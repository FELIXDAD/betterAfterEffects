//! Writes animation presets (`.ffx`; [`super::ffx`] says how one is laid out):
//! parts of a layer as the `.aep` writer has them ([`super::write::alone`]),
//! after a preset's header and the list of their places.

use super::ffx::END;
use super::write::{self, Chunks, EffectDefs};
use super::{Chunk, Fields, format_error, parse_chunks};
use crate::{Error, Interchange};

/// A part of a layer to save in a preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FfxPart {
    /// AE's matchNames from the layer down, each with which item of its group
    /// it is (0 the first) where the group can have several.
    pub path: Vec<(String, Option<usize>)>,
    /// Its name as the user sees it.
    pub name: String,
}

/// AE 26.2.1's header of a preset.
const HEAD: [u32; 4] = [3, 0x61, 5, 0];

/// The preset (`.ffx`) of `parts` of the layer `layer` of comp `comp` (their
/// paths in `doc`). A part the layer has nothing of in an AE project is an
/// error: nobody should find a preset without what was put in it.
pub fn write_ffx(
    doc: &Interchange,
    (comp, layer): (&str, &str),
    parts: &[FfxPart],
    defs: &dyn EffectDefs,
) -> Result<Vec<u8>, Error> {
    let alone = write::alone(doc, comp, layer, defs)?;
    let chunks = parse_chunks(&alone.chunks, 0)?;
    let ldta = chunks.iter().find(|c| c.is(b"ldta"));
    let ldta = Fields(ldta.map_or(&[], |c| c.data));
    let root = chunks.iter().find(|c| c.is_list(b"tdgp"));
    let root = root.ok_or_else(|| format_error("a layer without properties"))?;

    let mut besc = Chunks::default();
    besc.leaf(b"beso", &origin(&alone, &ldta));
    let mut bodies = Chunks::default();
    for part in parts {
        let found = find(root, &part.path).ok_or_else(|| {
            let path: Vec<_> = part.path.iter().map(|(name, _)| name.as_str()).collect();
            format_error(format!("no {} on the layer", path.join(" > ")))
        })?;
        besc.list(b"tdsp", place(&part.path));
        let mut name = Chunks::default();
        name.text(&part.name);
        besc.leaf(b"tdsn", &name.0);
        for chunk in found {
            match chunk.list {
                Some(ty) => bodies.list(&ty, Chunks(chunk.data.to_vec())),
                None => bodies.leaf(&chunk.id, chunk.data),
            }
        }
    }
    besc.list(b"tdsp", place(&[(END.to_owned(), None)]));
    besc.0.extend(bodies.0);

    let mut file = Chunks::default();
    file.leaf(b"head", &HEAD.map(u32::to_be_bytes).concat());
    file.list(b"besc", besc);
    let size = u32::try_from(file.0.len() + 4).map_err(|_| format_error("a preset over 4 GiB"))?;
    let mut out = b"RIFX".to_vec();
    out.extend(size.to_be_bytes());
    out.extend(b"FaFX");
    out.extend(file.0);
    Ok(out)
}

/// `beso`: what the layer was and how large, for what is a part of its size.
fn origin(alone: &write::Alone, ldta: &Fields<'_>) -> [u8; 56] {
    let mut beso = [0; 56];
    let mut put = |at: usize, bytes: &[u8]| beso[at..at + bytes.len()].copy_from_slice(bytes);
    let pair = |(w, h): (u16, u16)| [w.to_be_bytes(), h.to_be_bytes()].concat();
    put(0, &1u32.to_be_bytes());
    put(4, &1u32.to_be_bytes());
    put(12, &alone.base.to_be_bytes());
    put(16, &alone.rate.to_be_bytes());
    // 0 one with a source, 1 a light, 2 a camera, 3 text, 4 shapes.
    let kind = ldta.u8(131).unwrap_or(0);
    put(23, &[if kind > 4 { 0 } else { kind }]);
    let source = if matches!(kind, 1 | 2) {
        alone.size
    } else {
        alone.source
    };
    put(24, &pair(source));
    put(28, &pair(alone.size));
    put(32, &alone.aspects[0].to_be_bytes());
    put(40, &alone.aspects[1].to_be_bytes());
    // 3D, Per-character 3D; a light's type.
    put(49, &[u8::from(ldta.bit(38, 2)), u8::from(ldta.bit(37, 3))]);
    let light = [ldta.u8(139).unwrap_or(0), 0, 0, 0];
    put(52, if kind == 1 { &light } else { &[0xff; 4] });
    beso
}

/// Where a part goes (`tdsp`).
fn place(path: &[(String, Option<usize>)]) -> Chunks {
    let mut out = Chunks::default();
    out.leaf(b"tdot", &[0xff; 4]);
    out.leaf(b"tdpl", &(path.len() as u32).to_be_bytes());
    for (name, item) in path {
        let mut step = Chunks::default();
        let index = item.map_or(u32::MAX, |i| i as u32);
        step.leaf(b"tdix", &index.to_be_bytes());
        let mut label = [0; 40];
        let end = name.len().min(39);
        label[..end].copy_from_slice(&name.as_bytes()[..end]);
        step.leaf(b"tdmn", &label);
        out.list(b"tdsi", step);
    }
    out
}

/// The chunks of the part at `path` in `group`: its own, a mask's settings
/// (`mkif`) before it and what follows a text's data (`btgu`).
fn find<'c, 'a>(
    group: &'c Chunk<'a>,
    path: &[(String, Option<usize>)],
) -> Option<Vec<&'c Chunk<'a>>> {
    let ((name, item), rest) = path.split_first()?;
    let mut count = 0;
    let mut current = None;
    for (at, c) in group.children.iter().enumerate() {
        if c.is(b"tdmn") {
            current = Some(at);
            continue;
        }
        if c.list.is_none() || c.is_list(b"OvG2") {
            continue;
        }
        let Some(from) = current.take() else {
            continue;
        };
        let label = group.children[from].data;
        let here = Fields(label).cstr(0, label.len()) == *name;
        let is_it = here && item.is_none_or(|i| i == count);
        count += 1;
        if !is_it {
            continue;
        }
        if !rest.is_empty() {
            return find(c, rest);
        }
        let after = group.children.get(at + 1).filter(|c| c.is_list(b"btgu"));
        let own = group.children[from + 1..=at].iter();
        return Some(own.chain(after).collect());
    }
    None
}
