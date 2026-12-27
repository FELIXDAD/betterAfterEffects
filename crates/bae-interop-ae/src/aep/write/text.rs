//! AE 26 text engine dictionaries. Run lengths include the final carriage return.
use super::streams::mask_id;
use super::*;
use crate::aep_text::IllustratorText;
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

fn runs<'a, T>(
    text: &str,
    first: &'a T,
    changes: &'a [bae_model::StyleRun<T>],
) -> Result<Vec<(&'a T, usize)>> {
    let mut result = Vec::new();
    let mut current = first;
    let mut start = 0;
    let mut chars = text.chars();
    for change in changes {
        let len = change
            .start
            .checked_sub(start)
            .ok_or_else(|| format_error("unsorted text runs"))?;
        let mut units = 0;
        for _ in 0..len {
            units += chars
                .next()
                .ok_or_else(|| format_error("style run past end of text"))?
                .len_utf16();
        }
        if units > 0 {
            result.push((current, units));
        }
        current = &change.style;
        start = change.start;
    }
    result.push((current, chars.map(char::len_utf16).sum::<usize>() + 1));
    Ok(result)
}

/// [`runs`] of the paragraphs, one for each: AE takes a longer one for a
/// single paragraph and lays its text out in one line.
fn paragraphs(d: &TextDocument) -> Result<Vec<(&bae_model::ParagraphStyle, usize)>> {
    let mut left = d
        .text
        .split_inclusive(['\r', '\n'])
        .map(|p| p.encode_utf16().count())
        .collect::<std::collections::VecDeque<_>>();
    // The carriage return at the end belongs to the last one.
    match left.back_mut().filter(|_| !d.text.ends_with(['\r', '\n'])) {
        Some(last) => *last += 1,
        None => left.push_back(1),
    }
    let mut out = Vec::new();
    for (style, mut n) in runs(&d.text, &d.paragraph, &d.paragraphs)? {
        while n > 0 {
            let Some(paragraph) = left.front_mut() else {
                break;
            };
            let part = n.min(*paragraph);
            out.push((style, part));
            n -= part;
            *paragraph -= part;
            if *paragraph == 0 {
                left.pop_front();
            }
        }
    }
    Ok(out)
}

/// Kerning set by hand, a run for each character that has some, as AE has
/// them; nothing without any.
fn kerning(out: &mut Vec<u8>, d: &TextDocument) {
    // Whole numbers in AE.
    let whole = |by: f64| by.round() as i32;
    let mut runs: Vec<(i32, usize)> = Vec::new();
    for (i, c) in d.text.chars().enumerate() {
        let by = whole(d.style_at(i).kerning);
        match runs.last_mut().filter(|r| r.0 == 0 && by == 0) {
            Some(last) => last.1 += c.len_utf16(),
            None => runs.push((by, c.len_utf16())),
        }
    }
    // The carriage return at the end.
    match runs.last_mut().filter(|r| r.0 == 0) {
        Some(last) => last.1 += 1,
        None => runs.push((0, 1)),
    }
    if whole(d.first_kerning) != 0 {
        write!(out, "/7 {} ", whole(d.first_kerning)).expect("buffer");
    }
    if runs.len() < 2 {
        return;
    }
    out.extend(b"/8 << /0 [ ");
    for (by, n) in runs {
        match by {
            0 => write!(out, "<< /0 << >> /1 {n} >> "),
            _ => write!(out, "<< /0 << /0 {by} >> /1 {n} >> "),
        }
        .expect("buffer");
    }
    out.extend(b"] >> ");
}

/// The frame `d` is in; Illustrator's is at a place in the document: `placed` says where.
fn frame(out: &mut Vec<u8>, d: &TextDocument, placed: Option<&IllustratorText>) {
    out.extend(b"<< /0 << ");
    let numbers = |all: &[f64]| all.iter().map(|v| format!("{v:.6} ")).collect::<String>();
    let matrix = placed.map(|t| {
        let ([[a, b], [c, e]], [x, y]) = (t.axes, t.position);
        format!("/2 [ {}] ", numbers(&[a, b, c, e, x, y]))
    });
    let matrix = matrix.unwrap_or_default();
    if let Some(on) = placed.and_then(|t| t.on_path.as_ref()) {
        let points: Vec<f64> = on.curves.iter().flatten().copied().collect();
        write!(
            out,
            "/1 << /0 [ {}] >> /2 << /0 2 {matrix}/6 [ {}] /11 << /4 11 /18 {:.6} /6 {} /22 .025 >> ",
            numbers(&points),
            numbers(&on.range),
            d.style.font_size,
            on.flipped
        )
        .expect("buffer");
    } else if let Some([w, h]) = d.box_size {
        let [x, y] = d.box_position.unwrap_or([-w / 2., -h / 2.]);
        out.extend(b"/1 << /0 [ ");
        let points = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        let shape = placed.map_or(&[][..], |t| &t.shape);
        out.extend(numbers(shape.as_flattened()).bytes());
        for i in 0..if shape.is_empty() { 4 } else { 0 } {
            for (u, v) in [points[i], points[(i + 1) % 4]] {
                write!(out, "{u:.6} {v:.6} {u:.6} {v:.6} ").expect("buffer");
            }
        }
        match placed {
            Some(_) => write!(out, "] >> /2 << /0 1 {matrix}").expect("buffer"),
            None => out.extend(b"] >> /2 << /0 1 /6 [ -2.0 -2.0 ] "),
        }
        // As AE: only what is not at its default.
        let b = &d.text_box;
        let [align, first] = crate::aep_text::box_numbers(b);
        if b.inset != 0. {
            write!(out, "/9 {:.6} ", b.inset).expect("buffer");
        }
        // (Illustrator's default is another one in every language.)
        let default = b.first_baseline == Default::default() && b.first_baseline_min == 0.;
        if !default || placed.is_some() {
            let min = b.first_baseline_min;
            write!(out, "/10 << /0 {first} /1 {min:.6} >> ").expect("buffer");
        }
        if align != 0 {
            write!(out, "/13 {align} ").expect("buffer");
        }
    } else {
        match placed {
            Some(_) => write!(out, "/0 [ 0.0 0.0 ] /2 << {matrix}").expect("buffer"),
            None => out.extend(b"/2 << /6 [ -1.0 -1.0 ] "),
        }
    }
    if d.line_orientation == bae_model::LineOrientation::Vertical {
        out.extend(match d.columns_left_to_right {
            true => b"/1 1 ",
            false => b"/1 2 ",
        });
    }
    out.extend(b">> >> >> ");
}

/// A number of `data` that other data is most unlikely to have (FNV-1a).
pub(in crate::aep) fn fingerprint(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |n, b| {
        (n ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn engine(docs: &[&TextDocument]) -> Result<Vec<u8>> {
    engine_with(docs, &|_| None)
}

/// The texts of a document of Illustrator's in one piece, as [`crate::illustrator_texts`] reads
/// them: the text with the number `n` of what is drawn is `texts[n]`. The box of each, if it has
/// one, is where its document says, from the text's own origin.
pub fn illustrator_text_data(texts: &[IllustratorText]) -> Result<Vec<u8>> {
    let docs: Vec<&TextDocument> = texts.iter().map(|t| &t.document).collect();
    engine_with(&docs, &|i| texts.get(i))
}

/// `placed`: where the document with this number is, in Illustrator.
fn engine_with<'t>(
    docs: &[&TextDocument],
    placed: &dyn Fn(usize) -> Option<&'t IllustratorText>,
) -> Result<Vec<u8>> {
    let mut out = b" /98 << /0 13 >> /0 << /1 << /0 [ ".to_vec();
    let mut fonts = Vec::new();
    for d in docs {
        for font in std::iter::once(&d.style.font).chain(d.runs.iter().map(|r| &r.style.font)) {
            if !fonts.contains(&font) {
                fonts.push(font);
                out.extend(b"<< /0 << /99 /CoolTypeFont /0 << /0 ");
                literal(&mut out, font);
                out.extend(b" /2 1 >> >> >> ");
            }
        }
    }
    out.extend(b"] >> /5 << /0 [ << /0 << /0 (\xfe\xff) /6 << /0 0 /1 12.0 >> >> >> ] /1 [ << /0 0 >> ] >> /6 << /0 [ << /0 << /0 (\xfe\xff) /5 << /0 0 >> >> >> ] /1 [ << /0 0 >> ] >> /8 << /0 [ ");
    for (i, d) in docs.iter().enumerate() {
        frame(&mut out, d, placed(i));
    }
    out.extend(b"] >> >> /1 << /0 << /0 << /0 3 /1 [ ");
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
    out.extend(
        b"] >> /1 0 /2 0 /3 .583 /4 .333 /5 .583 /6 .333 /7 .7 /8 true /16 false /17 0 >> /1 [ ",
    );
    for (frame_id, d) in docs.iter().enumerate() {
        out.extend(b"<< /0 << /0 ");
        let text = d.text.replace('\n', "\r") + "\r";
        literal(&mut out, &text);
        out.extend(b" /5 << /0 [ ");
        for (p, n) in paragraphs(d)? {
            let align = match p.justification.as_str() {
                "right" => 1,
                "center" => 2,
                "justify_last_left" => 3,
                "justify_last_right" => 4,
                "justify_last_center" => 5,
                "justify_all" => 6,
                _ => 0,
            };
            out.extend(b"<< /0 << /0 << /0 (\xfe\xff)");
            write!(
                out,
                " /5 << /0 {align} /1 {:.6} /2 {:.6} /3 {:.6} /4 {:.6} /5 {:.6} /6 1 /7 1.2 \
                 /8 {} /9 {} /21 {} /29 {} /33 {} >> /6 0 >> >> /1 {n} >> ",
                p.first_line_indent,
                p.left_indent,
                p.right_indent,
                p.space_before,
                p.space_after,
                u8::from(p.top_leading),
                !p.no_hyphens,
                p.hanging_punctuation,
                p.every_line,
                u8::from(p.right_to_left),
            )
            .expect("buffer");
        }
        out.extend(b"] >> /6 << /0 [ ");
        for (s, n) in runs(&d.text, &d.style, &d.runs)? {
            let font = fonts
                .iter()
                .position(|f| **f == s.font)
                .expect("indexed text font");
            write!(out, "<< /0 << /0 << /0 ").expect("buffer");
            literal(&mut out, "");
            write!(out, " /5 0 /6 << /0 {font}").expect("buffer");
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
            let caps = if s.all_caps {
                2 + u8::from(s.all_small_caps)
            } else {
                u8::from(s.small_caps)
            };
            let baseline = match s.baseline_option {
                bae_model::BaselineOption::Normal => 0,
                bae_model::BaselineOption::Superscript => 1,
                bae_model::BaselineOption::Subscript => 2,
            };
            let join = match s.line_join {
                bae_model::TextJoin::Miter => 0,
                bae_model::TextJoin::Round => 1,
                bae_model::TextJoin::Bevel => 2,
            };
            let direction = match s.baseline_direction {
                bae_model::BaselineDirection::UprightRoman => 1,
                bae_model::BaselineDirection::Default => 2,
                bae_model::BaselineDirection::TateChuYoko => 3,
            };
            let kern = match s.auto_kern {
                bae_model::AutoKern::None => 0,
                bae_model::AutoKern::Metrics => 1,
                bae_model::AutoKern::Optical => 2,
            };
            let tsume = s.tsume / 100.;
            let digits = crate::aep_text::digits_number(s);
            // Without them AE has its ligatures and Every-line Composer on.
            write!(
                out,
                " /11 {kern} /12 {caps} /13 {baseline} /18 {} /35 {direction} /36 {tsume:.6} \
                 /52 {} /70 {digits}",
                s.ligatures, s.no_break
            )
            .expect("buffer");
            for (id, [r, g, b, a]) in [
                (53, s.fill_color),
                (
                    54,
                    s.stroke_color
                        .or(s.stroke_off_color)
                        .unwrap_or([0., 0., 0., 1.]),
                ),
            ] {
                write!(
                    out,
                    " /{id} << /99 /SimplePaint /0 << /0 1 /1 [ {a:.7} {r:.7} {g:.7} {b:.7} ] >> >>"
                )
                .expect("buffer");
            }
            write!(
                out,
                " /56 {} /57 {} /58 {} /62 {join} /63 {:.6} >> >> >> /1 {n} >> ",
                s.fill_color[3] > 0.,
                s.stroke_color.is_some(),
                s.stroke_over_fill,
                s.stroke_width
            )
            .expect("buffer");
        }
        out.extend(b"] >> ");
        kerning(&mut out, d);
        write!(out, ">> /1 << /5 0 /0 [ << /0 {frame_id} >> ] >> >> ").expect("buffer");
    }
    out.extend(b"] >>");
    if !out.len().is_multiple_of(2) {
        out.push(b' ');
    }
    Ok(out)
}

impl Chunks {
    /// Path Options › Path: the mask with this id, as AE writes it (the
    /// value in `tdli`, `cdat` zero).
    fn text_path(&mut self, timing: Timing, mask: u32) {
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 1;
        info[9] = 1;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for at in [24, 32, 40, 48] {
            double(&mut info, at, 1.);
        }
        info[59] = 4;
        info[60] = 4;
        info[72] = 0x80;
        prop.leaf(b"tdb4", &info);
        prop.leaf(b"cdat", &[0; 40]);
        prop.number(b"tdli", mask);
        self.match_name("ADBE Text Path");
        self.list(b"tdbs", prop);
    }
    /// Source Text (`mn`), on the layer or the controller `id`.
    pub(super) fn source_text(
        &mut self,
        mn: &str,
        attr: &AttrSpec,
        timing: Timing,
        id: u32,
    ) -> Result<()> {
        let empty = TextDocument::new("", "Helvetica", 36.);
        let mut times = Vec::new();
        let mut docs = Vec::new();
        if attr.keyframes.is_empty() {
            docs.push(match attr.value.as_ref() {
                Some(Value::TextDocument(d)) => d.as_ref(),
                _ => &empty,
            });
        } else {
            for (time, k) in timing.in_layer_order(&attr.keyframes) {
                let Value::TextDocument(d) = &k.value else {
                    return Err(format_error("expected source text key"));
                };
                times.push(timing.local(time.as_seconds())?);
                docs.push(d.as_ref());
            }
        }
        let mut source = Self::default();
        let mut stream = Self::split(timing, &times, None);
        stream.expression(attr);
        source.list(b"tdbs", stream);
        source.list(b"btdk", Self(engine(&docs)?));
        self.match_name(mn);
        self.list(b"btds", source);
        let mut guids = Self::default();
        for (i, doc) in docs.iter().enumerate() {
            // AE knows a text by this number alone: with the same one it shows
            // the picture it drew of the layer before, whatever is in the file.
            let content = u128::from(fingerprint(&engine(&[doc])?));
            let place = (i as u128) << 32 | u128::from(id);
            guids.leaf(b"pgui", &(content << 64 | place).to_be_bytes());
        }
        guids.leaf(b"pgui", &[0; 16]);
        self.list(b"btgu", guids);
        Ok(())
    }
    pub(super) fn text_layer(&mut self, t: &PrimTree, timing: Timing, id: u32) -> Result<()> {
        let key = "ae:ADBE_Text_Properties:ADBE_Text_Document";
        let none = AttrSpec::default();
        let attr = t.spec.attrs.get(key).unwrap_or(&none);
        let mut text = Self::group("-_0_/-");
        text.source_text("ADBE Text Document", attr, timing, id)?;
        // Path Options (the path is one of the layer's masks, by its id: its
        // place among them, see `masks`) and More Options.
        let mut path_options = Self::group("-_0_/-");
        let path = names::encode_names(&[
            "ADBE Text Properties",
            "ADBE Text Path Options",
            "ADBE Text Path",
        ]);
        if let Some(id) = reference(t, &path).and_then(|mask| mask_id(t, mask)) {
            path_options.text_path(timing, id);
        }
        for (mn, group) in [
            ("ADBE Text Path Options", path_options),
            ("ADBE Text More Options", Self::group("-_0_/-")),
        ] {
            let mut group = group;
            group.attributes(t, timing, &["ADBE Text Properties", mn])?;
            text.subgroup(mn, group);
        }
        let mut animators = Self::group("-_0_/-");
        for a in children(&t.children, "animators") {
            let mut animator = Self::named(a);
            let mut selectors = Self::group("-_0_/-");
            for sel in children(&a.children, "selectors") {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A text has another number when anything of it is another.
    #[test]
    fn a_changed_text_has_another_number() {
        let numbers = |docs: &[&TextDocument]| {
            let mut attr = AttrSpec::default();
            for (i, d) in docs.iter().enumerate() {
                let key = bae_model::Keyframe::hold(Value::TextDocument(Box::new((*d).clone())));
                let time = bae_model::Time::from_seconds(i as f64);
                attr.keyframes.insert(time, key);
            }
            let mut out = Chunks::default();
            let timing = Timing {
                base: 600,
                start: 0.,
                stretch: 100.,
            };
            out.source_text("ADBE Text Document", &attr, timing, 7)
                .unwrap();
            let at = out.0.windows(4).position(|w| w == b"btgu").unwrap();
            let list = out.0[at + 4..].chunks(24);
            list.map(|c| c[8..24].to_vec())
                .take(docs.len())
                .collect::<Vec<_>>()
        };
        let one = TextDocument::new("One", "ArialMT", 40.0);
        let mut red = one.clone();
        red.style.fill_color = [1.0, 0.0, 0.0, 1.0];
        let other = TextDocument::new("Two", "ArialMT", 40.0);
        let first = numbers(&[&one, &one, &red, &other]);
        assert_eq!(
            first,
            numbers(&[&one, &one, &red, &other]),
            "of what it is only"
        );
        for (i, a) in first.iter().enumerate() {
            assert!(first[i + 1..].iter().all(|b| a != b), "{first:?}");
        }
        assert_ne!(numbers(&[&one]), numbers(&[&other]));
        assert_ne!(numbers(&[&one]), numbers(&[&red]));
        assert_eq!(numbers(&[&one])[0], first[0]);
    }

    /// AE makes one line of the paragraphs that have a run in common.
    #[test]
    fn each_paragraph_has_a_run_of_its_own() {
        let lengths = |d: &TextDocument| -> Vec<usize> {
            paragraphs(d).unwrap().iter().map(|(_, n)| *n).collect()
        };
        let mut d = TextDocument::new("", "Arial", 10.);
        for (text, runs) in [
            ("", vec![1]),
            ("one", vec![4]),
            ("one\ntwo", vec![4, 4]),
            ("one\r\rtwo\r", vec![4, 1, 4, 1]),
            // In UTF-16; a soft return ends no paragraph.
            ("\u{1f600}\n\u{3}b", vec![3, 3]),
        ] {
            d.text = text.into();
            assert_eq!(lengths(&d), runs, "{text:?}");
        }
        // Styles that change with a paragraph.
        d.text = "one\ntwo\nthree".into();
        d.edit_paragraphs(4..5, |p| p.justification = "right".into());
        assert_eq!(lengths(&d), [4, 4, 6]);
        let styles = paragraphs(&d).unwrap();
        let styles: Vec<_> = styles.iter().map(|(p, _)| &*p.justification).collect();
        assert_eq!(styles, ["left", "right", "left"]);
    }
}
