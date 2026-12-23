//! Expressions nested deeply, or with long chains (`a + b + c …`, `if … else
//! if …`): reading them, and freeing what was read, calls itself for each
//! level, and a stack that is full ends the app. Both are done on a thread
//! with a large stack, or not at all.

/// Levels that have room on any stack.
const FEW: usize = 60;

/// On a thread of its own there is room for [`MOST`] levels, also in a build
/// without optimizations. (Reserved, not taken.)
const STACK: usize = 512 << 20;

/// More than this is an error.
const MOST: usize = 10_000;

/// Runs `read`, which reads `source` or frees what was read of it, where
/// there is room for it. `None`: more
/// than [`MOST`] levels.
pub(crate) fn with_room<R: Send>(source: &str, read: impl FnOnce() -> R + Send) -> Option<R> {
    let levels = levels(source);
    if levels <= FEW {
        return Some(read());
    }
    if levels > MOST {
        return None;
    }
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("bae-expression".into())
            .stack_size(STACK)
            .spawn_scoped(scope, read)
            .ok()?;
        thread
            .join()
            .map_err(|panic| std::panic::resume_unwind(panic))
            .ok()
    })
}

/// One level of brackets.
#[derive(Clone, Copy, Default)]
struct Level {
    /// Operators of the running expression.
    operators: usize,
    /// `if`, `else`, `for` … of the running statement.
    heads: usize,
}

/// How deep the syntax tree of `source` is at most.
fn levels(source: &str) -> usize {
    const HEADS: [&[u8]; 9] = [
        b"if",
        b"else",
        b"for",
        b"while",
        b"do",
        b"with",
        b"function",
        b"try",
        b"class",
    ];
    /// They go on with what is before them.
    const GO_ON: [&[u8]; 5] = [b"else", b"while", b"catch", b"finally", b"in"];
    const PREFIXES: [&[u8]; 10] = [
        b"new",
        b"typeof",
        b"void",
        b"delete",
        b"await",
        b"yield",
        b"in",
        b"instanceof",
        b"return",
        b"throw",
    ];
    let b = source.as_bytes();
    let word_at = |i: usize| {
        let part = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$') || *c >= 0x80;
        let len = b[i..].iter().take_while(|c| part(c)).count();
        &b[i..i + len]
    };
    let next_word = |i: usize| {
        let blank = b[i..].iter().take_while(|c| c.is_ascii_whitespace());
        word_at(i + blank.count())
    };
    let mut open: Vec<Level> = Vec::new();
    let mut now = Level::default();
    // Of the levels in `open`.
    let (mut outside, mut most) = (0, 0);
    // The last thing was an operator: a line break does not end anything.
    let mut operator = true;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let at = i;
        i += 1;
        match c {
            b'"' | b'\'' => {
                while i < b.len() && b[i] != c && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                operator = false;
            }
            b'/' if b.get(i) == Some(&b'/') => {
                i += b[i..].iter().take_while(|c| **c != b'\n').count();
            }
            b'/' if b.get(i) == Some(&b'*') => {
                let end = b[i + 1..].windows(2).position(|w| w == b"*/");
                i = end.map_or(b.len(), |end| i + end + 3);
            }
            b'(' | b'[' | b'{' => {
                // `a(1)(2)`, `a[1][2]`: a chain, too.
                now.operators += usize::from(!operator && c != b'{');
                outside += 1 + now.operators + now.heads;
                open.push(std::mem::take(&mut now));
                operator = true;
            }
            b')' | b']' | b'}' => {
                now = open.pop().unwrap_or_default();
                outside = outside.saturating_sub(1 + now.operators + now.heads);
                operator = false;
                let next = next_word(i);
                if c == b'}' && !next.is_empty() && !GO_ON.contains(&next) {
                    now = Level::default();
                }
            }
            b';' => {
                now.operators = 0;
                if !GO_ON.contains(&next_word(i)) {
                    now.heads = 0;
                }
                operator = true;
            }
            b',' => {
                now.operators = 0;
                operator = true;
            }
            b'\n' => {
                let next = next_word(i);
                if !operator && !next.is_empty() && !GO_ON.contains(&next) {
                    now.operators = 0;
                }
            }
            c if c.is_ascii_whitespace() => {}
            // (What is in a template is counted as if it were outside.)
            b'`' => {
                now.operators += 1;
                operator = false;
            }
            c if c.is_ascii_punctuation() && !matches!(c, b'_' | b'$') => {
                now.operators += 1;
                operator = true;
            }
            _ => {
                let word = word_at(at);
                i = at + word.len().max(1);
                operator = PREFIXES.contains(&word);
                now.operators += usize::from(operator);
                now.heads += usize::from(HEADS.contains(&word));
            }
        }
        most = most.max(outside + now.operators + now.heads);
    }
    most
}

#[cfg(test)]
mod tests {
    use super::levels;

    #[test]
    fn levels_are_those_of_the_tree() {
        assert_eq!(levels("value"), 0);
        assert_eq!(levels("((((1))))"), 4);
        assert_eq!(levels("1 + 2 + 3 + 4"), 3);
        assert!((1000..1010).contains(&levels(&"if (a) 1; else ".repeat(500))));
        assert!(levels(&"if (a) { 1 } else ".repeat(500)) >= 1000);
        assert!(levels(&"if (a)\n  1\nelse ".repeat(500)) >= 1000);
        assert!(levels(&"1 ? 1 : ".repeat(500)) >= 1000);
        assert!(levels(&"new ".repeat(500)) >= 500);
        assert!(levels(&format!("a{}", "[1]".repeat(500))) >= 500);
        assert!(levels(&format!("a{}", "(1)".repeat(500))) >= 500);
        assert!(levels(&format!("a{}", "`1`".repeat(500))) >= 500);
        // Long, but not deep.
        for flat in [
            "a = b + c * 2;\n",
            "a = b + c * 2\n",
            "if (a > b) { a = b + 1 }\n",
            "if (a > b) a = b + 1;\n",
            "// ((((((((((((\n",
            "a = '((((';\n",
            "/* (((( */ x = [1, 2, 3];\n",
            "[1 + 2, 3 + 4], ",
            "a = f(1)[2];\n",
            "f(1)[2]\n",
        ] {
            assert!(levels(&flat.repeat(500)) < 12, "{flat}");
        }
    }
}
