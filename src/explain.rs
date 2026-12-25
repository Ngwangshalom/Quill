//! `quill explain`: says how Quill read one line.

use crate::bring::File;
use crate::checker::{self, KnownValue};
use crate::diagnostic::Diagnostic;
use crate::lexer;
use crate::parser::{self, Arm, Contract, Expr, ExprKind, Program, Statement, TextTool, ValueArm};

/// Describes line `line` (1-based) of `source`, a program with no file of its own.
pub fn explain(source: &str, line: usize) -> String {
    explain_file("example.quill", source, line)
}

/// Describes line `line` (1-based) of the program in `path`, with the files it brings.
///
/// The caller checks that the line exists. The report says what each piece
/// means, and, when this line has a problem, why Quill stopped.
pub fn explain_file(path: &str, source: &str, line: usize) -> String {
    let line_text = source.lines().nth(line.saturating_sub(1)).unwrap_or("");
    let header = format!("Line {line}:  {line_text}\n");

    let tokens = match lexer::lex(source) {
        Ok(tokens) => tokens,
        Err(problem) => {
            return if problem.line == line {
                stopped(
                    &header,
                    &problem_text(&problem.message, &problem.suggestion),
                )
            } else {
                blocked(&header, problem.line)
            };
        }
    };

    let program = match parser::parse(&tokens) {
        Ok(program) => program,
        Err(problem) => {
            return if problem.line == line {
                stopped(
                    &header,
                    &problem_text(&problem.message, &problem.suggestion),
                )
            } else {
                blocked(&header, problem.line)
            };
        }
    };

    // With the files it brings, so their functions and types are known.
    let (whole, files) = crate::bring::load(path, source);
    let program = whole.unwrap_or(program);

    let Some(found) = find(&program.statements, line) else {
        let note = if line_text.trim().is_empty() {
            "  (blank)   an empty line, skipped\n".to_string()
        } else if let Some(note) = comment_note(line_text) {
            format!("{note}\n")
        } else {
            "  Quill didn't see a statement on this line.\n\
             A line can start with say, check, var, set, when, for, or a name and =.\n"
                .to_string()
        };
        return format!("{header}\n{note}");
    };

    let known = checker::values_before(&program, line);
    let describer = Describer {
        program: &program,
        known: &known,
    };
    let rows = match found {
        Found::Statement(statement) => describer.statement(statement),
        Found::Arm(arm) => describer.arm(arm),
        Found::Contract(function, contract) => describer.contract(function, contract),
        Found::ValueArm(arm) => describer.value_arm(arm),
    };
    let mut body = header;
    body.push('\n');
    body.push_str(&format_rows(&rows));

    match problem_on(&program, &files, line) {
        Some(problem) => stopped(&body, &problem_text(&problem.message, &problem.suggestion)),
        None => body,
    }
}

/// The problem Quill finds on `line` of the program's own file before running it. A
/// broken contract is on two lines: the contract's, and the call's that breaks it.
fn problem_on(program: &Program, files: &[File], line: usize) -> Option<Diagnostic> {
    if let Err(problems) = checker::check(program) {
        return problems
            .into_iter()
            .find(|problem| problem.file == 0 && problem.line == line);
    }
    let chunk = crate::compiler::compile(program).ok()?;
    crate::early::broken_contracts(&chunk, files)
        .into_iter()
        .find(|broken| {
            (broken.problem.file == 0 && broken.problem.line == line)
                || (broken.tried.file == 0 && broken.tried.line == line)
        })
        .map(|broken| broken.problem)
}

/// What starts on the line being explained.
enum Found<'a> {
    Statement(&'a Statement),
    /// A case of a `when`, which has its own line.
    Arm(&'a Arm),
    /// A `require` or `ensure` line, with the name of its function.
    Contract(&'a str, &'a Contract),
    /// A case of a `when` that gives a value.
    ValueArm(&'a ValueArm),
}

fn find(statements: &[Statement], line: usize) -> Option<Found<'_>> {
    // Lines of brought files have their own numbers.
    for statement in statements.iter().filter(|statement| statement.file() == 0) {
        if statement.line() == line {
            return Some(Found::Statement(statement));
        }
        if let Some(found) = find_in(statement, line) {
            return Some(found);
        }
    }
    None
}

/// A case of a `when` that gives a value, inside `expr`.
fn find_value_arm(expr: &Expr, line: usize) -> Option<Found<'_>> {
    let ExprKind::When(arms) = &expr.kind else {
        return None;
    };
    arms.iter().find_map(|arm| {
        if arm.span.line == line {
            Some(Found::ValueArm(arm))
        } else {
            find_value_arm(&arm.value, line)
        }
    })
}

fn find_in(statement: &Statement, line: usize) -> Option<Found<'_>> {
    match statement {
        Statement::Let { value, .. }
        | Statement::Set { value, .. }
        | Statement::Say { value, .. }
        | Statement::Return {
            value: Some(value), ..
        } => find_value_arm(value, line),
        Statement::When { arms, .. } => {
            for arm in arms {
                if arm.span.line == line {
                    return Some(Found::Arm(arm));
                }
                if let Some(found) = find_in(&arm.body, line) {
                    return Some(found);
                }
            }
            None
        }
        Statement::Function {
            name,
            contracts,
            body,
            ..
        } => {
            if let Some(contract) = contracts.iter().find(|c| c.span.line == line) {
                return Some(Found::Contract(name, contract));
            }
            for statement in body {
                if statement.line() == line {
                    return Some(Found::Statement(statement));
                }
                if let Some(found) = find_in(statement, line) {
                    return Some(found);
                }
            }
            None
        }
        Statement::For { body, .. }
        | Statement::Block { body, .. }
        | Statement::Transaction { body, .. } => {
            for statement in body {
                if statement.line() == line {
                    return Some(Found::Statement(statement));
                }
                if let Some(found) = find_in(statement, line) {
                    return Some(found);
                }
            }
            None
        }
        Statement::Match { arms, .. } => arms.iter().find_map(|arm| find_in(&arm.body, line)),
        _ => None,
    }
}

struct Describer<'a> {
    program: &'a Program,
    known: &'a [KnownValue],
}

impl Describer<'_> {
    fn statement(&self, statement: &Statement) -> Vec<(String, String)> {
        match statement {
            Statement::Give { value, .. } => self.value(value),
            Statement::Say { value, .. } => {
                let mut rows = vec![("say".to_string(), "show a value".to_string())];
                rows.extend(self.value(value));
                rows
            }
            Statement::Let {
                name,
                value,
                mutable,
                ..
            } => {
                let (label, meaning) = if *mutable {
                    (format!("var {name}"), "a new value (can change with set)")
                } else {
                    (name.clone(), "a new value (can't change)")
                };
                let mut rows = vec![
                    (label, meaning.to_string()),
                    (
                        "=".to_string(),
                        format!("store the value on the right in {name}"),
                    ),
                ];
                rows.extend(self.value(value));
                rows
            }
            Statement::Set { name, value, .. } => {
                let meaning = match self.lookup(name) {
                    Some(known) => format!("change {name}, created on line {}", known.span.line),
                    None => format!("change {name}"),
                };
                let mut rows = vec![
                    (format!("set {name}"), meaning),
                    ("=".to_string(), format!("store the new value in {name}")),
                ];
                rows.extend(self.value(value));
                rows
            }
            Statement::Add { item, .. } => {
                let mut rows = vec![(
                    statement.to_string(),
                    "put one item at the end of the list".to_string(),
                )];
                rows.extend(self.value(item));
                rows
            }
            Statement::Check {
                left,
                op,
                right,
                example,
                ..
            } => {
                let head = if *example {
                    (
                        "--- example".to_string(),
                        "a doc example, run as a test".to_string(),
                    )
                } else {
                    ("check".to_string(), "a test".to_string())
                };
                let mut rows = vec![head];
                rows.extend(self.value(left));
                rows.push((op.symbol().to_string(), "compare the two sides".to_string()));
                rows.extend(self.value(right));
                rows
            }
            Statement::CheckFails {
                call,
                name,
                reason,
                example,
                ..
            } => {
                let mut rows = vec![if *example {
                    (
                        "--- example".to_string(),
                        "a doc example, run as a test".to_string(),
                    )
                } else {
                    ("check".to_string(), "a test".to_string())
                }];
                rows.extend(self.value(call));
                rows.push((
                    format!("fails {name}"),
                    format!("the call has to fail with {name}"),
                ));
                if let Some(reason) = reason {
                    rows.push((reason.to_string(), "the reason it has to give".to_string()));
                }
                rows
            }
            Statement::When { arms, .. } => {
                let cases = if arms.len() == 1 { "case" } else { "cases" };
                vec![(
                    "when".to_string(),
                    format!(
                        "run the first of the {} {cases} below whose condition is true",
                        arms.len()
                    ),
                )]
            }
            Statement::Function {
                name,
                params,
                result,
                ..
            } => {
                let gives = match result {
                    Some(kind) => format!("gives back {}", kind.written()),
                    None => "does its work and gives nothing back".to_string(),
                };
                let mut rows = vec![(format!("fn {name}"), format!("a function that {gives}"))];
                for param in params {
                    rows.push((
                        format!("{}: {}", param.name, param.kind.written()),
                        "a parameter".to_string(),
                    ));
                    if let Some(rule) = &param.rule {
                        rows.push((
                            rule.to_string(),
                            format!(
                                "{} has to be {}, checked each time {name} is called",
                                param.name,
                                rule.range()
                            ),
                        ));
                    }
                }
                rows
            }
            Statement::Return { value, .. } => {
                let mut rows = vec![(
                    "return".to_string(),
                    "leave the function, giving a value back".to_string(),
                )];
                if let Some(value) = value {
                    rows.extend(self.value(value));
                }
                rows
            }
            Statement::Match { subject, arms, .. } => {
                let choosing = arms.iter().any(|arm| {
                    !matches!(
                        arm.case,
                        crate::parser::Case::Found(..) | crate::parser::Case::Missing
                    )
                });
                let meaning = if choosing {
                    "run the case for the choice the value holds"
                } else {
                    "open a maybe, then handle found and missing"
                };
                let mut rows = vec![("when".to_string(), meaning.to_string())];
                rows.extend(self.value(subject));
                for arm in arms {
                    rows.extend(self.statement(&arm.body));
                }
                rows
            }
            Statement::Fail {
                name,
                reason: Some(reason),
                ..
            } => {
                let mut rows = vec![(
                    format!("fail {name}"),
                    "leave the function with this failure, and the reason after it".to_string(),
                )];
                rows.extend(self.value(reason));
                rows
            }
            Statement::Fail { name, .. } => {
                vec![(
                    format!("fail {name}"),
                    "leave the function with this failure".to_string(),
                )]
            }
            Statement::Permit { access, target, .. } => {
                let what = match access {
                    crate::parser::Permission::Read => format!("read files in {target}"),
                    crate::parser::Permission::Write => format!("write files in {target}"),
                    crate::parser::Permission::Net => format!("talk to {target} over the network"),
                    crate::parser::Permission::Env => format!("read the setting {target}"),
                };
                vec![(
                    format!("permit {} {target:?}", access.word()),
                    format!("allow the program to {what}; anything else is refused"),
                )]
            }
            Statement::Allow { target, .. } => {
                vec![(
                    format!("allow origin {target:?}"),
                    "let that site call every route of this service".to_string(),
                )]
            }
            Statement::Block { body, .. } => {
                body.iter().flat_map(|line| self.statement(line)).collect()
            }
            Statement::Transaction { target, body, .. } => {
                let mut rows = vec![(
                    format!("transaction {target}"),
                    "the changes below are kept together, or undone together".to_string(),
                )];
                rows.extend(self.value(target));
                for line in body {
                    rows.extend(self.statement(line));
                }
                rows
            }
            Statement::Seed { value, .. } => {
                let mut rows = vec![(
                    format!("seed {value}"),
                    "make later random and pick draws follow from this number".to_string(),
                )];
                rows.extend(self.value(value));
                rows
            }
            Statement::Bring { target, quoted, .. } => {
                let file = if *quoted {
                    target.clone()
                } else {
                    format!("{target}.quill")
                };
                vec![(
                    format!("bring {target}"),
                    format!("use the functions and types written in {file}"),
                )]
            }
            Statement::Type { name, choices, .. } if !choices.is_empty() => {
                let names: Vec<&str> = choices.iter().map(|(choice, _)| choice.as_str()).collect();
                vec![(
                    format!("type {name} is one of"),
                    format!(
                        "a choice: every {name} is one of {}, written {name}.{}",
                        names.join(", "),
                        names[0]
                    ),
                )]
            }
            Statement::Type { name, fields, .. } => {
                let mut rows = vec![(
                    format!("type {name}"),
                    format!("a kind of record: every {name} has the fields below"),
                )];
                for field in fields {
                    let mut meaning = format!("a field, {}", field.kind.written());
                    if let Some(rule) = &field.rule {
                        meaning.push_str(&format!(
                            ", {}, checked each time a {name} is made",
                            rule.range()
                        ));
                    }
                    rows.push((field.name.clone(), meaning));
                }
                rows
            }
            Statement::Call { name, args, .. } => {
                let mut rows = vec![(
                    format!("{name}()"),
                    "call the function, which gives nothing back".to_string(),
                )];
                for arg in args {
                    rows.extend(self.value(arg));
                }
                rows
            }
            Statement::For {
                name,
                start,
                end,
                body,
                ..
            } => {
                let lines = if body.len() == 1 { "line" } else { "lines" };
                match end {
                    Some(end) => {
                        let mut rows = vec![
                            (
                                "for".to_string(),
                                format!(
                                    "repeat the {} {lines} below, once for each number",
                                    body.len()
                                ),
                            ),
                            (
                                name.clone(),
                                format!("the number this pass, from {start} through {end}"),
                            ),
                            ("in".to_string(), "counts through this range".to_string()),
                        ];
                        rows.extend(self.value(start));
                        rows.push((
                            "..".to_string(),
                            "through, including the first number and the last".to_string(),
                        ));
                        rows.extend(self.value(end));
                        rows
                    }
                    None => {
                        let mut rows = vec![
                            (
                                "for".to_string(),
                                format!(
                                    "repeat the {} {lines} below, once for each item",
                                    body.len()
                                ),
                            ),
                            (name.clone(), "the item this pass".to_string()),
                            ("in".to_string(), "walks this list".to_string()),
                        ];
                        rows.extend(self.value(start));
                        rows
                    }
                }
            }
        }
    }

    fn arm(&self, arm: &Arm) -> Vec<(String, String)> {
        let mut rows = match &arm.condition {
            Some(condition) => {
                let mut rows = self.value(condition);
                rows.push(("->".to_string(), "when that is true, run:".to_string()));
                rows
            }
            None => vec![
                (
                    "else".to_string(),
                    "when none of the cases above are true".to_string(),
                ),
                ("->".to_string(), "run:".to_string()),
            ],
        };
        rows.extend(self.statement(&arm.body));
        rows
    }

    fn value_arm(&self, arm: &ValueArm) -> Vec<(String, String)> {
        let mut rows = match &arm.condition {
            Some(condition) => {
                let mut rows = self.value(condition);
                rows.push((
                    "->".to_string(),
                    "when that is true, the value is:".to_string(),
                ));
                rows
            }
            None => vec![
                (
                    "else".to_string(),
                    "when none of the cases above are true".to_string(),
                ),
                ("->".to_string(), "the value is:".to_string()),
            ],
        };
        rows.extend(self.value(&arm.value));
        rows
    }

    fn contract(&self, function: &str, contract: &Contract) -> Vec<(String, String)> {
        let head = if contract.ensure {
            format!("checked each time {function} gives back; the program stops unless it is true")
        } else {
            format!("checked each time {function} is called; the program stops unless it is true")
        };
        let condition = &contract.condition;
        let mut rows = vec![
            (contract.keyword().to_string(), head),
            (condition.to_string(), self.meaning(condition)),
        ];
        for name in condition.names() {
            let meaning = if contract.ensure && name == "result" {
                format!("the value {function} gives back")
            } else {
                self.name_meaning(&name)
            };
            rows.push((name, meaning));
        }
        rows
    }

    /// A row for a value, then a row for each name used inside it.
    fn value(&self, expr: &Expr) -> Vec<(String, String)> {
        let mut rows = vec![(expr.to_string(), self.meaning(expr))];
        if !matches!(expr.kind, ExprKind::Name(_)) {
            for name in expr.names() {
                rows.push((name.clone(), self.name_meaning(&name)));
            }
        }
        rows
    }

    /// Whether `expr` is a list of records.
    fn holds_records(&self, expr: &Expr) -> bool {
        matches!(
            checker::kind_of(self.program, expr, self.known),
            checker::Kind::List(item) if matches!(*item, checker::Kind::Record(_))
        )
    }

    fn meaning(&self, expr: &Expr) -> String {
        let kind = checker::kind_of(self.program, expr, self.known).name();
        match &expr.kind {
            ExprKind::Text(_) | ExprKind::Number(_) => kind.to_string(),
            ExprKind::Bool(_) => "true/false".to_string(),
            ExprKind::Name(name) => self.name_meaning(name),
            ExprKind::Template(_) => "Text with values inside".to_string(),
            ExprKind::Group(inner) => self.meaning(inner),
            ExprKind::Arithmetic { .. } | ExprKind::Negate(_) => format!("a calculation, {kind}"),
            ExprKind::Compare { .. } => format!("a comparison, {kind}"),
            ExprKind::Logic { .. } | ExprKind::Not(_) => format!("a condition, {kind}"),
            ExprKind::List { .. } => kind,
            ExprKind::Record { .. } => kind,
            ExprKind::With { record, .. } => {
                format!("a copy of {record} with the fields after with changed, {kind}")
            }
            ExprKind::Typed { name, .. } => format!("a new {name}, {kind}"),
            ExprKind::Round { .. } => format!("a rounded value, {kind}"),
            ExprKind::Split { .. } => {
                format!("parts in whole cents that add up to the amount, {kind}")
            }
            ExprKind::Percent { .. } => format!("a percent of a value, {kind}"),
            ExprKind::Convert { .. } => format!("money changed at the rate written, {kind}"),
            ExprKind::At { .. } => format!("an item from a list, {kind}"),
            ExprKind::Field { .. } => format!("a field of a record, {kind}"),
            ExprKind::Sum { .. } => format!("the sum of one field, {kind}"),
            ExprKind::Total { average: true, .. } => {
                format!("the average of the list's items, {kind}")
            }
            ExprKind::Total { .. } => format!("the sum of the list's items, {kind}"),
            ExprKind::Get { fields, .. } if fields.len() == 1 => {
                format!("one field of each record, {kind}")
            }
            ExprKind::Get { .. } => format!("those fields of each record, {kind}"),
            ExprKind::GetWith { .. } => format!("records and the data embedded in them, {kind}"),
            ExprKind::Where { .. } => {
                let what = if self.holds_records(expr) {
                    "records"
                } else {
                    "items"
                };
                format!("the {what} whose condition is true, {kind}")
            }
            ExprKind::Count { .. } => format!("how many items the list has, {kind}"),
            ExprKind::Grouped { average: true, .. } => {
                format!("one row for each group, with its average, {kind}")
            }
            ExprKind::Grouped {
                amount: Some(_), ..
            } => {
                format!("one row for each group, with its sum, {kind}")
            }
            ExprKind::Grouped { .. } => format!("one row for each group, with its count, {kind}"),
            ExprKind::First { .. } => {
                format!("the first item of the list, or missing when it has none, {kind}")
            }
            ExprKind::Bearer { .. } => {
                format!("the Bearer token on the request, or missing, {kind}")
            }
            ExprKind::Average { .. } => format!("the average of one field, {kind}"),
            ExprKind::Sorted { field, highest, .. } => {
                let records = self.holds_records(expr);
                let what = if records { "records" } else { "items" };
                let highest = *highest || (!records && field.as_deref() == Some("highest"));
                let first = if highest { "highest" } else { "lowest" };
                format!("the {what} in order, {first} first, {kind}")
            }
            ExprKind::Tool { tool, .. } => {
                let what = match tool {
                    TextTool::Length => "how many letters the text has",
                    TextTool::Trim => "the text without spaces at either end",
                    TextTool::Uppercase => "the text in capital letters",
                    TextTool::Lowercase => "the text in small letters",
                    TextTool::Contains => "whether the second value is inside the first",
                    TextTool::StartsWith => "whether the text starts with the second",
                    TextTool::EndsWith => "whether the text ends with the second",
                    TextTool::Join => "the items as one text, with the second text between them",
                    TextTool::Replace => "the text with every old part changed to the new one",
                };
                format!("{what}, {kind}")
            }
            ExprKind::Random { .. } => {
                format!("a whole number drawn from that range, {kind}")
            }
            ExprKind::PickFrom { .. } => format!("one item drawn from the list, {kind}"),
            ExprKind::Hash { .. } => format!("the text hashed to hex letters, {kind}"),
            ExprKind::Clock { part, .. } => {
                let what = match part {
                    crate::clock::Part::Today => "the date now",
                    crate::clock::Part::Now => "the time now",
                    crate::clock::Part::Date => "a date on the calendar",
                    crate::clock::Part::Time => "a moment, shown in its time zone",
                    crate::clock::Part::Duration(_) => {
                        "a length of time, to add to a date or a time"
                    }
                    crate::clock::Part::Between(_) => {
                        "how many whole units go from the first value to the second"
                    }
                    crate::clock::Part::InZone => "the same moment, shown in another time zone",
                };
                format!("{what}, {kind}")
            }
            ExprKind::Call { name, .. } => format!("a call of {name}, {kind}"),
            ExprKind::Money { .. } => kind,
            ExprKind::Found(_) => format!("a maybe that holds a value, {kind}"),
            ExprKind::Missing => "a maybe that holds nothing".to_string(),
            ExprKind::Try(inner) => format!("{}, passing failures upward", self.meaning(inner)),
            ExprKind::WhenOf { subject, .. } => {
                format!("the value of the case below that matches {subject}, {kind}")
            }
            ExprKind::When(arms) => format!(
                "the value of the first of the {} cases below whose condition is true, {kind}",
                arms.len()
            ),
        }
    }

    fn name_meaning(&self, name: &str) -> String {
        match self.lookup(name) {
            Some(known) => format!("{}, created on line {}", known.kind.name(), known.span.line),
            None => format!("no value called {name}"),
        }
    }

    fn lookup(&self, name: &str) -> Option<&KnownValue> {
        self.known.iter().find(|known| known.name == name)
    }
}

fn format_rows(rows: &[(String, String)]) -> String {
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0)
        + 3;
    let mut out = String::new();
    for (label, detail) in rows {
        out.push_str("  ");
        out.push_str(label);
        let pad = width.saturating_sub(label.chars().count());
        out.extend(std::iter::repeat_n(' ', pad));
        out.push_str(detail);
        out.push('\n');
    }
    out
}

fn comment_note(line_text: &str) -> Option<String> {
    let trimmed = line_text.trim();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if rest.trim_start().starts_with("example:") {
            return None;
        }
        return Some(format!(
            "  {trimmed}   a doc comment, skipped when the program runs"
        ));
    }
    trimmed
        .strip_prefix("--")
        .map(|_| format!("  {trimmed}   a comment, skipped when the program runs"))
}

fn problem_text(message: &str, suggestion: &Option<String>) -> String {
    match suggestion {
        Some(suggestion) => format!("{message}\n\nDid you mean:  {suggestion}"),
        None => message.to_string(),
    }
}

fn stopped(body: &str, message: &str) -> String {
    let mut text = body.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(message);
    if !message.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("\nQuill stopped here before running anything.\n");
    text
}

fn blocked(body: &str, earlier: usize) -> String {
    format!(
        "{body}\nQuill found a problem on line {earlier}, so it stopped before reading this line.\n\
         \nQuill stopped here before running anything.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_creating_a_value() {
        assert_eq!(
            explain("year = 2026\n", 1),
            "Line 1:  year = 2026\n\n  year   a new value (can't change)\n  =      store the value on the right in year\n  2026   Number\n"
        );
    }

    #[test]
    fn explains_a_name_by_where_it_was_created() {
        assert_eq!(
            explain("greeting = \"Hello\"\nsay greeting\n", 2),
            "Line 2:  say greeting\n\n  say        show a value\n  greeting   Text, created on line 1\n"
        );
    }

    #[test]
    fn explains_a_check() {
        let text = explain("greeting = \"Hello\"\ncheck greeting == \"Hello\"\n", 2);
        assert!(text.contains("check      a test"));
        assert!(text.contains("Text, created on line 1"));
        assert!(text.contains("compare the two sides"));
        assert!(!text.contains("stopped"));
    }

    #[test]
    fn a_problem_on_the_line_stops_before_running() {
        let text = explain("say greting\n", 1);
        assert!(text.contains("no value called greting"));
        assert!(text.contains("There's no value called greting"));
        assert!(text.contains("Quill stopped here before running anything."));
    }

    #[test]
    fn a_broken_contract_shows_on_its_line_and_on_the_call() {
        let source = "fn withdraw(balance: USD, amount: USD) -> USD\n  ensure result >= 0 USD\n  return balance - amount\nsay \"hi\"\nsay withdraw(10 USD, 30 USD)\n";
        for line in [2, 5] {
            let text = explain(source, line);
            assert!(text.contains("but result is -20 USD."), "{text}");
            assert!(text.contains("trying the call on line 5"), "{text}");
            assert!(text.contains("Quill stopped here before running anything."));
        }
        for line in [1, 3, 4] {
            let text = explain(source, line);
            assert!(!text.contains("stopped"), "{text}");
        }
    }

    #[test]
    fn a_blank_line_is_skipped() {
        let text = explain("say \"hi\"\n\nsay \"there\"\n", 2);
        assert!(text.contains("(blank)"));
        assert!(text.contains("empty line, skipped"));
    }

    #[test]
    fn a_comment_is_skipped() {
        let text = explain("say \"hi\" -- note\n", 1);
        assert!(text.contains("show a value"));
        assert!(!text.contains("stopped"));
        let text = explain("-- just a note\n", 1);
        assert!(text.contains("a comment, skipped"));
    }

    #[test]
    fn an_earlier_problem_blocks_a_later_line() {
        let text = explain("say \"oops\nsay 1\n", 2);
        assert!(text.contains("problem on line 1"));
        assert!(text.contains("Quill stopped here before running anything."));
    }

    #[test]
    fn explains_a_calculation_and_the_names_in_it() {
        assert_eq!(
            explain("price = 10\ntotal = price * 3 + 1\n", 2),
            "Line 2:  total = price * 3 + 1\n\n\
             \x20 total           a new value (can't change)\n\
             \x20 =               store the value on the right in total\n\
             \x20 price * 3 + 1   a calculation, Number\n\
             \x20 price           Number, created on line 1\n"
        );
    }

    #[test]
    fn explains_var_and_set() {
        let text = explain("var visits = 0\nset visits = visits + 1\n", 1);
        assert!(text.contains("var visits   a new value (can change with set)"));
        let text = explain("var visits = 0\nset visits = visits + 1\n", 2);
        assert!(text.contains("set visits   change visits, created on line 1"));
        assert!(text.contains("visits + 1   a calculation, Number"));
    }

    #[test]
    fn explains_a_when_and_its_cases() {
        let source = "n = 4\nwhen\n  n % 2 == 0 -> say \"even\"\n  else -> say \"odd\"\n";
        assert!(explain(source, 2).contains("run the first of the 2 cases below"));
        let case = explain(source, 3);
        assert!(case.contains("n % 2 == 0   a comparison, true/false"));
        assert!(case.contains("when that is true, run:"));
        assert!(case.contains("say          show a value"));
        let other = explain(source, 4);
        assert!(other.contains("else    when none of the cases above are true"));
    }

    #[test]
    fn explains_values_inside_text() {
        let text = explain("name = \"Amina\"\nsay \"Hi {name}\"\n", 2);
        assert!(text.contains("\"Hi {name}\"   Text with values inside"));
        assert!(text.contains("name          Text, created on line 1"));
    }

    #[test]
    fn a_kind_mistake_stops_before_running() {
        let text = explain("price = 100\ntotal = price + \"5\"\n", 2);
        assert!(text.contains("You're adding Number (price) to Text (\"5\")."));
        assert!(text.contains("Did you mean:  total = price + 5"));
        assert!(text.contains("Quill stopped here before running anything."));
    }

    #[test]
    fn explains_a_check_of_a_failure() {
        let source = "fn half(n: number) -> number\n  fails Odd\n  fail Odd\ncheck half(3) fails Odd \"Odd\"\n";
        let shown = explain(source, 4);
        assert!(shown.contains("the call has to fail with Odd"), "{shown}");
        assert!(shown.contains("the reason it has to give"), "{shown}");
    }

    #[test]
    fn explains_a_for_loop() {
        let text = explain("for i in 1..3\n  say i\n", 1);
        assert!(text.contains("repeat the 1 line below"));
        assert!(text.contains("the number this pass, from 1 through 3"));
        assert!(text.contains("including the first number and the last"));
        let body = explain("for i in 1..3\n  say i\n", 2);
        assert!(body.contains("Number, created on line 1"));
    }

    #[test]
    fn explains_require_and_ensure() {
        let source = "fn withdraw(amount: USD) -> USD\n  require amount > 0 USD\n  ensure result >= 0 USD\n  return amount\n";
        let require = explain(source, 2);
        assert!(require.contains("checked each time withdraw is called"));
        assert!(require.contains("money in USD, created on line 1"));
        let ensure = explain(source, 3);
        assert!(ensure.contains("checked each time withdraw gives back"));
        assert!(ensure.contains("the value withdraw gives back"));
    }

    #[test]
    fn explains_a_range() {
        let source = "fn book(guests: number where 1..500) -> text\n  return \"ok\"\n";
        let line = explain(source, 1);
        assert!(line.contains("where 1..500"));
        assert!(
            line.contains("guests has to be from 1 through 500, checked each time book is called")
        );
    }

    #[test]
    fn explains_where() {
        let source = "a = record name = \"A\", score = 80\nstudents = list a\npassed = students where score >= 50\n";
        let line = explain(source, 3);
        assert!(line.contains("the records whose condition is true"));
    }

    #[test]
    fn explains_a_type() {
        let source = "type Booking\n  venue: text\n  guests: number where 1..500\nb = Booking venue = \"Hall\", guests = 9\n";
        let line = explain(source, 1);
        assert!(line.contains("every Booking has the fields below"));
        assert!(line.contains("from 1 through 500, checked each time a Booking is made"));
        assert!(explain(source, 4).contains("a new Booking"));
    }

    #[test]
    fn explains_a_when_that_gives_a_value() {
        let source = "score = 64\nlabel = when\n  score >= 50 -> \"Pass\"\n  else -> \"Fail\"\n";
        assert!(explain(source, 2).contains("the value of the first of the 2 cases below"));
        let case = explain(source, 3);
        assert!(case.contains("when that is true, the value is:"));
        assert!(explain(source, 4).contains("when none of the cases above are true"));
    }
}
