//! Pixel-style effects drawn several at a time ([`Effect::render_chain`]):
//! one shader that calls their pixel functions one after another. It is an
//! effect made of theirs, compiled on a thread of its own once a chain has been
//! drawn a few times; until then they are drawn one by one.

use std::any::Any;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::ops::Range;

use super::*;

/// How often a chain is drawn before its shader is worth compiling.
const TRIED: u32 = 4;
/// Chains whose shaders are kept.
const KEPT: usize = 32;

/// What only makes sense while the effect reads a texture itself, or differs
/// between the effects of one chain.
const OWN_PASS: [&str; 11] = [
    "bae_load_input",
    "bae_sample_input",
    "bae_rect_input",
    "bae_tex_input",
    "bae_sources",
    "bae_out",
    "bae_store",
    "BAE_FRAME_INPUT_STRAIGHT",
    "BAE_FRAME_INPUT_OPAQUE",
    "seed",
    "pass_index",
];

/// The bytes of an effect's uniform, or `None`: these parameters change nothing.
type UniformBytes = dyn Fn(&EffectParams<'_>) -> Option<Vec<u8>> + Send + Sync;

/// A per-pixel effect written in Rust, for [`Effect::per_pixel`].
pub struct PixelFunction {
    /// Declares `struct <uniform>` and `fn <entry>(c: vec4<f32>) -> vec4<f32>`,
    /// premultiplied in and as the next effect gets it out, which reads the
    /// uniform as `u`.
    pub source: &'static [&'static str],
    /// The function.
    pub entry: &'static str,
    /// The uniform's type.
    pub uniform: &'static str,
    /// The uniform's bytes.
    pub bytes: Box<UniformBytes>,
}

impl std::fmt::Debug for PixelFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PixelFunction")
            .field("entry", &self.entry)
            .finish_non_exhaustive()
    }
}

/// An effect of a chain.
#[derive(Clone, Copy)]
enum Stage<'a> {
    Packaged(&'a DeclarativeEffect),
    Rust(&'a PixelFunction),
}

/// Whose code a stage runs.
#[derive(Clone)]
enum Code {
    Packaged(Arc<Shader>),
    Rust(&'static [&'static str]),
}

impl Stage<'_> {
    fn code(&self) -> Code {
        match self {
            Stage::Packaged(effect) => Code::Packaged(effect.shader.clone()),
            Stage::Rust(function) => Code::Rust(function.source),
        }
    }

    fn runs(&self, code: &Code) -> bool {
        match (self, code) {
            (Stage::Packaged(effect), Code::Packaged(shader)) => {
                Arc::ptr_eq(&effect.shader, shader)
            }
            (Stage::Rust(function), Code::Rust(source)) => std::ptr::eq(function.source, *source),
            _ => false,
        }
    }
}

struct Chain {
    code: Vec<Code>,
    format: wgpu::TextureFormat,
    tried: u32,
    effect: Option<Arc<DeclarativeEffect>>,
}

/// The chains drawn last, the latest at the end.
static CHAINS: Mutex<Vec<Chain>> = Mutex::new(Vec::new());

impl DeclarativeEffect {
    /// Whether its pixel function can be called by another effect's kernel.
    pub(super) fn joins(shader: &Shader) -> bool {
        let decl = &shader.decl;
        decl.shader_style() == ShaderStyle::Pixel
            && shader.sources == [Source::Input]
            && decl.cost.is_none()
            && decl.roi.is_none()
            && decl.features.is_empty()
            && !shader.files.iter().any(|file| {
                let mut names = identifiers(&file.text).peekable();
                while let Some((at, member)) = names.next() {
                    let name = &file.text[at];
                    // `frame` as a whole: its flags are the effect's own.
                    let whole = !member && name == "frame" && !names.peek().is_some_and(|n| n.1);
                    if whole || OWN_PASS.contains(&name) {
                        return true;
                    }
                }
                false
            })
    }
}

/// [`Effect::render_chain`] of the effects that know this module.
pub fn render(
    ctx: &mut EncodeContext<'_>,
    chain: &[(&dyn Any, EffectParams<'_>)],
    input: &GpuImage,
    output_roi: IRect,
) -> Result<Option<GpuImage>, RenderError> {
    let Some((_, first)) = chain.first() else {
        return Ok(None);
    };
    // The same layer at the same time: the frame is the same for all.
    let grid = pixel_scale(first, input);
    let layer = layer_rect(first, input, grid);
    let mut stages = Vec::with_capacity(chain.len());
    let mut values = Values {
        slots: Vec::new(),
        own: Vec::new(),
        scale: first.scale,
        aspect: f64::from(layer.width()) / f64::from(layer.height().max(1)),
    };
    for (effect, params) in chain {
        if let Some(effect) = effect.downcast_ref::<DeclarativeEffect>() {
            let own = effect.evaluate(params, layer);
            if !effect.is_identity(&own) {
                values.slots.extend(own.slots);
                values.own.push(frame_flags(params).to_le_bytes().to_vec());
                stages.push(Stage::Packaged(effect));
            }
        } else if let Some(function) = effect.downcast_ref::<PixelFunction>() {
            if let Some(bytes) = (function.bytes)(params) {
                values.own.push(bytes);
                stages.push(Stage::Rust(function));
            }
        } else {
            return Ok(None);
        }
    }
    if stages.len() < 2 {
        return Ok(None);
    }
    let gpu = ctx.gpu.clone();
    let Some((effect, program)) = ready(&gpu, &stages, ctx.format) else {
        return Ok(None);
    };
    let frame = FrameInfo::new(first, layer, grid, input.alpha);
    let plan = Plan {
        output: output_roi,
        textures: Vec::new(),
    };
    let output = effect.encode_in(ctx, &program, &values, &frame, input, &plan)?;
    Ok(Some(output))
}

/// The effect that does what `stages` do one after another, once compiled.
fn ready(
    gpu: &GpuContext,
    stages: &[Stage<'_>],
    format: wgpu::TextureFormat,
) -> Option<(Arc<DeclarativeEffect>, Arc<GpuProgram>)> {
    let mut chains = CHAINS.lock();
    let known = chains.iter().position(|chain| {
        chain.format == format
            && chain.code.len() == stages.len()
            && (stages.iter().zip(&chain.code)).all(|(stage, code)| stage.runs(code))
    });
    let mut chain = match known {
        Some(at) => chains.remove(at),
        None => Chain {
            code: stages.iter().map(Stage::code).collect(),
            format,
            tried: 0,
            effect: None,
        },
    };
    chain.tried += 1;
    if chain.tried > TRIED && chain.effect.is_none() {
        chain.effect = Some(Arc::new(join(stages, format)));
    }
    let effect = chain.effect.clone();
    if chains.len() >= KEPT {
        chains.remove(0);
    }
    chains.push(chain);
    drop(chains);
    let effect = effect?;
    let mut programs = effect.programs.lock();
    programs.retain(|slot| &slot.device == gpu.device());
    if let Some(slot) = programs.first() {
        let program = slot.result.get()?.clone().ok()?;
        drop(programs);
        return Some((effect, program));
    }
    let slot = Arc::new(ProgramSlot {
        device: gpu.device().clone(),
        format,
        draws: draws::pays(gpu),
        result: OnceLock::new(),
        redraw: Mutex::new(false),
    });
    programs.push(slot.clone());
    let (shader, name) = (effect.shader.clone(), effect.def.match_name.clone());
    let built = std::thread::Builder::new()
        .name("bae-wgsl-compile".into())
        .spawn(move || {
            bae_gpu::warm_up::lower_priority();
            if let Err(error) = slot.compile(&shader, &name) {
                tracing::warn!("effects stay apart: {name}: {error}");
            }
        });
    if let Err(error) = built {
        tracing::debug!("effects stay apart: {error}");
    }
    None
}

/// One effect of several: its parameters are theirs, its pixel function calls
/// theirs. Between two of them a colour is what the texture between them
/// would hold.
fn join(stages: &[Stage<'_>], format: wgpu::TextureFormat) -> DeclarativeEffect {
    let mut decl: EffectDecl =
        toml::from_str("id = \"chain\"\nname = \"\"\ncategory = \"\"\nimplementation = \"wgsl\"")
            .expect("a declaration");
    let mut files = Vec::new();
    let mut names = Vec::new();
    let half = format == wgpu::TextureFormat::Rgba16Float;
    let mut body = String::from("fn chain(c: vec4<f32>, px: BaePixel) -> vec4<f32> {\n");
    body.push_str("    var v = c;\n");
    for (k, stage) in stages.iter().enumerate() {
        if k > 0 && half {
            // GPUs round towards zero when they store a half float.
            body.push_str(
                "    v = bitcast<vec4<f32>>(bitcast<vec4<u32>>(v) & vec4(0xffffe000u));\n",
            );
        }
        match stage {
            Stage::Packaged(effect) => {
                let shader = &effect.shader;
                names.push(effect.def.match_name.as_str());
                decl.params.extend(shader.decl.params.iter().map(|param| {
                    let mut param = param.clone();
                    param.key = format!("s{k}_{}", param.key);
                    param
                }));
                let texts: Vec<_> = (shader.files.iter())
                    .map(|file| (file.path.as_str(), file.text.as_str()))
                    .collect();
                files.extend(own_names(&texts, k, false));
                decl.own_params.push((format!("s{k}_flags"), "u32".into()));
                files.push(SourceFile {
                    path: format!("{k}/clamp.wgsl"),
                    text: format!(
                        "fn host_clamp_s{k}(c: vec4<f32>) -> vec4<f32> {{\n    return bae_depth_clamp_as(c, params.s{k}_flags);\n}}\n"
                    ),
                });
                let entry = shader.decl.pixel_entry();
                let _ = writeln!(body, "    v = host_clamp_s{k}({entry}_s{k}(v, px));");
            }
            Stage::Rust(function) => {
                names.push(function.entry);
                let uniform = format!("{}_s{k}", function.uniform);
                decl.own_params.push((format!("s{k}_own"), uniform));
                let source = function.source.concat();
                files.extend(own_names(&[(function.entry, &source)], k, true));
                let _ = writeln!(body, "    v = {}_s{k}(v);", function.entry);
            }
        }
    }
    body.push_str("    return v;\n}\n");
    files.push(SourceFile {
        path: "chain.wgsl".into(),
        text: body,
    });
    decl.stores_as_is = true;
    let def = EffectDef {
        match_name: names.join(" + "),
        name: String::new(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    DeclarativeEffect::new(&EffectPackage {
        decl,
        def,
        shader_files: files,
    })
}

/// The files of the `k`th effect of a chain ([`renamed`]).
fn own_names(files: &[(&str, &str)], k: usize, uniform: bool) -> Vec<SourceFile> {
    let names: HashSet<&str> = files.iter().flat_map(|(_, text)| declared(text)).collect();
    (files.iter())
        .map(|(path, text)| SourceFile {
            path: format!("{k}/{path}"),
            text: renamed(text, &names, k, uniform),
        })
        .collect()
}

/// The identifiers of WGSL `text`, and whether each is a member (`.x`).
fn identifiers(text: &str) -> impl Iterator<Item = (Range<usize>, bool)> + '_ {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut at = 0;
    let mut member = false;
    std::iter::from_fn(move || {
        while at < bytes.len() {
            let start = at;
            let rest = &bytes[at..];
            if rest.starts_with(b"//") {
                at += rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
            } else if rest.starts_with(b"/*") {
                let mut depth = 0;
                while at < bytes.len() {
                    if bytes[at..].starts_with(b"/*") {
                        depth += 1;
                        at += 2;
                    } else if bytes[at..].starts_with(b"*/") {
                        depth -= 1;
                        at += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        at += 1;
                    }
                }
            } else if rest[0].is_ascii_digit() {
                // `1.5e3f`: no name.
                at += (rest.iter())
                    .position(|&b| !word(b) && b != b'.')
                    .unwrap_or(rest.len());
                member = false;
            } else if word(rest[0]) {
                at += rest.iter().position(|&b| !word(b)).unwrap_or(rest.len());
                return Some((start..at, std::mem::take(&mut member)));
            } else {
                at += 1;
                if !rest[0].is_ascii_whitespace() {
                    member = rest[0] == b'.';
                }
            }
        }
        None
    })
}

/// The names `text` declares at module scope.
fn declared(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let (mut depth, mut seen, mut keyword) = (0, 0, false);
    for (at, _) in identifiers(text) {
        let between = &text[seen..at.start];
        for b in between.bytes() {
            depth += match b {
                b'{' | b'(' => 1,
                b'}' | b')' => -1,
                _ => 0,
            };
        }
        seen = at.end;
        if depth != 0 {
            continue;
        }
        let name = &text[at];
        // `var<private>`: the name comes after the address space.
        if keyword && !between.trim_end().ends_with(['<', ',']) {
            names.push(name);
            keyword = false;
        } else if !keyword {
            keyword = matches!(
                name,
                "fn" | "struct" | "const" | "alias" | "override" | "var"
            );
        }
    }
    names
}

/// `text` as the `k`th effect of a chain: its `names` and parameters its own.
/// `uniform`: it reads its parameters as `u` ([`PixelFunction`]).
fn renamed(text: &str, names: &HashSet<&str>, k: usize, uniform: bool) -> String {
    let mut out = String::with_capacity(text.len() + 256);
    let mut copied = 0;
    let mut after_params = false;
    // Where `frame` was written, if that was the last name.
    let mut after_frame = None;
    for (at, member) in identifiers(text) {
        out.push_str(&text[copied..at.start]);
        copied = at.end;
        let name = &text[at];
        let params = std::mem::take(&mut after_params);
        let frame = after_frame.take();
        if member {
            if let Some(frame) = frame.filter(|_| name == "flags") {
                // Each effect has its own.
                out.truncate(frame);
                let _ = write!(out, "params.s{k}_flags");
                continue;
            }
            if params {
                let _ = write!(out, "s{k}_");
            }
            out.push_str(name);
        } else if names.contains(name) {
            let _ = write!(out, "{name}_s{k}");
        } else if name == "bae_input_straight" && k > 0 {
            // What an effect before it drew is premultiplied.
            out.push_str("bae_unpremultiply");
        } else if name == "bae_depth_clamp" {
            let _ = write!(out, "host_clamp_s{k}");
        } else if name == "u" && uniform {
            let _ = write!(out, "params.s{k}_own");
        } else {
            after_params = name == "params";
            after_frame = (name == "frame").then_some(out.len());
            out.push_str(name);
        }
    }
    out.push_str(&text[copied..]);
    out
}

#[test]
fn an_effects_names_become_its_own() {
    let text = "const A: f32 = 1e-4; // A params.x\nvar<private> held: f32;\nstruct T { size: f32 }\nfn tint(c: vec4f) -> T { let q = params.size.r + A; return T(q * c.a); }\n";
    let names: HashSet<&str> = declared(text).into_iter().collect();
    assert_eq!(names, HashSet::from(["A", "held", "T", "tint"]));
    assert_eq!(
        renamed(text, &names, 2, false),
        "const A_s2: f32 = 1e-4; // A params.x\nvar<private> held_s2: f32;\nstruct T_s2 { size: f32 }\nfn tint_s2(c: vec4f) -> T_s2 { let q = params.s2_size.r + A_s2; return T_s2(q * c.a); }\n"
    );
    let text = "fn f(c: vec4f) -> vec4f { return c * frame.time * f32(frame.flags); }";
    assert_eq!(
        renamed(text, &HashSet::from(["f"]), 1, false),
        "fn f_s1(c: vec4f) -> vec4f { return c * frame.time * f32(params.s1_flags); }"
    );
    let text = "fn levels(c: vec4f) -> vec4f { return c * u.gain; }";
    assert_eq!(
        renamed(text, &HashSet::from(["levels"]), 1, true),
        "fn levels_s1(c: vec4f) -> vec4f { return c * params.s1_own.gain; }"
    );
}
