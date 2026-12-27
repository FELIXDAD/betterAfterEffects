//! Texts in shapes and along paths, letter by letter, against what Illustrator made of the same
//! (`data/letters.txt`; Arial, which macOS and Windows have).

use bae_draw::letters::laid_out;
use bae_draw::scene::Along;
use bae_model::TextDocument;
use bae_text::{FontMatch, FontSystem, char_outlines};
use bae_vector::kurbo::{BezPath, Ellipse, Line, Rect, Shape as _};

const MEASURED: &str = include_str!("data/letters.txt");

/// As Illustrator draws an ellipse: four curves, from the left one round over the top.
fn ellipse(around: Rect) -> BezPath {
    let round = Ellipse::from_rect(around);
    let (c, r) = (round.center(), round.radii());
    let k = 0.552_284_75;
    let at = |x: f64, y: f64| (c.x + r.x * x, c.y + r.y * y);
    let mut path = BezPath::new();
    path.move_to(at(-1.0, 0.0));
    path.curve_to(at(-1.0, -k), at(-k, -1.0), at(0.0, -1.0));
    path.curve_to(at(k, -1.0), at(1.0, -k), at(1.0, 0.0));
    path.curve_to(at(1.0, k), at(k, 1.0), at(0.0, 1.0));
    path.curve_to(at(-k, 1.0), at(-1.0, k), at(-1.0, 0.0));
    path.close_path();
    path
}

fn shape(name: &str) -> BezPath {
    let polygon = |points: &[(f64, f64)]| {
        let mut path = BezPath::new();
        path.move_to(points[0]);
        points[1..].iter().for_each(|p| path.line_to(*p));
        path.close_path();
        path
    };
    match name {
        "short" => Line::new((100.0, 100.0), (250.0, 100.0)).to_path(0.1),
        "circle" => ellipse(Rect::new(100.0, 100.0, 220.0, 220.0)),
        "ellipse" => ellipse(Rect::new(100.0, 100.0, 300.0, 220.0)),
        "box" => Rect::new(100.0, 100.0, 300.0, 220.0).to_path(0.1),
        "triangle" => polygon(&[(100.0, 220.0), (300.0, 220.0), (200.0, 100.0)]),
        "notch" => polygon(&[
            (100.0, 100.0),
            (180.0, 100.0),
            (180.0, 160.0),
            (220.0, 160.0),
            (220.0, 100.0),
            (300.0, 100.0),
            (300.0, 220.0),
            (100.0, 220.0),
        ]),
        other => panic!("{other}"),
    }
}

#[test]
fn letters_are_where_illustrator_has_them() {
    let mut fonts = FontSystem::new();
    let known = TextDocument::new("H", "ArialMT", 12.0);
    if !matches!(fonts.resolve(&known.style.font), FontMatch::Found(_)) {
        return; // no Arial here
    }
    let mut wrong = Vec::new();
    for case in MEASURED.split("\n== ").skip(1) {
        let mut lines = case.lines();
        let [head, words, _, measured] = [0; 4].map(|_| lines.next().unwrap());
        let mut head_words = head.split(' ');
        let [kind, name, size, side] = [0; 4].map(|_| head_words.next().unwrap());
        let mut text =
            TextDocument::new(words.replace('|', "\n"), "ArialMT", size.parse().unwrap());
        text.paragraph.justification = match side {
            "fulljustify" => "justify_all",
            "fulljustifylastlineleft" => "justify_last_left",
            side => side,
        }
        .into();
        let path = shape(name);
        let mut along = Along {
            is_area: kind == "area",
            margins: [0.0; 2],
            flipped: false,
            path,
        };
        for more in head_words {
            let (what, value) = more.split_once('=').unwrap();
            match what {
                "inset" => text.text_box.inset = value.parse().unwrap(),
                "leading" => text.style.leading = value.parse().ok(),
                "t" => {
                    let (from, to) = value.split_once("..").unwrap();
                    let [from, to]: [f64; 2] = [from, to].map(|v| v.parse().unwrap());
                    let long = if name == "short" { 150.0 } else { 0.0 };
                    // (On the circle they end where they begin, but for a hair.)
                    along.margins = [from * long, (to - 1.0) * long];
                }
                other => panic!("{other}"),
            }
        }
        let layout = laid_out(&mut fonts, &text, Some(&along));
        let seen = char_outlines(&layout);
        let is: Vec<Rect> = seen.iter().map(|c| c.path.bounding_box()).collect();
        let was: Vec<Rect> = measured
            .split(' ')
            .map(|at| {
                let v: Vec<f64> = at.split(',').map(|v| v.parse().unwrap()).collect();
                Rect::new(v[0], v[1], v[2], v[3])
            })
            .collect();
        let off = |(a, b): (&Rect, &Rect)| {
            let all = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
            all.iter().fold(0.0_f64, |far, v| far.max(v.abs()))
        };
        let far = is.iter().zip(&was).map(off).fold(0.0, f64::max);
        println!(
            "{head}: {} of {} letters, {far:.3} off",
            is.len(),
            was.len()
        );
        if is.len() != was.len() || far > 0.25 {
            let lines = layout
                .lines
                .iter()
                .map(|l| (l.x, l.baseline, l.chars.clone()));
            wrong.push(format!(
                "{head}: {} of {}, {far:.3}: {:?}",
                is.len(),
                was.len(),
                lines.collect::<Vec<_>>()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
