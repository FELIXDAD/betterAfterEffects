//! The letters of a text as outlines: where Illustrator cannot have the text as it is, and for
//! what shows a file without having its fonts.

use bae_anim::TextPathOptions;
use bae_model::{PrimPath, TextDocument};
use bae_text::{CharOutline, FontSystem, TextLayout};
use bae_vector::kurbo::Affine;
use bae_vector::path::from_bez_path;
use bae_vector::{BlendMode, Brush, Composite, FillRule, Paint, PaintKind, StrokeStyle};

use crate::doc::{AiGroup, AiItem, AiPath, AiText};
use crate::flat::{self, Stroked};

/// Runs `with` with the fonts of this computer.
pub(crate) fn with_fonts<T>(with: impl FnOnce(&mut FontSystem) -> T) -> T {
    let fonts = bae_text::system_fonts();
    let mut fonts = fonts.lock();
    with(fonts.get_or_insert_with(FontSystem::new))
}

/// `text` as outlines on its page.
pub(crate) fn outlined(text: &AiText) -> AiGroup {
    let document = document_of(text);
    let layout = with_fonts(|fonts| {
        let mut layout = bae_text::layout_text(fonts, &document);
        if let Some(on) = &text.path {
            let options = TextPathOptions {
                mask: PrimPath::root(),
                reverse: on.reversed,
                perpendicular: true,
                force_alignment: false,
                first_margin: on.margins[0],
                last_margin: on.margins[1],
            };
            let justification = &document.paragraph.justification;
            bae_text::path::place_on_path(&mut layout, &on.path, &options, justification, [0.0; 2]);
        }
        layout
    });
    let to_page = Affine::translate((text.position[0], text.position[1])) * text.axes();
    let mut group = AiGroup::new(text.name.clone());
    (group.opacity, group.blend) = (text.opacity, text.blend);
    group.clips.clone_from(&text.clips);
    group.hidden = text.hidden;
    group.items = items(&layout, &document.text, to_page);
    group
}

/// The settings of `text`: its own, or the one style it has.
pub(crate) fn document_of(text: &AiText) -> TextDocument {
    if let Some(document) = &text.document {
        return TextDocument::clone(document);
    }
    let mut document = TextDocument::new(&*text.text, &*text.font, text.size);
    document.style.fill_color = text.fill.unwrap_or([0.0; 4]);
    if let Some((color, width)) = text.stroke {
        document.style.stroke_color = Some(color);
        document.style.stroke_width = width;
    }
    let justification = &mut document.paragraph.justification;
    justification.clone_from(&text.justification);
    document
}

/// The letters of `layout`, each named after its characters; the last is on top, as it is drawn.
pub(crate) fn items(layout: &TextLayout, text: &str, to_page: Affine) -> Vec<AiItem> {
    let characters: Vec<char> = text.chars().collect();
    let letter = |c: CharOutline| {
        let mut path = AiPath::new(from_bez_path(&(to_page * &c.path)));
        let source = characters.get(c.source.clone()).unwrap_or_default();
        let name: String = source.iter().collect();
        path.name = Some(name).filter(|n| !n.trim().is_empty());
        let paint = |kind, color| Paint {
            kind,
            brush: Brush::Solid(color),
            opacity: 1.0,
            blend: BlendMode::Normal,
            composite: Composite::Below,
        };
        let kind = PaintKind::Fill(FillRule::NonZero);
        let fill = c.paint.fill.map(|color| paint(kind, color));
        let stroke = c.paint.stroke.filter(|s| s.width > 0.0).map(|s| {
            let style = StrokeStyle {
                width: s.width,
                join: s.join,
                miter_limit: s.miter_limit,
                ..StrokeStyle::default()
            };
            let style = match flat::stroked(&c.path, &style, to_page) {
                Stroked::Line(style) => style,
                // (Of a stretched text: about as wide.)
                Stroked::Outline(_) => StrokeStyle {
                    width: s.width * to_page.determinant().abs().sqrt(),
                    ..style
                },
            };
            paint(PaintKind::Stroke(style), s.color)
        });
        path.paints = match c.paint.stroke_over_fill {
            true => stroke.into_iter().chain(fill).collect(),
            false => fill.into_iter().chain(stroke).collect(),
        };
        AiItem::Path(path)
    };
    let letters = bae_text::char_outlines(layout).into_iter().map(letter);
    let mut letters: Vec<AiItem> = letters.collect();
    letters.reverse();
    letters
}
