//! Compute shaders as draws. Apple's GPUs compress what they draw into, not
//! what a compute shader writes: a full-screen pass that writes each pixel once
//! takes less than half the time as a draw, and so does whatever reads it.
//!
//! [`fragment_shader`] turns the WGSL of a kernel into a fragment shader that
//! computes the same number for the same pixel; [`wanted`] says when an image is
//! big enough to be worth a render pass of its own.

use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use crate::GpuContext;

/// From this many pixels on: a render pass costs about 45 µs whatever its size
/// (M4), which 0.45 million pixels make up for.
const PIXELS: u64 = 1 << 20;

/// Whether draws are what this GPU is faster at. (Measured on Apple's only.)
pub fn pays(gpu: &GpuContext) -> bool {
    gpu.adapter_info().backend == wgpu::Backend::Metal
}

thread_local! {
    static ALWAYS: Cell<Option<bool>> = const { Cell::new(None) };
    static DRAWN: Cell<usize> = const { Cell::new(0) };
}

/// For tests: runs `f` with everything of this thread that can be drawn drawn,
/// whatever the size, or nothing (on a GPU where [`pays`]). Returns how many
/// images were, too.
#[doc(hidden)]
pub fn with_draws<R>(all: bool, f: impl FnOnce() -> R) -> (R, usize) {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ALWAYS.set(self.0);
        }
    }
    let _restore = Restore(ALWAYS.replace(Some(all)));
    let before = DRAWN.get();
    let result = f();
    (result, DRAWN.get() - before)
}

/// What draws, made when an image is first big enough.
#[derive(Debug)]
pub struct Later<P> {
    made: OnceLock<Option<P>>,
    asked: AtomicBool,
}

impl<P> Default for Later<P> {
    fn default() -> Self {
        Self {
            made: OnceLock::new(),
            asked: AtomicBool::new(false),
        }
    }
}

impl<P> Later<P> {
    /// What was made, if [`wanted`] has said so.
    pub fn get(&self) -> Option<&P> {
        self.made.get()?.as_ref()
    }
}

/// Whether to draw `pixels` pixels with what `of` finds in `owner`: never at
/// first, while `make` makes it in the background.
pub fn wanted<T, P>(
    owner: &Arc<T>,
    pixels: u64,
    of: impl for<'a> Fn(&'a T) -> Option<&'a Later<P>> + Send + 'static,
    make: impl FnOnce(&T) -> Option<P> + Send + 'static,
) -> bool
where
    T: Send + Sync + 'static,
    P: Send + Sync + 'static,
{
    let always = ALWAYS.get();
    if !always.unwrap_or(pixels >= PIXELS) {
        return false;
    }
    let Some(later) = of(owner) else {
        return false;
    };
    if !later.asked.swap(true, Ordering::Relaxed) {
        let owner = owner.clone();
        let work = move || {
            if let Some(later) = of(&owner) {
                let _ = later.made.set(make(&owner));
            }
        };
        if always.is_some() {
            work();
        } else {
            let spawned = std::thread::Builder::new()
                .name("bae-draw-compile".into())
                .spawn(move || {
                    crate::warm_up::lower_priority();
                    work();
                });
            if let Err(e) = spawned {
                tracing::warn!("pipeline compile thread: {e}");
            }
        }
    }
    later.get().is_some()
}

/// The pipeline of a [`fragment_shader`].
pub fn pipeline(
    device: &wgpu::Device,
    label: &str,
    wgsl: &str,
    layout: &wgpu::BindGroupLayout,
    constants: &[(&str, f64)],
    format: wgpu::TextureFormat,
) -> Result<wgpu::RenderPipeline, wgpu::Error> {
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("drawn_vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("drawn_fs"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(e),
        None => Ok(pipeline),
    }
}

/// Draws the `size` pixels from the corner of `view` with a [`pipeline`]; the
/// rest becomes transparent.
pub fn draw(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
    offsets: &[u32],
    view: &wgpu::TextureView,
    size: [u32; 2],
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, offsets);
    pass.draw(0..3, 0..1);
    DRAWN.set(DRAWN.get() + 1);
}

/// The entry point `entry` of `wgsl` as the fragment shader `drawn_fs`: one
/// that stores in the image of binding `slot` alone, and there only the
/// invocation's own pixel, whatever its workgroup. That holds if `own` says so
/// of the text, given how a store begins, the invocation's name and where the
/// entry point's body is.
pub fn fragment_shader(
    wgsl: &str,
    slot: u32,
    entry: &str,
    own: impl FnOnce(&str, &str, Range<usize>) -> bool,
) -> Option<String> {
    // `@group(0) @binding(N) var dst: texture_storage_2d<...>;`
    let ty = wgsl.find("texture_storage_2d<")?;
    let from = wgsl[..ty].rfind([';', '}']).map_or(0, |i| i + 1);
    let to = ty + wgsl[ty..].find(';')? + 1;
    let declaration = &wgsl[from..to];
    let binding = format!("@binding({slot})");
    if !declaration.contains(&binding) || wgsl[to..].contains("texture_storage_2d<") {
        return None;
    }
    let name = declaration.split_once("var ")?.1.split_once(':')?.0.trim();
    let store = format!("textureStore({name},");

    // `@compute @workgroup_size(8, 8) fn main(@builtin(global_invocation_id) id: vec3u) {`
    let function = wgsl.find(&format!("fn {entry}("))?;
    let attributes = wgsl[..function].rfind([';', '}']).map_or(0, |i| i + 1);
    let arguments = function + "fn (".len() + entry.len();
    let end = arguments + closing(&wgsl[arguments..], b')')?;
    let id = (wgsl[arguments..end].trim().trim_end_matches(','))
        .strip_prefix("@builtin(global_invocation_id)")?
        .split_once(':')
        .filter(|(_, ty)| matches!(ty.trim(), "vec3u" | "vec3<u32>"))?
        .0
        .trim();
    let body = end + wgsl[end..].find('{')? + 1;
    let body = body..body + closing(&wgsl[body..], b'}')?;
    let compute: String = wgsl[attributes..function].split_whitespace().collect();
    let shared = wgsl[body.clone()].contains("workgroup");
    if !compute.contains("@compute@workgroup_size(") || shared || !own(&store, id, body) {
        return None;
    }

    // The pieces to replace, in the order they stand.
    let mut pieces = vec![
        (from..to, "\nvar<private> drawn_pixel: vec4<f32>;\n".into()),
        (attributes..function, "\n".into()),
        (arguments..end, format!("{id}: vec3<u32>")),
    ];
    for (start, _) in wgsl.match_indices(&store) {
        let first = start + store.len();
        let second = first + closing(&wgsl[first..], b',')? + 1;
        pieces.push((start..second, "drawn_pixel = (".into()));
    }
    pieces.sort_by_key(|(range, _): &(Range<usize>, String)| range.start);
    let mut out = String::with_capacity(wgsl.len() + 512);
    let mut at = 0;
    for (range, with) in pieces {
        out.push_str(&wgsl[at..range.start]);
        out.push_str(&with);
        at = range.end;
    }
    out.push_str(&wgsl[at..]);
    // The image's size it only asks for to stay inside, where a draw always is.
    let (size, inside) = (format!("textureDimensions({name})"), format!("{id}.xy>="));
    while let Some(at) = out.find(&size) {
        let test: String = (out[..at].rsplit_once("any(")?.1.split_whitespace()).collect();
        if test != inside {
            return None;
        }
        out.replace_range(at..at + size.len(), "vec2<u32>(4294967295u)");
    }
    out.push_str(&format!(
        "
@vertex
fn drawn_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {{
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, 1.0 - f32(i & 2u) * 2.0, 0.0, 1.0);
}}
@fragment
fn drawn_fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {{
    drawn_pixel = vec4<f32>(0.0);
    {entry}(vec3<u32>(vec2<u32>(at.xy), 0u));
    return drawn_pixel;
}}
"
    ));
    Some(out)
}

/// Whether all the stores in `wgsl` (what follows each `store`) that the entry
/// point with this `body` reaches go to one of the texels `own`, or to a name
/// for one: its own say so, and no function it could call has any.
pub fn stores_only(wgsl: &str, store: &str, own: &[String], body: Range<usize>) -> bool {
    let code: String = wgsl[body.clone()].split_whitespace().collect();
    let named = |texel: &str| {
        // (Once, and not a variable: it can only mean that.)
        let names = [format!("let{texel}="), format!("let{texel}:")];
        names.iter().map(|n| code.matches(n).count()).sum::<usize>() == 1
            && !code.contains(&format!("var{texel}"))
            && own
                .iter()
                .any(|own| code.contains(&format!("let{texel}={own};")))
    };
    let mut any = false;
    for (start, _) in wgsl.match_indices(store) {
        if wgsl[..start].ends_with("fn ") {
            // The definition of `store`.
            continue;
        }
        let to = &wgsl[start + store.len()..];
        if body.contains(&start) {
            let Some(end) = closing(to, b',') else {
                return false;
            };
            let texel: String = to[..end].split_whitespace().collect();
            if !own.contains(&texel) && !named(&texel) {
                return false;
            }
            any = true;
        } else {
            // In another entry point, or in a function that this one may call.
            let Some(function) = wgsl[..start].rfind("fn ") else {
                return false;
            };
            let from = wgsl[..function].rfind([';', '}']).map_or(0, |i| i + 1);
            if !wgsl[from..function].contains("@compute") {
                return false;
            }
        }
    }
    any
}

/// Where the first `end` outside of brackets is.
fn closing(text: &str, end: u8) -> Option<usize> {
    let mut depth = 0;
    for (i, b) in text.bytes().enumerate() {
        match b {
            _ if b == end && depth == 0 => return Some(i),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    None
}
