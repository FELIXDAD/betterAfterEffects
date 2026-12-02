//! JSXBIN written by a small encoder below, decoded and run.

use super::*;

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

fn run(js: &str) -> String {
    let rt = rquickjs::Runtime::new().unwrap();
    let ctx = rquickjs::Context::full(&rt).unwrap();
    ctx.with(|ctx| {
        let mut opts = rquickjs::context::EvalOptions::default();
        opts.strict = false;
        ctx.eval_with_options::<rquickjs::Value<'_>, _>(js, opts)
            .map(|v| {
                v.as_string()
                    .and_then(|s| s.to_string().ok())
                    .or_else(|| v.as_number().map(number))
                    .unwrap_or_else(|| format!("{v:?}"))
            })
            .unwrap_or_else(|_| {
                let e = ctx.catch();
                format!("error: {e:?}")
            })
    })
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
    };
    assert_eq!(r.number().unwrap(), 0x2000_0000);
}

#[test]
fn a_script_decodes_to_javascript_that_runs() {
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
    // var x = add(2, 3) * 4; x += 1; var o = {k: "v"}; o.k = o.k + "\u{e9}"; x + o.k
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
    let js = decode(&script).unwrap();
    assert_eq!(run(&js), "21v\u{e9}", "{js}");
    // Statements stay on their source lines.
    assert_eq!(js.lines().count(), 7, "{js}");
    assert!(js.lines().nth(2).unwrap().contains("add(2, 3) * 4"), "{js}");
}

#[test]
fn precedence_is_kept() {
    let mut e = Enc::default();
    // (1 + 2) * 3, 10 - (4 - 3), -(-5), (5).toString(), new (f())(), [1, , ]
    let sum = {
        let one = e.value(n(1.0));
        e.binary_lit("+", one, n(2.0))
    };
    let product = e.binary_lit("*", sum, n(3.0));
    let diff = {
        let four = e.value(n(4.0));
        let inner = e.binary_lit("-", four, n(3.0));
        let ten = e.value(n(10.0));
        e.binary("-", ten, inner)
    };
    let neg = {
        let five = e.value(n(-5.0));
        format!("h{}{five}", e.id("-"))
    };
    let to_string = {
        let five = e.value(n(5.0));
        let m = e.member(five, "toString");
        e.call(m, vec![], false)
    };
    let array = {
        let one = e.value(n(1.0));
        let items = format!("RC{one}nf");
        format!("A{items}")
    };
    let length = e.member(array, "length");
    let parts = [product, diff, neg, to_string, length];
    let joined = parts
        .into_iter()
        .reduce(|a, b| {
            let comma = e.value(s(","));
            let a = e.binary("+", a, comma);
            e.binary("+", a, b)
        })
        .unwrap();
    let st = e.expr(0, joined);
    let script = e.script(&[], vec![], vec![st]);
    let js = decode(&script).unwrap();
    assert_eq!(run(&js), "9,9,5,5,2", "{js}");
}

#[test]
fn eval_of_embedded_jsxbin_runs_its_javascript() {
    let mut e = Enc::default();
    let v = e.value(s("ok"));
    let st = e.assign("answer", v, true);
    let st = e.expr(0, st);
    let script = e.script(&["answer"], vec![], vec![st]);
    // Split over lines the way such files are written.
    let (a, b) = script.split_at(20);
    let source = format!("var before = 1;\neval(\"{a}\\\n{b}\");\nanswer");
    let expanded = expand_embedded(&source).unwrap();
    assert!(!expanded.contains("@JSXBIN@"));
    assert_eq!(run(&expanded), "ok");
    assert_eq!(expand_embedded("eval('1 + 1')"), None);
}

#[test]
fn damaged_data_is_an_error_not_a_panic() {
    for bad in [
        "@JSXBIN@ES@2.0@",
        "@JSXBIN@ES@2.0@M",
        "@JSXBIN@ES@2.0@MyBbyBn",
        "@JSXBIN@ES@2.0@MyBbyBnAC~",
        "@JSXBIN@ES@9.0@MyB",
        "@JSXBIN@ES@2.0@V9",
    ] {
        assert!(decode(bad).is_err(), "{bad}");
    }
    // `!!!…x` nested far deeper than any script: refused, not a stack overflow.
    let mut e = Enc::default();
    let mut expr = e.name("x");
    for _ in 0..3000 {
        expr = format!("h{}{expr}", e.id("!"));
    }
    let st = e.expr(0, expr);
    let deep = e.script(&[], vec![], vec![st]);
    assert_eq!(
        decode(&deep).unwrap_err(),
        "the JSXBIN script is nested too deeply"
    );
}

/// Decodes every `.jsxbin` in `BAE_JSXBIN_CORPUS` (a local folder, nothing
/// from it is in the repository) and checks the JavaScript parses.
#[test]
fn local_corpus_parses() {
    let Ok(dir) = std::env::var("BAE_JSXBIN_CORPUS") else {
        return;
    };
    let show = std::env::var_os("BAE_JSXBIN_SHOW").is_some();
    let rt = rquickjs::Runtime::new().unwrap();
    let ctx = rquickjs::Context::full(&rt).unwrap();
    let mut failed = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("jsxbin"))
        {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        match decode(&source) {
            Ok(js) => {
                if show {
                    eprintln!("==== {name}\n{js}");
                }
                let ok = ctx.with(|ctx| {
                    let mut opts = rquickjs::context::EvalOptions::default();
                    opts.strict = false;
                    ctx.eval_with_options::<(), _>(format!("(function () {{{js}\n}})"), opts)
                        .map_err(|_| format!("{:?}", ctx.catch()))
                });
                if let Err(e) = ok {
                    // The line the parser stopped at, to see what was printed.
                    let line = e
                        .split("eval_script:")
                        .nth(1)
                        .and_then(|t| t.split(':').next()?.parse::<usize>().ok())
                        .and_then(|l| js.lines().nth(l - 1))
                        .unwrap_or_default();
                    let line: String = line.chars().take(400).collect();
                    failed.push(format!("{name}: {e}\n{line}"));
                }
            }
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
