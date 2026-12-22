//! The disk image's window as Finder shows it: a background picture, BAE.app at
//! the left, a link to Applications at the right and nothing else.
//!
//! Finder keeps a folder's view in its `.DS_Store`. It is written here, byte by
//! byte, instead of having Finder arrange the window through AppleScript: that
//! asks for permission to control Finder and needs a desktop session, which a
//! build machine does not have.
//!
//! Finder finds the picture through an alias record and a bookmark, both naming
//! the volume and the path on it; neither needs the mounted volume to be made.

use std::path::Path;

use anyhow::{Context as _, Result};

/// The background picture: 1x and 2x in one TIFF, drawn by `background.swift`
/// next to it.
pub const BACKGROUND: &str = "assets/dmg/background.tiff";
/// Where it goes in the image; the dot hides the folder in Finder.
const FOLDER: &str = ".background";
const PICTURE: &str = "background.tiff";

/// The window's content, in points. The picture is higher: where the title bar
/// is lower (28 pt before macOS 26) the window shows a little more of it.
const CONTENT: [u32; 2] = [660, 420];
/// Height of the title bar, which the window's bounds include (macOS 26).
const TITLE_BAR: u32 = 32;
/// Where the window opens on the screen.
const ORIGIN: [u32; 2] = [240, 160];
const ICON_SIZE: f64 = 128.0;
/// The icons' centers in the content (`background.swift` draws the arrow
/// between them).
const APP_AT: [u32; 2] = [180, 168];
const APPLICATIONS_AT: [u32; 2] = [480, 168];

/// Adds the window's picture and layout to `stage`, the folder the image of
/// the volume `volume` is made from, which holds `app` ("BAE.app") and the
/// link `applications`.
pub fn add_layout(
    root: &Path,
    stage: &Path,
    volume: &str,
    app: &str,
    applications: &str,
) -> Result<()> {
    let folder = stage.join(FOLDER);
    std::fs::create_dir_all(&folder)
        .with_context(|| format!("failed to create {}", folder.display()))?;
    std::fs::copy(root.join(BACKGROUND), folder.join(PICTURE))
        .with_context(|| format!("failed to copy {BACKGROUND}"))?;
    let store = layout(volume, app, applications);
    let path = stage.join(".DS_Store");
    std::fs::write(&path, store).with_context(|| format!("failed to write {}", path.display()))
}

/// The `.DS_Store` of the volume's root.
fn layout(volume: &str, app: &str, applications: &str) -> Vec<u8> {
    let [x, y] = ORIGIN;
    let [width, height] = [CONTENT[0], CONTENT[1] + TITLE_BAR];
    let window = plist(&[
        ("ContainerShowSidebar", Plist::Bool(false)),
        ("PreviewPaneVisibility", Plist::Bool(false)),
        ("ShowPathbar", Plist::Bool(false)),
        ("ShowSidebar", Plist::Bool(false)),
        ("ShowStatusBar", Plist::Bool(false)),
        ("ShowTabView", Plist::Bool(false)),
        ("ShowToolbar", Plist::Bool(false)),
        ("SidebarWidth", Plist::Int(180)),
        (
            "WindowBounds",
            Plist::Text(format!("{{{{{x}, {y}}}, {{{width}, {height}}}}}")),
        ),
    ]);
    let icons = plist(&[
        ("arrangeBy", Plist::Text("none".into())),
        ("backgroundColorBlue", Plist::Real(1.0)),
        ("backgroundColorGreen", Plist::Real(1.0)),
        ("backgroundColorRed", Plist::Real(1.0)),
        ("backgroundImageAlias", Plist::Data(alias(volume))),
        // 0 the default, 1 a color, 2 a picture.
        ("backgroundType", Plist::Int(2)),
        ("gridOffsetX", Plist::Real(0.0)),
        ("gridOffsetY", Plist::Real(0.0)),
        ("gridSpacing", Plist::Real(100.0)),
        ("iconSize", Plist::Real(ICON_SIZE)),
        ("labelOnBottom", Plist::Bool(true)),
        ("showIconPreview", Plist::Bool(false)),
        ("showItemInfo", Plist::Bool(false)),
        ("textSize", Plist::Real(13.0)),
        ("viewOptionsVersion", Plist::Int(1)),
    ]);
    let place = |[x, y]: [u32; 2]| {
        let mut blob = Vec::with_capacity(16);
        for v in [x, y, 0xffff_ffff, 0xffff_0000] {
            blob.extend_from_slice(&v.to_be_bytes());
        }
        blob
    };
    let mut records = vec![
        Record::blob(".", b"bwsp", window),
        Record::blob(".", b"icvp", icons),
        Record::blob(".", b"pBBk", bookmark(volume)),
        Record::new(".", b"vSrn", b"long", 1_u32.to_be_bytes().to_vec()),
        Record::new(".", b"vstl", b"type", b"icnv".to_vec()),
        Record::blob(app, b"Iloc", place(APP_AT)),
        Record::blob(applications, b"Iloc", place(APPLICATIONS_AT)),
    ];
    ds_store(&mut records)
}

// ---------------------------------------------------------------------------
// .DS_Store: one leaf of a B-tree in a buddy-allocated file
// ---------------------------------------------------------------------------

/// A property of a file in the folder ("." is the folder itself).
struct Record {
    file: String,
    property: [u8; 4],
    kind: [u8; 4],
    /// The value as stored after the kind.
    value: Vec<u8>,
}

impl Record {
    fn new(file: &str, property: &[u8; 4], kind: &[u8; 4], value: Vec<u8>) -> Self {
        Self {
            file: file.to_owned(),
            property: *property,
            kind: *kind,
            value,
        }
    }

    fn blob(file: &str, property: &[u8; 4], data: Vec<u8>) -> Self {
        let mut value = be32(data.len());
        value.extend_from_slice(&data);
        Self::new(file, property, b"blob", value)
    }
}

fn be32(n: usize) -> Vec<u8> {
    u32::try_from(n)
        .expect("fits 32 bits")
        .to_be_bytes()
        .to_vec()
}

/// Offsets in the file count from here, after its first four bytes.
const BASE: usize = 4;
/// Blocks, as (offset, log2 of the size): the allocator's own tables, the
/// tree's header and its only node.
const TABLES: (usize, u32) = (0x800, 11);
const TREE: (usize, u32) = (0x20, 5);
const NODE: (usize, u32) = (0x2000, 13);
/// The log2 of the space the allocator hands out.
const SPACE: u32 = 31;

/// The file for `records`, which must fit one node of 8 KiB.
fn ds_store(records: &mut [Record]) -> Vec<u8> {
    // The tree's order: by file name without case, then by property.
    records.sort_by(|a, b| {
        let name = |r: &Record| r.file.to_lowercase();
        name(a)
            .cmp(&name(b))
            .then_with(|| a.property.cmp(&b.property))
    });

    // A leaf: no right child, the number of records, the records.
    let mut node = be32(0);
    node.extend(be32(records.len()));
    for r in records.iter() {
        let name: Vec<u16> = r.file.encode_utf16().collect();
        node.extend(be32(name.len()));
        node.extend(name.iter().flat_map(|u| u.to_be_bytes()));
        node.extend_from_slice(&r.property);
        node.extend_from_slice(&r.kind);
        node.extend_from_slice(&r.value);
    }
    assert!(node.len() <= 1 << NODE.1, "the layout fits one node");

    // The tree: its root node's block, its levels above the leaves, its
    // records, its nodes and the size of a page.
    let tree: Vec<u8> = [2, 0, records.len(), 1, 0x1000]
        .into_iter()
        .flat_map(be32)
        .collect();

    // The allocator's tables: the blocks' addresses (a multiple of 256 of
    // them), the named blocks and the free ones of every size.
    let blocks = [TABLES, TREE, NODE];
    let mut tables = be32(blocks.len());
    tables.extend(be32(0));
    for (offset, log2) in blocks {
        tables.extend(be32(offset | log2 as usize));
    }
    tables.resize(8 + 256 * 4, 0);
    tables.extend(be32(1));
    tables.push(4);
    tables.extend_from_slice(b"DSDB");
    tables.extend(be32(1));
    for free in free_blocks(&blocks) {
        tables.extend(be32(free.len()));
        tables.extend(free.into_iter().flat_map(be32));
    }
    assert!(tables.len() <= 1 << TABLES.1, "the tables fit their block");

    let mut out = vec![0; BASE + NODE.0 + (1 << NODE.1)];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &1_u32.to_be_bytes());
    put(BASE, b"Bud1");
    // Where the tables are, their size, and where they are once more.
    put(BASE + 4, &be32(TABLES.0));
    put(BASE + 8, &be32(1 << TABLES.1));
    put(BASE + 12, &be32(TABLES.0));
    put(BASE + TREE.0, &tree);
    put(BASE + TABLES.0, &tables);
    put(BASE + NODE.0, &node);
    out
}

/// The free blocks of every size (index: log2) around the file's header, which
/// is 32 bytes at 0, and `used`.
fn free_blocks(used: &[(usize, u32)]) -> Vec<Vec<usize>> {
    let mut free = vec![Vec::new(); 32];
    let mut taken = vec![(0, 5)];
    taken.extend_from_slice(used);
    // Halve the space until a block is all used or all free.
    let mut open = vec![(0_usize, SPACE)];
    while let Some((at, log2)) = open.pop() {
        let end = at + (1 << log2);
        let mut inside = taken
            .iter()
            .filter(|(o, l)| *o < end && o + (1 << l) > at)
            .peekable();
        if inside.peek().is_none() {
            free[log2 as usize].push(at);
        } else if !inside.any(|(o, l)| *o == at && *l == log2) {
            let half = log2 - 1;
            open.push((at + (1 << half), half));
            open.push((at, half));
        }
    }
    free.iter_mut().for_each(|list| list.sort_unstable());
    free
}

// ---------------------------------------------------------------------------
// The picture's place: an alias record and a bookmark
// ---------------------------------------------------------------------------

/// A version 2 alias record for the picture on `volume`. The catalog numbers
/// and dates are left out: Finder then goes by the names.
fn alias(volume: &str) -> Vec<u8> {
    let mut out = vec![0; 150];
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    let pascal = |text: &str| {
        let mut p = vec![u8::try_from(text.len()).expect("a short name")];
        p.extend_from_slice(text.as_bytes());
        p
    };
    put(6, &2_u16.to_be_bytes()); // version
    put(8, &0_u16.to_be_bytes()); // a file, not a folder
    put(10, &pascal(volume));
    put(42, b"H+"); // the volume's file system
    put(44, &5_u16.to_be_bytes()); // an ejectable disk
    put(50, &pascal(PICTURE));
    put(130, &u16::MAX.to_be_bytes()); // levels up: not a relative alias
    put(132, &u16::MAX.to_be_bytes()); // levels down

    // Then tagged strings, each padded to an even length.
    let mut tag = |kind: i16, data: &[u8]| {
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&u16::try_from(data.len()).expect("short").to_be_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
    };
    let unicode = |text: &str| {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut out = u16::try_from(units.len())
            .expect("short")
            .to_be_bytes()
            .to_vec();
        out.extend(units.iter().flat_map(|u| u.to_be_bytes()));
        out
    };
    tag(0, FOLDER.as_bytes());
    tag(2, format!("{volume}:{FOLDER}:{PICTURE}").as_bytes());
    tag(14, &unicode(PICTURE));
    tag(15, &unicode(volume));
    tag(18, format!("/{FOLDER}/{PICTURE}").as_bytes());
    tag(19, format!("/Volumes/{volume}").as_bytes());
    tag(-1, &[]);

    let size = u16::try_from(out.len()).expect("a short record");
    out[4..6].copy_from_slice(&size.to_be_bytes());
    out
}

/// A bookmark for the picture on `volume` (what `NSURL` bookmarks are): a table
/// of values, here the path, the volume's path, URL and name.
fn bookmark(volume: &str) -> Vec<u8> {
    const STRING: u32 = 0x0101;
    const DATA: u32 = 0x0201;
    const INT: u32 = 0x0303;
    const ARRAY: u32 = 0x0601;
    const URL: u32 = 0x0901;
    let mut body = vec![0; 4]; // the table's offset, set last
    let mut add = |kind: u32, data: &[u8]| {
        let at = u32::try_from(body.len()).expect("a short bookmark");
        body.extend_from_slice(&u32::try_from(data.len()).expect("short").to_le_bytes());
        body.extend_from_slice(&kind.to_le_bytes());
        body.extend_from_slice(data);
        body.resize(body.len().next_multiple_of(4), 0);
        at
    };
    let path: Vec<u8> = ["Volumes", volume, FOLDER, PICTURE]
        .map(|part| add(STRING, part.as_bytes()))
        .iter()
        .flat_map(|at| at.to_le_bytes())
        .collect();
    let mount = format!("/Volumes/{volume}");
    let mut entries = [
        (0x1004_u32, add(ARRAY, &path)),
        (
            0x1010,
            add(
                DATA,
                &[
                    1, 0, 0, 0, 0, 0, 0, 0, 0x0f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                ],
            ),
        ),
        (0x2002, add(STRING, mount.as_bytes())),
        (0x2005, add(URL, format!("file://{mount}/").as_bytes())),
        (0x2010, add(STRING, volume.as_bytes())),
        (0xc001, add(INT, &2_u32.to_le_bytes())), // the folder in the path
        (0xd010, add(INT, &0x200_u32.to_le_bytes())), // how it was made
    ];
    entries.sort_unstable_by_key(|e| e.0);

    let table = u32::try_from(body.len()).expect("short");
    body[..4].copy_from_slice(&table.to_le_bytes());
    let size = u32::try_from(12 * entries.len() + 12).expect("short");
    for v in [size, 0xffff_fffe, 1, 0, entries.len() as u32] {
        body.extend_from_slice(&v.to_le_bytes());
    }
    for (key, at) in entries {
        for v in [key, at, 0] {
            body.extend_from_slice(&v.to_le_bytes());
        }
    }

    let mut out = b"book".to_vec();
    for v in [body.len() as u32 + 48, 0x1004_0000, 48] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.resize(48, 0);
    out.extend_from_slice(&body);
    out
}

// ---------------------------------------------------------------------------
// Binary property lists
// ---------------------------------------------------------------------------

/// A value of the flat dictionaries Finder keeps.
enum Plist {
    Bool(bool),
    Int(u32),
    Real(f64),
    Text(String),
    Data(Vec<u8>),
}

/// A binary property list of one dictionary; `entries` sorted by key.
fn plist(entries: &[(&str, Plist)]) -> Vec<u8> {
    let count = entries.len();
    let mut out = b"bplist00".to_vec();
    let mut offsets = Vec::new();
    // A type's marker with its length, which moves behind it from 15 on.
    let marker = |out: &mut Vec<u8>, kind: u8, n: usize| {
        if n < 15 {
            out.push(kind | n as u8);
        } else {
            out.extend_from_slice(&[kind | 0x0f, 0x11]);
            out.extend_from_slice(&u16::try_from(n).expect("short").to_be_bytes());
        }
    };
    // Object 0: the dictionary, its keys the objects 1 to n, then the values.
    offsets.push(out.len());
    marker(&mut out, 0xd0, count);
    for i in 1..=2 * count {
        out.push(u8::try_from(i).expect("few entries"));
    }
    for (key, _) in entries {
        offsets.push(out.len());
        marker(&mut out, 0x50, key.len());
        out.extend_from_slice(key.as_bytes());
    }
    for (_, value) in entries {
        offsets.push(out.len());
        match value {
            Plist::Bool(on) => out.push(if *on { 0x09 } else { 0x08 }),
            Plist::Int(v) => {
                out.push(0x12);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Plist::Real(v) => {
                out.push(0x23);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Plist::Text(text) => {
                marker(&mut out, 0x50, text.len());
                out.extend_from_slice(text.as_bytes());
            }
            Plist::Data(data) => {
                marker(&mut out, 0x40, data.len());
                out.extend_from_slice(data);
            }
        }
    }
    let table = out.len() as u64;
    for at in &offsets {
        out.extend_from_slice(&u16::try_from(*at).expect("short").to_be_bytes());
    }
    // Trailer: the sizes of an offset and of a reference, the objects, the
    // root and where the offsets are.
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 2, 1]);
    for v in [offsets.len() as u64, 0, table] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(b: &[u8], at: usize) -> usize {
        u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize
    }

    /// Reads the records back the way Finder does: header, tables, the block
    /// named DSDB, its root node.
    fn read(store: &[u8]) -> Vec<(String, String, Vec<u8>)> {
        assert_eq!(&store[..8], b"\0\0\0\x01Bud1");
        let tables = BASE + u32_at(store, 8);
        assert_eq!(u32_at(store, 8), u32_at(store, 16));
        let block = |i: usize| {
            let address = u32_at(store, tables + 8 + 4 * i);
            BASE + (address & !0x1f)
        };
        let names = tables + 8 + 256 * 4;
        assert_eq!(u32_at(store, names), 1);
        assert_eq!(&store[names + 4..names + 9], b"\x04DSDB");
        let tree = block(u32_at(store, names + 9));
        let node = block(u32_at(store, tree));
        assert_eq!(u32_at(store, node), 0, "a leaf");
        let mut at = node + 8;
        let mut out = Vec::new();
        for _ in 0..u32_at(store, node + 4) {
            let units = u32_at(store, at);
            at += 4;
            let name: Vec<u16> = store[at..at + 2 * units]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            at += 2 * units;
            let property = String::from_utf8(store[at..at + 4].to_vec()).unwrap();
            let kind = &store[at + 4..at + 8];
            at += 8;
            let size = if kind == b"blob" {
                at += 4;
                u32_at(store, at - 4)
            } else {
                4
            };
            let name = String::from_utf16(&name).unwrap();
            out.push((name, property, store[at..at + size].to_vec()));
            at += size;
        }
        assert_eq!(out.len(), u32_at(store, tree + 8));
        out
    }

    #[test]
    fn the_layout_reads_back() {
        let store = layout("BAE", "BAE.app", "Applications");
        let records = read(&store);
        let keys: Vec<String> = records.iter().map(|r| format!("{} {}", r.0, r.1)).collect();
        assert_eq!(
            keys,
            [
                ". bwsp",
                ". icvp",
                ". pBBk",
                ". vSrn",
                ". vstl",
                "Applications Iloc",
                "BAE.app Iloc"
            ]
        );
        assert_eq!(u32_at(&records[5].2, 0), 480);
        assert_eq!(u32_at(&records[6].2, 0), 180);
        assert_eq!(u32_at(&records[5].2, 4), u32_at(&records[6].2, 4));
        let window = &records[0].2;
        let bounds = b"{{240, 160}, {660, 452}}";
        assert!(window.windows(bounds.len()).any(|w| w == bounds));
    }

    /// Every byte of the space is in exactly one block, used or free.
    #[test]
    fn the_blocks_cover_the_space_once() {
        let used = [TABLES, TREE, NODE];
        let mut all: Vec<(usize, usize)> = used.iter().map(|(o, l)| (*o, 1 << l)).collect();
        all.push((0, 32));
        for (log2, list) in free_blocks(&used).into_iter().enumerate() {
            all.extend(list.into_iter().map(|at| (at, 1 << log2)));
        }
        all.sort_unstable();
        let mut end = 0;
        for (at, size) in all {
            assert_eq!(at, end);
            end = at + size;
        }
        assert_eq!(end, 1 << SPACE);
    }

    #[test]
    fn records_name_the_picture_on_the_volume() {
        let alias = alias("BAE");
        assert_eq!(
            alias.len(),
            usize::from(u16::from_be_bytes([alias[4], alias[5]]))
        );
        let has = |data: &[u8], text: &[u8]| data.windows(text.len()).any(|w| w == text);
        assert!(has(&alias, b"/.background/background.tiff"));
        assert!(has(&alias, b"/Volumes/BAE"));
        assert!(has(&bookmark("BAE"), b"background.tiff"));
    }

    /// The picture is committed, has both sizes and covers the window.
    #[test]
    fn the_background_covers_the_window_at_both_scales() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let tiff = std::fs::read(root.join(BACKGROUND)).unwrap();
        let sizes = tiff_sizes(&tiff);
        assert_eq!(sizes.len(), 2, "{sizes:?}");
        let [w, h] = sizes[0];
        assert_eq!(w, CONTENT[0]);
        assert!(h >= CONTENT[1] + 20, "{h}");
        assert_eq!(sizes[1], [2 * w, 2 * h]);
    }

    /// Width and height of each picture in a TIFF.
    fn tiff_sizes(b: &[u8]) -> Vec<[u32; 2]> {
        let little = &b[..2] == b"II";
        let num = |at: usize, n: usize| {
            let bytes = &b[at..at + n];
            let fold = |v: u32, x: &u8| (v << 8) | u32::from(*x);
            if little {
                bytes.iter().rev().fold(0, fold)
            } else {
                bytes.iter().fold(0, fold)
            }
        };
        let mut out = Vec::new();
        let mut at = num(4, 4) as usize;
        while at != 0 {
            let count = num(at, 2) as usize;
            let tag = |id: u32| {
                (0..count)
                    .map(|i| at + 2 + 12 * i)
                    .find(|e| num(*e, 2) == id)
                    .map_or(0, |e| num(e + 8, if num(e + 2, 2) == 3 { 2 } else { 4 }))
            };
            out.push([tag(256), tag(257)]);
            at = num(at + 2 + 12 * count, 4) as usize;
        }
        out
    }
}
