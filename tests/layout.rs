//! Formats every Quill program in the repository: the examples, the templates, the test
//! programs, and the code in the book. Each must still be the same program afterwards.

use std::fs;
use std::path::{Path, PathBuf};

use quill::{layout, lexer, parser};

fn collect(dir: &Path, ending: &str, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, ending, files);
        } else if path.to_string_lossy().ends_with(ending) {
            files.push(path);
        }
    }
}

fn programs() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut programs = Vec::new();
    let mut files = Vec::new();
    for folder in ["examples", "templates", "tests/programs"] {
        collect(&root.join(folder), ".quill", &mut files);
    }
    for file in files {
        let name = file.strip_prefix(root).unwrap().display().to_string();
        programs.push((name, fs::read_to_string(&file).unwrap()));
    }
    let mut chapters = Vec::new();
    collect(&root.join("book/src"), ".md", &mut chapters);
    for chapter in chapters {
        let name = chapter.file_name().unwrap().to_string_lossy().to_string();
        let text = fs::read_to_string(&chapter).unwrap().replace("\r\n", "\n");
        for (index, block) in text.split("\n```quill").enumerate().skip(1) {
            let code = block.split_once('\n').map_or("", |(_, code)| code);
            let code = code.split("\n```").next().unwrap_or("");
            programs.push((format!("{name}, example {index}"), format!("{code}\n")));
        }
    }
    programs
}

/// The program as Quill reads it, without where each part stands.
fn meaning(source: &str) -> Option<String> {
    let program = parser::parse(&lexer::lex(source).ok()?).ok()?;
    let mut shown = String::new();
    for part in format!("{program:?}").split("Span {") {
        // A span holds only numbers, up to its closing brace.
        let rest = part.split_once('}').map_or(part, |(_, rest)| rest);
        shown.push_str(if shown.is_empty() { part } else { rest });
    }
    Some(shown)
}

/// `source` with every space between two pieces of code made wider.
fn stretched(source: &str) -> String {
    let mut lines: Vec<Vec<char>> = source.lines().map(|line| line.chars().collect()).collect();
    let tokens = lexer::lex(source).unwrap();
    for pair in tokens.windows(2).rev() {
        let (before, after) = (&pair[0], &pair[1]);
        let gap = before.line == after.line && after.column > before.column + before.length;
        if gap && after.length > 0 && before.length > 0 {
            let at = after.column - 1;
            lines[after.line - 1].splice(at..at, [' ', ' ']);
        }
    }
    let lines: Vec<String> = lines
        .into_iter()
        .map(|line| line.into_iter().collect())
        .collect();
    lines.join("  \n\n\n")
}

#[test]
fn stretched_programs_come_back_the_same() {
    let without_blanks = |text: &str| {
        let lines = text.lines().filter(|line| !line.is_empty());
        // A comment after code keeps its own place, so only the code is compared.
        lines
            .map(|line| {
                line.split(" --")
                    .next()
                    .unwrap_or("")
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
    };
    for (name, source) in programs() {
        let Ok(tidy) = layout::format(&source) else {
            continue;
        };
        let wide = stretched(&tidy);
        let back = layout::format(&wide)
            .unwrap_or_else(|problem| panic!("{name}: {}\n{wide}", problem.message));
        assert_eq!(without_blanks(&back), without_blanks(&tidy), "{name}");
    }
}

#[test]
fn every_program_means_the_same_after_formatting() {
    let programs = programs();
    assert!(programs.len() > 300, "only {} programs", programs.len());
    let mut formatted = 0;
    for (name, source) in programs {
        let Ok(tidy) = layout::format(&source) else {
            assert!(lexer::lex(&source).is_err(), "{name} wasn't formatted");
            continue;
        };
        formatted += 1;
        // A book example that shows wrong indentation gets it repaired.
        if lexer::lex(&source).is_ok() {
            assert_eq!(meaning(&tidy), meaning(&source), "{name}");
        }
        assert_eq!(
            layout::format(&tidy).unwrap(),
            tidy,
            "{name}, a second time"
        );
    }
    assert!(formatted > 300, "only {formatted} were formatted");
}
