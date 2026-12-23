//! JSXBIN written by a small encoder below, read into the syntax tree.

use super::*;
use crate::parse;

/// Writes the JSXBIN encoding the decoder reads.
#[derive(Default)]
struct Enc {
    ids: HashMap<String, u32>,
}

fn byte(b: u8) -> String {
    if b < 26 {
        char::from(b'A' + b).to_string()
    } else {
        let low = b % 32;
        let low = if low < 26 {
            b'A' + low
        } else {
            b'a' + low - 26
        };
        format!("{}{}", char::from(b'g' + b / 32), char::from(low))
    }
}

fn num(n: i64) -> String {
    let sign = if n < 0 { "y" } else { "" };
    let m = n.unsigned_abs();
    let body = if m < 256 {
        byte(m as u8)
    } else if m < 65536 {
        format!("2{}", (m as u16).to_le_bytes().map(byte).concat())
    } else {
        format!("4{}", (m as u32).to_le_bytes().map(byte).concat())
    };
    format!("{sign}{body}")
}

fn string(s: &str) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut out = num(units.len() as i64);
    for u in units {
        out.push_str(&num(i64::from(u)));
    }
    out
}

fn boolean(b: bool) -> &'static str {
    if b { "t" } else { "f" }
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::Undefined => "a".into(),
        Lit::Null => "b".into(),
        Lit::Bool(b) => format!("c{}", boolean(*b)),
        Lit::Num(n)
            if n.fract() == 0.0 && n.abs() < 4e9 && !(*n == 0.0 && n.is_sign_negative()) =>
        {
            format!("d{}", num(*n as i64))
        }
        Lit::Num(n) => format!("d8{}", n.to_le_bytes().map(byte).concat()),
        Lit::Str(units) => format!("e{}", string(&String::from_utf16_lossy(units))),
    }
}

fn s(text: &str) -> Lit {
    Lit::Str(text.encode_utf16().collect())
}

fn n(v: f64) -> Lit {
    Lit::Num(v)
}

impl Enc {
    /// A placeholder: [`Enc::finish`] defines each name where the stream
    /// first mentions it.
    fn id(&self, name: &str) -> String {
        format!("\u{1}{name}\u{2}")
    }

    fn finish(&mut self, stream: &str) -> String {
        let mut out = String::new();
        let mut rest = stream;
        while let Some(start) = rest.find('\u{1}') {
            out.push_str(&rest[..start]);
            let end = rest[start..].find('\u{2}').unwrap() + start;
            let name = &rest[start + 1..end];
            match self.ids.get(name) {
                Some(i) => out.push_str(&num(i64::from(*i))),
                None => {
                    let i = self.ids.len() as u32 + 1;
                    self.ids.insert(name.into(), i);
                    out.push_str(&format!("z{}{}", string(name), num(i64::from(i))));
                }
            }
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        out
    }

    fn line(&self, line: u32, body: Option<String>, labels: &[&str]) -> String {
        let mut out = num(i64::from(line));
        out.push_str(&body.unwrap_or_else(|| "n".into()));
        out.push_str(&num(labels.len() as i64));
        for l in labels {
            out.push_str(&self.id(l));
        }
        out
    }

    fn name(&self, name: &str) -> String {
        format!("V{}fyB", self.id(name))
    }

    fn value(&self, l: Lit) -> String {
        format!("F{}", lit(&l))
    }

    fn member(&self, object: String, name: &str) -> String {
        format!("X{}f{object}", self.id(name))
    }

    fn args(&self, items: Vec<String>) -> String {
        format!("R{}{}f", num(items.len() as i64), items.concat())
    }

    fn call(&self, callee: String, args: Vec<String>, new: bool) -> String {
        let args = self.args(args);
        format!("E{callee}{args}{}", boolean(new))
    }

    fn binary(&self, op: &str, left: String, right: String) -> String {
        format!("C{}{left}{right}nn", self.id(op))
    }

    fn binary_lit(&self, op: &str, left: String, right: Lit) -> String {
        format!("C{}{left}nn{}", self.id(op), lit(&right))
    }

    fn assign(&self, name: &str, value: String, declare: bool) -> String {
        format!("S{}yB{value}nf{}", self.id(name), boolean(declare))
    }

    fn compound(&self, name: &str, op: &str, value: Lit) -> String {
        let b = format!("C{}nnn{}", self.id(op), lit(&value));
        format!("S{}yB{b}nt{}", self.id(name), boolean(false))
    }

    fn member_assign(&self, target: String, value: String) -> String {
        format!("B{target}{value}nf")
    }

    fn expr(&self, line: u32, e: String) -> String {
        let l = self.line(line, None, &[]);
        format!("J{l}{e}")
    }

    fn block(&self, functions: Vec<String>, statements: Vec<String>) -> String {
        let l = self.line(0, None, &[]);
        format!(
            "b{l}{}{}{}{}",
            num(functions.len() as i64),
            functions.concat(),
            num(statements.len() as i64),
            statements.concat()
        )
    }

    fn function(
        &self,
        line: u32,
        name: &str,
        params: &[&str],
        locals: &[&str],
        body: String,
        wrapper: bool,
    ) -> String {
        let l = self.line(line, Some(body), &[]);
        let mut sig = num((params.len() + locals.len()) as i64);
        for (i, p) in params.iter().enumerate() {
            sig.push_str(&self.id(p));
            sig.push_str(&num(i64::from(PARAMETER) + i as i64));
        }
        for (i, p) in locals.iter().enumerate() {
            sig.push_str(&self.id(p));
            sig.push_str(&num(i as i64));
        }
        sig.push_str(&num(params.len() as i64));
        sig.push_str("AA");
        sig.push_str(&self.id(name));
        sig.push_str(&num(i64::from(wrapper)));
        format!("M{l}{sig}A")
    }

    fn script(
        &mut self,
        locals: &[&str],
        functions: Vec<String>,
        statements: Vec<String>,
    ) -> String {
        let body = self.block(functions, statements);
        let root = self.function(0, "", &[], locals, body, true);
        format!("@JSXBIN@ES@2.0@{}", self.finish(&root))
    }
}

/// The tree with every line set to 0 (JSXBIN keeps the lines of a source
/// these tests do not have) and no function text ranges (JSXBIN has no
/// text).
fn shape(body: &[crate::ast::Stmt]) -> String {
    let mut text = format!("{body:?}");
    while let Some(at) = text.find("text: Some(") {
        let end = at + text[at..].find(')').unwrap() + 1;
        text.replace_range(at..end, "text: None");
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("line: ") {
        out.push_str(&rest[..at + 6]);
        rest = rest[at + 6..].trim_start_matches(|c: char| c.is_ascii_digit());
        out.push('0');
    }
    out.push_str(rest);
    out
}

#[test]
fn bytes_numbers_and_strings_round_trip() {
    for b in [0u8, 1, 25, 26, 31, 32, 100, 255] {
        let mut r = Reader {
            s: byte(b).into_bytes(),
            pos: 0,
            zeros: 0,
            symbols: HashMap::new(),
            v1: false,
            depth: 0,
            deepest: 0,
        };
        assert_eq!(r.byte().unwrap(), b);
    }
    for v in [0i64, 7, -7, 300, -300, 70000, 0x2000_0001] {
        let mut r = Reader {
            s: num(v).into_bytes(),
            pos: 0,
            zeros: 0,
            symbols: HashMap::new(),
            v1: false,
            depth: 0,
            deepest: 0,
        };
        assert_eq!(r.number().unwrap(), v);
    }
    // A run of zeros: "0B" is three.
    let mut r = Reader {
        s: b"40BhA".to_vec(),
        pos: 0,
        zeros: 0,
        symbols: HashMap::new(),
        v1: false,
        depth: 0,
        deepest: 0,
    };
    assert_eq!(r.number().unwrap(), 0x2000_0000);
}

#[test]
fn jsxbin_and_its_source_read_into_the_same_tree() {
    let mut e = Enc::default();
    // function add(a, b) { return a + b; }
    let ret = {
        let a = e.name("a");
        let b = e.name("b");
        let sum = e.binary("+", a, b);
        let l = e.line(1, None, &[]);
        format!("Z{l}{sum}")
    };
    let body = e.block(vec![], vec![ret]);
    let add = e.function(0, "add", &["a", "b"], &[], body, false);
    let call = {
        let f = e.name("add");
        let two = e.value(n(2.0));
        let three = e.value(n(3.0));
        e.call(f, vec![two, three], false)
    };
    let product = e.binary_lit("*", call, n(4.0));
    let s1 = e.assign("x", product, true);
    let s1 = e.expr(2, s1);
    let s2 = e.compound("x", "+", n(1.0));
    let s2 = e.expr(3, s2);
    let obj = {
        let v = e.value(s("v"));
        format!("W{}B{}{v}", e.id("Object"), e.id("k"))
    };
    let s3 = e.assign("o", obj, true);
    let s3 = e.expr(4, s3);
    let s4 = {
        let o = e.name("o");
        let target = e.member(o, "k");
        let o = e.name("o");
        let read = e.member(o, "k");
        let joined = e.binary_lit("+", read, s("\u{e9}"));
        let a = e.member_assign(target, joined);
        e.expr(5, a)
    };
    let s5 = {
        let x = e.name("x");
        let o = e.name("o");
        let k = e.member(o, "k");
        let sum = e.binary("+", x, k);
        e.expr(6, sum)
    };
    let script = e.script(&["x", "o"], vec![add], vec![s1, s2, s3, s4, s5]);
    assert!(is_jsxbin(&script));
    let tree = read(&script).unwrap();
    let source = parse(
        "var x, o; function add(a, b) { return a + b } var x = add(2, 3) * 4; x += 1; \
         var o = {k: 'v'}; o.k = o.k + '\\u00e9'; x + o.k;",
    )
    .unwrap();
    assert_eq!(shape(&tree.body), shape(&source.body));
    let v21 = script.replacen("@2.0@", "@2.1@", 1);
    assert_eq!(shape(&read(&v21).unwrap().body), shape(&source.body));
    // Statements keep their source lines.
    let lines: Vec<u32> = tree.body.iter().map(|s| s.line).collect();
    assert_eq!(&lines[2..], [2, 3, 4, 5, 6]);
}

/// AE writes a constant element (`a[0]`) as a member named "0"; it reads
/// the element, as `a["0"]`.
#[test]
fn a_member_named_by_an_index_is_an_element() {
    let mut e = Enc::default();
    let a = e.name("a");
    let first = e.member(a, "0");
    let s1 = e.expr(1, first);
    let script = e.script(&["a"], vec![], vec![s1]);
    let tree = read(&script).unwrap();
    let source = parse("var a; a[\"0\"];").unwrap();
    assert_eq!(shape(&tree.body), shape(&source.body));
}

#[test]
fn damaged_data_is_an_error_not_a_panic() {
    assert!(read("@JSXBIN@ES@3.0@AAA").is_err());
    assert!(read("@JSXBIN@ES@2.0@").is_err());
    assert!(read("not jsxbin").is_err());
    for cut in [
        "@JSXBIN@ES@2.0@M",
        "@JSXBIN@ES@2.0@MyBbyBn0AB",
        "@JSXBIN@ES@2.0@zzzz",
    ] {
        assert!(read(cut).is_err(), "{cut}");
    }
    // Nesting deeper than the reader allows.
    let deep = format!("@JSXBIN@ES@2.0@{}", "h".repeat(5000));
    assert!(read(&deep).is_err());
}

/// A JSXBIN script's error reads as in AE in the dialog; its log text
/// keeps only the file, line and error number.
#[test]
fn jsxbin_errors_show_as_in_ae_and_log_without_code() {
    let mut e = Enc::default();
    // var o = {}; o.foo();
    let obj = format!("W{}A", e.id("Object"));
    let s1 = e.assign("o", obj, true);
    let s1 = e.expr(1, s1);
    let s2 = {
        let o = e.name("o");
        let f = e.member(o, "foo");
        let call = e.call(f, vec![], false);
        e.expr(2, call)
    };
    let source = e.script(&["o"], vec![], vec![s1, s2]);
    let Err(err) = crate::Engine::new().run(&source, "tool.jsxbin") else {
        panic!("the call should fail");
    };
    assert_eq!(err.message, "ReferenceError: Function o.foo is undefined");
    assert_eq!((err.line, err.number), (2, Some(24)));
    assert_eq!(err.log_text(), "tool.jsxbin: error 24 (line 2)");
}

/// Reads every `.jsxbin` in `BAE_JSXBIN_CORPUS` (a local folder; nothing
/// from it is in the repository) into the syntax tree and compiles it.
#[test]
fn local_corpus_reads() {
    let Ok(dir) = std::env::var("BAE_JSXBIN_CORPUS") else {
        return;
    };
    let mut failed = Vec::new();
    let mut read_ok = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("jsxbin"))
        {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        match read(&source) {
            Ok(tree) => {
                read_ok += 1;
                // Nodes the engine cannot run yet (E4X), named.
                let text = format!("{tree:?}");
                let unsupported: Vec<&str> = text
                    .match_indices("Unsupported(\"")
                    .map(|(at, m)| {
                        let rest = &text[at + m.len()..];
                        &rest[..rest.find('"').unwrap_or(0)]
                    })
                    .collect();
                let start = std::time::Instant::now();
                let mut atoms = crate::heap::Atoms::default();
                if let Err(e) = crate::compile::compile_script(&tree, &mut atoms) {
                    failed.push(format!(
                        "{}: line {}: {}",
                        path.display(),
                        e.line,
                        e.message
                    ));
                }
                eprintln!(
                    "{}: {} statements, unsupported {unsupported:?}, compiled in {:?}",
                    path.display(),
                    tree.body.len(),
                    start.elapsed()
                );
            }
            Err(e) => failed.push(format!("{}: {e}", path.display())),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    eprintln!("{read_ok} JSXBIN scripts read");
}
