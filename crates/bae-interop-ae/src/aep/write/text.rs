//! AE 26 text engine dictionaries. Run lengths include the final carriage return.
use super::*;
use bae_model::TextDocument;
use std::io::Write;

fn literal(out: &mut Vec<u8>, s: &str) {
    out.extend(b"(\xfe\xff");
    for byte in s.encode_utf16().flat_map(u16::to_be_bytes) {
        if matches!(byte, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out.push(b')');
}

fn engine(d: &TextDocument) -> Result<Vec<u8>> {
    if d.box_size.is_some() || !d.runs.is_empty() || !d.paragraphs.is_empty() {
        return Err(format_error("unsupported box text or mixed styles"));
    }
    let s = &d.style;
    let mut out =
        b" /98 << /0 13 >> /0 << /1 << /0 [ << /0 << /99 /CoolTypeFont /0 << /0 ".to_vec();
    literal(&mut out, &s.font);
    out.extend(b" /2 1 >> >> >> ] >> /5 << /0 [ << /0 << /0 (\xfe\xff) /6 << /0 0 /1 12.0 >> >> >> ] /1 [ << /0 0 >> ] >> /6 << /0 [ << /0 << /0 (\xfe\xff) /5 << /0 0 >> >> >> ] /1 [ << /0 0 >> ] >> /8 << /0 [ << /0 << /2 << /6 [ -1.0 -1.0 ] >> >> >> ] >> >> /1 << /0 << /0 << /0 3 /1 [ ");
    // Text engine whitespace classes for paragraph endings, tabs and soft hyphens.
    for (ch, class) in [
        (" ", "1"),
        ("\r", "6"),
        ("\t", "0"),
        ("\u{2029}", "5"),
        ("\u{3}", "5"),
        ("\u{3000}", "1"),
        ("\u{ad}", "3"),
    ] {
        out.extend(b"<< /0 ");
        literal(&mut out, ch);
        out.extend(b" /1 ");
        literal(&mut out, class);
        out.extend(b" >> ");
    }
    out.extend(b"] >> /1 0 /2 0 /3 .583 /4 .333 /5 .583 /6 .333 /7 .7 /8 true /16 false /17 0 >> /1 [ << /0 << /0 ");
    let text = d.text.replace('\n', "\r") + "\r";
    literal(&mut out, &text);
    let n = text.encode_utf16().count();
    let p = &d.paragraph;
    let align = match p.justification.as_str() {
        "right" => 1,
        "center" => 2,
        _ => 0,
    };
    out.extend(b" /5 << /0 [ << /0 << /0 << /0 (\xfe\xff)");
    write!(out," /5 << /0 {align} /1 {:.6} /2 {:.6} /3 {:.6} /4 {:.6} /5 {:.6} /6 1 /7 1.2 >> /6 0 >> >> /1 {n} >> ] >>",p.first_line_indent,p.left_indent,p.right_indent,p.space_before,p.space_after).expect("buffer");
    out.extend(b" /6 << /0 [ << /0 << /0 << /0 (\xfe\xff) /5 0 /6 << /0 0");
    write!(
        out,
        " /1 {:.6} /2 {} /3 {} /4 {} /5 {:.6} /6 {:.6} /7 {:.6} /8 {:.0} /9 {:.6}",
        s.font_size,
        s.faux_bold,
        s.faux_italic,
        s.leading.is_none(),
        s.leading.unwrap_or(0.),
        s.horizontal_scale / 100.,
        s.vertical_scale / 100.,
        s.tracking,
        s.baseline_shift
    )
    .expect("buffer");
    for (id, [r, g, b, a]) in [
        (53, s.fill_color),
        (54, s.stroke_color.unwrap_or([0., 0., 0., 1.])),
    ] {
        write!(
            out,
            " /{id} << /99 /SimplePaint /0 << /0 1 /1 [ {a:.7} {r:.7} {g:.7} {b:.7} ] >> >>"
        )
        .expect("buffer");
    }
    write!(out," /56 {} /57 {} /58 {} /63 {:.6} >> >> >> /1 {n} >> ] >> >> /1 << /5 0 /0 [ << /0 0 >> ] >> >> ] >>",s.fill_color[3]>0.,s.stroke_color.is_some(),s.stroke_over_fill,s.stroke_width).expect("buffer");
    if !out.len().is_multiple_of(2) {
        out.push(b' ');
    }
    Ok(out)
}

impl Chunks {
    pub(super) fn text_layer(&mut self, t: &PrimTree, timing: Timing, id: u32) -> Result<()> {
        let key = "ae:ADBE_Text_Properties:ADBE_Text_Document";
        let Some(Value::TextDocument(d)) = value(t, key) else {
            return Err(format_error("missing source text"));
        };
        let mut text = Self::group("-_0_/-");
        let mut source = Self::default();
        source.list(b"tdbs", Self::split(timing, &[], None));
        source.list(b"btdk", Self(engine(d)?));
        text.match_name("ADBE Text Document");
        text.list(b"btds", source);
        let mut guids = Self::default();
        guids.leaf(b"pgui", &u128::from(id).to_be_bytes());
        guids.leaf(b"pgui", &[0; 16]);
        text.list(b"btgu", guids);
        for mn in ["ADBE Text Path Options", "ADBE Text More Options"] {
            text.subgroup(mn, Self::group("-_0_/-"));
        }
        let mut animators = Self::group("-_0_/-");
        for a in children(&t.children, "animators") {
            let mut animator = Self::named(a);
            let mut selectors = Self::group("-_0_/-");
            for sel in &a.children {
                let mn = string(sel, "match_name")
                    .ok_or_else(|| format_error("missing selector type"))?;
                let mut props = Self::named(sel);
                props.attributes(sel, timing, &[])?;
                selectors.subgroup(mn, props);
            }
            animator.subgroup("ADBE Text Selectors", selectors);
            let mut props = Self::group("-_0_/-");
            props.attributes(a, timing, &["ADBE Text Animator Properties"])?;
            animator.subgroup("ADBE Text Animator Properties", props);
            animators.subgroup("ADBE Text Animator", animator);
        }
        text.subgroup("ADBE Text Animators", animators);
        self.subgroup("ADBE Text Properties", text);
        Ok(())
    }
}
