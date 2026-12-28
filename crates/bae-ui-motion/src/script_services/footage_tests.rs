//! `FootageItem`, its sources and proxies, and `replaceSource` in scripts,
//! against what AE 26.2.1 says to the same scripts.

use super::test_app::{App, check};
use serde_json::json;
use std::path::Path;

/// A picture `width` × 2 of one pixel value, with alpha or without.
fn picture(file: &Path, width: u32, pixel: &[u8]) {
    let mut encoder = png::Encoder::new(std::fs::File::create(file).unwrap(), width, 2);
    encoder.set_color(if pixel.len() == 4 {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    let mut writer = encoder.write_header().unwrap();
    let data = pixel.repeat(width as usize * 2);
    writer.write_image_data(&data).unwrap();
}

/// An app with a comp, and pictures in a folder: `alpha.png` (8 × 2),
/// `plain.png` (6 × 2), `f_0003.png` to `f_0007.png` (4 × 2).
fn app(dir: &Path) -> (App, String) {
    picture(&dir.join("alpha.png"), 8, &[100, 50, 0, 128]);
    picture(&dir.join("plain.png"), 6, &[1, 2, 3]);
    for n in 3..8 {
        picture(&dir.join(format!("f_000{n}.png")), 4, &[n, n, n]);
    }
    let app = App::new(r#"app.project.items.addComp("Main", 100, 100, 1, 10, 24); 0"#);
    let base = dir.to_string_lossy().replace('\\', "/");
    let names = format!(
        r#"var c; for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name === "Main") c = app.project.item(i);
           function f(name) {{ return new File("{base}/" + name); }}
           function imp(name, sequence) {{ var o = new ImportOptions(f(name)); o.sequence = !!sequence; return app.project.importFile(o); }}
           function item(name) {{ for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name === name) return app.project.item(i); }}
           function of(i) {{ var s = i.mainSource; return s instanceof SolidSource ? "solid" : s instanceof FileSource ? "file" : s instanceof PlaceholderSource ? "placeholder" : "?"; }}
           "#
    );
    (app, names)
}

/// The colors of a Swatch Exchange file, as AE 26.2.1 gives them.
#[test]
fn swatch_files_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, names) = app(dir.path());
    let mut file = b"ASEF".to_vec();
    for n in [1u16, 0, 0, 4] {
        file.extend(n.to_be_bytes());
    }
    let mut block = |kind: u16, name: &str, model: &[u8], values: &[f32]| {
        let units: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut body = (units.len() as u16).to_be_bytes().to_vec();
        body.extend(units.iter().flat_map(|u| u.to_be_bytes()));
        body.extend(model);
        body.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        file.extend(kind.to_be_bytes());
        file.extend((body.len() as u32).to_be_bytes());
        file.extend(body);
    };
    block(0xc001, "Set", b"", &[]);
    block(1, "红", b"RGB ", &[1.0, 0.25, 0.0]);
    block(1, "Ink", b"CMYK", &[0.5, 0.125, 0.0, 1.0]);
    block(1, "Lab", b"LAB ", &[0.5, 20.0, -30.0]);
    std::fs::write(dir.path().join("t.ase"), file).unwrap();
    let got = app.run(&format!(
        r#"{names} var s = app.parseSwatchFile(f("t.ase"));
           [s.majorVersion, s.minorVersion, s.values, app.parseSwatchFile(f("plain.png")) === undefined, no(function () {{ app.parseSwatchFile("x"); }})]"#
    ));
    check(
        &got,
        &json!([
            1,
            0,
            [
                {"name": "红", "type": "RGB", "r": 1, "g": 0.25, "b": 0},
                {"name": "Ink", "type": "CMYK", "c": 0.5, "m": 0.125, "y": 0, "k": 1},
                {"name": "Lab", "type": "LAB", "L": 0.5, "a": 20, "b": -30}
            ],
            true,
            "Unable to call “parseSwatchFile” because of parameter 1. x is not a file or folder object."
        ]),
    );
}

/// A part of a numbered sequence (AE 26.2.1): its name, length and first file.
#[test]
fn a_part_of_a_sequence_is_imported() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, names) = app(dir.path());
    let got = app.run(&format!(
        r#"{names} var o = new ImportOptions(f("f_0003.png")); o.sequence = true;
           var start = [o.rangeStart, o.rangeEnd]; o.rangeStart = 4; o.rangeEnd = 6;
           var part = app.project.importFile(o), all = imp("f_0005.png", true);
           function say(i) {{ return [i.name, Math.round(i.duration * i.frameRate), i.file.name]; }}
           o.rangeEnd = 2;
           [start, say(part), say(all), no(function () {{ app.project.importFile(o); }}), no(function () {{ o.rangeStart = -1; }})]"#
    ));
    check(
        &got,
        &json!([
            [0, 0],
            ["f_{0004-0006}.png", 3, "f_0004.png"],
            ["f_[0003-0007].png", 5, "f_0003.png"],
            "The range end can not be less than the range start.",
            "Sequence range start can not be negative."
        ]),
    );
    // Read again with files before and after them.
    for n in [1, 2, 8] {
        picture(&dir.path().join(format!("f_000{n}.png")), 4, &[n, n, n]);
    }
    let got = app.run(&format!(
        r#"{names} var part = item("f_{{0004-0006}}.png"), all = item("f_[0003-0007].png"); part.mainSource.reload(); all.mainSource.reload();
           function say(i) {{ return [i.name, Math.round(i.duration * i.frameRate), i.file.name]; }} [say(part), say(all)]"#
    ));
    check(
        &got,
        &json!([
            ["f_{0004-0006}.png", 3, "f_0004.png"],
            ["f_[0001-0008].png", 8, "f_0001.png"]
        ]),
    );
}

/// A Photoshop file comes in as a composition of its layers, in a folder of
/// their own: the layers as large as the file, or cropped (AE 26.2.1).
#[test]
fn photoshop_files_come_in_as_compositions() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, names) = app(dir.path());
    let art = include_bytes!("../../../bae-interop-psd/tests/fixtures/art.psd");
    std::fs::write(dir.path().join("art.psd"), art).unwrap();
    let got = app.run(&format!(
        r#"{names} var o = new ImportOptions(f("art.psd")), plain = new ImportOptions(f("plain.png"));
           var can = [o.importAs, o.canImportAs(ImportAsType.COMP), o.canImportAs(ImportAsType.COMP_CROPPED_LAYERS), o.canImportAs(ImportAsType.PROJECT), plain.canImportAs(ImportAsType.COMP)];
           function as(type) {{ o.importAs = type; var i = app.project.importFile(o); return [i.typeName === c.typeName, i.name, i.numLayers, i.width, i.layer(1).name, i.layer(1).source.width]; }}
           var flat = app.project.importFile(new ImportOptions(f("art.psd"))), other = imp("plain.png");
           other.replace(f("art.psd"));
           [can, as(ImportAsType.COMP), as(ImportAsType.COMP_CROPPED_LAYERS), [flat.name, flat.width, other.name, other.width], no(function () {{ o.importAs = ImportAsType.PROJECT; }}).replace(o.file.fsName, "FILE"), no(function () {{ o.importAs = 5; }})]"#
    ));
    check(
        &got,
        &json!([
            [3813, true, true, false, false],
            [true, "art", 2, 8, "Title", 8],
            [true, "art 2", 2, 8, "Title", 2],
            ["art.psd", 8, "art.psd", 8],
            "ImportAs type “PROJECT” is not available for “FILE”.",
            "Unable to set “importAs”. The enum is of the incorrect type."
        ]),
    );
}

#[test]
fn footage_has_its_file_and_source() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, names) = app(dir.path());
    let got = app.run(&format!(
        r#"{names} var a = imp("alpha.png"), p = imp("plain.png"), q = imp("f_0003.png", true);
           var s = c.layers.addSolid([1, 0, 0], "S", 50, 40, 1).source, h = app.project.importPlaceholder("P", 64, 48, 25, 3);
           function all(i) {{ var m = i.mainSource; return [of(i), i.file ? i.file.name : null, i.width, m.isStill, m.hasAlpha, i.hasVideo, i.hasAudio, i.footageMissing]; }}
           [all(a), all(p), all(q), all(s), all(h), h.duration, h.frameRate, a.mainSource.file.name, a.mainSource.missingFootagePath,
            no(function () {{ app.project.importPlaceholder("P", 0, 48, 25, 3); }})]"#
    ));
    check(
        &got,
        &json!([
            ["file", "alpha.png", 8, true, true, true, false, false],
            ["file", "plain.png", 6, true, false, true, false, false],
            ["file", "f_0003.png", 4, false, false, true, false, false],
            ["solid", null, 50, true, false, true, false, false],
            ["placeholder", null, 64, false, false, true, false, true],
            3,
            25,
            "alpha.png",
            "",
            "Unable to call “importPlaceholder” because of parameter 2. Value 0 out of range 4 to 30000."
        ]),
    );
    // Its interpretation: footage without alpha stays as it is; Guess reads
    // the pixels.
    let got = app.run(&format!(
        r#"{names} var a = item("alpha.png").mainSource, p = item("plain.png").mainSource, q = item("f_[0003-0007].png") || item("f_[####].png"), r = [];
           a.alphaMode = AlphaMode.PREMULTIPLIED; p.alphaMode = AlphaMode.PREMULTIPLIED; a.invertAlpha = true; p.invertAlpha = true;
           r.push(a.alphaMode, p.alphaMode, a.invertAlpha, p.invertAlpha); a.guessAlphaMode(); r.push(a.alphaMode === AlphaMode.PREMULTIPLIED);
           r.push(no(function () {{ a.conformFrameRate = 12; }}), no(function () {{ item("alpha.png").width = 5; }}), no(function () {{ item("alpha.png").pixelAspect = 0; }}));
           item("alpha.png").pixelAspect = 2; r.push(item("alpha.png").pixelAspect);
           var s = c.layer("S").source; s.width = 77; s.height = 66; s.pixelAspect = 2; s.mainSource.color = [0, 0, 1];
           r.push([s.width, s.height, s.pixelAspect, s.mainSource.color]); r"#
    ));
    let guessed = got[4].clone();
    check(
        &got,
        &json!([
            5414,
            5412,
            true,
            false,
            guessed,
            "Unable to change conformFrameRate, because the footage source is a still image.",
            "Unable to change “width” of item “alpha.png”, because the item is neither a composition nor a solid.",
            "Unable to set “pixelAspect”. Value 0 out of range 0.01 to 100.",
            2,
            [77, 66, 2, [0, 0, 1]]
        ]),
    );
    // A file that is gone.
    std::fs::remove_file(dir.path().join("plain.png")).unwrap();
    let got = app.run(&format!(
        r#"{names} var p = item("plain.png"); [p.footageMissing, p.mainSource.missingFootagePath.split(/[\\/]/).pop(), p.file.name]"#
    ));
    check(&got, &json!([true, "plain.png", "plain.png"]));
}

#[test]
fn footage_is_replaced_and_stays_the_same_item() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, names) = app(dir.path());
    let got = app.run(&format!(
        r#"{names} var a = imp("alpha.png"), l = c.layers.add(a), n = c.layers.add(a), id = a.id, r = []; n.name = "Named"; a.label = 7; a.comment = "cc"; l.position.setValue([10, 20]);
           function now() {{ return [of(a), a.name, a.width, a.duration, l.name, n.name, l.width, l.anchorPoint.value[0], l.position.value[0], a.id === id, a.label, a.comment]; }}
           a.replace(f("plain.png")); r.push(now());
           a.replaceWithSequence(f("f_0003.png"), false); r.push(now().slice(2, 4));
           a.replaceWithPlaceholder("PP", 100, 50, 25, 2); r.push(now());
           a.replaceWithSolid([0, 1, 0], "SS", 80, 60, 1); r.push(now(), a.mainSource.color);
           a = item("SS"); r.push(a === l.source, no(function () {{ a.replace(f("nosuch.png")); }}).indexOf("The path is invalid") > 0, no(function () {{ a.replace("x"); }}),
               no(function () {{ a.replaceWithSolid([0, 1, 0], "x", 0, 60, 1); }}));
           r"#
    ));
    check(
        &got,
        &json!([
            [
                "file",
                "plain.png",
                6,
                0,
                "plain.png",
                "Named",
                6,
                3,
                10,
                true,
                7,
                "cc"
            ],
            [4, 5.0 / 30.0],
            [
                "placeholder",
                "PP",
                100,
                2,
                "PP",
                "Named",
                100,
                50,
                10,
                true,
                7,
                "cc"
            ],
            [
                "solid", "SS", 80, 0, "SS", "Named", 80, 40, 10, true, 7, "cc"
            ],
            [0, 1, 0],
            true,
            true,
            "Unable to call “replace” because of parameter 1. x is not a file or folder object.",
            "Unable to call “replaceWithSolid” because of parameter 3. Value 0 out of range 1 to 30000."
        ]),
    );
    // A layer's source: it ends with a shorter one, and where it did before with the longer one
    // again (AE 26.2.1; so it does when the comp itself is made shorter and longer).
    let got = app.run(&format!(
        r#"{names} var d = app.project.items.addComp("Short", 99, 88, 1, 1, 24), e = app.project.items.addComp("Long", 60, 88, 1, 3, 24), l = c.layers.add(e), r = [];
           function now() {{ return [l.source.name, l.name, l.width, l.startTime, l.inPoint, l.outPoint]; }}
           l.startTime = 1; l.outPoint = 3; l.replaceSource(d, false); r.push(now()); l.replaceSource(e, true); r.push(now());
           r.push(no(function () {{ l.replaceSource(d); }}), no(function () {{ l.replaceSource(null, false); }}),
               no(function () {{ c.layers.addText("x").replaceSource(d, false); }}), no(function () {{ l.replaceSource(c, false); }}) !== "taken");
           r"#
    ));
    check(
        &got,
        &json!([
            ["Short", "Short", 99, 1, 1, 2],
            ["Long", "Long", 60, 1, 1, 3],
            "Unable to call “replaceSource” because 2 parameters are required.",
            "Unable to call “replaceSource” because of parameter 1. null is not of the correct type.",
            "The layer has no source.",
            true
        ]),
    );
}

#[test]
fn proxies_and_import_options() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, names) = app(dir.path());
    let got = app.run(&format!(
        r#"{names} var a = imp("alpha.png"), r = [];
           function now(i) {{ var s = i.proxySource; return [i.useProxy, s ? [s instanceof FileSource, s.file.name, s.isStill] : null, i.width, i.name]; }}
           r.push(now(a), no(function () {{ a.useProxy = true; }}));
           a.setProxy(f("plain.png")); r.push(now(a)); a.useProxy = false; r.push(now(a)); a.useProxy = true;
           a.setProxyWithSequence(f("f_0003.png"), false); r.push(now(a)); a.setProxyToNone(); r.push(now(a)); a.setProxyToNone();
           c.setProxy(f("plain.png")); r.push(now(c)); c.setProxyToNone(); r.push(now(c)); r"#
    ));
    check(
        &got,
        &json!([
            [false, null, 8, "alpha.png"],
            "Unable to set the item to use a proxy, because it has no proxy.",
            [true, [true, "plain.png", true], 8, "alpha.png"],
            [false, [true, "plain.png", true], 8, "alpha.png"],
            [true, [true, "f_0003.png", false], 8, "alpha.png"],
            [false, null, 8, "alpha.png"],
            [true, [true, "plain.png", true], 100, "Main"],
            [false, null, 100, "Main"]
        ]),
    );
    let got = app.run(&format!(
        r#"{names} var o = new ImportOptions(f("plain.png")), r = [o.importAs, o.canImportAs(ImportAsType.FOOTAGE), o.canImportAs(ImportAsType.COMP)];
           function n(s) {{ var v = o.isFileNameNumbered(s); return [v.isNumbered, v.num]; }}
           r.push(n("a_12.png"), n("frame5.png"), n("/x/a_0012.png"), n("a.png"), n("a_12_b.png"));
           o = new ImportOptions(f("f_0003.png")); o.sequence = true; o.forceAlphabetical = true; r.push(app.project.importFile(o).duration * 30); r"#
    ));
    check(
        &got,
        &json!([
            3813,
            true,
            false,
            [true, 12],
            [true, 5],
            [true, 12],
            [false, 0],
            [true, 12],
            7
        ]),
    );
}
