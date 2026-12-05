//! Problems found in user code, and how they are shown.
//!
//! Every stage reports problems the same way, in the README style:
//! where it happened, what went wrong, why, and a likely fix.

/// A place in the source: 1-based line and column, counted in characters.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Span {
    /// Which file: 0 is the program that was run, and each brought file has its own number.
    pub file: usize,
    pub line: usize,
    pub column: usize,
    /// How many characters the span covers.
    pub length: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    /// The file the problem is in, as in `Span::file`.
    pub file: usize,
    pub line: usize,
    pub column: usize,
    /// How many characters to underline, starting at `column`.
    pub length: usize,
    /// What went wrong, then why.
    pub message: String,
    /// A corrected version the user probably meant.
    pub suggestion: Option<String>,
}

impl Diagnostic {
    pub fn new(span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            file: span.file,
            line: span.line,
            column: span.column,
            length: span.length,
            message: message.into(),
            suggestion: None,
        }
    }

    pub fn suggest(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    /// Formats the problem in the README style: where, what, why, and a fix.
    pub fn render(&self, file_name: &str, source: &str) -> String {
        let line_text = source
            .lines()
            .nth(self.line.saturating_sub(1))
            .unwrap_or("");
        // Keep tabs so the carets line up with the source line.
        let padding: String = line_text
            .chars()
            .take(self.column.saturating_sub(1))
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let carets = "^".repeat(self.length.max(1));

        let mut out = format!(
            "Problem on line {} of {}:\n\n    {}\n    {}{}\n{}\n",
            self.line, file_name, line_text, padding, carets, self.message
        );
        if let Some(suggestion) = &self.suggestion {
            out.push_str(&format!("\nDid you mean:  {suggestion}\n"));
        }
        out
    }
}

/// Whether problems written to standard error get colors: only in a terminal, and
/// never when `NO_COLOR` is set.
pub fn colors_on_stderr() -> bool {
    use std::io::IsTerminal;
    std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

/// Problems as `render` writes them, with colors for a terminal: "Problem" in red,
/// the `^^^` under the mistake in red, and "Did you mean:" in green. The words stay
/// the same, so nothing is lost without color.
pub fn paint(report: &str) -> String {
    const RED: &str = "\x1b[1;31m";
    const GREEN: &str = "\x1b[1;32m";
    const PLAIN: &str = "\x1b[0m";
    let mut out = String::with_capacity(report.len() + 64);
    for line in report.split_inclusive('\n') {
        let (text, end) = match line.strip_suffix('\n') {
            Some(text) => (text, "\n"),
            None => (line, ""),
        };
        let marker = text.trim_start();
        if let Some(rest) = text.strip_prefix("Problem") {
            out.push_str(&format!("{RED}Problem{PLAIN}{rest}{end}"));
        } else if let Some(rest) = text.strip_prefix("Did you mean:") {
            out.push_str(&format!("{GREEN}Did you mean:{PLAIN}{rest}{end}"));
        } else if !marker.is_empty() && marker.chars().all(|c| c == '^') {
            let indent = &text[..text.len() - marker.len()];
            out.push_str(&format!("{indent}{RED}{marker}{PLAIN}{end}"));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// `paint`, when standard error is a terminal that takes colors.
pub fn for_stderr(report: &str) -> String {
    if colors_on_stderr() {
        paint(report)
    } else {
        report.to_string()
    }
}

/// Finds the candidate closest to `word`, if it is close enough to be a typo.
pub fn closest_match<'a>(
    word: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let limit = (word.chars().count() / 3).max(1);
    candidates
        .into_iter()
        .map(|candidate| (edit_distance(word, candidate), candidate))
        .filter(|(distance, _)| *distance <= limit)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Levenshtein distance, where swapping two neighbouring letters counts as one edit.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in table.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in table[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (table[i - 1][j] + 1)
                .min(table[i][j - 1] + 1)
                .min(table[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(table[i - 2][j - 2] + 1);
            }
            table[i][j] = best;
        }
    }
    table[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_colors_the_problem_the_marker_and_the_fix() {
        let report = "Problem on line 1 of a.quill:\n\n    say foo\n        ^^^\nfoo isn't a value.\n\nDid you mean:  say food\n";
        let painted = paint(report);
        assert!(painted.starts_with("\x1b[1;31mProblem\x1b[0m on line 1 of a.quill:\n"));
        assert!(painted.contains("\n        \x1b[1;31m^^^\x1b[0m\n"));
        assert!(painted.contains("\x1b[1;32mDid you mean:\x1b[0m  say food\n"));
        assert!(painted.contains("\nfoo isn't a value.\n"));
        let unpainted = painted
            .replace("\x1b[1;31m", "")
            .replace("\x1b[1;32m", "")
            .replace("\x1b[0m", "");
        assert_eq!(unpainted, report);
    }

    #[test]
    fn finds_typos() {
        assert_eq!(edit_distance("visits", "vistis"), 1);
        assert_eq!(closest_match("vistis", ["visits", "name"]), Some("visits"));
        assert_eq!(closest_match("greting", ["greeting"]), Some("greeting"));
        assert_eq!(closest_match("rnu", ["run", "check"]), Some("run"));
    }

    #[test]
    fn ignores_names_that_are_too_different() {
        assert_eq!(closest_match("x", ["name", "total"]), None);
        assert_eq!(closest_match("price", ["greeting"]), None);
    }

    #[test]
    fn renders_without_suggestion() {
        let diagnostic = Diagnostic::new(
            Span {
                file: 0,
                line: 1,
                column: 5,
                length: 3,
            },
            "Something is wrong.\nHere is why.",
        );
        assert_eq!(
            diagnostic.render("a.quill", "say foo"),
            "Problem on line 1 of a.quill:\n\n    say foo\n        ^^^\nSomething is wrong.\nHere is why.\n"
        );
    }
}
