use super::*;

fn script(src: &str) -> Vec<Stmt> {
    let mut script = parse(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    std::mem::take(&mut script.body)
}

fn expr(src: &str) -> Expr {
    match script(src).remove(0).kind {
        StmtKind::Expr(e) => e,
        other => panic!("{other:?}"),
    }
}

fn name(n: &str) -> Box<Expr> {
    Box::new(Expr::Name(n.into()))
}

fn num(n: f64) -> Box<Expr> {
    Box::new(Expr::Lit(Lit::Number(n)))
}

#[test]
fn precedence_and_associativity() {
    assert_eq!(
        expr("a + b * c - d"),
        Expr::Binary(
            BinaryOp::Sub,
            Box::new(Expr::Binary(
                BinaryOp::Add,
                name("a"),
                Box::new(Expr::Binary(BinaryOp::Mul, name("b"), name("c")))
            )),
            name("d")
        )
    );
    assert_eq!(
        expr("a = b = 1"),
        Expr::Assign {
            op: None,
            target: name("a"),
            value: Box::new(Expr::Assign {
                op: None,
                target: name("b"),
                value: num(1.0)
            })
        }
    );
    assert_eq!(
        expr("x || y && z"),
        Expr::Logical(
            LogicalOp::Or,
            name("x"),
            Box::new(Expr::Logical(LogicalOp::And, name("y"), name("z")))
        )
    );
}

#[test]
fn new_member_and_call_chains() {
    assert_eq!(
        expr("new a.b(c).d"),
        Expr::Member(
            Box::new(Expr::New(
                Box::new(Expr::Member(name("a"), "b".into())),
                vec![Expr::Name("c".into())]
            )),
            "d".into()
        )
    );
    assert_eq!(expr("new Foo"), Expr::New(name("Foo"), vec![]));
    // Reserved words as property names.
    assert_eq!(
        expr("o.default.class"),
        Expr::Member(
            Box::new(Expr::Member(name("o"), "default".into())),
            "class".into()
        )
    );
}

#[test]
fn automatic_semicolons() {
    let body = script("a = 1\nb = 2\nreturn\nx");
    assert_eq!(body.len(), 4);
    assert_eq!(body[2].kind, StmtKind::Return(None));
    // `a\n++b` is `a; ++b`.
    let body = script("a\n++b");
    assert_eq!(body.len(), 2);
    assert!(matches!(
        &body[1].kind,
        StmtKind::Expr(Expr::Update { prefix: true, .. })
    ));
    assert!(parse("a b").is_err());
    assert_eq!(script("if (a) b; else c").len(), 1);
    assert_eq!(script("do x++; while (x < 3) y()").len(), 2);
}

#[test]
fn regular_expressions_versus_division() {
    assert_eq!(
        expr("a / b / c"),
        Expr::Binary(
            BinaryOp::Div,
            Box::new(Expr::Binary(BinaryOp::Div, name("a"), name("b"))),
            name("c")
        )
    );
    assert_eq!(
        expr("x = /a[/]b\\//gi"),
        Expr::Assign {
            op: None,
            target: name("x"),
            value: Box::new(Expr::RegExp {
                pattern: js_str("a[/]b\\/"),
                flags: "gi".into()
            })
        }
    );
    assert_eq!(
        expr("s.replace(/=+/, '')"),
        Expr::Call(
            Box::new(Expr::Member(name("s"), "replace".into())),
            vec![
                Expr::RegExp {
                    pattern: js_str("=+"),
                    flags: String::new()
                },
                Expr::Lit(Lit::String(js_str("")))
            ]
        )
    );
}

#[test]
fn extendscript_additions() {
    let body = script("for each (var v in o) f(v);");
    assert!(matches!(
        &body[0].kind,
        StmtKind::ForIn { each: true, target: ForInTarget::Var(n, None), .. } if &**n == "v"
    ));
    let body = script(
        "try { a() } catch (e if e instanceof TypeError) { b() } catch (e) { c() } finally { d() }",
    );
    let StmtKind::Try {
        catches, finally, ..
    } = &body[0].kind
    else {
        panic!()
    };
    assert_eq!(catches.len(), 2);
    assert!(catches[0].filter.is_some() && catches[1].filter.is_none());
    assert!(finally.is_some());
    assert!(matches!(
        &script("const K = 1, L;")[0].kind,
        StmtKind::Var { constant: true, decls } if decls.len() == 2
    ));
    // Function declarations inside blocks.
    let body = script("if (x) { function f() { return 1 } }");
    let StmtKind::If { then, .. } = &body[0].kind else {
        panic!()
    };
    assert!(matches!(&then.kind, StmtKind::Block(b) if matches!(b[0].kind, StmtKind::Function(_))));
}

#[test]
fn statements_and_labels() {
    let body = script(
        "outer: for (var i = 0, n = a.length; i < n; i++) {\n  switch (a[i]) { case 1: continue outer; default: break outer; }\n}\nwith (o) x = y;\nfor (k in o) {}\nwhile (false);\ndebugger;",
    );
    assert!(matches!(&body[0].kind, StmtKind::Labeled { label, .. } if &**label == "outer"));
    assert!(matches!(&body[1].kind, StmtKind::With { .. }));
    assert!(matches!(
        &body[2].kind,
        StmtKind::ForIn {
            each: false,
            target: ForInTarget::Expr(_),
            ..
        }
    ));
    assert_eq!(body[1].line, 4);
    assert_eq!(body[4].kind, StmtKind::Debugger);
}

#[test]
fn literals() {
    assert_eq!(
        expr("[1,,2,]"),
        Expr::Array(vec![
            Some(Expr::Lit(Lit::Number(1.0))),
            None,
            Some(Expr::Lit(Lit::Number(2.0)))
        ])
    );
    assert_eq!(
        expr("({a: 1, 'b c': 2, 3: 4, 1.5: 5, if: 6})"),
        Expr::Object(vec![
            (js_str("a"), Expr::Lit(Lit::Number(1.0))),
            (js_str("b c"), Expr::Lit(Lit::Number(2.0))),
            (js_str("3"), Expr::Lit(Lit::Number(4.0))),
            (js_str("1.5"), Expr::Lit(Lit::Number(5.0))),
            (js_str("if"), Expr::Lit(Lit::Number(6.0))),
        ])
    );
    assert_eq!(
        expr("'\\uD800'"),
        Expr::Lit(Lit::String(vec![0xD800u16].into()))
    );
}

#[test]
fn errors_name_their_line() {
    let e = parse("var a = 1;\nvar b = ;\n").unwrap_err();
    assert_eq!(e.line, 2);
    assert_eq!(parse("function (").unwrap_err().line, 1);
    assert_eq!(parse("x = {\n a: 1\n").unwrap_err().line, 3);
    let deep = "(".repeat(5000) + &")".repeat(5000);
    assert!(parse(&deep).is_err());
}

#[test]
fn directives_stay_with_the_script() {
    let s = parse("#target aftereffects\n#include \"lib.jsx\"\nalert(1);").unwrap();
    assert_eq!(s.directives.len(), 2);
    assert_eq!(s.directives[1].argument, "lib.jsx");
    assert_eq!(s.body[0].line, 3);
}

/// Every compatibility script of bae-script parses.
#[test]
fn compat_scripts_parse() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-script/tests/compat");
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "jsx") {
            let src = std::fs::read_to_string(&path).unwrap();
            parse(&src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            n += 1;
        }
    }
    assert!(n >= 10, "{n} scripts");
}
