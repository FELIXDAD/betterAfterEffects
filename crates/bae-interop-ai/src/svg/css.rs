//! As much of CSS as SVG files are painted with: rules for elements, classes and ids, and colors.

use roxmltree::Node;

use super::read::{Rgba, numbers};

/// What a rule says of the elements it is for.
pub(super) struct Rule {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    pub says: Vec<(String, String)>,
}

impl Rule {
    pub fn is_for(&self, node: Node<'_, '_>) -> bool {
        let tag = (self.tag.as_ref()).is_none_or(|tag| *tag == node.tag_name().name());
        let id = (self.id.as_ref()).is_none_or(|id| node.attribute("id") == Some(id));
        tag && id
            && (self.classes.is_empty() || {
                let own = node.attribute("class").unwrap_or_default();
                let has = |c: &String| own.split_whitespace().any(|o| o == c);
                self.classes.iter().all(has)
            })
    }

    /// Of two rules the one that says more about what it is for counts.
    fn weight(&self) -> [usize; 3] {
        let of = |is: bool| usize::from(is);
        [
            of(self.id.is_some()),
            self.classes.len(),
            of(self.tag.is_some()),
        ]
    }
}

/// `name: value` of each part of `text`.
pub(super) fn declarations(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split(';').filter_map(|one| {
        let (name, value) = one.split_once(':')?;
        let value = value.trim();
        let value = value.strip_suffix("!important").unwrap_or(value);
        Some((name.trim(), value.trim()))
    })
}

/// The rules of all style sheets, those that count more later.
pub(super) fn rules<'a>(sheets: impl Iterator<Item = &'a str>) -> Vec<Rule> {
    let mut all = Vec::new();
    for sheet in sheets {
        read(&without_comments(sheet), &mut all);
    }
    // (Of two that count the same it is the later one.)
    all.sort_by_key(Rule::weight);
    all
}

fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        out.push_str(before);
        out.push(' ');
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

fn read(text: &str, out: &mut Vec<Rule>) {
    let mut rest = text;
    while let Some((head, after)) = rest.split_once('{') {
        // (What is before a block ends with the one before that, or an `@import`.)
        let head = head.rsplit(['}', ';']).next().unwrap_or_default().trim();
        if head.starts_with('@') {
            rest = &after[block(after)..];
            continue;
        }
        let (body, after) = after.split_once('}').unwrap_or((after, ""));
        rest = after;
        let says: Vec<_> = declarations(body)
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        for selector in head.split(',') {
            if let Some(rule) = selected(selector.trim(), &says) {
                out.push(rule);
            }
        }
    }
}

/// Where the block ends that `text` is in, with those in it.
fn block(text: &str) -> usize {
    let mut depth = 1;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return at + 1;
        }
    }
    text.len()
}

/// `None`: it is for nothing in a picture that stands still. Of `g .a` only `.a` is looked at.
fn selected(selector: &str, says: &[(String, String)]) -> Option<Rule> {
    let own = selector.rsplit([' ', '>', '+', '~']).next()?;
    if own.is_empty() || own.contains([':', '[']) {
        return None;
    }
    let mut rule = Rule {
        tag: None,
        id: None,
        classes: Vec::new(),
        says: says.to_vec(),
    };
    let mut rest = own;
    while !rest.is_empty() {
        let end = rest[1..].find(['.', '#']).map_or(rest.len(), |at| at + 1);
        let (one, after) = rest.split_at(end);
        rest = after;
        match one.as_bytes()[0] {
            b'.' => rule.classes.push(one[1..].to_owned()),
            b'#' => rule.id = Some(one[1..].to_owned()),
            b'*' => {}
            _ => rule.tag = Some(one.to_owned()),
        }
    }
    Some(rule)
}

/// `current`: what `currentColor` is.
pub(super) fn color(text: &str, current: Rgba) -> Option<Rgba> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        return self::hex(hex);
    }
    if let Some((kind, numbers_in)) = text.split_once('(') {
        return function(kind, numbers_in);
    }
    match text.as_str() {
        "currentcolor" => return Some(current),
        "transparent" => return Some([0.0; 4]),
        _ => {}
    }
    let mut known = include_str!("colors.txt").lines();
    let line = known.find(|l| l.split_once(' ').is_some_and(|(name, _)| name == text))?;
    hex(line.split_once(' ')?.1)
}

fn hex(text: &str) -> Option<Rgba> {
    let digits: Option<Vec<u32>> = text.chars().map(|c| c.to_digit(16)).collect();
    let digits = digits?;
    let pairs: Vec<u32> = match digits.len() {
        3 | 4 => digits.iter().map(|d| d * 17).collect(),
        6 | 8 => digits
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[a, b]| a * 16 + b)
            .collect(),
        _ => return None,
    };
    let part = |i: usize| pairs.get(i).map_or(1.0, |v| *v as f32 / 255.0);
    Some([part(0), part(1), part(2), part(3)])
}

fn function(kind: &str, args: &str) -> Option<Rgba> {
    let args = args.trim_end().trim_end_matches(')');
    let all = numbers(args);
    let parts: Vec<&str> = args
        .split([',', ' ', '/'])
        .filter(|p| !p.is_empty())
        .collect();
    if all.len() < 3 || parts.len() != all.len() {
        return None;
    }
    // A number of `whole`, or percent of it.
    let part = |i: usize, whole: f64| match parts[i].ends_with('%') {
        true => all[i] / 100.0,
        false => all[i] / whole,
    };
    let alpha = if all.len() > 3 { part(3, 1.0) } else { 1.0 };
    let [r, g, b] = match kind {
        "rgb" | "rgba" => [part(0, 255.0), part(1, 255.0), part(2, 255.0)],
        "hsl" | "hsla" => {
            let (hue, much, light) = (
                all[0].rem_euclid(360.0) / 30.0,
                part(1, 100.0),
                part(2, 100.0),
            );
            let far = much * light.min(1.0 - light);
            [0.0, 8.0, 4.0].map(|n: f64| {
                let k = (n + hue) % 12.0;
                light - far * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
            })
        }
        _ => return None,
    };
    Some([r, g, b, alpha].map(|v| v.clamp(0.0, 1.0) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_said_in_many_ways() {
        let of = |text: &str| color(text, [0.5, 0.5, 0.5, 1.0]);
        let red = Some([1.0, 0.0, 0.0, 1.0]);
        for text in [
            "#f00",
            "#FF0000",
            "red",
            "rgb(255, 0, 0)",
            "rgb(100% 0% 0%)",
            "hsl(0, 100%, 50%)",
        ] {
            assert_eq!(of(text), red, "{text}");
        }
        assert_eq!(of("rgba(0,0,0,.5)"), Some([0.0, 0.0, 0.0, 0.5]));
        assert_eq!(of("currentColor"), Some([0.5, 0.5, 0.5, 1.0]));
        assert_eq!(of("tomato"), of("#ff6347"));
        assert_eq!(of("nothing"), None);
    }

    #[test]
    fn what_says_more_counts_more() {
        let sheet = "@media print { .a { fill: red } } /* .a{} */ .b, .a { fill: blue; stroke: none }\n\
                     rect.a { fill: lime } #one { fill: #fff !important } a:hover { fill: red }";
        let rules = rules([sheet].into_iter());
        let xml = "<svg><rect class='a' id='one'/><g class='x b'/></svg>";
        let xml = roxmltree::Document::parse(xml).unwrap();
        let fills = |i: usize| -> Vec<&str> {
            let node = xml.root_element().children().nth(i).unwrap();
            let own = rules.iter().filter(|r| r.is_for(node));
            let fill = |r: &'_ Rule| r.says.iter().position(|(n, _)| n == "fill");
            own.filter_map(|r| Some(r.says[fill(r)?].1.as_str()))
                .collect()
        };
        assert_eq!(fills(0), ["blue", "lime", "#fff"]);
        assert_eq!(fills(1), ["blue"]);
    }
}
