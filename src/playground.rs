//! Runs a program in the browser playground.
//!
//! The same pipeline as `quill run`, writing what the program says and any problem
//! into one JSON text the page can show. A run stops after [`MAX_STEPS`] instructions
//! or [`MAX_OUTPUT`] bytes of `say`, so a loop that never ends cannot freeze the page.
//! Files, the network, a database, and web routes need Quill on a computer; the
//! playground says so when a program asks for them.

use std::io::{self, Write};

use serde_json::json;

use crate::diagnostic::Diagnostic;

/// Programs longer than this are refused before they compile.
pub const MAX_SOURCE: usize = 100_000;
/// `say` stops once it has written this many bytes. Earlier lines stay.
pub const MAX_OUTPUT: usize = 64 * 1024;
/// A run stops after this many instructions. `quill run` has no such limit.
pub const MAX_STEPS: u64 = 2_000_000;

/// Compiles and runs `source`. The text is JSON: `output` is what `say` printed,
/// and `problems` is empty when the program ran.
pub fn run_in_playground(source: &str) -> String {
    run_limited(source, MAX_STEPS)
}

fn run_limited(source: &str, steps: u64) -> String {
    if source.chars().count() > MAX_SOURCE {
        return report(
            "",
            "This program is longer than the playground accepts.\n\
             Keep it under 100,000 characters, or run the file with quill on your computer.\n",
        );
    }
    let mut printed = Capped::default();
    let problems = match crate::compile_source(source) {
        Err(problems) => render(&problems, source),
        Ok(chunk) => match crate::vm::run_with_budget(&chunk, &mut printed, steps) {
            Ok(()) => String::new(),
            Err(problem) => render(&[problem], source),
        },
    };
    report(&printed.text(), &problems)
}

fn report(output: &str, problems: &str) -> String {
    json!({ "output": output, "problems": problems }).to_string()
}

fn render(problems: &[Diagnostic], source: &str) -> String {
    problems
        .iter()
        .map(|problem| problem.render("playground.quill", source))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Keeps the first [`MAX_OUTPUT`] bytes and then refuses, with a message the page
/// can show as a problem. Bytes already accepted stay in the buffer.
struct Capped {
    buf: Vec<u8>,
}

impl Default for Capped {
    fn default() -> Self {
        Self {
            buf: Vec::with_capacity(256),
        }
    }
}

impl Capped {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.buf).into_owned()
    }
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > MAX_OUTPUT {
            return Err(io::Error::new(
                io::ErrorKind::QuotaExceeded,
                "The playground stopped this program: it said more than 64 KB.\n\
                 A loop may be printing without end. Print less, or run the program with quill on your computer.",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The page's WebAssembly entry. `run_program` is what the playground calls.
#[cfg(target_arch = "wasm32")]
mod wasm {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    pub fn run_program(source: &str) -> String {
        super::run_in_playground(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn parsed(source: &str) -> Value {
        serde_json::from_str(&run_in_playground(source)).unwrap()
    }

    #[test]
    fn a_program_says_what_it_prints() {
        let value = parsed("say \"Hello, World!\"\n");
        assert_eq!(value["output"], "Hello, World!\n");
        assert_eq!(value["problems"], "");
    }

    #[test]
    fn a_mistake_is_reported_and_nothing_is_printed() {
        let value = parsed("say 1 +\n");
        assert_eq!(value["output"], "");
        assert!(value["problems"]
            .as_str()
            .unwrap()
            .contains("Problem on line"));
    }

    #[test]
    fn lines_said_before_a_problem_are_kept() {
        let value = parsed("say \"before\"\ncheck 1 == 2\n");
        assert_eq!(value["output"], "before\n");
        assert!(value["problems"]
            .as_str()
            .unwrap()
            .contains("Problem on line"));
    }

    #[test]
    fn a_run_that_does_not_end_stops() {
        let source = "for i in 1..100000000\n  check i > 0\n";
        let value: Value = serde_json::from_str(&run_limited(source, 1_000)).unwrap();
        let problems = value["problems"].as_str().unwrap();
        assert!(
            problems.contains("too many steps"),
            "problems were:\n{problems}\noutput was:\n{}",
            value["output"]
        );
    }

    #[test]
    fn saying_too_much_stops_and_keeps_the_start() {
        let value = parsed("for i in 1..5000\n  say \"0123456789abcdef\"\n");
        let output = value["output"].as_str().unwrap();
        assert!(output.starts_with("0123456789abcdef\n"));
        assert!(output.len() <= MAX_OUTPUT);
        assert!(value["problems"]
            .as_str()
            .unwrap()
            .contains("more than 64 KB"));
    }

    #[test]
    fn a_program_longer_than_the_limit_is_refused() {
        let source = "a".repeat(MAX_SOURCE + 1);
        let value = parsed(&source);
        assert_eq!(value["output"], "");
        assert!(value["problems"]
            .as_str()
            .unwrap()
            .contains("100,000 characters"));
    }

    /// The programs on the examples page of `playground/index.html`, each with its id.
    fn gallery() -> Vec<(String, String)> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/playground/index.html");
        // Windows may check the page out with its own line ends.
        let page = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        let start = page.find("const EXAMPLES = [").unwrap();
        let end = start + page[start..].find("\n    ];").unwrap();
        page[start..end]
            .split("\n        id: \"")
            .skip(1)
            .map(|entry| {
                let id = entry.split('"').next().unwrap().to_string();
                let code = entry.split_once("\n        code: ").unwrap().1;
                let code = if let Some(raw) = code.strip_prefix("String.raw`") {
                    raw.split('`').next().unwrap().to_string()
                } else {
                    // A short program between single quotes. Between double quotes, it is JSON.
                    let line = code.lines().next().unwrap();
                    let inside = line.trim_matches('\'').replace('"', "\\\"");
                    serde_json::from_str(&format!("\"{inside}\"")).unwrap()
                };
                (id, code)
            })
            .collect()
    }

    #[test]
    fn every_example_in_the_gallery_runs() {
        let gallery = gallery();
        assert!(gallery.len() >= 50, "only {} were found", gallery.len());
        // The id is the example's link, so two can't share one.
        let ids: std::collections::HashSet<_> = gallery.iter().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), gallery.len(), "two examples have the same id");
        for (id, code) in gallery {
            let value = parsed(&code);
            let problems = value["problems"].as_str().unwrap();
            // One example breaks on purpose, to show what a problem looks like.
            assert_eq!(id == "problem", !problems.is_empty(), "{id}:\n{problems}");
            assert_eq!(id == "problem", value["output"] == "", "{id} says nothing");
        }
    }

    #[test]
    fn every_example_card_has_a_color_and_a_topic() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/playground/index.html");
        let page = std::fs::read_to_string(path).unwrap();
        let entries: Vec<_> = page
            .lines()
            .filter(|line| line.starts_with("        id: \""))
            .collect();
        assert_eq!(entries.len(), gallery().len());
        for entry in entries {
            let part = |name: &str| {
                let rest = entry.split_once(&format!(" {name}: \"")).unwrap().1;
                rest.split('"').next().unwrap()
            };
            let color = format!(".tok-{} {{", part("kind"));
            assert!(page.contains(&color), "no color for this card: {entry}");
            let topic = format!("\n      \"{}\": \"", part("group"));
            assert!(
                page.replace("\r\n", "\n").contains(&topic),
                "no line in ABOUT for this topic: {entry}"
            );
        }
    }

    #[test]
    fn the_step_limit_is_two_million() {
        assert_eq!(MAX_STEPS, 2_000_000);
        assert_eq!(MAX_OUTPUT, 64 * 1024);
        assert_eq!(MAX_SOURCE, 100_000);
    }
}
