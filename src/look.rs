//! What an editor shows about the name under the cursor, and where that name was made.
//!
//! The checker already knows every value's kind and the line that created it. This module
//! finds the name at a position and puts what the checker knows into words.

use std::path::Path;

use crate::bring;
use crate::checker::{self, program_types, with_a, FieldKind, Kind, KnownType, Origin, Seen, What};
use crate::diagnostic::Span;
use crate::lexer::{self, TokenKind};
use crate::parser::{Program, Statement};

/// What Quill knows about the name at one position.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The name itself, in the file that was asked about.
    pub span: Span,
    /// What it is, as Markdown.
    pub about: String,
    /// Where it was made. Absent for what Quill itself gives.
    pub made: Option<Place>,
}

/// A place in one of the program's files.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// The brought file it is in. Absent for the file that was asked about.
    pub file: Option<bring::File>,
    pub span: Span,
}

/// Looks up the name at `line` and `column` (both 1-based, in characters) of the program
/// in `path`. `None` when no name is there, or when Quill can't read the program.
pub fn at(path: &str, source: &str, line: usize, column: usize) -> Option<Look> {
    let (program, files) = bring::load(path, source);
    let program = program.ok()?;
    let types = program_types(&program);
    let found = name_at(&program, line, column)
        .or_else(|| type_at(source, &types, line, column))
        .or_else(|| brought_at(&program, path, &files, line, column))?;
    let place = |span: Span| Place {
        file: match span.file {
            0 => None,
            file => files.get(file).cloned(),
        },
        span,
    };
    let mut about = words(&found, &types);
    if let Some(shown) = found.made.filter(|_| shows_its_line(&found.what)) {
        let same_line = shown.file == 0 && shown.line == found.span.line;
        let written = files
            .get(shown.file)
            .and_then(|file| file.source.lines().nth(shown.line - 1))
            .map(str::trim)
            // Three backticks would end the block early.
            .filter(|written| !same_line && !written.contains("```"));
        if let Some(written) = written {
            about = format!("```quill\n{written}\n```\n\n{about}");
        }
    }
    if let Some(made) = found.made.filter(|made| made.file != 0) {
        if let Some(name) = files
            .get(made.file)
            .and_then(|file| Path::new(&file.path).file_name())
        {
            about.push_str(&format!("\n\nFrom {}.", name.to_string_lossy()));
        }
    }
    Some(Look {
        span: found.span,
        about,
        made: found.made.map(place),
    })
}

/// The smallest name that covers the position. A cursor right after a name counts too.
fn name_at(program: &Program, line: usize, column: usize) -> Option<Seen> {
    checker::names_seen(program)
        .into_iter()
        .filter(|seen| covers(seen.span, line, column))
        .min_by_key(|seen| {
            (
                column == seen.span.column + seen.span.length,
                seen.span.length,
            )
        })
}

fn covers(span: Span, line: usize, column: usize) -> bool {
    span.file == 0
        && span.line == line
        && (span.column..=span.column + span.length).contains(&column)
}

/// The name of a type, wherever it is written: `-> Booking`, `list of Booking`.
fn type_at(source: &str, types: &[KnownType], line: usize, column: usize) -> Option<Seen> {
    lexer::lex(source).ok()?.into_iter().find_map(|token| {
        let TokenKind::Identifier(name) = &token.kind else {
            return None;
        };
        if !covers(token.span(), line, column) {
            return None;
        }
        let known = types.iter().find(|known| &known.name == name)?;
        Some(Seen {
            name: name.clone(),
            span: token.span(),
            made: (known.span.line > 0).then_some(known.span),
            what: What::Type,
        })
    })
}

/// The file a `bring` line names: its first line.
fn brought_at(
    program: &Program,
    path: &str,
    files: &[bring::File],
    line: usize,
    column: usize,
) -> Option<Seen> {
    program.statements.iter().find_map(|statement| {
        let Statement::Bring {
            target,
            quoted,
            target_span,
            ..
        } = statement
        else {
            return None;
        };
        if !covers(*target_span, line, column) {
            return None;
        }
        let folder = Path::new(path).parent().unwrap_or(Path::new(""));
        let names = if *quoted {
            vec![target.clone()]
        } else {
            vec![
                format!("{target}{}", crate::EXTENSION),
                format!("{target}{}", crate::OLD_EXTENSION),
            ]
        };
        let file = files.iter().skip(1).position(|file| {
            names
                .iter()
                .any(|name| bring::shown(&folder.join(name)) == file.path)
        })? + 1;
        Some(Seen {
            name: target.clone(),
            span: *target_span,
            made: Some(Span {
                file,
                line: 1,
                column: 1,
                length: 0,
            }),
            what: What::File,
        })
    })
}

/// Whether the line that made it says more than the words do.
fn shows_its_line(what: &What) -> bool {
    match what {
        What::Value { origin, .. } => !matches!(origin, Origin::Result(_)),
        What::Function { .. } | What::Field(_) => true,
        What::Type | What::Choice(_) | What::File => false,
    }
}

fn words(seen: &Seen, types: &[KnownType]) -> String {
    let name = &seen.name;
    match &seen.what {
        What::Value {
            kind,
            mutable,
            origin,
        } => {
            let from = match origin {
                Origin::Line if *mutable => " It was created with `var`, so `set` can change it.",
                Origin::Line | Origin::Loop | Origin::Found => "",
                Origin::Field(_) => " It is a field of each record in the list.",
                Origin::Item => " It is each item of the list, one at a time.",
                Origin::Parameter(function) if function.starts_with(crate::parser::ROUTE) => {
                    " The request gives it."
                }
                Origin::Parameter(function) => {
                    return format!(
                        "{} It is a parameter of `{function}`.{}",
                        value_words(name, kind, types),
                        parts(kind, types)
                    )
                }
                Origin::Reason(failure) => {
                    return format!("`{name}` is text: the reason of the failure `{failure}`.")
                }
                Origin::Result(function) => {
                    return format!(
                        "{} It is what `{function}` gives back.{}",
                        value_words(name, kind, types),
                        parts(kind, types)
                    )
                }
            };
            format!(
                "{}{from}{}",
                value_words(name, kind, types),
                parts(kind, types)
            )
        }
        What::Field(kind) => format!("{}{}", value_words(name, kind, types), parts(kind, types)),
        What::Function {
            result,
            fails,
            written,
        } => {
            let mut about = match written {
                Some(written) => format!("```quill\n{written}\n```\n\n"),
                None => String::new(),
            };
            match result {
                Some(kind) => {
                    about.push_str(&format!("`{name}` gives back {}.", phrase(kind, types)))
                }
                None => about.push_str(&format!("`{name}` gives nothing back.")),
            }
            if !fails.is_empty() {
                let fails: Vec<String> = fails.iter().map(|fail| format!("`{fail}`")).collect();
                about.push_str(&format!(" It can fail with {}.", fails.join(" or ")));
            }
            if let Some(kind) = result {
                about.push_str(&parts(kind, types));
            }
            about
        }
        What::Type => match types.iter().find(|known| &known.name == name) {
            Some(known) if !known.choices.is_empty() => {
                format!("`{name}` is one of {}.", known.choices.join(", "))
            }
            Some(known) if !known.fields.is_empty() => {
                let fields: Vec<String> = known
                    .fields
                    .iter()
                    .map(|field| {
                        let rule = field.rule.as_ref().map(|rule| format!(" {rule}"));
                        format!(
                            "- `{}`: {}{}",
                            field.name,
                            field.kind.written(),
                            rule.unwrap_or_default()
                        )
                    })
                    .collect();
                format!("`{name}` is a type. Its fields:\n\n{}", fields.join("\n"))
            }
            _ => format!("`{name}` is a type."),
        },
        What::Choice(type_name) => {
            let all = types
                .iter()
                .find(|known| &known.name == type_name)
                .map(|known| known.choices.join(", "))
                .unwrap_or_default();
            format!("`{name}` is a choice of `{type_name}`, which is one of {all}.")
        }
        What::File => format!("Brings the functions and types of `{name}` into this file."),
    }
}

fn value_words(name: &str, kind: &Kind, types: &[KnownType]) -> String {
    match kind {
        Kind::Unknown => format!("Quill can't tell the kind of `{name}` yet."),
        kind => format!("`{name}` is {}.", phrase(kind, types)),
    }
}

/// The kind in a sentence: `a number`, `a list of Booking`.
fn phrase(kind: &Kind, types: &[KnownType]) -> String {
    match kind {
        Kind::Text => "text".to_string(),
        Kind::Bool => "true or false".to_string(),
        Kind::Money(code) => format!("money in {code}"),
        Kind::Maybe(inner) => format!("a maybe: {}, or missing", phrase(inner, types)),
        Kind::Unknown => "a value".to_string(),
        kind => with_a(&item(kind, types)),
    }
}

/// The kind the way Quill code writes it, with a type's name where the fields are a type's.
fn item(kind: &Kind, types: &[KnownType]) -> String {
    match kind {
        Kind::Text => "text".to_string(),
        Kind::Number => "number".to_string(),
        Kind::Bool => "true/false".to_string(),
        Kind::Money(code) => code.clone(),
        Kind::Date => "date".to_string(),
        Kind::Time => "time".to_string(),
        Kind::Duration => "duration".to_string(),
        Kind::Choice(name) => name.clone(),
        Kind::List(inner) => match inner.as_ref() {
            Kind::Record(fields) if type_of(fields, types).is_none() => {
                "list of records".to_string()
            }
            Kind::Unknown => "list".to_string(),
            inner => format!("list of {}", item(inner, types)),
        },
        Kind::Maybe(inner) => format!("maybe {}", item(inner, types)),
        Kind::Record(fields) => match type_of(fields, types) {
            Some(known) => known.name.clone(),
            None => "record".to_string(),
        },
        Kind::Unknown => "value".to_string(),
    }
}

/// The type whose fields these are. A record's kind doesn't keep its type's name, but each
/// field keeps where it was written.
fn type_of<'t>(fields: &[FieldKind], types: &'t [KnownType]) -> Option<&'t KnownType> {
    types.iter().find(|known| {
        known.span.line > 0
            && !known.fields.is_empty()
            && known.fields.len() == fields.len()
            && known
                .fields
                .iter()
                .zip(fields)
                .all(|(written, field)| written.name_span == field.span)
    })
}

/// The fields of a record, or of each record in a list, or the choices of a choice.
fn parts(kind: &Kind, types: &[KnownType]) -> String {
    let mut inner = kind;
    let mut each = false;
    loop {
        match inner {
            Kind::List(item) => {
                each = true;
                inner = item;
            }
            Kind::Maybe(item) => inner = item,
            _ => break,
        }
    }
    match inner {
        Kind::Record(fields) if !fields.is_empty() => {
            let listed: Vec<String> = fields
                .iter()
                .map(|field| format!("- `{}`: {}", field.name, item(&field.kind, types)))
                .collect();
            format!(
                "\n\n{}\n\n{}",
                if each { "Each one has:" } else { "Its fields:" },
                listed.join("\n")
            )
        }
        Kind::Choice(name) => types
            .iter()
            .find(|known| &known.name == name)
            .map(|known| format!("\n\n`{name}` is one of {}.", known.choices.join(", ")))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks up the place marked with `^`, which stands right before a letter.
    fn look(marked: &str) -> Option<Look> {
        let before = marked.split('^').next().unwrap();
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        at("example.quill", &marked.replacen('^', "", 1), line, column)
    }

    fn about(marked: &str) -> String {
        look(marked).expect("something to say").about
    }

    fn made(marked: &str) -> Option<(usize, usize)> {
        let made = look(marked).expect("something to say").made?;
        Some((made.span.line, made.span.column))
    }

    #[test]
    fn a_value_shows_its_kind_and_the_line_that_made_it() {
        let program = "var total = 5 USD\nset total = ^total + 1 USD\n";
        assert_eq!(
            about(program),
            "```quill\nvar total = 5 USD\n```\n\n`total` is money in USD. It was created with \
             `var`, so `set` can change it."
        );
        assert_eq!(made(program), Some((1, 5)));
        // Where it is made, its line is already on the screen.
        assert_eq!(about("^price = 3\n"), "`price` is a number.");
    }

    #[test]
    fn a_name_inside_text_is_found() {
        assert_eq!(made("name = \"Amina\"\nsay \"🪶 {^name}\"\n"), Some((1, 1)));
        assert_eq!(look("name = \"Amina\"\nsay \"^name\"\n"), None);
    }

    #[test]
    fn a_cursor_right_after_a_name_counts() {
        assert_eq!(
            about("price = 3\nsay price^\n").lines().last(),
            Some("`price` is a number.")
        );
    }

    #[test]
    fn a_function_shows_what_it_gives_back_and_how_it_fails() {
        let function = "fn charge(n: number) -> maybe number\n  fails Declined, Down\n  \
                        when\n    n > 5 -> fail Declined\n    n > 4 -> fail Down\n  \
                        return found ^n\n";
        assert_eq!(
            about(function).lines().last(),
            Some("`n` is a number. It is a parameter of `charge`.")
        );
        let called = function.replace('^', "")
            + "x = ^charge(1)\n  on Declined -> say \"no\"\n  on Down -> say \"down\"\n";
        assert_eq!(
            about(&called).lines().last(),
            Some(
                "`charge` gives back a maybe: a number, or missing. It can fail with \
                 `Declined` or `Down`."
            )
        );
        assert_eq!(made(&called), Some((1, 4)));
    }

    #[test]
    fn quills_own_function_shows_how_to_call_it() {
        let found = look("permit read \"notes.txt\"\nnotes = ^read_file(\"notes.txt\")\n  on NotFound -> say \"no\"\n")
            .expect("something to say");
        assert!(
            found.about.starts_with("```quill\nread_file("),
            "{}",
            found.about
        );
        assert_eq!(found.made, None);
    }

    const BOOKING: &str = "type Status is one of pending, paid\n\
                           type Booking\n  guests: whole number where 1..500\n  status: Status\n";

    #[test]
    fn a_type_and_its_fields_lead_to_where_they_are_written() {
        let with = |rest: &str| format!("{BOOKING}{rest}");
        let list = with("fn first_ones(all: list of ^Booking) -> number\n  return 1\n");
        assert_eq!(made(&list), Some((2, 6)));
        assert_eq!(
            about(&list),
            "`Booking` is a type. Its fields:\n\n- `guests`: whole number where 1..500\n\
             - `status`: Status"
        );
        let field = with("one = Booking guests = 2, status = Status.paid\nsay one.^guests\n");
        assert_eq!(made(&field), Some((3, 3)));
        let whole = with("one = Booking guests = 2, status = Status.paid\nsay ^one.guests\n");
        assert!(
            about(&whole).contains("`one` is a Booking."),
            "{}",
            about(&whole)
        );
        let filtered = with(
            "all = list Booking guests = 2, status = Status.paid\nsay count of (all where ^guests > 1)\n",
        );
        assert_eq!(made(&filtered), Some((3, 3)));
    }

    #[test]
    fn a_choice_leads_to_its_type_line() {
        let program = format!("{BOOKING}x = Status.^paid\n");
        assert_eq!(made(&program), Some((1, 32)));
        assert_eq!(
            about(&program),
            "`paid` is a choice of `Status`, which is one of pending, paid."
        );
        let case =
            format!("{BOOKING}x = Status.paid\nwhen x\n  ^paid -> say 1\n  pending -> say 2\n");
        assert_eq!(made(&case), Some((1, 32)));
    }

    #[test]
    fn it_and_result_say_what_they_are() {
        let filtered = "prices = list 1, 2\nsay count of (prices where ^it > 1)\n";
        assert!(about(filtered).contains("each item of the list"));
        assert_eq!(made(filtered), None);
        let ensured = "fn one() -> number\n  ensure ^result > 0\n  return 1\n";
        assert_eq!(
            about(ensured),
            "`result` is a number. It is what `one` gives back."
        );
    }

    #[test]
    fn a_route_gives_its_parameters_but_its_path_is_not_a_name() {
        let route = |path: &str, answer: &str| {
            format!("bring web\nroute GET \"{path}\"\n  respond 200, \"Hi, {{{answer}}}\"\n")
        };
        let used = route("/hello/{name}", "^name");
        assert_eq!(made(&used), Some((2, 11)));
        assert_eq!(
            about(&used).lines().last(),
            Some("`name` is text. The request gives it.")
        );
        assert_eq!(look(&route("/^hello/{name}", "name")), None);
    }

    #[test]
    fn a_problem_elsewhere_does_not_hide_the_rest() {
        assert_eq!(
            made("price = 3\nsay nothing_here\nsay ^price\n"),
            Some((1, 1))
        );
    }

    #[test]
    fn there_is_nothing_to_say_about_words_blanks_or_broken_programs() {
        assert_eq!(look("^say 1\n"), None);
        assert_eq!(look("say 1\n^\n"), None);
        assert_eq!(look("say ^unknown\n"), None);
        assert_eq!(look("price = 3\nsay ^price\nsay \"never ends\n"), None);
        assert_eq!(at("example.quill", "say 1\n", 40, 9), None);
    }

    #[test]
    fn a_brought_file_is_named_and_reached() {
        let folder = std::env::temp_dir().join(format!("quill-look-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let billing = "fn double(n: number) -> number\n  return n * 2\n";
        std::fs::write(folder.join("billing.quill"), billing).unwrap();
        let main = folder.join("main.quill").to_string_lossy().into_owned();
        let source = "bring billing\nsay double(2)\n";

        let called = at(&main, source, 2, 5).expect("double");
        assert!(
            called.about.contains("fn double(n: number)"),
            "{}",
            called.about
        );
        assert!(
            called.about.ends_with("From billing.quill."),
            "{}",
            called.about
        );
        let made = called.made.expect("a place");
        assert_eq!((made.span.line, made.span.column), (1, 4));
        assert_eq!(made.file.map(|file| file.source), Some(billing.to_string()));

        let brought = at(&main, source, 1, 7)
            .expect("billing")
            .made
            .expect("a place");
        assert!(brought.file.unwrap().path.ends_with("billing.quill"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
