//! The layers of an Illustrator or PDF file, each drawn alone. What After Effects makes of the
//! same files (26.2.1) was measured with files written like these and with
//! `data/illustrator/art_layers.ai` (crates/bae-interop-ae/tests/aep/build_art_layers*.jsx).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_interop_ai::render::VectorFootageProvider;
use bae_interop_ai::{Layers, draw_layers, draw_page, read_artwork};
use bae_model::art_layer::ArtLayer;
use bae_model::{PrimPath, Time};
use bae_render::{
    CustomContent, LayerSource, SourceProvider, SourceRequest, VECTOR_FOOTAGE_PROVIDER,
    VectorFootageRef, testing,
};
use bae_vector::{Brush, DrawItem, VectorScene};

const RED: &str = "1 0 0 rg";
const GREEN: &str = "0 1 0 rg";
const BLUE: &str = "0 0 1 rg";
const YELLOW: &str = "1 1 0 rg";

/// A file with the optional content groups `names`, objects 10 on, on pages of `pages` (size
/// and content; `/MC0` is the first group). `order`: what is in `/Order`.
fn file(names: &[&str], order: &str, pages: &[([u32; 2], String)]) -> PathBuf {
    let mut all = String::from("%PDF-1.7\n");
    let mut add = |n: usize, o: &str| all += &format!("{n} 0 obj {o} endobj\n");
    let of = |refs: &[usize]| {
        let refs: Vec<_> = refs.iter().map(|n| format!("{n} 0 R")).collect();
        refs.join(" ")
    };
    let groups: Vec<usize> = (10..10 + names.len()).collect();
    let kids: Vec<usize> = (0..pages.len()).map(|i| 40 + 2 * i).collect();
    let config = format!("<</OCGs[{}]/D<</Order[{order}]/OFF[]>>>>", of(&groups));
    add(
        1,
        &format!("<</Type/Catalog/Pages 2 0 R/OCProperties{config}>>"),
    );
    let count = pages.len();
    add(
        2,
        &format!("<</Type/Pages/Kids[{}]/Count {count}>>", of(&kids)),
    );
    for (n, name) in groups.iter().zip(names) {
        add(*n, &format!("<</Type/OCG/Name({name})>>"));
    }
    let marks: String = (groups.iter().enumerate())
        .map(|(i, n)| format!("/MC{i} {n} 0 R"))
        .collect();
    for (n, ([w, h], content)) in kids.iter().zip(pages) {
        let resources = format!("/Resources<</Properties<<{marks}>>>>");
        let contents = n + 1;
        let size = format!("/MediaBox[0 0 {w} {h}]/Contents {contents} 0 R");
        add(*n, &format!("<</Type/Page/Parent 2 0 R{size}{resources}>>"));
        let length = content.len();
        add(
            n + 1,
            &format!("<</Length {length}>> stream\n{content}\nendstream"),
        );
    }
    all += "trailer <</Root 1 0 R>>\n%%EOF";
    // (A name of its own: tests run beside each other.)
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("bae-layers-{}-{n}.pdf", std::process::id()));
    std::fs::write(&file, all).unwrap();
    file
}

/// `content` in the group `/MC<i>`.
fn of(i: usize, content: &str) -> String {
    format!("/OC /MC{i} BDC\n{content}\nEMC\n")
}

/// 15 × 30 at the `place`-th place from the left.
fn square(color: &str, place: usize) -> String {
    format!("{color} {} 10 15 30 re f", 10 + 20 * place)
}

fn read(file: &Path, page: u32) -> Layers {
    let layers = draw_layers(file, page).unwrap();
    std::fs::remove_file(file).unwrap();
    layers
}

/// The colours in `scene`, by the left side of what has them.
fn colors(scene: &VectorScene) -> Vec<(i32, [u8; 3])> {
    fn all(items: &[DrawItem], out: &mut Vec<(i32, [u8; 3])>) {
        for item in items {
            match item {
                DrawItem::Fill(f) => {
                    use bae_vector::kurbo::Shape as _;
                    let left = (f.transform * &f.path).bounding_box().x0.round() as i32;
                    if let Brush::Solid([r, g, b, _]) = f.brush {
                        out.push((left, [r, g, b].map(|v| (v * 255.0).round() as u8)));
                    }
                }
                DrawItem::Layer(l) => all(&l.items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    all(&scene.items, &mut out);
    out
}

type Seen<'a> = (&'a str, Vec<(i32, [u8; 3])>);

fn seen(layers: &Layers) -> Vec<Seen<'_>> {
    let one = |l: &'_ bae_interop_ai::Layer| colors(&l.scene);
    let layers = layers.layers.iter();
    layers.map(|l| (l.name.as_str(), one(l))).collect()
}

const R: [u8; 3] = [255, 0, 0];
const G: [u8; 3] = [0, 255, 0];
const B: [u8; 3] = [0, 0, 255];
const Y: [u8; 3] = [255, 255, 0];

/// The list is what `/Order` says, from the lowest up, whatever order the groups are in or are
/// painted in.
#[test]
fn layers_are_in_the_order_of_the_panel_and_have_only_what_is_theirs() {
    let content = of(2, &square(BLUE, 2)) + &of(0, &square(RED, 0)) + &of(1, &square(GREEN, 1));
    let pages = [([100, 80], content)];
    let file = file(&["A", "B", "C"], "11 0 R 10 0 R 12 0 R", &pages);
    let layers = read(&file, 0);
    assert_eq!(layers.size, [100.0, 80.0]);
    let want = [
        ("C", vec![(50, B)]),
        ("A", vec![(10, R)]),
        ("B", vec![(30, G)]),
    ];
    assert_eq!(seen(&layers), want);
}

/// What is in no layer is in all of them, a list in `/Order` is one layer, and a layer in a
/// layer shows only where both are on.
#[test]
fn what_is_in_no_layer_and_layers_in_layers() {
    let content = square(YELLOW, 3) + "\n" + &of(0, &square(RED, 0)) + &of(1, &square(GREEN, 1));
    let pages = [([100, 80], content)];
    let layers = read(&file(&["A", "B"], "11 0 R 10 0 R", &pages), 0);
    let want = [("A", vec![(70, Y), (10, R)]), ("B", vec![(70, Y), (30, G)])];
    assert_eq!(seen(&layers), want);
    // It is not counted for the size.
    assert_eq!(layers.layers[0].area, Some([9.75, 9.75, 25.25, 40.25]));

    let inner = square(GREEN, 1) + "\n" + &of(2, &square(BLUE, 2));
    let content = of(0, &square(RED, 0)) + &of(1, &inner) + &of(3, &square(YELLOW, 3));
    let pages = [([100, 80], content)];
    let order = "11 0 R [12 0 R 13 0 R] 10 0 R";
    let layers = read(&file(&["A", "P", "Q", "S"], order, &pages), 0);
    let want = [
        ("A", vec![(10, R)]),
        ("Q", vec![(70, Y)]),
        ("P", vec![(30, G)]),
    ];
    assert_eq!(seen(&layers), want);

    // Nothing in `/Order`: a file without layers.
    let pages = [([100, 80], of(0, &square(RED, 0)))];
    assert!(read(&file(&["A"], "", &pages), 0).layers.is_empty());
}

/// Clips and states go on through what does not show: Illustrator closes a layer's `q` in the
/// next one.
#[test]
fn states_go_on_through_other_layers() {
    let content = String::from(
        "/OC /MC0 BDC q 10 10 20 20 re W n 1 0 0 rg 0 0 100 80 re f EMC \
         /OC /MC1 BDC Q 0 1 0 rg 50 10 20 20 re f EMC",
    );
    let layers = read(
        &file(&["A", "B"], "11 0 R 10 0 R", &[([100, 80], content)]),
        0,
    );
    let bounds = |i: usize| {
        let r = layers.layers[i].scene.bounds(false).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| v.round() as i32)
    };
    assert_eq!([bounds(0), bounds(1)], [[10, 50, 30, 70], [50, 50, 70, 70]]);
}

/// What is beyond the page is there for a layer of its own size, but for what the file itself
/// clips to the page (AE 26.2.1).
#[test]
fn what_is_beyond_the_page() {
    let content = of(0, "1 0 0 rg 80 -20 50 50 re f")
        + &of(1, "q 0 0 100 80 re W n 0 1 0 rg 80 -20 50 50 re f Q");
    let file = file(&["A", "B"], "11 0 R 10 0 R", &[([100, 80], content)]);
    let layers = read(&file, 0);
    let bounds = |i: usize| {
        let r = layers.layers[i].scene.bounds(false).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| v.round() as i32)
    };
    assert_eq!(
        [bounds(0), bounds(1)],
        [[80, 50, 130, 100], [80, 50, 100, 80]]
    );
}

/// The size AE gives a layer of its own size, side by side with its numbers.
#[test]
fn own_sizes_are_those_of_after_effects() {
    let line = "0 0 0 RG 0 j 0 J 30 40 m 60 40 l 60 60 l S";
    let cases = [
        (format!("4 w 10 M {line}"), [20.0, 30.0, 70.0, 70.0]),
        (format!("4 w 4 M {line}"), [26.0, 36.0, 64.0, 64.0]),
        (format!("4 w 2 M {line}"), [28.0, 38.0, 62.0, 62.0]),
        (format!("1 w 10 M {line}"), [27.5, 37.5, 62.5, 62.5]),
        (format!("0 w 10 M {line}"), [29.75, 39.75, 60.25, 60.25]),
        // By its handles, and what a clip leaves out counts.
        (
            "20 20 m 20 60 60 60 60 20 c f".into(),
            [19.75, 19.75, 60.25, 60.25],
        ),
        (
            "q 20 20 10 10 re W n 15 15 50 50 re f Q".into(),
            [14.75, 14.75, 65.25, 65.25],
        ),
        ("q 4 w 30 40 m 60 40 l S Q".into(), [28.0, 38.0, 62.0, 42.0]),
        (
            "q 4 w 30 40 20 20 re B Q".into(),
            [27.17157, 37.17157, 52.82843, 62.82843],
        ),
        // Beyond the page too.
        ("80 -20 50 50 re f".into(), [79.75, -20.25, 130.25, 30.25]),
        (
            "q 2 0 0 2 0 0 cm 4 w 10 10 10 10 re S Q".into(),
            [14.34315, 14.34315, 45.65685, 45.65685],
        ),
        (
            "q 20 0 0 10 30 40 cm BI /W 2 /H 1 /BPC 8 /CS /G ID ab EI Q".into(),
            [30.0, 40.0, 50.0, 50.0],
        ),
    ];
    let names: Vec<String> = (0..cases.len()).map(|i| format!("L{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let order: Vec<String> = (10..10 + cases.len())
        .rev()
        .map(|n| format!("{n} 0 R"))
        .collect();
    let content = (cases.iter().enumerate())
        .map(|(i, (content, _))| of(i, content))
        .collect();
    let file = file(&names, &order.join(" "), &[([100, 80], content)]);
    let layers = read(&file, 0);
    for ((content, want), layer) in cases.iter().zip(&layers.layers) {
        let is = layer.area.unwrap();
        let near = is.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4);
        assert!(near, "{content}: {is:?} is not {want:?}");
    }
}

/// Of a file with several artboards AE takes a layer of its own size from the second, which it
/// has in the middle of the first.
#[test]
fn a_layer_of_the_second_page_is_in_the_middle_of_the_first() {
    let first = of(0, "1 0 0 rg 10 10 20 20 re f");
    let second = of(0, "0 1 0 rg 5 5 10 10 re f") + &of(1, "0 0 1 rg 20 5 10 10 re f");
    let pages = [([100, 80], first), ([60, 40], second)];
    let file = file(&["A", "B"], "11 0 R 10 0 R", &pages);
    let layers = draw_layers(&file, 1).unwrap();
    assert_eq!(layers.size, [100.0, 80.0]);
    let bounds = |i: usize| {
        let r = layers.layers[i].scene.bounds(false).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| v.round() as i32)
    };
    assert_eq!([bounds(0), bounds(1)], [[25, 45, 35, 55], [40, 45, 50, 55]]);
    // In a file with one page it is the first.
    assert_eq!(
        seen(&draw_layers(&file, 0).unwrap()),
        seen(&draw_layers(&file, 7).unwrap())
    );
    std::fs::remove_file(&file).unwrap();
}

fn illustrator() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/illustrator/art_layers.ai")
}

/// AE's list of an Illustrator file, and the size and the middle it gives each layer.
#[test]
fn an_illustrator_file_has_the_layers_after_effects_finds() {
    let layers = draw_layers(&illustrator(), 0).unwrap();
    // From the lowest up: the sides, and whether the eye is on.
    let want = [
        ("背景", [-0.25, -0.25, 400.25, 300.25], true),
        ("Outside", [339.75, 39.75, 400.249, 80.251], true),
        ("Picture", [20.0, 20.0, 80.0, 60.0], true),
        ("Same", [19.75, 249.75, 70.25, 280.25], true),
        ("Same", [89.75, 249.75, 140.25, 280.25], true),
        ("Hidden", [142.687, 101.209, 257.313, 210.25], false),
        ("Group", [30.0, 130.0, 150.0, 210.0], true),
        ("Blend", [100.0, 120.0, 220.0, 240.0], true),
        ("Clip", [229.75, 139.75, 380.25, 240.25], true),
        ("Sub", [239.75, 89.75, 310.25, 120.25], true),
        ("Empty", [0.0; 4], true),
        ("No print", [149.75, 79.75, 190.25, 100.25], false),
        ("Locked", [149.75, 49.75, 190.25, 70.25], true),
        ("Stroke/线", [153.5, 247.5, 387.75, 291.75], true),
        ("Gradient", [249.75, 29.75, 310.25, 70.25], true),
        ("Title", [31.883, 93.187, 99.963, 119.773], true),
    ];
    assert_eq!(layers.layers.len(), want.len());
    for (layer, (name, sides, visible)) in layers.layers.iter().zip(want) {
        assert_eq!((layer.name.as_str(), layer.visible), (name, visible));
        match layer.area {
            Some(is) => {
                let near = is.iter().zip(sides).all(|(a, b)| (a - b).abs() < 2e-3);
                assert!(near, "{name}: {is:?} is not {sides:?}");
            }
            None => assert_eq!(name, "Empty"),
        }
        assert_eq!(layer.scene.is_empty(), name == "Empty", "{name}");
    }
    // One that is off in the file is there all the same, and nothing is there twice: as much
    // as in the whole picture and what that leaves out.
    let bytes: u64 = layers.layers.iter().map(|l| l.scene.bytes()).sum();
    let whole = draw_page(&illustrator()).unwrap().scene.bytes();
    assert!(bytes < whole + whole / 2, "{bytes} of {whole}");
}

fn content(file: PathBuf, size: [u32; 2], layer: Option<ArtLayer>, hash: u64) -> CustomContent {
    CustomContent {
        provider: VECTOR_FOOTAGE_PROVIDER.to_owned(),
        prim: PrimPath::new("/comps/main/layers/art").unwrap(),
        size: Some(size),
        hash,
        data: Arc::new(VectorFootageRef {
            asset: PrimPath::new("/art").unwrap(),
            file: Some(file),
            layer,
            color: Arc::default(),
        }),
    }
}

/// The pixels of `source`, all of it, as the renderer has them.
fn pixels(source: &dyn LayerSource) -> Option<([u32; 2], Vec<[u8; 4]>)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let request = SourceRequest {
        roi: source.bounds(),
        scale: 1.0,
        time: Time::ZERO,
    };
    let image = testing::render_source(&gpu, source, &request).unwrap();
    let texels = testing::read_pixels(&gpu, &image).unwrap();
    let [w, h] = source.size();
    let mut out = vec![[0; 4]; (w * h) as usize];
    let wide = image.rect.width() as usize;
    for (i, texel) in texels.into_iter().enumerate() {
        let x = image.rect.x0 as usize + i % wide;
        let y = image.rect.y0 as usize + i / wide;
        out[y * w as usize + x] = texel.map(|v| (v * 255.0).round() as u8);
    }
    Some(([w, h], out))
}

/// Footage of one layer: on the page where it is there, of its own size from its corner on. The
/// file is read once for all of them.
#[test]
fn footage_of_a_layer_shows_that_layer() {
    let provider = VectorFootageProvider::new();
    let layers = provider.layers(&illustrator(), 0);
    assert!(Arc::ptr_eq(&layers, &provider.layers(&illustrator(), 0)));
    let layer = |i: usize, own: bool| ArtLayer {
        index: i as u32,
        name: layers.layers[i].name.clone(),
        of: Some(layers.layers.len() as u32),
        area: layers.layers[i].area.filter(|_| own),
        page: 0,
    };
    let at = |i: usize, size: [u32; 2], own: bool| {
        let hash = i as u64 * 2 + u64::from(own) + 1;
        let content = content(illustrator(), size, Some(layer(i, own)), hash);
        provider.source(&content).unwrap()
    };
    // The lower of the two called Same, then the upper one.
    for (i, x, color) in [(3, 20, [255, 160, 0, 255]), (4, 90, [0, 160, 255, 255])] {
        let Some(([w, _], page)) = pixels(&*at(i, [400, 300], false)) else {
            return;
        };
        let of = |x: usize, y: usize| page[y * w as usize + x];
        assert_eq!(of(x + 10, 30), color);
        assert_eq!(
            [of(x - 5, 30)[3], of(x + 60, 30)[3], of(200, 100)[3]],
            [0; 3]
        );
        let (size, own) = pixels(&*at(i, [51, 31], true)).unwrap();
        assert_eq!(size, [51, 31]);
        let of = |x: usize, y: usize| own[y * 51 + x];
        assert_eq!([of(1, 1), of(25, 15), of(49, 29)], [color; 3]);
        // It begins and ends a quarter of a pixel in.
        assert!((185..198).contains(&of(0, 15)[3]), "{:?}", of(0, 15));
    }
    // A layer the file does not have shows nothing.
    let gone = ArtLayer {
        name: "gone".into(),
        of: Some(3),
        ..layer(3, false)
    };
    let content = content(illustrator(), [400, 300], Some(gone), 99);
    let source = provider.source(&content).unwrap();
    assert!(source.bounds().is_empty(), "{:?}", source.bounds());
}

/// A file that was read while it was being saved comes back by itself, though it has the same
/// size and time once it is whole; what could be read before stays until then.
#[test]
fn a_file_read_half_way_comes_back() {
    let whole = std::fs::read(illustrator()).unwrap();
    let mut half = whole.clone();
    half[whole.len() / 3..].fill(0);
    let name = format!("bae-half-{}.ai", std::process::id());
    let file = std::env::temp_dir().join(name);
    let time = std::time::SystemTime::now();
    let save = |bytes: &[u8], time| {
        std::fs::write(&file, bytes).unwrap();
        let open = std::fs::File::options().write(true).open(&file).unwrap();
        open.set_modified(time).unwrap();
    };
    let layer = |name: &str| ArtLayer {
        index: 3,
        name: name.into(),
        of: Some(16),
        ..ArtLayer::default()
    };
    let provider = VectorFootageProvider::new();
    // (Another number is another version of the item, as after Reload Footage.)
    let one = |hash: u64| {
        let content = content(file.clone(), [400, 300], Some(layer("Same")), hash);
        provider.source(&content)
    };
    let all = || provider.source(&content(file.clone(), [400, 300], None, 100));
    save(&half, time);
    assert!(one(1).is_err_and(|e| e.is_warming_up()));
    assert!(all().is_err_and(|e| e.is_warming_up()));
    save(&whole, time);
    std::thread::sleep(std::time::Duration::from_millis(600));
    for source in [one(1).unwrap(), all().unwrap()] {
        assert!(!source.unfinished() && !source.bounds().is_empty());
    }

    save(&half, time + std::time::Duration::from_millis(1500));
    let before = one(2).unwrap();
    assert!(before.unfinished() && !before.bounds().is_empty());
    std::fs::remove_file(&file).unwrap();
}

/// Create Shapes from Vector Layer takes the paths of the one layer, from its corner on.
#[test]
fn the_artwork_of_one_layer() {
    let layer = ArtLayer {
        index: 5,
        name: "Hidden".into(),
        of: Some(16),
        area: Some([142.687, 101.209, 257.313, 210.25]),
        page: 0,
    };
    let (artboard, corner) = read_artwork(&illustrator(), Some(&layer)).unwrap();
    let names: Vec<_> = artboard.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Hidden"]);
    assert!(artboard.layers[0].visible && artboard.layers[0].items.len() == 1);
    assert!((corner[0] - 142.687).abs() < 1e-3 && (corner[1] - 89.75).abs() < 1e-3);
    let (all, corner) = read_artwork(&illustrator(), None).unwrap();
    assert!(all.layers.len() > 10 && corner == [0.0; 2]);
}
