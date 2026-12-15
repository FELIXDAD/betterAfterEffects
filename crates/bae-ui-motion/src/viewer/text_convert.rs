//! AE's Convert to Paragraph Text / Convert to Point Text (the Type tool's
//! menu), as AE 26.2 does them
//! (`docs/reference/ae/interaction/text-convert-1215.md`): the characters stay
//! where they are.

use bae_model::TextDocument;
use bae_motion::text::TextReplacement;
use bae_text::{CharKind, TextLayout};

/// Where a line's justification puts its anchor across the box: 0 left,
/// ½ centre, 1 right.
fn across(doc: &TextDocument) -> f64 {
    let j = doc.paragraph_at(0).justification.as_str();
    if j.contains("center") {
        0.5
    } else if j.contains("right") {
        1.0
    } else {
        0.0
    }
}

/// Point text laid out as `layout` → the paragraph box (top-left, size):
/// the longest line plus 21.5 px wide, its lines plus 1.35 em tall, its top
/// the first line's ascent above the first baseline, placed across by the
/// justification.
pub(crate) fn paragraph_box(doc: &TextDocument, layout: &TextLayout) -> ([f64; 2], [f64; 2]) {
    let size = doc.style_at(0).font_size;
    let longest = layout.lines.iter().map(|l| l.width).fold(0.0, f64::max);
    let w = (longest + 21.5).ceil();
    let (top, span) = match (layout.lines.first(), layout.lines.last()) {
        (Some(f), Some(l)) => (-f.ascent, l.baseline - f.baseline),
        _ => (-0.72 * size, 0.0),
    };
    let h = (span + 1.35 * size).ceil();
    ([-across(doc) * w, top], [w, h])
}

/// Paragraph text laid out as `layout` → point text: the replacements (to
/// apply in order) that end every wrapped line with a return and drop what
/// did not fit, and the point text's origin in the layer (the first
/// baseline, at the box's left, middle or right by the justification).
pub(crate) fn point_text(
    doc: &TextDocument,
    layout: &TextLayout,
) -> (Vec<TextReplacement>, [f64; 2]) {
    let chars: Vec<char> = doc.text.chars().collect();
    let n = chars.len();
    let mut edits = Vec::new();
    for (i, line) in layout.lines.iter().enumerate() {
        let cs = &layout.chars[line.chars.clone()];
        let Some(end) = cs.iter().map(|c| c.source.end).max() else {
            continue;
        };
        let hard = cs.last().is_some_and(|c| c.kind == CharKind::LineBreak);
        let last = i + 1 == layout.lines.len();
        if last && end < n && hard {
            edits.push(TextReplacement {
                range: end..n,
                text: String::new(),
            });
        }
        if hard || last && end >= n {
            continue;
        }
        // The spaces the line wrapped at become the return; after the last
        // line shown, the rest goes too.
        let start = (0..end)
            .rev()
            .find(|k| !chars[*k].is_whitespace())
            .map_or(0, |k| k + 1);
        let stop = if last { n } else { end };
        edits.push(TextReplacement {
            range: start..stop,
            text: "\r".to_owned(),
        });
    }
    // From the end, so earlier ranges stay where they are.
    edits.reverse();
    let ([x, _], [w, _]) = (
        doc.box_position.unwrap_or_default(),
        doc.box_size.unwrap_or_default(),
    );
    let baseline = layout.lines.first().map_or(0.0, |l| l.baseline);
    (edits, [x + across(doc) * w, baseline])
}
