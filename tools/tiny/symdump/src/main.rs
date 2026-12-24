//! `symdump <bae.dSYM/.../DWARF/bae>` or `symdump <bae.exe> <bae.pdb>`:
//! one line per symbol, `address<TAB>size<TAB>section<TAB>demangled name`, in hex and decimal.
//! `symdump --coff <program> <linker map>`: a Windows program linked by lld, from its map.
//! `symdump --names`: symbol names on standard input, as readable names on standard output,
//! without what changes from build to build.
//! The size of a Mach-O symbol is the distance to the next one in its section; a PDB
//! procedure records its own.

use std::collections::BTreeMap;

use object::{Object, ObjectSection, ObjectSymbol};
use pdb2::FallibleIterator;

fn name(raw: &str) -> String {
    let raw = raw.strip_prefix("__R").map_or(raw.to_owned(), |r| format!("_R{r}"));
    let raw = raw.strip_prefix("__ZN").map_or(raw.clone(), |r| format!("_ZN{r}"));
    format!("{:#}", rustc_demangle::demangle(&raw))
}

fn macho(path: &str) {
    let data = std::fs::read(path).unwrap();
    let file = object::File::parse(&*data).unwrap();
    let mut sections: Vec<(u64, u64, String)> = file
        .sections()
        .map(|s| (s.address(), s.size(), s.name().unwrap_or("?").to_owned()))
        .collect();
    sections.sort();
    let mut symbols: BTreeMap<u64, String> = BTreeMap::new();
    for s in file.symbols() {
        if let Ok(n) = s.name()
            && s.address() != 0
            && !n.is_empty()
        {
            symbols.entry(s.address()).or_insert_with(|| n.to_owned());
        }
    }
    for (start, size, section) in sections {
        if size == 0 {
            continue;
        }
        let end = start + size;
        let mut inside: Vec<(u64, &str)> = symbols
            .range(start..end)
            .map(|(a, n)| (*a, n.as_str()))
            .collect();
        if inside.first().is_none_or(|(a, _)| *a != start) {
            inside.insert(0, (start, "(no symbol)"));
        }
        for i in 0..inside.len() {
            let (a, n) = inside[i];
            let next = inside.get(i + 1).map_or(end, |(b, _)| *b);
            println!("{a:x}\t{}\t{section}\t{}", next - a, name(n));
        }
    }
}

fn pe(exe: &str, pdb: &str) {
    let data = std::fs::read(exe).unwrap();
    let file = object::File::parse(&*data).unwrap();
    let base = file.relative_address_base();
    let sections: Vec<(u64, u64, String)> = file
        .sections()
        .map(|s| (s.address() - base, s.size(), s.name().unwrap_or("?").to_owned()))
        .collect();
    let section_of = |rva: u64| sections.iter().find(|s| rva >= s.0 && rva < s.0 + s.1);
    let mut pdb = pdb2::PDB::open(std::fs::File::open(pdb).unwrap()).unwrap();
    let map = pdb.address_map().unwrap();
    // Publics first (mangled, everything the linker kept); procedures add the exact size.
    let mut symbols: BTreeMap<u64, (Option<u64>, String)> = BTreeMap::new();
    let global = pdb.global_symbols().unwrap();
    let mut it = global.iter();
    while let Some(s) = it.next().unwrap() {
        if let Ok(pdb2::SymbolData::Public(p)) = s.parse()
            && let Some(rva) = p.offset.to_rva(&map)
        {
            symbols
                .entry(u64::from(rva.0))
                .or_insert_with(|| (None, name(&p.name.to_string())));
        }
    }
    let dbi = pdb.debug_information().unwrap();
    let mut modules = dbi.modules().unwrap();
    while let Some(m) = modules.next().unwrap() {
        let Ok(Some(info)) = pdb.module_info(&m) else { continue };
        let mut it = info.symbols().unwrap();
        while let Ok(Some(s)) = it.next() {
            match s.parse() {
                Ok(pdb2::SymbolData::Procedure(p)) => {
                    if let Some(rva) = p.offset.to_rva(&map) {
                        let e = symbols
                            .entry(u64::from(rva.0))
                            .or_insert_with(|| (None, name(&p.name.to_string())));
                        e.0 = Some(u64::from(p.len));
                    }
                }
                Ok(pdb2::SymbolData::Data(d)) => {
                    if let Some(rva) = d.offset.to_rva(&map) {
                        symbols
                            .entry(u64::from(rva.0))
                            .or_insert_with(|| (None, name(&d.name.to_string())));
                    }
                }
                _ => {}
            }
        }
    }
    let list: Vec<(u64, Option<u64>, String)> =
        symbols.into_iter().map(|(a, (s, n))| (a, s, n)).collect();
    for i in 0..list.len() {
        let (a, size, n) = &list[i];
        let Some((start, len, section)) = section_of(*a) else { continue };
        let end = list.get(i + 1).map_or(start + len, |x| x.0).min(start + len);
        let size = size.unwrap_or(end - a);
        println!("{a:x}\t{size}\t{section}\t{n}");
    }
}

/// lld's `/map`: ` 0001:00000010       _RNv…    0000000140001010     file.o`.
fn coff(exe: &str, map: &str) {
    let data = std::fs::read(exe).unwrap();
    let file = object::File::parse(&*data).unwrap();
    let base = file.relative_address_base();
    let mut symbols: BTreeMap<u64, String> = BTreeMap::new();
    for line in std::fs::read_to_string(map).unwrap().lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if let [place, n, address, ..] = f[..]
            && place.len() == 13
            && address.len() == 16
            && let Ok(a) = u64::from_str_radix(address, 16)
            && a > base
        {
            symbols.entry(a - base).or_insert_with(|| n.to_owned());
        }
    }
    for s in file.sections() {
        let (start, end) = (s.address() - base, s.address() - base + s.size());
        let inside: Vec<(&u64, &String)> = symbols.range(start..end).collect();
        for (i, (a, n)) in inside.iter().enumerate() {
            let next = inside.get(i + 1).map_or(end, |x| *x.0);
            println!("{a:x}\t{}\t{}\t{}", next - **a, s.name().unwrap_or("?"), name(n));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match &args[..] {
        [one] if one == "--names" => {
            for line in std::io::stdin().lines() {
                println!("{}", name(line.unwrap().trim_end()));
            }
        }
        [flag, exe, map] if flag == "--coff" => coff(exe, map),
        [one] => macho(one),
        [exe, pdb] => pe(exe, pdb),
        _ => panic!("symdump <Mach-O with symbols> | <exe> <pdb>"),
    }
}
