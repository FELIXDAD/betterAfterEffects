//! Scripts run on the engine: ES3 semantics as AE's ExtendScript has them.

use bae_extendscript::Engine;

/// The script's completion (its `return`) as text. It is the same with objects
/// collected wherever they may be.
fn run(src: &str) -> String {
    let [value, collected] = [false, true].map(|always| {
        let mut e = Engine::new();
        e.vm.heap.always = always;
        match e.run(src, "test.jsx") {
            Ok(v) => e.display(&v),
            Err(err) => panic!("{src}\n=> {err}"),
        }
    });
    assert_eq!(value, collected, "{src}");
    value
}

fn error(src: &str) -> bae_extendscript::ScriptError {
    let mut e = Engine::new();
    match e.run(src, "test.jsx") {
        Ok(v) => panic!("{src} returned {}", e.display(&v)),
        Err(err) => err,
    }
}

#[test]
fn arithmetic_strings_and_conversions() {
    assert_eq!(run("return 1 + 2 * 3"), "7");
    assert_eq!(run("return '1' + 2"), "12");
    assert_eq!(run("return '6' / '2'"), "3");
    // AE prints at most 15 significant digits.
    assert_eq!(run("return 0.1 + 0.2"), "0.3");
    assert_eq!(
        run("return [1 / 3, 0.1 + 0.2 == 0.3, Math.PI]"),
        "0.33333333333333,false,3.14159265358979"
    );
    assert_eq!(run("return 7 % 3 + -7 % 3"), "0");
    assert_eq!(
        run("return (5 >> 1) + (-1 >>> 28) + (3 << 2) + (5 & 3) + (5 | 3) + (5 ^ 3)"),
        "43"
    );
    assert_eq!(
        run(
            "return [typeof 1, typeof 'a', typeof null, typeof undefined, typeof {}, typeof function(){}, typeof nosuch].join()"
        ),
        "number,string,object,undefined,object,function,undefined"
    );
    assert_eq!(
        run("return 1/0 + ' ' + -1/0 + ' ' + (0/0)"),
        "Infinity -Infinity NaN"
    );
    assert_eq!(
        run("return [1 == '1', null == undefined, NaN == NaN, '' == 0, 1 === 1, '1' === 1].join()"),
        "true,true,false,true,true,false"
    );
    assert_eq!(
        run("return ['b' < 'a', 2 < 10, '2' < '10', null < 1].join()"),
        "false,true,false,true"
    );
    assert_eq!(run("var x = 5; x += 2; x *= 3; x -= 1; return x"), "20");
    assert_eq!(
        run("var i = 1; var a = i++; var b = ++i; return [a, b, i].join()"),
        "1,3,3"
    );
    assert_eq!(
        run("return !!'' + ',' + !!'0' + ',' + !!{}"),
        "false,true,true"
    );
}

#[test]
fn control_flow() {
    assert_eq!(
        run(
            "var s = 0; for (var i = 0; i < 10; i++) { if (i == 5) continue; if (i == 8) break; s += i; } return s"
        ),
        "23"
    );
    assert_eq!(
        run("var n = 0; while (n < 5) n++; do { n += 10 } while (n < 30); return n"),
        "35"
    );
    assert_eq!(
        run(
            "var out = []; outer: for (var i = 0; i < 3; i++) { for (var j = 0; j < 3; j++) { if (j == 1) continue outer; if (i == 2) break outer; out.push(i + '' + j); } } return out.join()"
        ),
        "00,10"
    );
    assert_eq!(
        run(
            "function f(x) { switch (x) { case 1: return 'one'; case 'a': case 'b': return 'ab'; default: return 'other'; case 3: return 'three' } } return [f(1), f('b'), f(3), f(9)].join()"
        ),
        "one,ab,three,other"
    );
    assert_eq!(
        run(
            "var s = ''; switch (2) { case 1: s += 1; case 2: s += 2; case 3: s += 3; break; case 4: s += 4 } return s"
        ),
        "23"
    );
    assert_eq!(
        run("var a = 1, b = 0; return (a && 'x') + (b || 'y') + (a ? 'T' : 'F')"),
        "xyT"
    );
    assert_eq!(
        run("blk: { if (true) break blk; return 'no' } return 'yes'"),
        "yes"
    );
    // Conditions: NaN compares false both ways; && / || / ! decide jumps.
    assert_eq!(
        run(
            "var n = NaN, out = ''; if (!(n < 1)) out += 'a'; if (!(n >= 1)) out += 'b'; if (n != n) out += 'c'; if ('10' < '9') out += 'd'; if (1 < 2 && !(2 < 1) || x()) out += 'e'; if (0 || null || '') out += 'no'; if (!(1 && 0)) out += 'f'; return out"
        ),
        "abcdef"
    );
    assert_eq!(
        run(
            "var i = 0, s = ''; for (;;) { if (++i > 3) break; s += i } while (i < 6) { i++; if (i % 2) continue; s += i } return s + (i > 5 ? '!' : '?')"
        ),
        "1236!"
    );
    assert_eq!(
        run(
            "var c = 0; for (var k = 0; k < 3; k++) for (var j = 0; k + j < 4 && j < 9; j++) c++; return c"
        ),
        "9"
    );
}

#[test]
fn functions_closures_and_this() {
    assert_eq!(
        run("function add(a, b) { return a + b } return add(2, 3)"),
        "5"
    );
    assert_eq!(
        run(
            "function counter() { var n = 0; return function () { return ++n } } var c = counter(); c(); c(); return c()"
        ),
        "3"
    );
    assert_eq!(
        run(
            "var fs = []; for (var i = 0; i < 3; i++) fs.push(function () { return i }); return fs[0]() + fs[2]()"
        ),
        "6"
    );
    assert_eq!(
        run(
            "function outer() { var a = 1; function mid() { var b = 2; return function () { return a + b } } return mid()() } return outer()"
        ),
        "3"
    );
    assert_eq!(
        run("return hoisted(); function hoisted() { return 'up' }"),
        "up"
    );
    assert_eq!(
        run("var f = function fact(n) { return n <= 1 ? 1 : n * fact(n - 1) }; return f(5)"),
        "120"
    );
    assert_eq!(
        run(
            "function P(x) { this.x = x } P.prototype.get = function () { return this.x }; var p = new P(4); return '' + p.get() + (p instanceof P) + p.constructor.name"
        ),
        "4trueP"
    );
    assert_eq!(
        run("var o = { v: 3, f: function () { return this.v } }; return o.f() + o['f']()"),
        "6"
    );
    assert_eq!(
        run("function f() { return arguments.length + ':' + arguments[1] } return f(1, 'b', 3)"),
        "3:b"
    );
    assert_eq!(
        run("function f(a) { arguments[0] = 9; return a } return f(1)"),
        "9"
    );
    assert_eq!(
        run("function f() { return this === undefined ? 'u' : typeof this } return f()"),
        "object"
    );
    assert_eq!(
        run(
            "function sum() { var s = 0; for (var i = 0; i < arguments.length; i++) s += arguments[i]; return s } return sum.apply(null, [1, 2, 3]) + sum.call(null, 4, 5)"
        ),
        "15"
    );
    assert_eq!(
        run(
            "function f() {} f.prototype.k = 1; function C() {} C.prototype = new f(); return new C().k"
        ),
        "1"
    );
    assert_eq!(
        run("function R() { return { r: 1 } } return new R().r"),
        "1"
    );
    assert_eq!(
        run("function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) } return fib(20)"),
        "6765"
    );
}

#[test]
fn exceptions() {
    assert_eq!(
        run("try { throw 'x' } catch (e) { return 'caught ' + e }"),
        "caught x"
    );
    assert_eq!(
        run(
            "var s = ''; try { s += 'a'; nosuch(); } catch (e) { s += e.name } finally { s += 'f' } return s"
        ),
        "aReferenceErrorf"
    );
    assert_eq!(
        run(
            "function f() { try { return 'try' } finally { log = 'fin' } } var log; return f() + log"
        ),
        "tryfin"
    );
    assert_eq!(
        run(
            "var s = ''; for (var i = 0; i < 3; i++) { try { if (i == 1) continue; s += i } finally { s += 'f' } } return s"
        ),
        "0ff2f"
    );
    assert_eq!(
        run(
            "try { try { throw new TypeError('inner') } finally { x = 1 } } catch (e) { return e.message + x } var x;"
        ),
        "inner1"
    );
    assert_eq!(
        run(
            "try { throw new RangeError('r') } catch (e if e instanceof TypeError) { return 'type' } catch (e if e instanceof RangeError) { return 'range' }"
        ),
        "range"
    );
    assert_eq!(
        run(
            "function f() { throw new Error('deep') } function g() { f() } try { g() } catch (e) { return e.message + ' ' + e.line }"
        ),
        "deep 1"
    );
    assert_eq!(
        run("try { null.x } catch (e) { return e instanceof TypeError }"),
        "true"
    );
    assert_eq!(
        run("var e = new Error('m'); return e.toString() + '|' + String(new TypeError())"),
        "Error: m|TypeError"
    );
    let err = error("var a = 1;\nnosuch();");
    assert_eq!(
        (err.message.as_str(), err.line),
        ("ReferenceError: Function nosuch is undefined", 2)
    );
    let err = error("throw 5");
    assert_eq!(err.message, "Uncaught exception 5");
    // AE 26.2's messages and error numbers.
    for (src, message) in [
        (
            "var o = {}; o.foo()",
            "ReferenceError: Function o.foo is undefined #24",
        ),
        (
            "var o = {x: 5}; o.x()",
            "ReferenceError: Function o.x is undefined #24",
        ),
        (
            "var o = {p: {}}; o.p()",
            "ReferenceError: Function Object is undefined #24",
        ),
        (
            "(function () { var x = 5; x() })()",
            "ReferenceError: Function x is undefined #24",
        ),
        ("nope()", "ReferenceError: Function nope is undefined #24"),
        ("nope + 1", "ReferenceError: nope is undefined #2"),
        (
            "var o = {}; new o.foo()",
            "ReferenceError: o.foo does not have a constructor #22",
        ),
        (
            "var o = {a: {f: function () { return {} }}}; o.a.f().g()",
            "ReferenceError: Function o.a.f().g is undefined #24",
        ),
        (
            "var o = {}; o['k']()",
            "ReferenceError: Function o.k is undefined #24",
        ),
        (
            "var o = {}, i = 3; o[i]()",
            "ReferenceError: Function o[i] is undefined #24",
        ),
        (
            "this.zz()",
            "ReferenceError: Function this.zz is undefined #24",
        ),
        (
            "Math.nope(1, 2)",
            "ReferenceError: Function Math.nope is undefined #24",
        ),
        (
            "var o = {a: {}}; o.a.b.c()",
            "TypeError: undefined is not an object #21",
        ),
        ("var n = null; n.x", "TypeError: null is not an object #21"),
        (
            "Function.prototype.call.call(5)",
            "Error: Function Function.call() cannot work with this class #26",
        ),
    ] {
        assert_eq!(
            run(&format!(
                "try {{ {src} }} catch (e) {{ return e.name + ': ' + e.message + ' #' + e.number }}"
            )),
            message,
            "{src}"
        );
    }
}

/// Long chains of operators, as scripts with much text in them have, and
/// deep nesting: compiled, copied and freed on a thread with little stack.
#[test]
fn long_chains_and_deep_nesting() {
    let sum = |n: usize| format!("1{}", " + 1".repeat(n - 1));
    let run = |source: String| {
        let thread = std::thread::Builder::new().stack_size(1 << 20);
        let run = move || {
            let mut engine = Engine::new();
            let result = engine.run(&source, "long.jsx");
            result.map(|v| engine.display(&v)).map_err(|e| e.message)
        };
        thread.spawn(run).unwrap().join().unwrap()
    };
    for (source, value) in [
        (format!("return {}", sum(20_000)), "20000"),
        (
            format!("function f() {{ return {} }} return f()", sum(20_000)),
            "20000",
        ),
        (format!("return eval('{}')", sum(20_000)), "20000"),
        (
            format!("return new Function('return {}')()", sum(5000)),
            "5000",
        ),
        (
            format!("return ('a'{}).length", " + 'bc'".repeat(5000)),
            "10001",
        ),
        (format!("return 1{}", " && 1".repeat(5000)), "1"),
        (
            format!("return {}1{}", "(".repeat(400), ")".repeat(400)),
            "1",
        ),
        (
            format!("var s = 'a'; return s{}", ".toString()".repeat(5000)),
            "a",
        ),
        (format!("{}5", "if (0) 1; else ".repeat(400)), "5"),
    ] {
        assert_eq!(
            run(source.clone()).as_deref(),
            Ok(value),
            "{}",
            &source[..30]
        );
    }
    for source in [
        format!("return {}", sum(60_000)),
        format!("return {}1", "(".repeat(5000)),
    ] {
        let error = run(source).unwrap_err();
        assert!(error.contains("Syntax error"), "{error}");
    }
}

#[test]
fn objects_arrays_and_for_in() {
    assert_eq!(
        run(
            "var o = {b: 1, a: 2, 10: 3, 2: 4}; var k = []; for (var p in o) k.push(p); return k.join()"
        ),
        "b,a,10,2"
    );
    assert_eq!(
        run("var a = [1, 2, 3]; a[5] = 6; return a.length + ':' + a.join('-')"),
        "6:1-2-3---6"
    );
    assert_eq!(
        run(
            "var a = [3, 1, 2]; a.sort(); a.reverse(); return a.join() + '|' + [10, 9, 1].sort() + '|' + [10, 9, 1].sort(function (x, y) { return x - y })"
        ),
        "3,2,1|1,10,9|1,9,10"
    );
    assert_eq!(
        run(
            "var a = [1, 2, 3, 4, 5]; var r = a.splice(1, 2, 'x'); return a + '|' + r + '|' + a.slice(-2) + '|' + a.concat([7], 8)"
        ),
        "1,x,4,5|2,3|4,5|1,x,4,5,7,8"
    );
    assert_eq!(
        run(
            "var a = []; a.push(1, 2); a.unshift(0); var p = a.pop(); var s = a.shift(); return [a, p, s].join('/')"
        ),
        "1/2/0"
    );
    assert_eq!(
        run("var a = [1,2,3]; a.length = 1; return a + ':' + a.length"),
        "1:1"
    );
    assert_eq!(
        run("var o = {x: 1}; delete o.x; return ('x' in o) + ',' + o.hasOwnProperty('x')"),
        "false,false"
    );
    assert_eq!(
        run("var a = ['a', 'b']; var v = []; for each (var x in a) v.push(x); return v.join()"),
        "a,b"
    );
    assert_eq!(
        run(
            "var o = {a: 1, b: 2}; var seen = []; for (var k in o) { delete o.b; seen.push(k) } return seen.join()"
        ),
        "a"
    );
    assert_eq!(
        run("return Object.prototype.toString.call([]) + Object.prototype.toString.call(Math)"),
        "[object Array][object Math]"
    );
    assert_eq!(
        run(
            "return [typeof [].indexOf, typeof [].forEach, typeof Object.keys, typeof JSON, typeof ''.trim].join()"
        ),
        "undefined,undefined,undefined,undefined,undefined"
    );
    assert_eq!(
        run("var a = new Array(3); return a.length + String(a[0])"),
        "3undefined"
    );
    assert_eq!(
        run(
            "Array.prototype.indexOf = function (x) { for (var i = 0; i < this.length; i++) if (this[i] === x) return i; return -1 }; return [5, 6].indexOf(6)"
        ),
        "1"
    );
}

#[test]
fn strings_numbers_and_math() {
    assert_eq!(
        run("return 'abc'.charAt(1) + 'abc'.charCodeAt(0) + 'abc'.length + 'abc'[2]"),
        "b973c"
    );
    assert_eq!(
        run(
            "return 'a,b,,c'.split(',').length + '|' + 'abc'.split('') + '|' + 'aXbXc'.split('X', 2)"
        ),
        "4|a,b,c|a,b"
    );
    assert_eq!(
        run(
            "return 'Hello'.substring(1, 3) + 'Hello'.substr(-3, 2) + 'Hello'.slice(-2) + 'Hello'.indexOf('l') + 'Hello'.lastIndexOf('l')"
        ),
        "ellllo23"
    );
    assert_eq!(
        run(
            "return 'a-b'.replace('-', '[$&]') + 'x'.replace('x', function (m) { return m.toUpperCase() })"
        ),
        "a[-]bX"
    );
    assert_eq!(
        run("return 'ABC'.toLowerCase() + 'def'.toUpperCase() + String.fromCharCode(72, 105)"),
        "abcDEFHi"
    );
    assert_eq!(
        run(
            "return (255).toString(16) + (3.14159).toFixed(2) + (1234.5).toExponential(2) + (0.000123).toPrecision(2)"
        ),
        "ff3.141.23e+30.00012"
    );
    assert_eq!(
        run(
            "var r = []; try { (1).toPrecision() } catch (e) { r.push(e.name + ': ' + e.message) } return r.concat((0.5).toFixed(0), (2.5).toFixed(0), (0).toExponential(), (255.5).toString(16)).join()"
        ),
        "RangeError: undefined is out of range,0,2,0e+00,ff"
    );
    assert_eq!(
        run("return parseInt('42px') + parseFloat('3.5e1x') + Number('0x10') + Number('')"),
        "93"
    );
    assert_eq!(
        run("return isNaN('abc') + ',' + isFinite('12')"),
        "true,true"
    );
    assert_eq!(
        run(
            "return Math.max(1, 5, 3) + Math.min(2, -1) + Math.abs(-3) + Math.floor(2.7) + Math.round(-2.5) + Math.pow(2, 10)"
        ),
        "1031"
    );
    assert_eq!(run("var r = Math.random(); return r >= 0 && r < 1"), "true");
    assert_eq!(
        run(
            "return new String('x') + new Number(2) + typeof new Boolean(false) + (new Boolean(false) ? 'T' : 'F')"
        ),
        "x2objectT"
    );
}

#[test]
fn regular_expressions() {
    for (src, result) in [
        (
            "var m = /(\\d+)-(\\w+)/.exec('ab 12-cd ef'); return [m.join('|'), m.index, m.input]",
            "12-cd|12|cd,3,ab 12-cd ef",
        ),
        (
            "var re = /a(\\d)/g, s = 'a1 a2 a3', out = [], m; while ((m = re.exec(s)) != null) out.push(m[1] + '@' + re.lastIndex); return out.join() + ' ' + re.lastIndex",
            "1@2,2@5,3@8 0",
        ),
        (
            "return [/^x/i.test('Xy'), /^x/.test('Xy'), /b$/m.test('ab\\nc')]",
            "true,false,true",
        ),
        (
            "return 'a1b22c333'.match(/\\d+/g).join() + ' ' + 'a1b2'.match(/(\\d)/).index + ' ' + 'ab'.match(/x/g)",
            "1,22,333 1 null",
        ),
        (
            "return ['abc'.search(/c/), 'abc'.search('z'), 'a.c'.search('.')]",
            "2,-1,0",
        ),
        (
            "return 'John Smith'.replace(/(\\w+)\\s(\\w+)/, '$2, $1')",
            "Smith, John",
        ),
        (
            "return 'aaa'.replace(/a/g, 'b') + 'aaa'.replace('a', 'b') + 'x'.replace('x', '$&$&$$')",
            "bbbbaaxx$",
        ),
        (
            "return 'a-b'.replace(/(\\w)/g, function (m, p1, off, s) { return p1.toUpperCase() + off + s.length })",
            "A03-B23",
        ),
        (
            "return 'abc'.replace(/b/, \"$'$`\") + 'a'.replace(/(x)?a/, '[$1]') + 'ab'.replace(/(?:)/g, '-')",
            "acac[]-a-b-",
        ),
        (
            "return ['a1b2c'.split(/\\d/), 'a1b2c'.split(/(\\d)/), 'abc'.split(/(?:)/), 'a,b,c'.split(',', 2)].join('|')",
            "a,b,c|a,1,b,2,c|a,b,c|a,b",
        ),
        (
            "return [''.split(/x/).length, ''.split(/(?:)/).length, 'ab'.split().length]",
            "1,0,1",
        ),
        (
            "/(b)(c)/.exec('abcd'); return [RegExp.$1, RegExp.$2, RegExp.lastMatch, RegExp.leftContext, RegExp.rightContext, RegExp.lastParen, RegExp['$&'], RegExp.$3 === ''].join()",
            "b,c,bc,a,d,c,bc,true",
        ),
        (
            "return [/b/('abc')[0], typeof /x/, String(/a\\/b/gi), /x/g.global + '' + /x/.ignoreCase]",
            "b,function,/a\\/b/gi,truefalse",
        ),
        (
            "var a = /x/g, b = RegExp(a), c = new RegExp(a); return [a === b, a === c, new RegExp('a+', 'mg').source, RegExp('q', 'i').ignoreCase, new RegExp().test('z')]",
            "true,false,a+,true,true",
        ),
        (
            "try { new RegExp('a(') } catch (e) { return e.name }",
            "SyntaxError",
        ),
        (
            "try { new RegExp('a', 'gg') } catch (e) { return e.name }",
            "SyntaxError",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
}

#[test]
fn dates() {
    for (src, result) in [
        (
            "var d = new Date(2020, 0, 2, 3, 4, 5, 678); return [d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes(), d.getSeconds(), d.getMilliseconds(), d.getYear()]",
            "2020,0,2,4,3,4,5,678,120",
        ),
        (
            "return /^Thu Jan 02 2020 03:04:05 GMT[+-]\\d{4}$/.test(new Date(2020, 0, 2, 3, 4, 5).toString())",
            "true",
        ),
        (
            "return new Date(Date.UTC(2020, 0, 2)).toUTCString()",
            "Thursday, 02 Jan 2020 00:00:00 GMT",
        ),
        (
            "return [Date.UTC(2020, 0, 2), Date.UTC(99, 0), new Date(0).getTime(), new Date(-1).getUTCFullYear()]",
            "1577923200000,915148800000,0,1969",
        ),
        (
            "return [String(new Date(NaN)), new Date(8.64e15 + 1).getTime(), isNaN(new Date(NaN).getMonth())]",
            "Invalid Date,NaN,true",
        ),
        (
            "var d = new Date(2020, 13, 31); return [d.getFullYear(), d.getMonth(), d.getDate()]",
            "2021,2,3",
        ),
        (
            "return [new Date(99, 0).getFullYear(), typeof Date(), typeof Date.now(), new Date(1e12).valueOf()]",
            "1999,string,number,1000000000000",
        ),
        (
            "var d = new Date(2020, 0, 31); d.setMonth(1); var a = [d.getMonth(), d.getDate()]; d.setFullYear(2021, 5, 15); d.setHours(25, 61); d.setYear(95); return a.concat(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes())",
            "2,2,1995,5,16,2,1",
        ),
        (
            "var d = new Date(NaN); d.setFullYear(2000); return d.getFullYear() + ' ' + isNaN(new Date(NaN).setMonth(1))",
            "2000 true",
        ),
        (
            "var d = new Date(2020, 0, 2); return [d.getTimezoneOffset() === -(new Date(2020, 0, 2).getHours() - new Date(2020, 0, 2).getUTCHours()) * 60 || d.getTimezoneOffset() % 15 === 0]",
            "true",
        ),
        (
            "var d = new Date(2020, 0, 2); return [typeof (d + 1), d - d, d == d.toString(), d < new Date(2021, 0)]",
            "string,0,true,true",
        ),
        (
            "return [Date.parse('Jan 2, 2020') === new Date(2020, 0, 2).getTime(), Date.parse('January 2, 2020 10:20:30') === new Date(2020, 0, 2, 10, 20, 30).getTime()]",
            "true,true",
        ),
        (
            "return [Date.parse('2020/01/02') === new Date(2020, 0, 2).getTime(), Date.parse('01/02/2020') === new Date(2020, 0, 2).getTime(), Date.parse('1/2/2020 3:04 PM') === new Date(2020, 0, 2, 15, 4).getTime()]",
            "true,true,true",
        ),
        (
            "return [Date.parse('Thu, 02 Jan 2020 00:00:00 GMT'), Date.parse('Thu Jan 02 2020 03:04:05 GMT-0800'), Date.parse('Thursday, 02 Jan 2020 00:00:00 GMT')]",
            "1577923200000,1577963045000,1577923200000",
        ),
        (
            "return [isNaN(Date.parse('garbage')), isNaN(Date.parse('')), Date.parse(new Date(2020, 5, 6, 7, 8, 9).toString()) === new Date(2020, 5, 6, 7, 8, 9).getTime()]",
            "true,true,true",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
}

#[test]
fn global_functions() {
    for (src, result) in [
        (
            "return encodeURIComponent('a b/é?') + ' ' + encodeURI('a b/é?x=1#y')",
            "a%20b%2F%C3%A9%3F a%20b/%C3%A9?x=1#y",
        ),
        (
            "return decodeURIComponent('a%20b%2F%C3%A9') + ' ' + decodeURI('%2F%20')",
            "a b/é %2F ",
        ),
        (
            "try { decodeURIComponent('%') } catch (e) { return e.name }",
            "URIError",
        ),
        (
            "return escape('a b+é/€') + ' ' + unescape('%u20AC%20%E9%zz')",
            "a%20b+%E9/%u20AC € é%zz",
        ),
        (
            "return [isXMLName('a'), isXMLName('1a'), isXMLName('a:b-c.d'), isXMLName('')]",
            "true,false,true,false",
        ),
        (
            "return localize('x %1 %2 %3', 'y', 3) + ' ' + localize({en: 'E', de: 'D'}) + localize({en_US: 'U', en: 'E'})",
            "x y 3 %3 EU",
        ),
        (
            "function f(x) { this.x = x; } return new f(Math.max(1, 2,),).x",
            "2",
        ),
        (
            "return localize('$$$/Script/Panel/Title=Page %1', 2)",
            "Page 2",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
}

#[test]
fn operator_overloading() {
    let class = "function V(x) { this.x = x }
        function val(o) { return o instanceof V ? o.x : o }
        V.prototype['+'] = function (o, rev) { return 'plus(' + this.x + ',' + val(o) + ',' + rev + ')' };
        V.prototype['-'] = function (o, rev) { return arguments.length ? 'minus' : 'neg' };
        V.prototype['=='] = function (o) { return this.x == val(o) };
        V.prototype['<'] = function (o, rev) { return this.x < val(o) };
        V.prototype['<='] = function (o, rev) { return this.x <= val(o) };";
    for (src, result) in [
        ("new V(1) + new V(2)", "plus(1,2,false)"),
        ("5 + new V(1)", "plus(1,5,true)"),
        ("'s' + new V(1)", "plus(1,s,true)"),
        ("[new V(3) - 1, -new V(3)]", "minus,neg"),
        (
            "[new V(1) == new V(1), new V(1) != new V(1), new V(1) == 1]",
            "true,false,true",
        ),
        (
            "[new V(1) < new V(2), new V(1) > new V(2), new V(2) >= new V(2), new V(3) <= new V(2)]",
            "true,false,true,false",
        ),
        (
            "(function () { var v = new V(1); v += 2; return v })()",
            "plus(1,2,false)",
        ),
        ("new V(4) / 2", "NaN"),
        (
            "(function () { var o = {}; o['+'] = function () { return 'own' }; return o + 1 })()",
            "own",
        ),
    ] {
        assert_eq!(run(&format!("{class} return {src}")), result, "{src}");
    }
}

#[test]
fn mozilla_extensions() {
    for (src, result) in [
        (
            "return [({}).__proto__ === Object.prototype, [].__proto__ === Array.prototype, ({}).__proto__.__proto__ === null]",
            "true,true,true",
        ),
        (
            "var p = {k: 1}, o = {}; o.__proto__ = p; return [o.k, p.isPrototypeOf(o)]",
            "1,true",
        ),
        (
            "try { var a = {}, b = {}; a.__proto__ = b; b.__proto__ = a } catch (e) { return e.name }",
            "TypeError",
        ),
        (
            "return [({a: 1, b: 2}).__count__, [1, , 3].__count__, ({}).__count__]",
            "2,2,0",
        ),
        (
            "return [({}).__class__, [].__class__, (function () {}).__class__, new Date(0).__class__, /x/.__class__, Math.__class__]",
            "Object,Array,Function,Date,RegExp,Math",
        ),
        (
            "return [(function (a, b, c) {}).arity, Math.max.arity, ({}).arity]",
            "3,2,",
        ),
        (
            "var o = {a: 1}, log = []; o.watch('a', function (id, oldv, newv) { log.push(id + oldv + newv); return newv * 10 }); o.a = 2; o.unwatch('a'); o.a = 3; return log.join() + ' ' + o.a",
            "a12 3",
        ),
        (
            "var o = {a: 1}; o.watch('a', function (id, o2, n) { this.a = n + 1; return n * 2 }); o.a = 5; return o.a",
            "10",
        ),
        (
            "var o = {a: 1, f: function (x) {}}, r = o.reflect; return [r.name, r.properties.length, r.properties[0].name, r.properties[0].type, r.properties[0].dataType, r.methods[0].name, r.find('a').name, r.find('zz') === null]",
            "Object,1,a,readwrite,number,f,a,true",
        ),
        (
            "return [Math.reflect.methods.length > 10, (function g() {}).reflect.name, ({}).reflect.properties.length]",
            "true,g,0",
        ),
        (
            "var k = []; for (var p in {a: 1}) k.push(p); return k.join()",
            "a",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
}

#[test]
fn to_source_and_uneval() {
    for (src, result) in [
        (
            "return ({a: 1, b: 'x', c: [1, 2]}).toSource()",
            "({a:1, b:\"x\", c:[1, 2]})",
        ),
        (
            "return uneval('a\"b\\n\\t\\\\é\\u0001\\u20ac')",
            "\"a\\\"b\\n\\t\\\\\\xE9\\x01\\u20AC\"",
        ),
        (
            "return [uneval(null), uneval(undefined), uneval(1 / 3), uneval(true)].join(' ')",
            "null (void 0) 0.33333333333333 true",
        ),
        (
            "return [[1, , 3].toSource(), ({}).toSource(), [].toSource(), ({a: {b: [{}]}}).toSource()].join(' ')",
            "[1, , 3] ({}) [] ({a:{b:[{}]}})",
        ),
        (
            "var o = {x: 1}; o.o = o; return o.toSource()",
            "({x:1, o:{}})",
        ),
        (
            "return [new Date(0).toSource(), /x/g.toSource(), (5).toSource(), 's'.toSource(), true.toSource()].join(' ')",
            "(new Date(0)) /x/g (new Number(5)) (new String(\"s\")) (new Boolean(true))",
        ),
        (
            "return ({'a b': 1, 2: 3, 'if': 4, $x: 5}).toSource()",
            "({\"a b\":1, 2:3, \"if\":4, $x:5})",
        ),
        (
            "return new TypeError('m').toSource().indexOf('(new TypeError(\"m\", ')",
            "0",
        ),
        (
            "function C() { this.a = 1 } C.prototype.b = 2; return new C().toSource()",
            "({a:1})",
        ),
        (
            "function U() {} U.prototype.toSource = function () { return 'U!' }; return uneval([new U()])",
            "[U!]",
        ),
        (
            "return [String(Math.max), Math.max.toSource()].join('|')",
            "function max() {\n    [native code]\n}|function max() {\n    [native code]\n}",
        ),
        (
            "function f(a, b) { return a+b; /* c */ } return f.toString()",
            "\nfunction f(a, b) { return a+b; /* c */ }\n",
        ),
        (
            "var g = function (x) { return x }; return g.toSource()",
            "function (x) { return x }",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
}

#[test]
fn dollar_object() {
    for (src, result) in [
        (
            "return [$.version, $.build, $.engineName, $.decimalPoint, $.global === this, $.fileName, $.buildDate.getFullYear()]",
            "4.5.6,80.1060872,main,.,true,test.jsx,2016",
        ),
        ("var a = 1;\nreturn $.line", "2"),
        (
            "function inner() { return $.stack } return inner()",
            "[test.jsx]\ninner()\n",
        ),
        (
            "$.setenv('BAE_TEST_X', 'v'); return [$.getenv('BAE_TEST_X'), $.getenv('BAE_TEST_NOPE_42')]",
            "v,",
        ),
        (
            "$.hiresTimer; $.sleep(20); var t = $.hiresTimer; return t >= 15000 && t < 2000000",
            "true",
        ),
        (
            "$.gc(); return typeof $.os + typeof $.locale + typeof $.includePath",
            "stringstringstring",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
    let mut e = Engine::new();
    e.run("$.write('a', 1); $.writeln('b'); $.writeln()", "w.jsx")
        .unwrap();
    assert_eq!(e.vm.output, "a1b\n\n");
}

#[test]
fn includes_and_eval_file() {
    let dir = std::env::temp_dir().join(format!("bae-es-include-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(
        dir.join("lib/util.jsx"),
        "function twice(x) { return 2 * x } var loadedFrom = $.fileName; 7",
    )
    .unwrap();
    std::fs::write(
        dir.join("other.jsx"),
        "\u{FEFF}var other = 'o'; other + '!'",
    )
    .unwrap();
    let main = dir.join("main.jsx");
    let mut e = Engine::new();
    let v = e
        .run(
            "#targetengine 'panel'\n#includepath 'lib'\n#include 'util.jsx'\nreturn [twice(4), /util\\.jsx$/.test(loadedFrom), $.fileName === loadedFrom, $.engineName, $.evalFile('other.jsx'), other].join()",
            &main.to_string_lossy(),
        )
        .unwrap();
    assert_eq!(e.display(&v), "8,true,false,panel,o!,o");
    let Err(err) = Engine::new().run("#include 'nope.jsx'\n1", &main.to_string_lossy()) else {
        panic!("a missing include should fail");
    };
    assert!(err.message.contains("nope.jsx"), "{}", err.message);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unit_values() {
    for (src, result) in [
        (
            "var u = new UnitValue(1, 'in'); return [u.value, u.type, String(u), u.as('pt'), u.as('px'), u.as('cm').toFixed(2)]",
            "1,in,1 in,72,72,2.54",
        ),
        (
            "var u = UnitValue('2.5 cm'); return [u.value, u.type, String(new UnitValue('12pt'))]",
            "2.5,cm,12 pt",
        ),
        (
            "var u = new UnitValue(1, 'inches'); var ok = u.convert('mm'); return [ok, u.value.toFixed(1), u.type, u.convert('furlongs')]",
            "true,25.4,mm,false",
        ),
        (
            "return [String(new UnitValue(1, 'in') + new UnitValue(72, 'pt')), String(new UnitValue(1, 'in') + 1), String(2 + new UnitValue(1, 'cm'))]",
            "2 in,2 in,3 cm",
        ),
        (
            "return [String(new UnitValue(2, 'cm') * 3), String(3 * new UnitValue(2, 'cm')), String(new UnitValue(4, 'cm') / 2), new UnitValue(4, 'cm') / new UnitValue(2, 'cm')]",
            "6 cm,6 cm,2 cm,2",
        ),
        (
            "return [String(new UnitValue(5, 'pt') - 2), String(10 - new UnitValue(4, 'pt')), String(-new UnitValue(2, 'cm'))]",
            "3 pt,6 pt,-2 cm",
        ),
        (
            "return [new UnitValue(1, 'in') == new UnitValue(72, 'pt'), new UnitValue(1, 'in') < new UnitValue(3, 'cm'), new UnitValue(1, 'mm') > new UnitValue(1, 'pt')]",
            "true,true,true",
        ),
        (
            "var u = new UnitValue(1, 'foo'); return [u.type, isNaN(u.as('pt')), new UnitValue(50, '%').as('pt'), new UnitValue().value]",
            "?,true,0.5,0",
        ),
        (
            "UnitValue.baseUnit = new UnitValue(1 / 300, 'in'); return new UnitValue(300, 'px').as('in')",
            "1",
        ),
        (
            "return [new UnitValue(2, 'cm').toSource(), uneval([new UnitValue(1, 'pt')])]",
            "(new UnitValue(2, \"cm\")),[(new UnitValue(1, \"pt\"))]",
        ),
    ] {
        assert_eq!(run(src), result, "{src}");
    }
}

#[test]
fn host_code() {
    let mut e = Engine::new();
    e.run_host(
        "(function (g) {
            var count = 0;
            var o = { get n() { return ++count; }, set n(v) { count = v * 10; } };
            var m = new Map(); m.set('a', 1); m.set('a', 2); m.set(3, 'x');
            var s = new Set([1, 2, 2]);
            var desc = Object.getOwnPropertyDescriptor(o, 'n');
            var copy = Object.create(null); Object.defineProperty(copy, 'n', desc);
            var items = __lib.indexed({ get length() { return 2; } }, function (i) { return 'item' + i; });
            g.report = [o.n, o.n, (o.n = 3, count), m.get('a'), m.has(3), m.size, s.size, s.has(2),
                JSON.stringify({a: [1, 'b', null, 0.1 + 0.2], f: function () {}, u: undefined}),
                JSON.parse('{\"x\": [1, 2.5, \"\\u00e9\"]}').x.join('|'),
                [1, 2, 3].map(function (x) { return x * 2; }).filter(function (x) { return x > 2; }).join(),
                Array.isArray([]), Number.isInteger(2.5), [5, 6].indexOf(6), items[1], items.length, items[0] === 'item0',
                Object.keys({p: 1, q: 2}).join(), typeof globalThis, typeof copy.n].join(' ; ');
        })(globalThis);",
        "host.js",
    )
    .unwrap();
    let v = e.run("report", "user.jsx").unwrap();
    assert_eq!(
        e.display(&v),
        "1 ; 2 ; 30 ; 2 ; true ; 2 ; 2 ; true ; {\"a\":[1,\"b\",null,0.30000000000000004]} ; 1|2.5|é ; 4,6 ; true ; false ; 1 ; item1 ; 2 ; true ; p,q ; object ; number"
    );
    // Scripts still see AE's surface.
    let v = e
        .run(
            "[typeof Map, typeof JSON, typeof [].map, typeof Object.defineProperty, typeof globalThis, typeof __lib, typeof ''.padStart, typeof Array.isArray].join()",
            "user.jsx",
        )
        .unwrap();
    assert_eq!(
        e.display(&v),
        "undefined,undefined,undefined,undefined,undefined,undefined,undefined,undefined"
    );
    // A getter literal is a syntax error in a script, as in AE.
    assert!(
        e.run("var o = { get x() { return 1 } }", "user.jsx")
            .is_err()
    );
}

#[test]
fn eval_with_and_globals() {
    assert_eq!(
        run("var o = eval('({a: 1, b: [2, 3]})'); return o.b[1]"),
        "3"
    );
    assert_eq!(
        run("function f() { var x = 1; eval('x = x + 1; var y = 5'); return x + y } return f()"),
        "7"
    );
    assert_eq!(
        run("var o = {p: 'in'}; var p = 'out'; with (o) { var r = p } return r + p"),
        "inout"
    );
    assert_eq!(
        run("implicitGlobal = 3; return this.implicitGlobal + typeof implicitGlobal"),
        "3number"
    );
    assert_eq!(
        run("var f = new Function('a', 'b', 'return a * b'); return f(6, 7)"),
        "42"
    );
    // eval and with inside a function see the variables around it.
    assert_eq!(
        run(
            "function outer() { var x = 5, y = 1; function inner() { with ({}) { y = 2 } return eval('x') + y } return inner() + y } return outer()"
        ),
        "9"
    );
    // A closure keeps the catch parameter of the time it was made.
    assert_eq!(
        run(
            "function f() { var fs = []; for (var i = 0; i < 3; i++) { try { throw i } catch (e) { fs.push(function () { return e }) } finally { fs.push(function () { return typeof e }) } } return fs[0]() + fs[2]() + fs[4]() + fs[1]() } return f()"
        ),
        "3undefined"
    );
    // A script's result: the last expression statement that ran, at any
    // depth (not inside finally).
    for (src, result) in [
        (
            "try { throw 3 } catch (e) { (function () { return e })() }",
            "3",
        ),
        ("if (true) { 5 } else { 6 }", "5"),
        ("try { 1 } finally { 2 }", "1"),
        ("var i = 0; while (i < 3) { i++; i * 10 }", "30"),
        ("7; while (false) {}", "7"),
        ("var g = 1; g++", "1"),
        ("var g = '1'; ++g", "2"),
        ("var g = 1; g += 2", "3"),
        (
            "(function () { var l = 5; l--; return l })(); var k = 0; while (k < 3) k++",
            "2",
        ),
        (
            "eval('if (true) 1; else 2') + eval('do { 3; break } while (1)')",
            "4",
        ),
    ] {
        let mut e = Engine::new();
        let v = e.run(src, "t.jsx").unwrap();
        assert_eq!(e.display(&v), result, "{src}");
    }
    // Scripts share the global scope of their engine (AE's main engine).
    let mut e = Engine::new();
    e.run(
        "var shared = 41; function inc() { return ++shared }",
        "a.jsx",
    )
    .unwrap();
    let v = e.run("return inc()", "b.jsx").unwrap();
    assert_eq!(e.display(&v), "42");
}

#[test]
fn runaway_scripts_stop() {
    let mut e = Engine::new();
    e.vm.deadline = Some(std::time::Instant::now() + std::time::Duration::from_millis(50));
    let err = e.run("while (true) {}", "loop.jsx").err().expect("stopped");
    assert!(err.message.contains("halted"), "{}", err.message);
    let mut e = Engine::new();
    let err = e
        .run("function r() { return r() } r()", "rec.jsx")
        .err()
        .expect("overrun");
    assert!(err.message.contains("Stack overrun"), "{}", err.message);
}

/// A script does not catch that it is stopped, and the engine goes on.
#[test]
fn stopping_is_not_caught() {
    let endless =
        "while (true) { try { $.sleep(1000); } catch (e) { n++; } finally { n++; continue; } }";
    for (by_host, source) in [(false, endless), (true, endless)] {
        let mut e = Engine::new();
        let stop = e.vm.interrupt.clone();
        let after = std::time::Duration::from_millis(50);
        if by_host {
            std::thread::spawn(move || {
                std::thread::sleep(after);
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            });
        } else {
            e.vm.deadline = Some(std::time::Instant::now() + after);
        }
        let source = format!("var n = 0; {source}");
        let error = e.run(&source, "loop.jsx").map(|_| ()).unwrap_err();
        assert!(error.message.contains("Execution halted"), "{error}");
        assert!(e.vm.is_halted());
        // The host's own code goes on; the script's does not.
        let host = "var m = 0; for (var i = 0; i < 5000; i++) { m += i % 2; } m";
        let m = e.run_host(host, "host.js").unwrap();
        assert_eq!(e.display(&m), "2500");
        let user = "try { while (true) {} } catch (e) { n = 0; }";
        e.run(user, "user.jsx").map(|_| ()).unwrap_err();
        e.vm.interrupt
            .store(false, std::sync::atomic::Ordering::Relaxed);
        e.vm.begin(None);
        let after = "try { nothing.at.all; } catch (e) { n += 10; } return n";
        let n = e.run(after, "after.jsx").unwrap();
        assert_eq!(e.display(&n), "10");
    }
}

#[test]
fn garbage_is_collected() {
    let mut e = Engine::new();
    e.run(
        "var keep = []; for (var i = 0; i < 200000; i++) { var o = {i: i, next: {v: i}}; if (i % 1000 == 0) keep.push(o) } return keep.length",
        "gc.jsx",
    )
    .unwrap();
    e.vm.collect();
    assert!(e.vm.heap.live < 20_000, "{} live objects", e.vm.heap.live);
    let v = e.run("return keep[199].next.v", "gc.jsx").unwrap();
    assert_eq!(e.display(&v), "199000");
}

/// Without being asked, and what is not garbage stays.
#[test]
fn garbage_is_collected_while_a_script_runs() {
    let mut e = Engine::new();
    e.run(
        "var keep = {v: 1}; for (var i = 0; i < 300000; i++) { var o = {i: i, a: [i]} }",
        "gc.jsx",
    )
    .unwrap();
    assert!(e.vm.heap.allocated < 100_000, "{}", e.vm.heap.allocated);
    let v = e.run("return keep.v + o.a[0]", "gc.jsx").unwrap();
    assert_eq!(e.display(&v), "300000");
}

/// A script that fills the memory ends in an error, and the engine goes on.
#[test]
fn memory_is_limited() {
    let long = "var s = 'ab'; for (var i = 0; i < 70; i++) ";
    for source in [
        "var a = []; for (;;) a.push({x: 1})".to_owned(),
        "var a = []; for (;;) a[a.length] = 1".to_owned(),
        "var a = []; for (;;) a.push('x' + a.length)".to_owned(),
        "var o = {}, i = 0; for (;;) o['k' + i++] = i".to_owned(),
        "var a = [1]; for (;;) a = a.concat(a)".to_owned(),
        "var a = []; for (;;) a.push(new Function('return ' + a.length))".to_owned(),
        "var a = []; for (;;) a.push(new RegExp('x' + a.length))".to_owned(),
        "var f = null; for (;;) f = (function (g) { return function () { return g } })(f)"
            .to_owned(),
        "[1, 2].sort(function () { var a = []; for (;;) a.push([1]); })".to_owned(),
        format!("{long}s += s"),
        format!("{long}s = s + s"),
        format!("{long}s = s.concat(s)"),
        format!("{long}s = [s, s].join('')"),
        format!("{long}s = s.replace(/a|b/g, s)"),
        format!("(function () {{ {long}s += s }})()"),
        "new Array(4294967295).join('x')".to_owned(),
        "new Array(4294967295).sort()".to_owned(),
    ] {
        let mut e = Engine::new();
        e.vm.heap.most = 64 << 20;
        let from = std::time::Instant::now();
        e.vm.deadline = Some(from + std::time::Duration::from_secs(60));
        let error = e.run(&source, "full.jsx").map(|_| ()).unwrap_err();
        assert!(error.message.contains("Out of memory"), "{source}: {error}");
        assert!(e.run("a = s = o = f = null; 1", "after.jsx").is_ok());
    }
}

/// A list that is in itself shows as an object there, as in AE 26.2.1 (which
/// ends when two lists are in each other), and however deep lists are in each
/// other, the script ends and not the program.
#[test]
fn lists_in_themselves_become_text() {
    let deep = |n: u32| format!("var a = [1]; for (var i = 0; i < {n}; i++) a = [a, 2]; ");
    for (source, text) in [
        (
            "var a = []; a[0] = a; String(a)".to_owned(),
            "[object Array]",
        ),
        (
            "var a = [1, 2]; a[2] = a; a[3] = 4; a.join('-')".to_owned(),
            "1-2-1,2,[object Array],4-4",
        ),
        (
            "var a = [1], b = [2, a]; a[1] = b; String(a)".to_owned(),
            "1,2,[object Array]",
        ),
        ("var b = [1, 2]; String([b, b])".to_owned(), "1,2,1,2"),
        (deep(100) + "String(a).length", "201"),
    ] {
        let mut e = Engine::new();
        let v = e.run(&source, "in.jsx").unwrap();
        assert_eq!(e.display(&v), text, "{source}");
    }
    for how in ["String(a)", "a.toLocaleString()", "a.toSource()", "a == ''"] {
        let mut e = Engine::new();
        let error = e.run(&(deep(100_000) + how), "in.jsx").map(|_| ());
        let error = error.unwrap_err().message;
        assert!(error.contains("Stack overrun"), "{how}: {error}");
        let v = e.run("String([1, [2]])", "after.jsx").unwrap();
        assert_eq!(e.display(&v), "1,2", "{how}");
    }
}

/// What nobody reads of a script's output is not kept.
#[test]
fn output_is_limited() {
    let mut e = Engine::new();
    e.vm.output_most = 100;
    let source = "$.write('ab'); for (var i = 0; i < 1000; i++) $.writeln('0123456789')";
    e.run(source, "out.jsx").unwrap();
    assert!(e.vm.output.starts_with("ab0123456789\n0123"));
    assert!(e.vm.output.ends_with("9\n") && e.vm.output.len() < 120);
}

/// What a script does in one step ends with its time, too.
#[test]
fn native_code_is_stopped() {
    let nested = "var a = [1]; for (var i = 0; i < 60; i++) a = [a, a]; ";
    for source in [
        format!("{nested}a.join()"),
        format!("{nested}String(a)"),
        format!("{nested}a.toSource()"),
        "$.sleep(1e30)".to_owned(),
        "$.sleep(Infinity)".to_owned(),
    ] {
        let mut e = Engine::new();
        let from = std::time::Instant::now();
        e.vm.deadline = Some(from + std::time::Duration::from_millis(200));
        let error = e.run(&source, "long.jsx").map(|_| ()).unwrap_err();
        let stopped = error.message.contains("Execution halted");
        assert!(
            stopped || error.message.contains("Out of memory"),
            "{source}: {error}"
        );
        assert!(from.elapsed().as_secs() < 20, "{source}");
    }
}

/// The speed items of the design (§2.3), against AE 26.2's times there:
/// `cargo test -p bae-extendscript --release --test engine speed -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark: run in release"]
fn speed_against_ae() {
    for (name, ae_us, src) in [
        (
            "empty loop, 1M additions",
            31_157,
            "var s = 0; for (var i = 0; i < 1000000; i++) s += i; s",
        ),
        (
            "empty loop in a function",
            31_157,
            "(function () { var s = 0; for (var i = 0; i < 1000000; i++) s += i; return s })()",
        ),
        (
            "fib(24)",
            50_703,
            "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) } fib(24)",
        ),
        (
            "string += 100k",
            1_392_656,
            "var s = ''; for (var i = 0; i < 100000; i++) s += 'x'; s.length",
        ),
        (
            "100k new properties",
            8_656_866,
            "var o = {}; for (var i = 0; i < 100000; i++) o['p' + i] = i; 0",
        ),
        (
            "array push 100k",
            21_220_346,
            "var a = []; for (var i = 0; i < 100000; i++) a.push(i); a.length",
        ),
        (
            "regex exec 100k",
            282_276,
            "var re = /(\\d+)-(\\w+)/, s = 'item 123-abc end', n = 0; for (var i = 0; i < 100000; i++) if (re.exec(s)) n++; n",
        ),
    ] {
        // Best of five runs, so other load on the machine counts less.
        let us = (0..5)
            .map(|_| {
                let mut e = Engine::new();
                let start = std::time::Instant::now();
                e.run(src, "speed.jsx")
                    .unwrap_or_else(|err| panic!("{name}: {err}"));
                start.elapsed().as_micros()
            })
            .min()
            .unwrap();
        println!(
            "{name}: {us} µs (AE {ae_us} µs, {:.1}× faster)",
            ae_us as f64 / us as f64
        );
    }
}

/// `$.fileName` is the file the code that runs was read from, whoever calls it; eval code is in its
/// caller's (AE 26.2.1). An error says the same.
#[test]
fn a_function_is_in_its_file() {
    let dir = std::env::temp_dir().join(format!("bae-jsx-files-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let inner = dir.join("sub/inner.jsx");
    std::fs::write(
        &inner,
        "top = $.fileName; function own() { return $.fileName; }\n\
         function fails() { try { nothing.x(); } catch (e) { return e.fileName + ':' + e.line; } }\n\
         eval('function made() { return $.fileName; }');",
    )
    .unwrap();
    let mut e = Engine::new();
    let path = inner.display().to_string();
    let source = format!(
        "$.evalFile({path:?}); function call(f) {{ return f(); }}\n\
         return [top, own(), call(own), fails(), made(), $.fileName].join('|')"
    );
    let v = e.run(&source, "outer.jsx").unwrap();
    let expected = [
        &path,
        &path,
        &path,
        &format!("{path}:2"),
        "outer.jsx",
        "outer.jsx",
    ];
    assert_eq!(e.display(&v), expected.join("|"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An object of the embedder's that does something when it is called, as AE's layers do
/// (`layer("opacity")`); it is an object all the same.
#[test]
fn objects_that_are_called() {
    assert_eq!(
        run(
            "function L(n) { this.n = n; } L.prototype._called = function (w) { return this.n + w; };\n\
             var l = new L('a'); return [l('b'), typeof l, l instanceof L].join()"
        ),
        "ab,object,true"
    );
    assert_eq!(
        error("var o = {}; o('b')").message,
        "ReferenceError: Function Object is undefined"
    );
}
