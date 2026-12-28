//! GPU drawing of text with Vello (feature `render`).
//!
//! * [`encode`] appends a [`TextLayout`] to a `vello::Scene` (glyph outlines,
//!   fill and stroke in AE's per-character paint order, faux bold/italic).
//! * [`TextSource`] / [`TextProvider`] plug text layers into bae-render
//!   ([`crate::TEXT_PROVIDER`]); rendering goes through bae-vector's shared
//!   [`VelloRenderer`].

use std::sync::Arc;

use bae_anim::EvaluatedLayer;
use bae_gpu::GpuContext;
use bae_model::{FillAndStroke, TextDocument, Time};
use bae_render::{
    ContentPlane, CustomContent, EncodeContext, FrameBatches, GpuImage, IRect, LayerSource,
    MovingContent, RenderError, SourceProvider, SourceRequest,
};
use bae_vector::batch::VectorBatch;
use bae_vector::render::{
    RenderMemo, ShapeSource, SourceCache, VectorDraw, VelloRenderer, cpu_paint,
};
use bae_vector::variable_stroke::merged;
use kurbo::{Affine, BezPath, Diagonal2, Rect};
use parking_lot::Mutex;
use vello::peniko::{self, Color};
use vello::{FontEmbolden, Glyph, NormalizedCoord};

use crate::fonts::{FontSystem, SharedFonts};
use crate::layout::{GlyphRun, PositionedGlyph, TextLayout, TextPaint, layout_text};
use crate::outline::{glyph_outlines, run_of, wider_than_a_contour};

/// Rasterize a family sample for the Character menu during background warm-up.
pub fn font_menu_sample(fonts: &mut FontSystem, family: &str, width: u16, height: u16) -> Vec<u8> {
    let doc = TextDocument::new("Aa", family, 32.0);
    let layout = layout_text(fonts, &doc);
    let mut ctx = vello_cpu::RenderContext::new(width, height);
    if let Some(bounds) = layout.bounds(false) {
        let w = f64::from(width);
        let h = f64::from(height);
        let scale = ((w - 2.0) / bounds.width().max(1.0))
            .min((h - 2.0) / bounds.height().max(1.0))
            .min(1.0);
        let center = bounds.center();
        let transform = Affine::translate((w * 0.5 - center.x * scale, h * 0.5 - center.y * scale))
            * Affine::scale(scale);
        draw_cpu(&mut ctx, &layout, transform);
    }
    ctx.flush();
    let mut pixmap = vello_cpu::Pixmap::new(width, height);
    ctx.render(&mut pixmap, &mut vello_cpu::Resources::new());
    pixmap
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[3])
        .collect()
}

/// The glyph draws of `text` encoded once, in layer space, for text that
/// draws the same every frame (no per-character styles): each frame appends
/// them with its transform ([`vello::Scene::append`] multiplies the identity
/// transform of every glyph run by it, giving what drawing with it encodes)
/// instead of encoding every character's fill and stroke again. A text with
/// a fill and a stroke draws each character twice, each a call that parses
/// the font. `None` with per-character styles or a colour or bitmap font
/// (Vello bakes the transform into those glyphs' paths).
fn glyph_fragment(text: &TextLayout) -> Option<vello::Scene> {
    if !text.styles.is_empty() || text.runs.iter().any(has_own_colors) {
        return None;
    }
    let mut scene = vello::Scene::new();
    encode_clipped(&mut scene, text, Affine::IDENTITY, None);
    Some(scene)
}

/// Whether the run's font may draw its glyphs in colours of its own, or as pictures: they are
/// larger than their outlines (or it does not parse).
fn has_own_colors(run: &GlyphRun) -> bool {
    use skrifa::MetadataProvider as _;
    use skrifa::raw::TableProvider as _;
    match skrifa::FontRef::from_index(run.font.data.as_ref(), run.font.index) {
        Ok(font) => {
            (font.colr().is_ok() && font.cpal().is_ok()) || !font.bitmap_strikes().is_empty()
        }
        Err(_) => true,
    }
}

fn encode_clipped(
    scene: &mut vello::Scene,
    text: &TextLayout,
    transform: Affine,
    mut viewport: Option<Rect>,
) {
    for &pass in Pass::of(text.fill_and_stroke) {
        for run in &text.runs {
            for_batches(text, run, transform, |glyphs, matrix, paint, opacity| {
                let paint = pass.keep(paint);
                if paint.fill.is_none() && paint.stroke.is_none() {
                    return;
                }
                if opacity < 1.0 {
                    let clip = viewport.get_or_insert_with(|| {
                        transform
                            .transform_rect_bbox(text.bounds(true).unwrap_or_default())
                            .inflate(1.0, 1.0)
                    });
                    scene.push_layer(
                        peniko::Fill::NonZero,
                        peniko::Mix::Normal,
                        opacity,
                        Affine::IDENTITY,
                        clip,
                    );
                }
                encode_batch(scene, run, matrix, glyphs, paint);
                if opacity < 1.0 {
                    scene.pop_layer();
                }
            });
        }
    }
}

/// What one pass over the glyphs paints: fill and stroke character by
/// character, or (More Options > Fill & Stroke) every stroke in one pass
/// and every fill in another.
#[derive(Clone, Copy)]
enum Pass {
    Both,
    Fills,
    Strokes,
}

impl Pass {
    fn of(order: FillAndStroke) -> &'static [Pass] {
        match order {
            FillAndStroke::PerCharacter => &[Pass::Both],
            FillAndStroke::AllFillsOverAllStrokes => &[Pass::Strokes, Pass::Fills],
            FillAndStroke::AllStrokesOverAllFills => &[Pass::Fills, Pass::Strokes],
        }
    }

    fn keep(self, mut paint: TextPaint) -> TextPaint {
        match self {
            Pass::Both => {}
            Pass::Fills => paint.stroke = None,
            Pass::Strokes => paint.fill = None,
        }
        paint
    }
}

// Plain text stays batched by font run. Adjacent identical animator results can
// also share a glyph draw, including clusters shaped into several glyphs.
fn for_batches(
    text: &TextLayout,
    run: &GlyphRun,
    transform: Affine,
    mut visit: impl FnMut(&[PositionedGlyph], Affine, TextPaint, f32),
) {
    if text.styles.is_empty() {
        visit(&run.glyphs, transform, run.paint, 1.0);
        return;
    }
    for batch in run.glyphs.chunk_by(|a, b| {
        a.char_index == b.char_index
            || (text.styles[a.char_index].opacity == 1.0
                && text.styles[a.char_index] == text.styles[b.char_index])
    }) {
        let style = text.styles[batch[0].char_index];
        let mut paint = style.paint;
        let mut opacity = style.opacity;
        if batch.len() == 1 && (paint.fill.is_none() || paint.stroke.is_none()) {
            // A single paint operation needs no intermediate layer.
            if let Some(fill) = &mut paint.fill {
                fill[3] *= opacity;
            }
            if let Some(stroke) = &mut paint.stroke {
                stroke.color[3] *= opacity;
            }
            opacity = 1.0;
        }
        visit(batch, transform * style.transform, paint, opacity);
    }
}

fn encode_batch(
    scene: &mut vello::Scene,
    run: &GlyphRun,
    transform: Affine,
    glyphs: &[PositionedGlyph],
    paint: TextPaint,
) {
    let fill = paint.fill.map(|c| peniko::Brush::Solid(Color::new(c)));
    let stroke = paint.stroke.map(|s| {
        let style = bae_vector::StrokeStyle {
            width: s.width,
            join: s.join,
            miter_limit: s.miter_limit,
            ..bae_vector::StrokeStyle::default()
        };
        (style, peniko::Brush::Solid(Color::new(s.color)))
    });
    match (&fill, &stroke) {
        (None, None) => {}
        (Some(f), None) => draw(scene, run, transform, glyphs, Paint::Fill(f)),
        (None, Some((style, brush))) => {
            draw(scene, run, transform, glyphs, Paint::Stroke(style, brush))
        }
        (Some(f), Some((style, brush))) => {
            // Per character: a later character's paint covers an earlier one's.
            for g in glyphs {
                let one = std::slice::from_ref(g);
                if paint.stroke_over_fill {
                    draw(scene, run, transform, one, Paint::Fill(f));
                    draw(scene, run, transform, one, Paint::Stroke(style, brush));
                } else {
                    draw(scene, run, transform, one, Paint::Stroke(style, brush));
                    draw(scene, run, transform, one, Paint::Fill(f));
                }
            }
        }
    }
}

enum Paint<'a> {
    Fill(&'a peniko::Brush),
    Stroke(&'a bae_vector::StrokeStyle, &'a peniko::Brush),
}

/// How far a stroke's outline may be from it, in pixels.
const TOLERANCE: f64 = 0.01;

fn draw(
    scene: &mut vello::Scene,
    run: &GlyphRun,
    transform: Affine,
    glyphs: &[PositionedGlyph],
    paint: Paint<'_>,
) {
    // Strokes wider than a contour of their glyph are filled as outlines. The
    // characters' own scale (horizontal, vertical, small capitals) does not
    // widen a stroke, so it is drawn round the scaled outline (AE 26.2).
    if let Paint::Stroke(style, brush) = &paint {
        let scaled = {
            let [a, b, c, d, ..] = run.basis.as_coeffs();
            (a.hypot(b) - 1.0).abs() > 1e-6 || (c.hypot(d) - 1.0).abs() > 1e-6
        };
        let wide = |g: &PositionedGlyph| wider_than_a_contour(run, g.id, style.width);
        if !scaled && !glyphs.iter().any(wide) {
            draw_run(scene, run, transform, glyphs, &paint);
            return;
        }
        let scale = transform.as_coeffs()[..4]
            .iter()
            .fold(0.0, |m: f64, c| m.max(c.abs()));
        for g in glyphs {
            let path = glyph_outlines(&run_of(run, *g)).pop().flatten();
            let tolerance = TOLERANCE / scale.max(1e-3);
            let outline = path
                .as_ref()
                .and_then(|path| merged(path, style, tolerance));
            match (outline, &path) {
                (Some(o), _) => scene.fill(peniko::Fill::NonZero, transform, *brush, None, &o),
                (None, Some(path)) if scaled => {
                    scene.stroke(&style.to_kurbo(), transform, *brush, None, path);
                }
                _ => draw_run(scene, run, transform, std::slice::from_ref(g), &paint),
            }
        }
        return;
    }
    draw_run(scene, run, transform, glyphs, &paint);
}

fn draw_run(
    scene: &mut vello::Scene,
    run: &GlyphRun,
    transform: Affine,
    glyphs: &[PositionedGlyph],
    paint: &Paint<'_>,
) {
    // vello's `NormalizedCoord` is the raw F2Dot14 bits.
    let coords: &[NormalizedCoord] = &run.normalized_coords;
    let skew = f64::from(run.skew_degrees).to_radians().tan();
    let mut builder = scene
        .draw_glyphs(&run.font)
        .font_size(run.font_size)
        .transform(transform)
        .normalized_coords(coords);
    if skew != 0.0 || run.basis != Affine::IDENTITY {
        // Vello applies the glyph transform in font space (y up): leaning right
        // moves points above the baseline (y > 0) to +x.
        builder = builder.glyph_transform(Some(
            Affine::FLIP_Y
                * run.basis
                * Affine::FLIP_Y
                * Affine::new([1.0, 0.0, skew, 1.0, 0.0, 0.0]),
        ));
    }
    if run.embolden > 0.0 {
        let e = f64::from(run.embolden);
        builder = builder.font_embolden(FontEmbolden::new(Diagonal2::new(e, e)));
    }
    let glyphs = glyphs.iter().map(|g| Glyph {
        id: g.id,
        x: g.x,
        y: g.y,
    });
    match paint {
        Paint::Fill(brush) => builder.brush(*brush).draw(peniko::Fill::NonZero, glyphs),
        Paint::Stroke(style, brush) => builder.brush(*brush).draw(&style.to_kurbo(), glyphs),
    }
}

/// How far blurred characters spread beyond their outlines (3σ).
fn blur_reach(text: &TextLayout) -> [f64; 2] {
    text.styles
        .iter()
        .fold([0.0f64; 2], |m, s| {
            [
                m[0].max(f64::from(s.blur[0])),
                m[1].max(f64::from(s.blur[1])),
            ]
        })
        .map(|b| (3.0 * crate::animator::blur_sigma(b)).ceil())
}

/// Integer layer-pixel bounds of a layout (stroke and one pixel of
/// anti-aliasing included); empty when nothing is drawn.
pub fn pixel_bounds(text: &TextLayout) -> IRect {
    let pad = blur_reach(text);
    match text.bounds(true).map(|r| r.inflate(pad[0], pad[1])) {
        Some(r) if r.is_finite() => {
            let clamp = |v: f64| v.clamp(-f64::from(1 << 24), f64::from(1 << 24));
            IRect::new(
                clamp(r.x0.floor()) as i32 - 1,
                clamp(r.y0.floor()) as i32 - 1,
                clamp(r.x1.ceil()) as i32 + 1,
                clamp(r.y1.ceil()) as i32 + 1,
            )
        }
        _ => IRect::EMPTY,
    }
}

/// A laid-out text layer as a bae-render layer source.
#[derive(Debug)]
pub struct TextSource {
    layout: Arc<TextLayout>,
    bounds: IRect,
    hash: u64,
    memo: Arc<RenderMemo>,
    placed: Mutex<Option<Arc<PlacedText>>>,
    /// Per-character 3D: the characters as planes, made once.
    planes: std::sync::OnceLock<Option<Arc<[ContentPlane]>>>,
    fragment: Arc<Fragment>,
    /// Characters that blend with each other, drawn as shapes.
    blended: Option<Arc<ShapeSource>>,
}

/// The display list of a text whose characters blend with those before them
/// (More Options > Inter-Character Blending, AE-TXT-050): each with its fill
/// and stroke as one; with Fill & Stroke in passes only what the upper one
/// paints, among itself. `None`: they do not blend; neither does BAE blend
/// blurred characters (AE does).
fn blended_scene(text: &TextLayout) -> Option<bae_vector::VectorScene> {
    use bae_vector::{Brush, DrawItem, FillDraw, FillRule, LayerDraw, StrokeDraw, StrokeStyle};
    if text.blend == bae_vector::BlendMode::Normal || !text.blurs().is_empty() {
        return None;
    }
    let characters = crate::outline::char_outlines(text);
    let pass = |pass: Pass, blend| -> Vec<DrawItem> {
        let draw = |c: &crate::CharOutline| {
            // Its outlines before its own transform, which its stroke takes
            // too.
            let style = text.styles.get(c.char_index);
            let transform = style.map_or(Affine::IDENTITY, |s| s.transform);
            if transform.determinant() == 0.0 {
                return None;
            }
            let path = transform.inverse() * c.path.clone();
            let paint = pass.keep(c.paint);
            let fill = paint.fill.map(|color| {
                DrawItem::Fill(FillDraw {
                    path: path.clone(),
                    transform,
                    rule: FillRule::NonZero,
                    brush: Brush::Solid(color),
                    opacity: 1.0,
                })
            });
            let stroke = paint.stroke.map(|s| {
                let style = StrokeStyle {
                    width: s.width,
                    join: s.join,
                    miter_limit: s.miter_limit,
                    ..StrokeStyle::default()
                };
                DrawItem::Stroke(StrokeDraw {
                    outline: merged(&path, &style, TOLERANCE),
                    path: path.clone(),
                    transform,
                    style,
                    brush: Brush::Solid(s.color),
                    opacity: 1.0,
                })
            });
            let mut items: Vec<DrawItem> = fill.into_iter().chain(stroke).collect();
            if !paint.stroke_over_fill {
                items.reverse();
            }
            let opacity = style.map_or(1.0, |s| s.opacity);
            (!items.is_empty() && opacity > 0.0)
                .then(|| DrawItem::Layer(LayerDraw::new(opacity, blend, items)))
        };
        characters.iter().filter_map(draw).collect()
    };
    let normal = bae_vector::BlendMode::Normal;
    let items = match *Pass::of(text.fill_and_stroke) {
        [lower, upper] => {
            let mut items = pass(lower, normal);
            let above = LayerDraw::new(1.0, normal, pass(upper, text.blend));
            items.push(DrawItem::Layer(above));
            items
        }
        _ => pass(Pass::Both, text.blend),
    };
    Some(bae_vector::VectorScene { items })
}

/// [`glyph_fragment`] of a source, made on the first draw.
#[derive(Default)]
struct Fragment(std::sync::OnceLock<Option<vello::Scene>>);

impl std::fmt::Debug for Fragment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fragment")
    }
}

impl TextSource {
    /// A source drawing `layout` (layer space).
    pub fn new(layout: Arc<TextLayout>) -> Self {
        Self {
            bounds: pixel_bounds(&layout),
            hash: layout.content_hash(),
            memo: Arc::default(),
            placed: Mutex::default(),
            planes: std::sync::OnceLock::new(),
            fragment: Arc::default(),
            blended: blended_scene(&layout).map(|s| Arc::new(ShapeSource::new(Arc::new(s)))),
            layout,
        }
    }

    /// The layout.
    pub fn layout(&self) -> &Arc<TextLayout> {
        &self.layout
    }

    /// Renders `roi` at `scale` on `gpu` with the shared Vello renderer.
    pub fn render_on(
        &self,
        gpu: &Arc<GpuContext>,
        roi: IRect,
        scale: f64,
    ) -> Result<GpuImage, RenderError> {
        let roi = roi.intersect(&self.bounds);
        self.memo.get_or_render(gpu, roi, scale, || {
            let blurs = self.layout.blurs();
            if !blurs.is_empty() {
                return render_blurred(gpu, &self.layout, &blurs, roi, scale);
            }
            VelloRenderer::shared(gpu)?.render_region(gpu, roi, scale, self.layout.as_ref())
        })
    }

    /// Renders `roi` at `scale` with a specific renderer (e.g. a forced backend).
    pub fn render_with(
        &self,
        renderer: &VelloRenderer,
        gpu: &GpuContext,
        roi: IRect,
        scale: f64,
    ) -> Result<GpuImage, RenderError> {
        let roi = roi.intersect(&self.bounds);
        let blurs = self.layout.blurs();
        if !blurs.is_empty() {
            return render_blurred(gpu, &self.layout, &blurs, roi, scale);
        }
        renderer.render_region(gpu, roi, scale, self.layout.as_ref())
    }
}

/// Text with blurred characters (Animate Text > Blur), drawn with `vello_cpu`:
/// the sharp characters, then the characters of each Blur value blurred over
/// them, uploaded as one premultiplied texture covering `roi`.
fn render_blurred(
    gpu: &GpuContext,
    text: &TextLayout,
    blurs: &[[f32; 2]],
    roi: IRect,
    scale: f64,
) -> Result<GpuImage, RenderError> {
    use bae_gpu::wgpu;
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = (f64::from(roi.width()) * scale).ceil() as u32;
    let height = (f64::from(roi.height()) * scale).ceil() as u32;
    let limit = gpu
        .limits()
        .max_texture_dimension_2d
        .min(u32::from(u16::MAX));
    if width > limit || height > limit {
        return Err(RenderError::TooLarge {
            width,
            height,
            limit,
        });
    }
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let base = Affine::scale(scale) * Affine::translate((-f64::from(roi.x0), -f64::from(roi.y0)));
    let raster = |layout: &TextLayout, w: usize, h: usize, transform: Affine| {
        let mut ctx = vello_cpu::RenderContext::new(w as u16, h as u16);
        draw_cpu(&mut ctx, layout, transform);
        ctx.flush();
        let mut pixmap = vello_cpu::Pixmap::new(w as u16, h as u16);
        ctx.render(&mut pixmap, &mut vello_cpu::Resources::new());
        pixmap.data_as_u8_slice().to_vec()
    };
    let sharp = |i: usize| blurs.get(i).is_none_or(|b| *b == [0.0; 2]);
    let mut out = raster(&text.subset(sharp), w, h, base);
    let mut values: Vec<[f32; 2]> = blurs.iter().copied().filter(|b| *b != [0.0; 2]).collect();
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values.dedup();
    for value in values {
        let part = text.subset(|i| blurs.get(i) == Some(&value));
        let Some(ink) = part.bounds(true) else {
            continue;
        };
        let sigma = value.map(|b| crate::animator::blur_sigma(f64::from(b) * scale));
        let (gx, gy) = ((3.0 * sigma[0]).ceil() + 1.0, (3.0 * sigma[1]).ceil() + 1.0);
        // The characters and their spread, as far as it can reach the target.
        let region = base
            .transform_rect_bbox(ink)
            .inflate(gx, gy)
            .intersect(Rect::new(-gx, -gy, w as f64 + gx, h as f64 + gy));
        let (x0, y0) = (region.x0.floor(), region.y0.floor());
        let pw = (region.x1.ceil() - x0).clamp(0.0, f64::from(u16::MAX)) as usize;
        let ph = (region.y1.ceil() - y0).clamp(0.0, f64::from(u16::MAX)) as usize;
        if pw == 0 || ph == 0 {
            continue;
        }
        let mut px = raster(&part, pw, ph, Affine::translate((-x0, -y0)) * base);
        crate::blur::gaussian(&mut px, pw, ph, sigma);
        crate::blur::over(&mut out, [w, h], &px, [pw, ph], [x0 as i64, y0 as i64]);
    }
    let texture = bae_gpu::transfer::create_texture_with_data(
        gpu,
        &wgpu::TextureDescriptor {
            label: Some("bae-text.blur"),
            size: wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: bae_vector::render::VELLO_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        },
        &out,
    )?;
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(GpuImage::new(
        texture,
        view,
        roi,
        bae_render::ImageAlpha::Premultiplied,
        1.0 / scale,
    ))
}

impl VectorDraw for TextLayout {
    fn encode(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect) {
        encode_clipped(scene, self, transform, Some(viewport));
    }

    fn encode_part(&self, scene: &mut vello::Scene, transform: Affine, viewport: Rect) {
        let part = self.shown_in(transform, viewport, has_own_colors);
        encode_clipped(scene, &part, transform, Some(viewport));
    }

    fn draw_cpu(&self, ctx: &mut vello_cpu::RenderContext, transform: Affine) {
        draw_cpu(ctx, self, transform);
    }
}

/// Draws `text` with `vello_cpu` (software fallback of [`encode`]): glyph
/// outlines from skrifa, filled and stroked as paths in the same per-character
/// order. Colour (COLR/bitmap) glyphs are drawn as their outlines.
pub fn draw_cpu(ctx: &mut vello_cpu::RenderContext, text: &TextLayout, transform: Affine) {
    ctx.set_fill_rule(peniko::Fill::NonZero);
    let outlines: Vec<_> = text.runs.iter().map(glyph_outlines).collect();
    for &pass in Pass::of(text.fill_and_stroke) {
        for (run, outlines) in text.runs.iter().zip(&outlines) {
            let mut paths = outlines.iter();
            for_batches(text, run, transform, |glyphs, matrix, paint, opacity| {
                let paths = paths.by_ref().take(glyphs.len());
                let paint = pass.keep(paint);
                if paint.fill.is_none() && paint.stroke.is_none() {
                    paths.for_each(drop);
                    return;
                }
                if opacity < 1.0 {
                    ctx.push_layer(None, None, Some(opacity), None, None);
                }
                ctx.set_transform(matrix);
                let fill = paint
                    .fill
                    .map(|c| cpu_paint(peniko::Brush::Solid(Color::new(c))));
                let stroke = paint.stroke.map(|s| {
                    let style = bae_vector::StrokeStyle {
                        width: s.width,
                        join: s.join,
                        miter_limit: s.miter_limit,
                        ..bae_vector::StrokeStyle::default()
                    };
                    (style, cpu_paint(peniko::Brush::Solid(Color::new(s.color))))
                });
                for path in paths.flatten() {
                    let paint_fill = |ctx: &mut vello_cpu::RenderContext| {
                        if let Some(f) = &fill {
                            ctx.set_paint(f.clone());
                            ctx.fill_path(path);
                        }
                    };
                    let paint_stroke = |ctx: &mut vello_cpu::RenderContext| {
                        if let Some((style, brush)) = &stroke {
                            ctx.set_paint(brush.clone());
                            match merged(path, style, TOLERANCE) {
                                Some(outline) => ctx.fill_path(&outline),
                                None => {
                                    ctx.set_stroke(style.to_kurbo());
                                    ctx.stroke_path(path);
                                }
                            }
                        }
                    };
                    if paint.stroke_over_fill {
                        paint_fill(ctx);
                        paint_stroke(ctx);
                    } else {
                        paint_stroke(ctx);
                        paint_fill(ctx);
                    }
                }
                if opacity < 1.0 {
                    ctx.pop_layer();
                }
            });
        }
    }
}

/// Rasterizes the editable layer preview with the same outlines and paints as
/// a render, `scale` pixels per layer pixel (the screen's, so it stays sharp
/// on Retina and zoomed in), at most 4096 pixels on a side.
pub fn preview_image(layout: &TextLayout, scale: f64) -> Option<(Rect, vello_cpu::Pixmap)> {
    let ink = layout.bounds(true)?.inflate(1., 1.).expand();
    let scale = (4096. / ink.width().max(ink.height())).min(scale.max(0.01));
    let width = (ink.width() * scale).ceil() as u16;
    let height = (ink.height() * scale).ceil() as u16;
    if width == 0 || height == 0 {
        return None;
    }
    let mut ctx = vello_cpu::RenderContext::new(width, height);
    draw_cpu(
        &mut ctx,
        layout,
        Affine::scale(scale) * Affine::translate((-ink.x0, -ink.y0)),
    );
    let mut image = vello_cpu::Pixmap::new(width, height);
    ctx.render(&mut image, &mut vello_cpu::Resources::new());
    let rect = Rect::new(
        ink.x0,
        ink.y0,
        ink.x0 + f64::from(width) / scale,
        ink.y0 + f64::from(height) / scale,
    );
    Some((rect, image))
}

/// Glyph outlines in composition coordinates. The final preview grid determines
/// both the curve coverage and the ROI's texel origin.
#[derive(Clone, Debug)]
struct PlacedText {
    layout: Arc<TextLayout>,
    transform: Affine,
    bounds: IRect,
    hash: u64,
    memo: Arc<RenderMemo>,
    /// The source's [`glyph_fragment`].
    fragment: Arc<Fragment>,
}

impl VectorDraw for PlacedText {
    fn encode(&self, scene: &mut vello::Scene, to_texels: Affine, viewport: Rect) {
        let transform = to_texels * self.transform;
        match self.fragment.0.get_or_init(|| glyph_fragment(&self.layout)) {
            Some(fragment) => scene.append(fragment, Some(transform)),
            None => self.layout.encode(scene, transform, viewport),
        }
    }

    fn encode_part(&self, scene: &mut vello::Scene, to_texels: Affine, viewport: Rect) {
        (self.layout).encode_part(scene, to_texels * self.transform, viewport);
    }

    fn draw_cpu(&self, ctx: &mut vello_cpu::RenderContext, to_texels: Affine) {
        self.layout.draw_cpu(ctx, to_texels * self.transform);
    }
}

impl PlacedText {
    /// The part of `roi` (composition pixels) it covers, from its bounds' corner.
    fn local_roi(&self, roi: IRect) -> IRect {
        let roi = roi.intersect(&self.bounds);
        IRect::new(
            roi.x0 - self.bounds.x0,
            roi.y0 - self.bounds.y0,
            roi.x1 - self.bounds.x0,
            roi.y1 - self.bounds.y0,
        )
    }
}

impl LayerSource for PlacedText {
    fn size(&self) -> [u32; 2] {
        self.bounds.size()
    }
    fn bounds(&self) -> IRect {
        self.bounds
    }
    fn content_hash(&self, _: Time) -> u64 {
        self.hash
    }
    /// A text layer that moved or turned is drawn again (at its new
    /// transform): with the frame's other vector rasters, in one pass.
    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        let gpu = batches.gpu().clone();
        batches.get::<VectorBatch>().add(
            &gpu,
            Arc::new(self.clone()),
            &self.memo,
            self.local_roi(request.roi),
            request.scale,
        );
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let roi = request.roi.intersect(&self.bounds);
        let local = self.local_roi(request.roi);
        let mut image = self.memo.get_or_render(ctx.gpu, local, request.scale, || {
            VelloRenderer::shared(ctx.gpu)?.render_region(ctx.gpu, local, request.scale, self)
        })?;
        image.rect = roi;
        Ok(image)
    }
}

impl LayerSource for TextSource {
    fn size(&self) -> [u32; 2] {
        [self.bounds.x1.max(0) as u32, self.bounds.y1.max(0) as u32]
    }

    /// Text is drawn around the first baseline's start: glyphs above the baseline
    /// have negative y.
    fn bounds(&self) -> IRect {
        self.bounds
    }

    /// Turned text: around the characters' own turned boxes, as in AE.
    fn effect_box(&self, matrix: [f64; 6]) -> bae_render::Rect {
        let matrix = Affine::new(matrix);
        let r = self.layout.placed_rect(matrix).unwrap_or_else(|| {
            let b = self.bounds.to_rect();
            matrix.transform_rect_bbox(kurbo::Rect::new(b.x0, b.y0, b.x1, b.y1))
        });
        let [x, y] = blur_reach(&self.layout);
        let blur = matrix
            .with_translation(kurbo::Vec2::ZERO)
            .transform_rect_bbox(kurbo::Rect::new(-x, -y, x, y));
        let r = r.inflate(blur.x1, blur.y1);
        bae_render::Rect::new(r.x0, r.y0, r.x1, r.y1)
    }

    fn content_hash(&self, _time: Time) -> u64 {
        self.hash
    }

    fn placed(&self, matrix: [f64; 6], bounds: IRect) -> Option<Arc<dyn LayerSource>> {
        use std::hash::{Hash, Hasher};
        if self.layout.styles.iter().any(|style| style.blur != [0.; 2]) {
            return None;
        }
        let transform =
            Affine::translate((-f64::from(bounds.x0), -f64::from(bounds.y0))) * Affine::new(matrix);
        let mut cached = self.placed.lock();
        if let Some(text) = cached.as_ref()
            && text.transform == transform
            && text.bounds == bounds
        {
            return Some(text.clone());
        }
        let mut h = rustc_hash::FxHasher::default();
        ("placed glyphs", self.hash, matrix.map(f64::to_bits), bounds).hash(&mut h);
        // A move by whole render texels only changes where the image is used.
        let memo = cached
            .as_ref()
            .filter(|text| text.transform == transform)
            .map(|text| text.memo.clone())
            .unwrap_or_default();
        let text = Arc::new(PlacedText {
            layout: self.layout.clone(),
            transform,
            bounds,
            hash: h.finish(),
            memo,
            fragment: self.fragment.clone(),
        });
        *cached = Some(text.clone());
        Some(text)
    }

    /// As a shape in space ([`ShapeSource`]): drawn at the size it has from the camera,
    /// with the frame's other vector rasters.
    fn batch(&self, batches: &mut FrameBatches, request: &SourceRequest) {
        if !self.layout.blurs().is_empty() {
            return;
        }
        let gpu = batches.gpu().clone();
        batches.get::<VectorBatch>().add(
            &gpu,
            self.layout.clone(),
            &self.memo,
            request.roi.intersect(&self.bounds),
            request.scale,
        );
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        self.render_on(ctx.gpu, request.roi, request.scale)
    }
}

/// Creates [`TextSource`]s for [`crate::TEXT_PROVIDER`] content, laying text out
/// with its own [`FontSystem`]. Sources are cached by `CustomContent::hash`.
#[derive(Debug, Default)]
pub struct TextProvider {
    fonts: SharedFonts,
    cache: Mutex<SourceCache<TextSource>>,
}

impl TextProvider {
    /// The process-wide system font provider used by layers and text effects.
    pub fn shared() -> Arc<Self> {
        static SYSTEM: std::sync::LazyLock<Arc<TextProvider>> = std::sync::LazyLock::new(|| {
            Arc::new(TextProvider {
                fonts: crate::fonts::system_fonts(),
                cache: Mutex::default(),
            })
        });
        SYSTEM.clone()
    }

    pub fn layout_for_render(&self, doc: &TextDocument) -> Result<TextLayout, RenderError> {
        let mut fonts = self.render_fonts()?;
        Ok(layout_text(fonts.get_or_insert_with(FontSystem::new), doc))
    }

    /// A provider with the system fonts (scanned on first use).
    pub fn new() -> Self {
        Self::default()
    }

    /// Expressions' `sourceRectAtTime` measures text and shapes with this
    /// provider (process-wide).
    pub fn measure_expressions(self: &Arc<Self>) {
        bae_anim::set_source_bounds(self.clone());
    }

    /// Scans the system fonts now (the app's warm-up) instead of at the first
    /// text layer.
    pub fn load_fonts(&self) {
        self.fonts.lock().get_or_insert_with(FontSystem::new);
    }

    /// The fonts for the render path. On an interactive thread it never waits
    /// for the warm-up still scanning them (the frame is drawn again later).
    fn render_fonts(&self) -> Result<parking_lot::MutexGuard<'_, Option<FontSystem>>, RenderError> {
        if bae_render::is_interactive_thread() && bae_gpu::warm_up::is_running() {
            return match self.fonts.try_lock() {
                Some(fonts) if fonts.is_some() => Ok(fonts),
                _ => Err(bae_render::warming_up("text layout")),
            };
        }
        let mut fonts = self.fonts.lock();
        fonts.get_or_insert_with(FontSystem::new);
        Ok(fonts)
    }

    /// Lays out `doc` with the provider's fonts.
    pub fn layout(&self, doc: &TextDocument) -> TextLayout {
        let mut fonts = self.fonts.lock();
        layout_text(fonts.get_or_insert_with(FontSystem::new), doc)
    }

    /// The layout for custom content: an `EvaluatedLayer` from 03, a
    /// `TextDocument` or a ready `TextLayout`.
    pub fn layout_of(&self, content: &CustomContent) -> Result<Arc<TextLayout>, RenderError> {
        if let Some(layout) = content.data.downcast_ref::<TextLayout>() {
            return Ok(Arc::new(layout.clone()));
        }
        if let Some(doc) = content.data.downcast_ref::<TextDocument>() {
            return self.layout_for_render(doc).map(Arc::new);
        }
        if let Some(layer) = content.data.downcast_ref::<EvaluatedLayer>() {
            if layer.text.is_none() {
                return Ok(Arc::new(TextLayout::empty(TextPaint::NONE)));
            }
            let mut fonts = self.render_fonts()?;
            return Ok(Arc::new(crate::outline::layout_layer(
                fonts.get_or_insert_with(FontSystem::new),
                layer,
            )));
        }
        Err(RenderError::Other(format!(
            "{}: `{}` content must be an EvaluatedLayer, a TextDocument or a TextLayout",
            content.prim, content.provider
        )))
    }
}

/// AE's colour bars for footage it cannot show, with the item's name
/// ([`bae_render::PLACEHOLDER_PROVIDER`]).
pub struct PlaceholderProvider {
    fonts: SharedFonts,
}

impl PlaceholderProvider {
    /// The provider with the system fonts (shared with [`TextProvider::shared`]).
    pub fn shared() -> Arc<Self> {
        Arc::new(Self {
            fonts: crate::fonts::system_fonts(),
        })
    }
}

/// AE writes the name in its interface font.
const LABEL_FONT: &str = if cfg!(target_os = "windows") {
    "Tahoma"
} else {
    "Lucida Grande"
};

/// The black box with `name` in white for bars `height` pixels tall.
pub fn placeholder_label(fonts: &mut FontSystem, name: &str, height: u32) -> bae_render::Label {
    let m = bae_render::LabelMetrics::new(height);
    let doc = TextDocument::new(name, LABEL_FONT, f64::from(m.font_size));
    let layout = layout_text(fonts, &doc);
    let advance = layout.lines.first().map_or(0.0, |l| l.x + l.width);
    let margin = f64::from(m.margin);
    let width = (advance + 2.0 * margin)
        .ceil()
        .clamp(1.0, f64::from(u16::MAX)) as u16;
    let box_height = m.height.min(u32::from(u16::MAX)) as u16;
    let mut ctx = vello_cpu::RenderContext::new(width, box_height);
    draw_cpu(
        &mut ctx,
        &layout,
        Affine::translate((margin, f64::from(m.baseline))),
    );
    ctx.flush();
    let mut pixmap = vello_cpu::Pixmap::new(width, box_height);
    ctx.render(&mut pixmap, &mut vello_cpu::Resources::new());
    bae_render::Label {
        size: [u32::from(width), u32::from(box_height)],
        coverage: pixmap
            .data_as_u8_slice()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3])
            .collect(),
    }
}

impl SourceProvider for PlaceholderProvider {
    fn id(&self) -> &str {
        bae_render::PLACEHOLDER_PROVIDER
    }

    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        let placeholder = content
            .data
            .downcast_ref::<bae_render::PlaceholderRef>()
            .ok_or_else(|| {
                RenderError::Other(format!(
                    "{}: `{}` content must be a PlaceholderRef",
                    content.prim, content.provider
                ))
            })?;
        // On an interactive thread it never waits for the warm-up still
        // scanning the fonts (the bars are drawn again with the name later).
        let mut fonts = if bae_render::is_interactive_thread() && bae_gpu::warm_up::is_running() {
            match self.fonts.try_lock() {
                Some(fonts) if fonts.is_some() => fonts,
                _ => return Err(bae_render::warming_up("text layout")),
            }
        } else {
            self.fonts.lock()
        };
        let fonts = fonts.get_or_insert_with(FontSystem::new);
        let label = placeholder_label(fonts, &placeholder.name, placeholder.size[1]);
        Ok(Arc::new(bae_render::ColorBars::new(
            placeholder.size,
            Some(label),
        )))
    }
}

impl SourceProvider for TextProvider {
    fn id(&self) -> &str {
        crate::TEXT_PROVIDER
    }

    /// The glyphs' filled outlines in layer pixels, for Advanced 3D
    /// extrusion (04).
    fn outlines(&self, content: &CustomContent) -> Option<Arc<bae_render::source::Outlines>> {
        let layout = self.layout_of(content).ok()?;
        Some(Arc::new(text_outlines(&layout)))
    }

    /// Every drawn character's contours, in text order (AE's text
    /// outlines for plug-ins).
    fn paths(&self, content: &CustomContent) -> Option<Arc<[bae_model::BezierPath]>> {
        let source = self.text_source(content).ok()?;
        Some(text_paths(&source.layout))
    }

    fn source(&self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        let source = self.text_source(content)?;
        Ok(match &source.blended {
            Some(shapes) => shapes.clone(),
            None => source,
        })
    }

    /// Per-character 3D (AE): the characters that leave the layer's plane
    /// are planes of their own, seen through the camera and lit like layers.
    fn planes(&self, content: &CustomContent) -> Option<Arc<[ContentPlane]>> {
        let layer = content.data.downcast_ref::<EvaluatedLayer>()?;
        if !layer.switches.per_char_3d {
            return None;
        }
        let source = self.text_source(content).ok()?;
        source
            .planes
            .get_or_init(|| {
                let planes = source.layout.planes_3d()?;
                Some(
                    planes
                        .into_iter()
                        .enumerate()
                        .map(|(i, (matrix, layout))| ContentPlane {
                            matrix,
                            content: CustomContent {
                                provider: content.provider.clone(),
                                prim: content.prim.clone(),
                                size: None,
                                hash: {
                                    use std::hash::{Hash, Hasher};
                                    let mut h = rustc_hash::FxHasher::default();
                                    (content.hash, i).hash(&mut h);
                                    h.finish()
                                },
                                data: Arc::new(layout),
                            },
                        })
                        .collect(),
                )
            })
            .clone()
    }

    /// Animated characters that only move while the shutter is open.
    fn moving(&self, contents: &[CustomContent]) -> Option<Vec<MovingContent>> {
        let source = |c: &CustomContent| {
            c.data.downcast_ref::<EvaluatedLayer>()?;
            self.text_source(c).ok()
        };
        let sources = contents.iter().map(source).collect::<Option<Vec<_>>>()?;
        let layouts: Vec<&TextLayout> = sources.iter().map(|s| &*s.layout).collect();
        let first = contents.first()?;
        let of = |part: crate::layout::Moving| MovingContent {
            opacity: part.opacity,
            places: (part.places.iter())
                .map(|p| bae_anim::glam::DAffine2::from_cols_array(&p.as_coeffs()))
                .collect(),
            content: CustomContent {
                provider: first.provider.clone(),
                prim: first.prim.clone(),
                size: None,
                hash: part.layout.content_hash(),
                data: Arc::new(part.layout),
            },
        };
        Some(
            crate::layout::moving(&layouts)?
                .into_iter()
                .map(of)
                .collect(),
        )
    }
}

impl TextProvider {
    fn text_source(&self, content: &CustomContent) -> Result<Arc<TextSource>, RenderError> {
        if let Some(hit) = self.cache.lock().get(content.hash) {
            return Ok(hit);
        }
        let source = Arc::new(TextSource::new(self.layout_of(content)?));
        let bytes = source.layout.bytes();
        self.cache
            .lock()
            .insert(content.hash, source.clone(), bytes);
        Ok(source)
    }
}

/// `sourceRectAtTime` for the expression engine: text laid out with the
/// provider's fonts, shapes from their geometry (the app registers the
/// provider with `bae_anim::set_source_bounds`).
impl bae_anim::SourceBounds for TextProvider {
    fn text(&self, text: &bae_anim::SourceText<'_>) -> Option<bae_anim::SourceRect> {
        // Expressions run on the UI thread: never wait for the font warm-up.
        let mut fonts = self.render_fonts().ok()?;
        let r = crate::outline::layout_source(fonts.as_mut()?, text).source_rect()?;
        Some([r.x0, r.y0, r.width(), r.height()])
    }

    fn shapes(
        &self,
        contents: &[bae_anim::EvaluatedPrim],
        include_extents: bool,
    ) -> Option<bae_anim::SourceRect> {
        let mut warnings = Vec::new();
        let group = bae_vector::ShapeGroup::from_evaluated(contents, &mut warnings);
        let r = bae_vector::VectorScene::from_group(&group).source_rect(include_extents)?;
        Some([r.x0, r.y0, r.width(), r.height()])
    }
}

impl bae_gpu::WarmUp for TextProvider {
    fn name(&self) -> &str {
        "fonts"
    }

    /// First of all: text needs it and the scan takes well under a
    /// millisecond (it must never wait behind the compositor or effects).
    fn priority(&self) -> u8 {
        0
    }

    fn run(&self, gpu: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        self.load_fonts();
        VelloRenderer::warm(gpu).map_err(|e| e.to_string())?;
        let doc = TextDocument::new("Text 文字 0123456789", "ArialMT", 48.);
        let source = TextSource::new(Arc::new(self.layout(&doc)));
        source
            .render_on(gpu, source.bounds, 1.)
            .map(drop)
            .map_err(|e| e.to_string())
    }
}

/// Primes vertical substitution, placement and Vello glyph drawing on the
/// existing warm-up worker, after the font collection and renderer are ready.
pub struct VerticalGlyphWarmUp(pub Arc<TextProvider>);

impl bae_gpu::WarmUp for VerticalGlyphWarmUp {
    fn name(&self) -> &str {
        "vertical text"
    }
    fn priority(&self) -> u8 {
        2
    }
    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        let doc = crate::layout::vertical_warmup_document();
        let layout = self.0.layout(&doc);
        let _ = preview_image(&layout, 1.);
        if !layout.is_empty() {
            VelloRenderer::shared(gpu)
                .and_then(|r| r.render_region(gpu, pixel_bounds(&layout), 1., &layout))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Flattened glyph fill outlines of `text` (layer pixels), consecutive
/// glyphs of one colour in one fill.
fn text_outlines(text: &TextLayout) -> bae_render::source::Outlines {
    let mut out = bae_render::source::Outlines::default();
    for run in &text.runs {
        let outlines = glyph_outlines(run);
        let mut paths = outlines.iter();
        for_batches(
            text,
            run,
            Affine::IDENTITY,
            |glyphs, matrix, paint, opacity| {
                let batch: Vec<&BezPath> = paths.by_ref().take(glyphs.len()).flatten().collect();
                let Some(mut color) = paint.fill else {
                    return;
                };
                color[3] *= opacity;
                if out.fills.last().is_none_or(|f| f.color != color) {
                    out.fills.push(bae_render::source::OutlineFill {
                        color,
                        contours: Vec::new(),
                    });
                }
                let contours = &mut out.fills.last_mut().expect("pushed").contours;
                for path in batch {
                    // Drawn flat each character is filled by itself. Here they are filled as
                    // one: where a character of another font lies over it, both have to run the
                    // same way round.
                    let path = matrix * path;
                    let path = match kurbo::Shape::area(&path) < 0. {
                        true => path.reverse_subpaths(),
                        false => path,
                    };
                    bae_render::mask::flatten(path, 0.25, |el| match el {
                        kurbo::PathEl::MoveTo(p) => contours.push(vec![[p.x, p.y]]),
                        kurbo::PathEl::LineTo(p) => {
                            if let Some(c) = contours.last_mut() {
                                c.push([p.x, p.y]);
                            }
                        }
                        _ => {}
                    });
                }
            },
        );
    }
    out
}

/// Every drawn character's contours as bezier paths, in text order.
fn text_paths(layout: &TextLayout) -> Arc<[bae_model::BezierPath]> {
    crate::outline::char_outlines(layout)
        .iter()
        .flat_map(|c| bae_vector::path::from_bez_path(&c.path))
        .collect()
}

#[cfg(test)]
mod outline_tests {
    use super::*;

    /// The letter O as bezier paths: its outside and its hole, closed and
    /// curved.
    #[test]
    fn letters_give_their_bezier_paths() {
        let mut fonts = crate::FontSystem::new();
        let doc = bae_model::TextDocument::new("O", "ArialMT", 40.0);
        let layout = crate::layout_text(&mut fonts, &doc);
        if layout.runs.is_empty() {
            return; // no font here
        }
        let paths = text_paths(&layout);
        assert_eq!(paths.len(), 2, "outside and hole");
        for p in paths.iter() {
            assert!(p.closed);
            assert!(
                p.out_tangents.iter().any(|t| t[0] != 0.0 || t[1] != 0.0),
                "curved"
            );
        }
    }

    /// The letter O: its outside and its hole, in layer pixels around the
    /// baseline.
    #[test]
    fn letters_give_their_outlines() {
        let mut fonts = crate::FontSystem::new();
        let doc = bae_model::TextDocument::new("O", "ArialMT", 40.0);
        let layout = crate::layout_text(&mut fonts, &doc);
        if layout.runs.is_empty() {
            return; // no font here
        }
        let out = text_outlines(&layout);
        let contours: Vec<&Vec<[f64; 2]>> = out.fills.iter().flat_map(|f| &f.contours).collect();
        assert_eq!(contours.len(), 2, "outside and hole");
        let area = |c: &&Vec<[f64; 2]>| bae_render::model::area::signed_area(c);
        assert!(
            contours.iter().map(area).sum::<f64>() > 0.,
            "whatever way the font's outlines run"
        );
        let ys: Vec<f64> = contours
            .iter()
            .flat_map(|c| c.iter().map(|p| p[1]))
            .collect();
        let (lo, hi) = ys
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        assert!(
            hi - lo > 20.0 && hi - lo < 40.0,
            "an O 40 px high: {lo} … {hi}"
        );
    }
}

#[cfg(test)]
mod placeholder_tests {
    use super::*;

    /// AE writes the item's name in white on a black box at the top left of
    /// its colour bars: 50 pixels tall on 360-pixel bars, 36-pixel type with
    /// its baseline 41.5 pixels down (AE 26: "Placeholder Clip" inks x 7 to
    /// 282 and y 14 to 48 in a 288-pixel box).
    #[test]
    fn the_name_is_written_in_the_box() {
        let mut fonts = crate::FontSystem::new();
        let label = placeholder_label(&mut fonts, "Placeholder Clip", 360);
        assert_eq!(label.size[1], 50);
        let [w, h] = label.size;
        let ink: Vec<(u32, u32)> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| label.coverage[(y * w + x) as usize] > 128)
            .collect();
        if ink.is_empty() {
            return; // no font here
        }
        // The text spans the box, a margin on each side.
        let left = ink.iter().map(|p| p.0).min().unwrap();
        let right = ink.iter().map(|p| p.0).max().unwrap();
        assert!((3..=10).contains(&left), "left {left}");
        assert!(w - right <= 10 && right > w / 2, "right {right} of {w}");
        // Capitals and ascenders rise about 28 pixels above the baseline.
        let top = ink.iter().map(|p| p.1).min().unwrap();
        assert!((10..=18).contains(&top), "top {top}");
        // Bars without a provider have no name; with it, the box is black.
        let bars = bae_render::bars::color_bars([640, 360], Some(&label));
        assert_eq!(bars[(45 * 640 + (w - 1)) as usize], [0, 0, 0, 255]);
    }
}

#[cfg(test)]
mod fragment_tests {
    use super::*;
    use vello::low_level::vello_encoding::{Encoding, Patch};

    /// Every stream and resource of `e`, floats as bits.
    fn bits(e: &Encoding) -> String {
        let t = |t: &vello::low_level::vello_encoding::Transform| {
            (t.matrix.map(f32::to_bits), t.translation.map(f32::to_bits))
        };
        let mut out = format!(
            "tags {:?}\ndata {:?}\ndraw {:?}\ndraw data {:?}\ntransforms {:?}\nstyles {:?}\n\
             counts {} {} {} {} {}\nglyphs {:?}\ncoords {:?}\nstops {}\n",
            e.path_tags.iter().map(|p| p.0).collect::<Vec<_>>(),
            e.path_data,
            e.draw_tags.iter().map(|d| d.0).collect::<Vec<_>>(),
            e.draw_data,
            e.transforms.iter().map(t).collect::<Vec<_>>(),
            e.styles,
            e.n_paths,
            e.n_path_segments,
            e.n_clips,
            e.n_open_clips,
            e.flags,
            e.resources
                .glyphs
                .iter()
                .map(|g| (g.id, g.x.to_bits(), g.y.to_bits()))
                .collect::<Vec<_>>(),
            e.resources.normalized_coords,
            e.resources.color_stops.len(),
        );
        for run in &e.resources.glyph_runs {
            out += &format!(
                "run {} {} {:?} {:?} {:?} {} {:?} {} {:?} {:?} {:?} {:?}\n",
                run.font.data.id(),
                run.font.index,
                t(&run.transform),
                run.glyph_transform.as_ref().map(t),
                run.brush_transform.as_ref().map(t),
                run.font_size.to_bits(),
                run.font_embolden,
                run.hint,
                run.normalized_coords,
                run.style,
                run.glyphs,
                run.stream_offsets,
            );
        }
        for patch in &e.resources.patches {
            out += &match patch {
                Patch::GlyphRun { index } => format!("glyph run patch {index}\n"),
                _ => "other patch\n".to_owned(),
            };
        }
        out
    }

    /// Appending a text's glyph fragment with a transform encodes what
    /// drawing the text with it encodes, after other content too: for a
    /// fill and a stroke drawn character by character (both orders), every
    /// fill over every stroke, faux bold and italic, Latin and CJK.
    #[test]
    fn the_appended_fragment_is_the_drawn_encoding() {
        let mut fonts = crate::FontSystem::new();
        let mut docs = Vec::new();
        for (text, over, bold) in [
            ("动效预览 Motion 07", false, false),
            ("Stroke over fill", true, false),
            ("Faux 粗斜", false, true),
        ] {
            let mut doc = TextDocument::new(text, "Arial", 56.0);
            doc.style.fill_color = [1.0, 0.9, 0.3, 1.0];
            doc.style.stroke_color = Some([0.1, 0.1, 0.4, 1.0]);
            doc.style.stroke_width = 4.0;
            doc.style.stroke_over_fill = over;
            doc.style.faux_bold = bold;
            doc.style.faux_italic = bold;
            docs.push(doc);
        }
        let transform = Affine::translate((812.25, 433.5))
            * Affine::rotate(0.7123)
            * Affine::scale_non_uniform(1.75, 1.25);
        let viewport = Rect::new(0.0, 0.0, 3840.0, 2160.0);
        for doc in &docs {
            for order in [
                FillAndStroke::PerCharacter,
                FillAndStroke::AllFillsOverAllStrokes,
            ] {
                let mut layout = crate::layout_text(&mut fonts, doc);
                layout.fill_and_stroke = order;
                let fragment = glyph_fragment(&layout).expect("outline fonts");
                // Something drawn before it.
                let before = |scene: &mut vello::Scene| {
                    scene.fill(
                        peniko::Fill::NonZero,
                        Affine::scale(2.0),
                        Color::new([0.2, 0.3, 0.4, 1.0]),
                        None,
                        &Rect::new(1.0, 2.0, 30.0, 40.0),
                    );
                };
                let mut drawn = vello::Scene::new();
                before(&mut drawn);
                encode_clipped(&mut drawn, &layout, transform, Some(viewport));
                let mut appended = vello::Scene::new();
                before(&mut appended);
                appended.append(&fragment, Some(transform));
                assert!(!drawn.encoding().resources.glyph_runs.is_empty() || layout.is_empty());
                assert_eq!(
                    bits(appended.encoding()),
                    bits(drawn.encoding()),
                    "{:?} {order:?}",
                    doc.text
                );
            }
        }
    }

    /// Inter-Character Blending (AE 26.2.1): each character, fill and stroke
    /// as one, blends with those before it; with Fill & Stroke in passes the
    /// lower one is drawn Normal and the upper one's characters blend among
    /// themselves.
    #[test]
    fn characters_blend_with_those_before_them() {
        use bae_vector::{BlendMode, DrawItem};
        let mut fonts = FontSystem::new();
        let mut doc = TextDocument::new("AV", "ArialMT", 60.0);
        doc.style.stroke_color = Some([0.1, 0.1, 0.4, 1.0]);
        doc.style.stroke_width = 3.0;
        let mut layout = layout_text(&mut fonts, &doc);
        assert!(blended_scene(&layout).is_none());
        layout.blend = BlendMode::Multiply;
        // How each item blends and what it holds.
        fn shape(items: &[DrawItem]) -> String {
            items
                .iter()
                .map(|i| match i {
                    DrawItem::Fill(_) => "f".to_owned(),
                    DrawItem::Stroke(_) => "s".to_owned(),
                    DrawItem::Image(_) => "i".to_owned(),
                    DrawItem::Layer(l) => format!("{:?}({})", l.blend, shape(&l.items)),
                })
                .collect()
        }
        for (order, over, want) in [
            (
                FillAndStroke::PerCharacter,
                false,
                "Multiply(sf)Multiply(sf)",
            ),
            (
                FillAndStroke::PerCharacter,
                true,
                "Multiply(fs)Multiply(fs)",
            ),
            (
                FillAndStroke::AllFillsOverAllStrokes,
                false,
                "Normal(s)Normal(s)Normal(Multiply(f)Multiply(f))",
            ),
            (
                FillAndStroke::AllStrokesOverAllFills,
                false,
                "Normal(f)Normal(f)Normal(Multiply(s)Multiply(s))",
            ),
        ] {
            layout.fill_and_stroke = order;
            for run in &mut layout.runs {
                run.paint.stroke_over_fill = over;
            }
            for c in &mut layout.chars {
                c.paint.stroke_over_fill = over;
            }
            let scene = blended_scene(&layout).unwrap();
            assert_eq!(shape(&scene.items), want, "{order:?}");
        }
    }

    /// Per-character styles (animators) draw anew every frame: no fragment.
    #[test]
    fn styled_text_has_no_fragment() {
        let mut fonts = crate::FontSystem::new();
        let mut layout = crate::layout_text(&mut fonts, &TextDocument::new("ab", "Arial", 40.0));
        if layout.is_empty() {
            return; // no font here
        }
        let plain = crate::animator::CharacterStyle::plain(layout.paint);
        layout.styles = vec![plain; layout.chars.len()];
        assert!(glyph_fragment(&layout).is_none());
    }
}
