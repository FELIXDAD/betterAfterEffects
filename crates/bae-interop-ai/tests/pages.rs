//! Illustrator and PDF files as they look. With `BAE_PAGES` set to a folder every
//! .ai and .pdf in it is drawn beside itself (`name.ai.bae.png`, `.bae2.png` twice as
//! large), to be laid over what After Effects makes of it.

use bae_interop_ai::{Lack, Page, draw_page};
use bae_vector::DrawItem;

use bae_render::{IRect, testing};
use bae_vector::render::{VectorBackend, VelloRenderer};
use kurbo::Affine;

/// Straight RGBA of `page`, `scale` pixels to a point.
fn pixels(page: &Page, scale: f64) -> Option<([u32; 2], Vec<u8>)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let size = page.size.map(|v| (v * scale).ceil() as u32);
    let mut scene = page.scene.clone();
    scene.transform(Affine::scale(scale));
    let renderer = VelloRenderer::shared(&gpu).unwrap();
    let roi = IRect::from_size(size[0], size[1]);
    let image = renderer.render_region(&gpu, roi, 1.0, &scene).unwrap();
    let texels = testing::read_pixels(&gpu, &image).unwrap();
    let cpu = renderer.backend() == VectorBackend::Cpu;
    let straight = |[r, g, b, a]: [f32; 4]| {
        let k = if cpu && a > 0.0 { 1.0 / a } else { 1.0 };
        [r * k, g * k, b * k, a].map(|v| (v * 255.0).round() as u8)
    };
    Some((size, texels.into_iter().flat_map(straight).collect()))
}

/// A file of one page, 100 × 100, that shows `content`. `objects`: more of it, from
/// number 10 on; `resources`: what the page has of them.
fn page(content: &str, resources: &str, objects: &[&str]) -> Page {
    let mut all = String::from("%PDF-1.7\n");
    let mut add = |n: usize, o: &str| all += &format!("{n} 0 obj {o} endobj\n");
    add(
        1,
        "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[8 0 R 9 0 R]/D<</OFF[9 0 R]>>>>>>",
    );
    add(2, "<</Type/Pages/Kids[3 0 R]/Count 1>>");
    let area = "/MediaBox[0 0 100 100]/Contents 4 0 R";
    add(
        3,
        &format!("<</Type/Page/Parent 2 0 R{area}/Resources<<{resources}>>>>"),
    );
    add(4, &stream("", content));
    add(8, "<</Type/OCG/Name(on)>>");
    add(9, "<</Type/OCG/Name(off)>>");
    objects.iter().enumerate().for_each(|(i, o)| add(10 + i, o));
    all += "trailer <</Root 1 0 R>>\n%%EOF";
    // (A name of its own: tests run beside each other.)
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("bae-page-{}-{n}.pdf", std::process::id()));
    std::fs::write(&file, all).unwrap();
    let page = draw_page(&file);
    std::fs::remove_file(&file).unwrap();
    page.unwrap()
}

fn stream(dict: &str, data: &str) -> String {
    let length = data.len();
    format!("<<{dict}/Length {length}>> stream\n{data}\nendstream")
}

/// Compares pixels of `page` (from its top left; what is clear is `[0, 0, 0, 0]`).
#[track_caller]
fn assert_pixels(page: &Page, want: &[([usize; 2], [u8; 4])]) {
    let Some(([w, _], pixels)) = pixels(page, 1.0) else {
        return;
    };
    for ([x, y], want) in want {
        let is = &pixels[(y * w as usize + x) * 4..][..4];
        // (Vello has a gradient's colour at a pixel's corner.)
        let off = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 9;
        let clear = want[3] == 0 && is[3] <= 3;
        let same = clear || !is.iter().zip(want).any(off);
        assert!(same, "at {x}, {y}: {is:?} is not {want:?}");
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const NONE: [u8; 4] = [0; 4];

/// A clip in a clip, a layer that is off, and a fill with its stroke at half opacity:
/// the fill does not show through the stroke.
#[test]
fn clips_layers_and_strokes() {
    let page = page(
        "q 0 0 50 100 re W n 20 20 60 60 re 30 30 40 40 re W* n 1 0 0 rg 0 0 100 100 re f Q
         /OC /off BDC 0 1 0 rg 0 0 100 100 re f EMC /OC /on BDC 0 0 1 rg 80 0 20 20 re f EMC
         /half gs 1 0 0 rg 0 0 1 RG 10 w 60 90 40 20 re B",
        "/Properties<</on 8 0 R/off 9 0 R>>/ExtGState<</half 10 0 R>>",
        &["<</ca 0.5/CA 0.5>>"],
    );
    let want = [
        ([25, 25], RED),
        ([40, 40], NONE),
        ([75, 40], NONE),
        ([5, 50], NONE),
        ([90, 90], BLUE),
        ([80, 2], [255, 0, 0, 128]),
        ([80, 12], [0, 0, 255, 128]),
        ([62, 5], [0, 0, 255, 128]),
    ];
    assert_pixels(&page, &want);
    assert!(page.lacks.is_empty());
}

/// The letters of an Illustrator file come from the fonts in it.
#[test]
fn letters_are_those_of_the_fonts_in_the_file() {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/illustrator");
    let page = draw_page(&data.join("text.ai")).unwrap();
    assert!(page.lacks.is_empty(), "{:?}", page.lacks);
    let points = |i: &DrawItem| match i {
        DrawItem::Fill(f) => f.path.elements().len(),
        _ => 0,
    };
    let points: usize = page.scene.items.iter().map(points).sum();
    assert!(points > 1000, "{points}");
    // One that is not in the file is told.
    let page = self::page(
        "BT /F 20 Tf 10 10 Td (Text) Tj ET",
        "/Font<</F 10 0 R>>",
        &["<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"],
    );
    assert!(page.scene.is_empty());
    let lacks: Vec<_> = page.lacks.into_iter().collect();
    assert_eq!(lacks, [Lack::Font("Helvetica".into())]);
}

/// A font whose letters are drawings: a square as wide as an em. The spaces between
/// letters and words, what is moved between them, and letters that clip.
#[test]
fn letters_stand_where_the_text_puts_them() {
    let objects = [
        "<</Type/Font/Subtype/Type3/FontMatrix[0.01 0 0 0.01 0 0]/FontBBox[0 0 100 100]
          /CharProcs<</a 11 0 R>>/Encoding<</Differences[97/a 32/space]>>/FirstChar 32/LastChar 97
          /Widths[50 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
          0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 100]>>",
        &stream("", "100 0 0 0 100 100 d1 0 0 100 100 re f"),
    ];
    let font = "/Font<</F 10 0 R>>";
    // 10 wide each: at 0, then 5 on, then a space of 5 and 10 more, then 20 back.
    let page = page(
        "1 0 0 rg BT /F 10 Tf 5 Tc 10 Tw 0 80 Td (aa a) Tj ET
         0 0 1 rg BT /F 10 Tf 0 Tc 0 Tw 200 Tz 0 40 Td [(a) -1000 (a)] TJ 0 -20 Td (a) ' ET",
        font,
        &objects,
    );
    let want = [
        ([5, 15], RED),
        ([12, 15], NONE),
        ([20, 15], RED),
        ([40, 15], NONE),
        ([55, 15], RED),
        ([10, 55], BLUE),
        ([30, 55], NONE),
        ([50, 55], BLUE),
        ([10, 75], BLUE),
    ];
    assert_pixels(&page, &want);
}

/// Pieces beside each other have no seams, in the pattern's place, not the path's.
#[test]
fn patterns_are_whole() {
    let piece = "1 0 0 rg 0 0 7 7 re f 0 0 1 RG 2 w 0 3.5 m 9 3.5 l S";
    let kind =
        "/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 7 7]/XStep 7/YStep 7/Resources<<>>";
    let place = "/Matrix[1.1 0 0 1.1 0.3 0.2]";
    let page = page(
        "/Pattern cs /P scn 10 10 80 80 re f",
        "/Pattern<</P 10 0 R>>",
        &[&stream(&format!("{kind}{place}"), piece)],
    );
    let Some(([w, _], pixels)) = pixels(&page, 1.0) else {
        return;
    };
    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w as usize, i / w as usize);
        let inside = (11..89).contains(&x) && (11..89).contains(&y);
        assert!(!inside || p[3] == 255, "at {x}, {y}: {p:?}");
        // The lines go through from one piece to the next.
        let row = &pixels[y * w as usize * 4..];
        assert!(!inside || row[20 * 4..][..4] == *p, "at {x}, {y}: {p:?}");
    }
}

#[test]
fn soft_masks_and_groups() {
    let group =
        "/Type/XObject/Subtype/Form/BBox[0 0 100 100]/Group<</S/Transparency/CS/DeviceGray>>";
    let objects = [
        // Half of it light, and the other way round.
        "<</SMask<</S/Luminosity/G 12 0 R>>>>",
        "<</SMask<</S/Luminosity/G 12 0 R/BC[1]/TR 13 0 R>>>>",
        &stream(group, "0.5 g 0 0 50 100 re f"),
        "<</FunctionType 2/Domain[0 1]/C0[1]/C1[0]/N 1>>",
        // Two that lap, half as one; it multiplies.
        &stream(group, "1 0 0 rg 0 0 60 100 re f 0 1 0 rg 40 0 60 100 re f"),
        "<</ca 0.5>>",
        "<</BM/Multiply>>",
    ];
    let names = "/ExtGState<</mask 10 0 R/other 11 0 R/half 15 0 R/multiply 16 0 R>>
        /XObject<</two 14 0 R>>";
    let half = page("/mask gs 1 0 0 rg 0 0 100 100 re f", names, &objects);
    assert_pixels(&half, &[([25, 50], [255, 0, 0, 128]), ([75, 50], NONE)]);
    let other = page("/other gs 1 0 0 rg 0 0 100 100 re f", names, &objects);
    assert_pixels(&other, &[([25, 50], [255, 0, 0, 128]), ([75, 50], NONE)]);
    let two = page("q /half gs /two Do Q", names, &objects);
    let want = [
        ([20, 50], [255, 0, 0, 128]),
        ([50, 50], [0, 255, 0, 128]),
        ([80, 50], [0, 255, 0, 128]),
    ];
    assert_pixels(&two, &want);
    let dark = "1 0 0 rg 0 0 100 50 re f q 0 0 50 100 re W n /multiply gs /two Do Q";
    let want = [
        ([20, 75], RED),
        ([45, 75], [0, 0, 0, 255]),
        ([45, 25], GREEN),
        ([80, 75], RED),
    ];
    assert_pixels(&page(dark, names, &objects), &want);
}

#[test]
fn pictures_of_every_kind() {
    let kind = "/Type/XObject/Subtype/Image/Width 2/Height 2";
    let hex = "/Filter/ASCIIHexDecode";
    let objects = [
        // Red, green, blue, white; with a mask of its own, twice as fine.
        &stream(
            &format!(
                "{kind}/BitsPerComponent 2/ColorSpace[/Indexed/DeviceRGB 3<ff000000ff000000ffffffff>]{hex}/SMask 11 0 R"
            ),
            "10B0>",
        ),
        &stream(
            &format!(
                "/Subtype/Image/Width 4/Height 4/BitsPerComponent 8/ColorSpace/DeviceGray{hex}"
            ),
            "FFFFFFFF FFFFFFFF FFFFFFFF FFFFFF00>",
        ),
        // A stencil: what is 0 is painted.
        &stream(
            &format!("{kind}/ImageMask true/BitsPerComponent 1{hex}"),
            "4080>",
        ),
        // Colours that are clear.
        &stream(
            &format!("{kind}/BitsPerComponent 8/ColorSpace/DeviceGray/Mask[0 10]{hex}"),
            "00 FF 80 05>",
        ),
        // One that nobody reads here.
        &stream(
            &format!("{kind}/BitsPerComponent 8/ColorSpace/DeviceGray/Filter/JBIG2Decode"),
            "?",
        ),
    ];
    let objects: Vec<&str> = objects.iter().map(|o| o.as_str()).collect();
    let page = page(
        "q 40 0 0 40 0 60 cm /index Do Q 0 0 1 rg q 40 0 0 40 50 60 cm /stencil Do Q
         q 40 0 0 40 0 10 cm /clear Do Q q 40 0 0 40 50 10 cm /none Do Q
         q 20 0 0 20 50 10 cm BI /W 1 /H 1 /BPC 8 /CS /RGB /F /AHx ID 00FF00> EI Q",
        "/XObject<</index 10 0 R/stencil 12 0 R/clear 13 0 R/none 14 0 R>>",
        &objects,
    );
    let want = [
        ([10, 10], RED),
        ([30, 10], GREEN),
        ([10, 30], BLUE),
        ([25, 25], [255; 4]),
        ([37, 37], NONE),
        ([60, 10], BLUE),
        ([80, 10], NONE),
        ([60, 30], NONE),
        ([80, 30], BLUE),
        ([10, 60], NONE),
        ([30, 60], [255; 4]),
        ([10, 80], [128, 128, 128, 255]),
        ([30, 80], NONE),
        ([60, 80], GREEN),
    ];
    assert_pixels(&page, &want);
    let lacks: Vec<_> = page.lacks.into_iter().collect();
    assert_eq!(lacks, [Lack::Picture("JBIG2".into())]);
}

/// Meshes of triangles and of patches, a gradient that ends where it ends, one that is
/// slanted.
#[test]
fn shadings() {
    let mesh = "/ColorSpace/DeviceRGB/BitsPerCoordinate 8/BitsPerComponent 8/BitsPerFlag 8
        /Decode[0 255 0 255 0 1 0 1 0 1]/Filter/ASCIIHexDecode";
    // A square with straight sides: along each, points a third of it apart.
    let patch = "00 0A32 0A3C 0A46 0A50 143C 1E3C 2850 2846 283C 2832 1E32 1432
        FF0000 FF0000 0000FF 0000FF>";
    let patch = patch.replace("143C 1E3C", "1450 1E50");
    let function = "/Function<</FunctionType 2/Domain[0 1]/C0[1 0 0]/C1[0 0 1]/N 1>>";
    let objects = [
        stream(
            &format!("/ShadingType 4{mesh}"),
            "00 3C32 00FF00 00 5A32 00FF00 00 3C50 00FF00>",
        ),
        stream(&format!("/ShadingType 6{mesh}"), &patch),
        format!("<</ShadingType 2/ColorSpace/DeviceRGB/Coords[20 0 40 0]{function}>>"),
        format!(
            "<</ShadingType 2/ColorSpace/DeviceRGB/Coords[0 0 1 0]/Extend[true true]{function}>>"
        ),
    ];
    let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
    let page = page(
        "/tri sh /patch sh q 0 0 50 20 re W n /short sh Q
         q 60 0 40 40 re W n 40 0 40 40 60 0 cm /slant sh Q",
        "/Shading<</tri 10 0 R/patch 11 0 R/short 12 0 R/slant 13 0 R>>",
        &objects,
    );
    let half = [123, 0, 132, 255];
    let want = [
        ([65, 40], GREEN),
        ([85, 25], NONE),
        ([25, 35], half),
        ([25, 25], half),
        ([10, 90], NONE),
        ([45, 90], NONE),
        ([30, 90], [124, 0, 131, 255]),
        // The lines of one colour run up to the right: along the lower edge it goes from
        // one end to the other, along the left one back beyond the first.
        ([79, 99], [134, 0, 121, 255]),
        ([62, 62], RED),
        ([98, 98], [19, 0, 236, 255]),
        ([98, 81], [128, 0, 127, 255]),
    ];
    assert_pixels(&page, &want);
}

#[test]
fn every_file_of_a_folder() {
    let Some(folder) = std::env::var_os("BAE_PAGES") else {
        return;
    };
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ai" || e == "pdf"))
        .collect();
    files.sort();
    for file in files {
        let started = std::time::Instant::now();
        let page = match draw_page(&file) {
            Ok(page) => page,
            Err(e) => {
                println!("{}: {e}", file.display());
                continue;
            }
        };
        println!(
            "{}: {:?}, {} items, {} KB, {:.1?}, lacks {:?}",
            file.file_name().unwrap().display(),
            page.size,
            page.scene.items.len(),
            page.scene.bytes() / 1000,
            started.elapsed(),
            page.lacks
        );
        for (scale, end) in [(1.0, "bae"), (2.0, "bae2")] {
            let Some((size, pixels)) = pixels(&page, scale) else {
                return;
            };
            let to = format!("{}.{end}.png", file.display());
            let mut out = png::Encoder::new(std::fs::File::create(to).unwrap(), size[0], size[1]);
            out.set_color(png::ColorType::Rgba);
            let mut out = out.write_header().unwrap();
            out.write_image_data(&pixels).unwrap();
        }
    }
}
