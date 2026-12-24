//! Any text at all, through every stage: it must give an answer or a problem that
//! points at a real place, never a crash.
#![no_main]

use std::io::{self, Write};

use libfuzzer_sys::{fuzz_mutator, fuzz_target, fuzzer_mutate};

/// Counts what a program says, and stops it when it says too much.
struct Counted(usize);

impl Write for Counted {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0 += data.len();
        if self.0 > 64 * 1024 {
            return Err(io::Error::other("said enough"));
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_place(problem: &quill::diagnostic::Diagnostic, source: &str) {
    // The end of the file may be one line after the last.
    let lines = source.lines().count();
    assert!(
        problem.line >= 1 && problem.line <= lines + 1,
        "problem on line {} of {lines}: {}",
        problem.line,
        problem.message
    );
    let width = source
        .lines()
        .nth(problem.line - 1)
        .map_or(0, |line| line.chars().count());
    assert!(
        problem.column >= 1 && problem.column <= width + 2,
        "problem at column {} of a line {width} wide: {}",
        problem.column,
        problem.message
    );
    assert!(
        !problem.message.trim().is_empty(),
        "a problem with no words"
    );
    // What Quill says when it has a mistake of its own.
    assert!(
        !problem.message.contains("mistake in Quill") && !problem.message.contains("bug in Quill"),
        "Quill blamed itself: {}",
        problem.message
    );
    let _ = quill::diagnostic::paint(&problem.render("fuzz.quill", source));
}

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    match quill::compile_source(source) {
        Err(problems) => {
            assert!(!problems.is_empty(), "refused without a problem");
            for problem in problems.iter().filter(|problem| problem.file == 0) {
                check_place(problem, source);
            }
        }
        Ok(chunk) => {
            if let Err(problem) = quill::vm::run_with_budget(&chunk, &mut Counted(0), 20_000) {
                if problem.file == 0 {
                    check_place(&problem, source);
                }
            }
        }
    }
    // `quill explain` on two lines, chosen by the text itself.
    let lines = source.lines().count();
    if lines > 0 {
        let _ = quill::explain::explain(source, 1 + data.len() % lines);
        let _ = quill::explain::explain(source, 1 + data.len() / 7 % lines);
    }
});

const PIECES: &[&str] = &[
    "0",
    "1",
    "-1",
    "0.1",
    "9223372036854775807",
    "9223372036854775808",
    "-9223372036854775808",
    "170141183460469231731687303715884105727",
    "99999999999999999999999999999999999999",
    "0.00000000000000000000000000000000000001",
    "\"\"",
    "\"é😀\"",
    "\"{1 + 1}\"",
    "missing",
    "list",
    "100 USD",
    "3 days",
    "9999999999 years",
    "today",
    "date \"9999-12-31\"",
    "date \"-9999-01-01\"",
    "when",
    "found",
    "fails",
    "on",
    "check",
    "try",
    "for",
    "in",
    "at",
    "(",
    ")",
    "{",
    "}",
    ",",
    ":",
    "->",
    "..",
    "=",
    "==",
    "+",
    "-",
    "*",
    "/",
    "%",
    "\t",
    "  ",
    "    ",
    "\r\n",
    "\u{feff}",
    "\u{0}",
    "\u{200b}",
    "\u{a0}",
];

// Half of the changes work on words and lines, so many programs still make sense.
fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    if seed % 2 == 0 {
        return fuzzer_mutate(data, size, max_size);
    }
    let Ok(source) = std::str::from_utf8(&data[..size]) else {
        return fuzzer_mutate(data, size, max_size);
    };
    let mut state = u64::from(seed) | 1;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 8) as usize % below.max(1)
    };
    let changed = if next(2) == 0 {
        let mut lines: Vec<String> = source.split('\n').map(str::to_string).collect();
        let (a, b) = (next(lines.len()), next(lines.len()));
        match next(5) {
            0 => lines.swap(a, b),
            1 => {
                lines.remove(a);
            }
            2 => {
                let line = lines[a].clone();
                lines.insert(b, line);
            }
            3 => lines[a].insert_str(0, "  "),
            _ => lines[a] = lines[a].strip_prefix("  ").unwrap_or(&lines[a]).to_string(),
        }
        lines.join("\n")
    } else {
        // Words, and the marks and spaces between them.
        let mut words: Vec<&str> = Vec::new();
        let mut start = 0;
        let mut last: Option<bool> = None;
        for (at, c) in source.char_indices() {
            let word = c.is_alphanumeric() || c == '_';
            if last.is_some_and(|last| last != word || !word) {
                words.push(&source[start..at]);
                start = at;
            }
            last = Some(word);
        }
        words.push(&source[start..]);
        let (a, b) = (next(words.len()), next(words.len()));
        match next(5) {
            0 => words.swap(a, b),
            1 => words[a] = words[b],
            2 => {
                words.remove(a);
            }
            3 => words[a] = PIECES[next(PIECES.len())],
            _ => words.insert(a, PIECES[next(PIECES.len())]),
        }
        words.concat()
    };
    if changed.len() > max_size {
        return fuzzer_mutate(data, size, max_size);
    }
    data[..changed.len()].copy_from_slice(changed.as_bytes());
    changed.len()
});
