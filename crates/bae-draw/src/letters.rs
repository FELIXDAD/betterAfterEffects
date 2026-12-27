//! How the letters of a drawing's text are laid out: at a point, in a box, in a shape or along a
//! line.

use bae_model::{BezierPath, PrimPath, TextDocument};
use bae_text::{FontSystem, TextChar, TextLayout, layout_in_shape, layout_text};

use crate::scene::Along;

/// A text that runs along a line, still on a straight one.
pub struct OnLine {
    /// Only what there is room for. Its `x` are how far it is from [`OnLine::from`].
    pub layout: TextLayout,
    pub line: BezierPath,
    /// How far from the beginning of the line it begins.
    pub from: f64,
    /// It goes from the end of the line to its beginning, on the other side.
    pub reverse: bool,
}

/// As measured in Illustrator 30.4: a text along a line is set as in a box as wide as that is
/// long, and only the first line of it is seen. `None`: it is at a point or in an area, or there
/// is no line.
pub fn on_line(fonts: &mut FontSystem, text: &TextDocument, along: &Along) -> Option<OnLine> {
    let line = bae_vector::path::from_bez_path(&along.path);
    let line = line.into_iter().next().filter(|_| !along.is_area)?;
    let [from, to] = along.margins;
    let room = bae_text::path::length(&line) + to - from;
    let mut boxed = text.clone();
    (boxed.box_position, boxed.box_size) = (None, Some([room.max(1.0), 1e6]));
    boxed.text_box = Default::default();
    let mut layout = layout_text(fonts, &boxed);
    let is_long = |l: &TextLayout| l.lines.first().is_some_and(|l| l.width > room + 1e-3);
    if is_long(&layout) {
        // (A word that is longer than the line goes as far as there is room, letter by letter.)
        boxed.paragraph.justification = "left".into();
        layout = layout_text(fonts, &boxed);
    }
    let mut end = layout.lines.first().map_or(0, |l| l.chars.end);
    if is_long(&layout) {
        let begins = layout.lines[0].x;
        let beside = |c: &TextChar| c.origin.x + c.advance - c.tracking - begins > room + 1e-3;
        let first = layout.chars[..end].iter().position(beside);
        end = first.unwrap_or(end);
        layout.lines[0].chars.end = end;
    }
    if layout.chars.len() > end {
        layout = layout.subset(|i| i < end);
        layout.chars.truncate(end);
        layout.lines.truncate(1);
        layout.styles.truncate(end);
        layout.overset = true;
    }
    layout.box_rect = None;
    Some(OnLine {
        layout,
        line,
        from,
        reverse: along.flipped,
    })
}

/// `text` with its letters where they are seen. `along`: what it runs along or is in.
pub fn laid_out(fonts: &mut FontSystem, text: &TextDocument, along: Option<&Along>) -> TextLayout {
    let Some(along) = along else {
        return layout_text(fonts, text);
    };
    if along.is_area {
        return layout_in_shape(fonts, text, &along.path);
    }
    let Some(mut on) = on_line(fonts, text, along) else {
        return layout_text(fonts, text);
    };
    let begins = on.layout.lines.first().map_or(0.0, |l| l.x);
    let options = bae_anim::TextPathOptions {
        mask: PrimPath::root(),
        reverse: on.reverse,
        perpendicular: true,
        force_alignment: false,
        // (Where its line has it, whichever side it is aligned to.)
        first_margin: on.from + begins,
        last_margin: 0.0,
    };
    bae_text::path::place_on_path(&mut on.layout, &on.line, &options, "left", [0.0; 2]);
    on.layout
}
