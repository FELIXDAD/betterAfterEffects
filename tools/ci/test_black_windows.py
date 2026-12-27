"""On Windows a program without a window of its own opens a black one when BAE, which has no
console, starts it: over whatever is in front, each time. Whoever starts one says that it has none
(`bae_platform::process::without_console`), in the same function. Such a line is easily lost in a
merge, and nothing but this misses it. Compiles nothing: reads the sources."""
import re, unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SAYS_SO = re.compile(r"without_console|creation_flags|CreateProcessW")
STARTS = re.compile(r'(process::)?\bCommand::new\(\s*("[^"]*")?')
# (`Command` is also what clap calls a command line.)
IMPORTED = re.compile(r"^\s*use std::process::(\{[^}]*\b)?Command\b", re.M)
FUNCTION = re.compile(r"\s*(pub(\(.*?\))? )?((const|async|unsafe) )*fn ")
# These have a window, or are not there on Windows.
FINE = re.compile(r'"(/.*|open|xdg-open|explorer)"')
# BAE itself, once more (after a change that needs it, or as the new version): it has a window.
ITSELF = {"crates/bae-shell/src/shell/mod.rs", "crates/bae-update/src/step.rs"}
TESTS = re.compile(r"(^|/)(tests?|benche?s?|acceptance|examples|testing)(/|\.rs$)|_(tests?|perf)\.rs$")


def without_tests(text):
    """The program's own part of a file: the tests in it are at its end."""
    return re.split(r"^#\[cfg\((?:all\()?test\b.*\)\]\n(?:#\[.*\]\n)*(?:pub(?:\(.*\))? )?mod \w+ \{", text, flags=re.M)[0]


def not_on_windows(lines, at):
    """Whether line `at` is in a block under `#[cfg(unix)]`."""
    for n in range(at - 1, -1, -1):
        if lines[n].strip() == "#[cfg(unix)]":
            end = re.match(r"\s*", lines[n])[0] + "}"
            return not any(line.startswith(end) for line in lines[n + 1 : at])
        if FUNCTION.match(lines[n]):
            return False
    return False


def seen(path, text):
    """`file:line` of each start of a program in `text` that may open a black window."""
    text = without_tests(text)
    out, lines, imported = [], text.splitlines(), IMPORTED.search(text)
    for match in STARTS.finditer(text):
        if not (match[1] or imported) or match[2] and FINE.fullmatch(match[2]):
            continue
        at = text.count("\n", 0, match.start())
        if not_on_windows(lines, at):
            continue
        first = next((n for n in range(at, -1, -1) if FUNCTION.match(lines[n])), 0)
        end = re.match(r"\s*", lines[first])[0] + "}"
        last = next((n for n in range(first + 1, len(lines)) if lines[n] == end), len(lines))
        if not SAYS_SO.search("\n".join(lines[first : last + 1])):
            out.append(f"{path}:{at + 1}")
    return out


class BlackWindows(unittest.TestCase):
    def test_programs_are_started_without_one(self):
        found, starts = [], 0
        for file in sorted([*(ROOT / "crates").glob("*/src/**/*.rs"), *(ROOT / "apps").glob("*/*.rs")]):
            path = file.relative_to(ROOT).as_posix()
            text = file.read_text(encoding="utf-8")
            if TESTS.search(path) or path in ITSELF:
                continue
            found += seen(path, text)
            starts += len(SAYS_SO.findall(text))
        self.assertEqual(found, [], "these need bae_platform::process::without_console")
        self.assertGreater(starts, 5)

    def test_what_counts(self):
        start = 'use std::process::Command;\nfn ask() {\n    let out = Command::new("cmd").output();\n}\n'
        self.assertEqual(seen("a.rs", start), ["a.rs:3"])
        quiet = start.replace('Command::new("cmd")', 'without_console(&mut Command::new("cmd"))')
        self.assertEqual(seen("a.rs", quiet), [])
        self.assertEqual(seen("a.rs", start.replace("std::process", "clap")), [])
        # Said in another function does not count; a program with a window needs nothing.
        self.assertEqual(seen("a.rs", start + "fn other() {\n    without_console(&mut c);\n}\n"), ["a.rs:3"])
        self.assertEqual(seen("a.rs", start.replace('"cmd"', '"explorer"')), [])
        block = "use std::process::Command;\nfn ask() {\n    #[cfg(unix)]\n    let out = {\n        Command::new(p)\n    };\n"
        self.assertEqual(seen("a.rs", block + "}\n"), [])
        self.assertEqual(seen("a.rs", block + "    Command::new(p);\n}\n"), ["a.rs:7"])
        self.assertEqual(seen("a.rs", "#[cfg(test)]\nmod tests {\n" + start + "}\n"), [])


if __name__ == "__main__":
    unittest.main()
