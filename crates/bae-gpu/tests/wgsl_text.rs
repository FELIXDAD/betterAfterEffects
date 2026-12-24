//! Every WGSL file the app embeds parses to the same naga module without its
//! comments, indentation, blank lines and blanks (`bae_gpu::wgsl!`); files that are
//! only parts of a shader keep the same tokens in the same order.

use bae_gpu::wgsl_text::minify_text;
use std::path::{Path, PathBuf};

fn wgsl_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            wgsl_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "wgsl") {
            out.push(path);
        }
    }
}

/// `src` in words, numbers and runs of operators, with comments dropped character by
/// character (not line by line like the minifier): the WGSL lexer sees the same tokens in
/// two texts that have the same ones.
fn tokens(src: &str) -> Vec<&str> {
    let mut code = Vec::new();
    let mut rest = src;
    while let Some(at) = rest.find("//") {
        code.extend(rest[..at].split_whitespace());
        rest = rest[at..].find('\n').map_or("", |end| &rest[at + end..]);
    }
    code.extend(rest.split_whitespace());
    let kind = |c: char| match c {
        _ if c.is_alphanumeric() || c == '_' || c == '.' => 1,
        _ if "<>!=+-*/%&|^~".contains(c) => 2,
        _ => 0,
    };
    let runs = code.into_iter().flat_map(|part| {
        let chars: Vec<_> = part.char_indices().collect();
        let new =
            |i: usize| i == 0 || kind(chars[i].1) == 0 || kind(chars[i].1) != kind(chars[i - 1].1);
        let mut at: Vec<_> = (0..chars.len())
            .filter(|&i| new(i))
            .map(|i| chars[i].0)
            .collect();
        at.push(part.len());
        at.windows(2).map(|w| &part[w[0]..w[1]]).collect::<Vec<_>>()
    });
    runs.collect()
}

/// `Debug` of a naga module without source positions (`Span { start, end }`),
/// the only thing minifying may change.
fn without_spans(module: &naga::Module) -> String {
    let text = format!("{module:?}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("Span { start: ") {
        out.push_str(&rest[..at]);
        out.push_str("Span");
        rest = &rest[at..];
        rest = &rest[rest.find('}').unwrap() + 1..];
    }
    out.push_str(rest);
    out
}

#[test]
fn minified_wgsl_is_the_same_shader() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["crates", "vendor/vello_shaders/shader"] {
        wgsl_files(&root.join(dir), &mut files);
    }
    assert!(files.len() > 150, "{} WGSL files", files.len());
    let (mut modules, mut parts) = (0, 0);
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        let min = minify_text(&src);
        let name = path.strip_prefix(&root).unwrap().display();
        assert_eq!(tokens(&src), tokens(&min), "{name}");
        assert!(!min.contains("//") && min.len() <= src.len(), "{name}");
        match naga::front::wgsl::parse_str(&src) {
            Ok(module) => {
                let minified = naga::front::wgsl::parse_str(&min)
                    .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&min)));
                assert!(without_spans(&module) == without_spans(&minified), "{name}");
                modules += 1;
            }
            // A part of a shader (needs the files it is concatenated with).
            Err(_) => {
                assert!(naga::front::wgsl::parse_str(&min).is_err(), "{name}");
                parts += 1;
            }
        }
    }
    eprintln!("{modules} complete modules, {parts} parts");
    assert!(modules > 20, "{modules} complete modules");
}
