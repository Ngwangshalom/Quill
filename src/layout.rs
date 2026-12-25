//! `quill format`: gives a program Quill's standard layout.
//!
//! It only moves space around. Every piece of code and every comment is copied from the
//! source as it was written, and the result is read again to make sure that Quill still
//! sees the same program. If it doesn't, the source is left as it was.

use crate::diagnostic::{Diagnostic, Span};
use crate::lexer::{lex, Piece, Token, TokenKind};

/// The spaces between the end of a line of code and a comment that has no place of its own.
const COMMENT_GAP: usize = 2;

/// `source` in the standard layout, or the first thing in it that Quill can't read.
pub fn format(source: &str) -> Result<String, Diagnostic> {
    // Blocks that move in by 4 spaces, or by a tab, can't be read until they are repaired.
    let (source_lines, tokens) = match lex(source) {
        Ok(tokens) => (lines_of(source), tokens),
        Err(problem) => {
            let repaired = repair_indentation(&lines_of(source)).ok_or_else(|| problem.clone())?;
            // A mistake elsewhere is shown at its place in the file as it is written.
            let tokens = lex(&repaired.join("\n")).map_err(|_| problem)?;
            (repaired, tokens)
        }
    };

    let mut by_line: Vec<Vec<&Token>> = vec![Vec::new(); source_lines.len()];
    for token in &tokens {
        let marker = matches!(
            token.kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::EndOfFile
        );
        if let (false, Some(line)) = (marker, by_line.get_mut(token.line.wrapping_sub(1))) {
            line.push(token);
        }
    }

    let mut out: Vec<String> = Vec::new();
    let mut above = 0;
    for (index, line) in source_lines.iter().enumerate() {
        let pieces = &by_line[index];
        if line.trim().is_empty() {
            // One blank line is a pause. More say nothing extra, and none open a file.
            if out.last().is_some_and(|last| !last.is_empty()) {
                out.push(String::new());
            }
            continue;
        }
        if pieces.is_empty() {
            let below = by_line[index + 1..]
                .iter()
                .position(|pieces| !pieces.is_empty())
                .map_or(0, |ahead| indentation(&source_lines[index + 1 + ahead]));
            let indent = comment_indent(line, above, below);
            out.push(format!("{}{}", " ".repeat(indent), comment(line.trim())));
            continue;
        }
        above = indentation(line);
        out.push(code_line(line, above, pieces));
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    let ending = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut formatted = out.join(ending);
    if !formatted.is_empty() {
        formatted.push_str(ending);
    }

    let same =
        lex(&formatted).is_ok_and(|after| same_pieces(&pieces_of(&after), &pieces_of(&tokens)));
    if same {
        Ok(formatted)
    } else {
        Err(Diagnostic::new(
            Span {
                file: 0,
                line: 1,
                column: 1,
                length: 1,
            },
            "Quill couldn't format this file without changing what it means, so it left the file alone.\n\
             This is a mistake in Quill, not in your program. Please report it with the file.",
        ))
    }
}

/// The lines of a file, without their endings.
fn lines_of(source: &str) -> Vec<String> {
    source.lines().map(str::to_string).collect()
}

fn same_pieces(left: &[&TokenKind], right: &[&TokenKind]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| match (left, right) {
                // Values inside text remember their line, which may have moved.
                (TokenKind::Template(left), TokenKind::Template(right)) => {
                    left.len() == right.len()
                        && left.iter().zip(right).all(|pair| match pair {
                            (
                                Piece::Code { source: left, .. },
                                Piece::Code { source: right, .. },
                            ) => left == right,
                            (left, right) => left == right,
                        })
                }
                (left, right) => left == right,
            })
}

/// What Quill reads, without where it stands. Blank lines don't count.
fn pieces_of(tokens: &[Token]) -> Vec<&TokenKind> {
    let mut kinds: Vec<&TokenKind> = Vec::new();
    for token in tokens {
        // Where a block ends among blank lines and comments makes no difference.
        let after_newline = kinds
            .iter()
            .rev()
            .find(|kind| !matches!(kind, TokenKind::Dedent))
            .is_none_or(|kind| **kind == TokenKind::Newline);
        let at_the_end = token.kind == TokenKind::EndOfFile;
        if token.kind == TokenKind::Newline && after_newline {
            continue;
        }
        if at_the_end && !after_newline {
            kinds.push(&TokenKind::Newline);
        }
        kinds.push(&token.kind);
    }
    // The last line may end with or without a new line, before the open blocks close.
    let is_end = |kind: &&TokenKind| {
        matches!(
            kind,
            TokenKind::Newline | TokenKind::Dedent | TokenKind::EndOfFile
        )
    };
    while kinds.last().is_some_and(is_end) {
        kinds.pop();
    }
    kinds
}

fn indentation(line: &str) -> usize {
    line.chars().take_while(|c| matches!(c, ' ' | '\t')).count()
}

/// Every block moved in by 2 spaces, when the lines show clearly where each block starts and
/// ends. `None` when they don't: tabs next to spaces, or a line that matches none above it.
fn repair_indentation(lines: &[String]) -> Option<Vec<String>> {
    let mut open = vec![0];
    let mut mark = None;
    let mut repaired = Vec::with_capacity(lines.len());
    for line in lines {
        let code = line.trim_start_matches([' ', '\t']);
        let is_example = code
            .strip_prefix("---")
            .is_some_and(|rest| rest.trim_start().starts_with("example:"));
        if code.trim().is_empty() || (code.starts_with("--") && !is_example) {
            repaired.push(line.clone());
            continue;
        }
        let space = &line[..line.len() - code.len()];
        if let Some(first) = space.chars().next() {
            if space.chars().any(|c| c != first) || *mark.get_or_insert(first) != first {
                return None;
            }
        }
        let width = space.len();
        if open.last().is_some_and(|last| width > *last) {
            open.push(width);
        } else {
            while open.last().is_some_and(|last| *last > width) {
                open.pop();
            }
            if open.last() != Some(&width) {
                return None;
            }
        }
        repaired.push(format!("{}{code}", "  ".repeat(open.len() - 1)));
    }
    Some(repaired)
}

/// Where a line that is only a comment starts. It belongs to the code below it, unless it
/// already lines up with a block that ends there.
fn comment_indent(line: &str, above: usize, below: usize) -> usize {
    let own = indentation(line);
    let fits = !line.starts_with('\t') && own.is_multiple_of(2) && own > below && own <= above;
    if fits {
        own
    } else {
        below
    }
}

/// `--note` as `-- note`. Doc comments and lines of dashes stay as they are.
fn comment(text: &str) -> String {
    match text.strip_prefix("--") {
        Some(note) if note.starts_with(|c: char| !c.is_whitespace() && c != '-') => {
            format!("-- {note}")
        }
        _ => text.to_string(),
    }
}

fn code_line(line: &str, indent: usize, pieces: &[&Token]) -> String {
    let chars: Vec<char> = line.chars().collect();
    let written = |from: usize, to: usize| -> String {
        chars
            .get(from..to.min(chars.len()))
            .unwrap_or_default()
            .iter()
            .collect()
    };
    let mut out = " ".repeat(indent);
    let mut end = indent;
    for (index, piece) in pieces.iter().enumerate() {
        let start = piece.column - 1;
        if index > 0 && space_before(pieces, index) {
            out.push(' ');
        }
        if piece.kind == TokenKind::Example {
            out.push_str("--- example:");
        } else {
            out.push_str(&written(start, start + piece.length));
        }
        end = start + piece.length;
    }
    let rest = written(end, chars.len());
    if !rest.trim().is_empty() {
        // Comments that stand under each other keep their column.
        let column = end + indentation(&rest);
        let width = out.chars().count();
        let gap = if column > width {
            column - width
        } else {
            COMMENT_GAP
        };
        out.push_str(&" ".repeat(gap));
        out.push_str(&comment(rest.trim()));
    }
    out
}

/// Whether a space goes between a piece of code and the one before it.
fn space_before(pieces: &[&Token], index: usize) -> bool {
    let (before, piece) = (pieces[index - 1], pieces[index]);
    let gap = piece.column > before.column + before.length;
    match (&before.kind, &piece.kind) {
        (TokenKind::Dot | TokenKind::DotDot | TokenKind::LeftParen, _) => false,
        (
            _,
            TokenKind::Dot
            | TokenKind::DotDot
            | TokenKind::RightParen
            | TokenKind::Comma
            | TokenKind::Colon,
        ) => false,
        // `double(4)` is a call and `hash (4)` a tool, so this is the writer's to say.
        (TokenKind::Identifier(_), TokenKind::LeftParen) => gap,
        (TokenKind::Minus, _) => !is_sign(pieces, index - 1),
        // `true/false` is one kind.
        (TokenKind::True, TokenKind::Slash) => {
            !matches!(pieces.get(index + 1), Some(next) if next.kind == TokenKind::False)
        }
        (TokenKind::Slash, TokenKind::False) => {
            !(index >= 2 && pieces[index - 2].kind == TokenKind::True)
        }
        // `20% of fee`, but `n % 2`.
        (_, TokenKind::Percent) => {
            !matches!(pieces.get(index + 1), Some(next) if next.kind == TokenKind::Of)
        }
        _ => true,
    }
}

/// Whether the `-` at `index` belongs to the number after it, as in `x = -5`, and isn't
/// between two values, as in `x - 5`.
fn is_sign(pieces: &[&Token], index: usize) -> bool {
    let Some(before) = index.checked_sub(1).map(|before| pieces[before]) else {
        return true;
    };
    // A field may have the name of any word: `event.type - 1`.
    if index >= 2 && pieces[index - 2].kind == TokenKind::Dot {
        return false;
    }
    match &before.kind {
        TokenKind::Text(_)
        | TokenKind::Template(_)
        | TokenKind::Number(_)
        | TokenKind::RightParen
        | TokenKind::True
        | TokenKind::False
        | TokenKind::Missing
        | TokenKind::Today
        | TokenKind::Now => false,
        // `random -5..5` starts with a sign, but `total - 5` has two values. Some of these
        // words may be names too, so the writer's space decides.
        TokenKind::Identifier(word) => {
            let minus = pieces[index];
            let spaced = minus.column > before.column + before.length;
            let touches = pieces
                .get(index + 1)
                .is_some_and(|next| next.column == minus.column + minus.length);
            matches!(
                word.as_str(),
                "random" | "seed" | "up" | "down" | "by" | "to" | "into" | "from" | "between"
            ) && spaced
                && touches
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn becomes(source: &str, expected: &str) {
        let formatted = format(source).unwrap_or_else(|problem| panic!("{source}\n{problem:?}"));
        assert_eq!(formatted, expected);
        assert_eq!(
            format(&formatted).unwrap(),
            formatted,
            "a second time changed it"
        );
    }

    #[test]
    fn space_between_the_pieces_of_a_line() {
        for (written, expected) in [
            ("x=1+2*3", "x = 1 + 2 * 3"),
            ("say   \"a   b\"", "say \"a   b\""),
            ("say \"{ a+1 }\"", "say \"{ a+1 }\""),
            ("x = - 5", "x = -5"),
            ("x = a-5", "x = a - 5"),
            ("x = a -5", "x = a - 5"),
            ("x = (a)-b", "x = (a) - b"),
            ("x = ( 1+2 )*-3", "x = (1 + 2) * -3"),
            ("say list 1 ,2,  -3", "say list 1, 2, -3"),
            ("say random -5..5", "say random -5..5"),
            ("say double( 4 )", "say double(4)"),
            ("say hash (name)", "say hash (name)"),
            ("say not(a)", "say not (a)"),
            ("say a . b", "say a.b"),
            ("say event.type-1", "say event.type - 1"),
            ("say 20 % of fee", "say 20% of fee"),
            ("say n%2", "say n % 2"),
            ("check a==b", "check a == b"),
            ("---example:a==b", "--- example: a == b"),
        ] {
            becomes(written, &format!("{expected}\n"));
        }
        becomes(
            "fn f(n:number where 1 .. 5,ok:true / false)->text\n  return \"a\"\n",
            "fn f(n: number where 1..5, ok: true/false) -> text\n  return \"a\"\n",
        );
        becomes("for i in 1 .. 3\n  say i\n", "for i in 1..3\n  say i\n");
    }

    #[test]
    fn blank_lines_and_line_ends() {
        becomes("\n\nsay 1  \n\n\n\nsay 2\n\n\n", "say 1\n\nsay 2\n");
        becomes(
            "say 1\n\n\nsay \"a {b} {c + 1}\"\n",
            "say 1\n\nsay \"a {b} {c + 1}\"\n",
        );
        becomes("say 1", "say 1\n");
        becomes("", "");
        becomes("\n\n", "");
        // A Windows file stays one.
        becomes("say  1\r\n\r\n\r\nsay 2\r\n", "say 1\r\n\r\nsay 2\r\n");
    }

    #[test]
    fn comments_stay_with_their_code() {
        becomes(
            "--note\n---- x ----\n--- doc\nsay 1",
            "-- note\n---- x ----\n--- doc\nsay 1\n",
        );
        // Comments under each other keep their column; one that no longer fits gets a gap.
        becomes(
            "a = 1    -- one\nbb = 22  -- two\nccc=3 --three\n",
            "a = 1    -- one\nbb = 22  -- two\nccc = 3  -- three\n",
        );
        becomes("say \"é\"  -- note\n", "say \"é\"  -- note\n");
        becomes(
            "for i in 1..2\n      -- inside\n  say i\n  -- still inside\n    -- after\n-- after\nsay 1\n",
            "for i in 1..2\n  -- inside\n  say i\n  -- still inside\n-- after\n-- after\nsay 1\n",
        );
        becomes("say 1\n  -- the end", "say 1\n-- the end\n");
    }

    #[test]
    fn blocks_move_in_by_two_spaces() {
        let wanted = "for i in 1..2\n  when\n    i > 1 -> say i\n  say 0\nsay 1\n";
        becomes(
            "for i in 1..2\n    when\n        i > 1 -> say i\n    say 0\nsay 1\n",
            wanted,
        );
        becomes(
            "for i in 1..2\n\twhen\n\t\ti > 1 -> say i\n\tsay 0\nsay 1\n",
            wanted,
        );
    }

    #[test]
    fn a_file_it_cannot_read_is_a_problem() {
        // Which block does the last line belong to?
        let unclear = format("for i in 1..2\n    say i\n  say 0\n").unwrap_err();
        assert_eq!(unclear.line, 2);
        let mixed = format("for i in 1..2\n \tsay i\n").unwrap_err();
        assert!(mixed.message.contains("mix of tabs and spaces"));
        // The mistake is shown where it is, not where the repair would move it.
        let text = format("say 1\nsay \"open\n").unwrap_err();
        assert_eq!((text.line, text.column), (2, 5));
    }
}
