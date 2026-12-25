//! The checker: finds mistakes before anything runs.
//!
//! - every name refers to a value created earlier
//! - a value is created once; only values marked `var` can change, with `set`
//! - every value has a kind (Text, Number, or true/false), and each operation
//!   gets the kinds it needs, so `price + "5"` is caught here, not while running

use crate::clock::{self, Part as ClockPart};
use crate::compiler::too_many_digits;
use crate::decimal::Decimal;
use crate::diagnostic::{closest_match, Diagnostic, Span};
use crate::habits;
use crate::native;
use crate::parser;
use crate::parser::{
    Access, Arithmetic, Case, Catch, Comparison, Contract, Expr, ExprKind, Handler, Param, Part,
    Permission, Program, Recovery, RoundTo, Rule, SigKind, Statement, TextTool, ValueArm, IT,
};

/// The kind of a value.
#[derive(Debug, Clone)]
pub enum Kind {
    Text,
    Number,
    Bool,
    /// Every item has this kind.
    List(Box<Kind>),
    /// Named fields. The order here is the order they were written.
    Record(Vec<FieldKind>),
    /// Money in one currency. The text is the code, such as `USD`.
    Money(String),
    /// A value that might be missing.
    Maybe(Box<Kind>),
    /// A day on the calendar.
    Date,
    /// A moment, shown in a time zone.
    Time,
    /// `3 days`, `2 hours`.
    Duration,
    /// One of the choices of a type written `type Status is one of pending, paid`. The text
    /// is the type's name; two choice types are different kinds even with the same choices.
    Choice(String),
    /// Not known because of an earlier problem. Never reported again, so one
    /// mistake gives one error.
    Unknown,
}

/// One field of a record's kind.
#[derive(Debug, Clone)]
pub struct FieldKind {
    pub name: String,
    pub kind: Kind,
    /// Where the field was written: in its type, or in the record. Line 0 when Quill made
    /// it itself. Two kinds are the same wherever their fields were written.
    pub span: Span,
}

/// How a value came to be, for the editor to say.
#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// `name = value`, or `var name = value`.
    Line,
    /// The name a `for` gives each item or number.
    Loop,
    /// A parameter of this function.
    Parameter(String),
    /// `found price`.
    Found,
    /// `why` in `on Declined why -> ...`, with the failure's name.
    Reason(String),
    /// A field, inside `where`, written here.
    Field(Span),
    /// `it`, inside `where`.
    Item,
    /// `result`, inside `ensure`, with the function's name.
    Result(String),
}

/// A name in the program, for an editor that asks about it.
#[derive(Debug, Clone)]
pub struct Seen {
    pub name: String,
    /// Where the name is.
    pub span: Span,
    /// Where it was made. Absent for what Quill itself gives.
    pub made: Option<Span>,
    pub what: What,
}

/// What a name in the program stands for.
#[derive(Debug, Clone)]
pub enum What {
    Value {
        kind: Kind,
        mutable: bool,
        origin: Origin,
    },
    Field(Kind),
    Function {
        /// Absent when the function gives nothing back.
        result: Option<Kind>,
        fails: Vec<String>,
        /// How one of Quill's own functions is written, as no file shows it.
        written: Option<String>,
    },
    Type,
    /// A choice of the type with this name.
    Choice(String),
    /// The file a `bring` line names.
    File,
}

impl PartialEq for Kind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Kind::Text, Kind::Text) | (Kind::Number, Kind::Number) | (Kind::Bool, Kind::Bool) => {
                true
            }
            (Kind::Unknown, Kind::Unknown) => true,
            (Kind::Date, Kind::Date) | (Kind::Time, Kind::Time) => true,
            (Kind::Duration, Kind::Duration) => true,
            (Kind::List(left), Kind::List(right)) => left == right,
            (Kind::Money(left), Kind::Money(right)) => left == right,
            (Kind::Maybe(left), Kind::Maybe(right)) => left == right,
            (Kind::Choice(left), Kind::Choice(right)) => left == right,
            (Kind::Record(left), Kind::Record(right)) => {
                left.len() == right.len()
                    && left.iter().all(|field| {
                        right
                            .iter()
                            .any(|other| other.name == field.name && other.kind == field.kind)
                    })
            }
            _ => false,
        }
    }
}

impl Kind {
    /// The kind's name, as errors and `quill explain` show it.
    pub fn name(&self) -> String {
        match self {
            Kind::Text => "Text".to_string(),
            Kind::Number => "Number".to_string(),
            Kind::Bool => "true/false".to_string(),
            Kind::List(item) => format!("a list of {}", item.name()),
            Kind::Record(fields) => {
                let names: Vec<&str> = fields.iter().map(|field| field.name.as_str()).collect();
                format!("a record with {}", names.join(", "))
            }
            Kind::Money(code) => format!("money in {code}"),
            Kind::Maybe(inner) => format!("maybe {}", inner.name()),
            Kind::Date => "a date".to_string(),
            Kind::Time => "a time".to_string(),
            Kind::Duration => "a duration".to_string(),
            Kind::Choice(name) => with_a(name),
            Kind::Unknown => "a value".to_string(),
        }
    }

    /// The name with "a" where English needs one: "holds a Number".
    fn with_article(&self) -> String {
        match self {
            Kind::Number => "a Number".to_string(),
            other => other.name(),
        }
    }

    fn known(&self) -> bool {
        !matches!(self, Kind::Unknown)
    }

    /// The kind the way a function writes it: "a number", "text", "a list of number".
    fn written_kind(&self) -> String {
        match self {
            Kind::Text => "text".to_string(),
            Kind::Number => "a number".to_string(),
            Kind::Bool => "true or false".to_string(),
            Kind::List(item) => format!("a list of {}", item.written_item()),
            Kind::Money(code) => format!("money in {code}"),
            Kind::Maybe(inner) => format!("maybe {}", inner.written_item()),
            other => other.with_article(),
        }
    }

    fn written_item(&self) -> String {
        match self {
            Kind::Text => "text".to_string(),
            Kind::Number => "number".to_string(),
            Kind::Bool => "true/false".to_string(),
            Kind::List(item) => format!("list of {}", item.written_item()),
            Kind::Money(code) => code.clone(),
            Kind::Maybe(inner) => format!("maybe {}", inner.written_item()),
            Kind::Date => "date".to_string(),
            Kind::Time => "time".to_string(),
            Kind::Duration => "duration".to_string(),
            other => other.name(),
        }
    }
}

/// A value created by the program.
#[derive(Debug, Clone)]
pub struct KnownValue {
    pub name: String,
    /// Where its name was written when it was created.
    pub span: Span,
    pub kind: Kind,
    pub mutable: bool,
    /// `true` when a `for` owns this name and moves it to the next number itself.
    pub loop_counter: bool,
    pub origin: Origin,
    /// The line that created it, as Quill code.
    pub created: String,
}

/// Checks the whole program and reports every problem it finds.
pub fn check(program: &Program) -> Result<(), Vec<Diagnostic>> {
    let mut checker = Checker::new(program);
    for statement in &program.statements {
        checker.statement(statement);
    }
    if checker.problems.is_empty() {
        Ok(())
    } else {
        Err(checker.problems)
    }
}

/// Every name in the program that Quill could make out, in no special order. Problems in
/// the program don't stop it, so an editor can ask about the rest.
pub fn names_seen(program: &Program) -> Vec<Seen> {
    let mut checker = Checker::new(program);
    checker.seen = Some(Vec::new());
    for statement in &program.statements {
        checker.statement(statement);
    }
    checker.seen.unwrap_or_default()
}

/// The values created before `line`, with their kinds.
pub fn values_before(program: &Program, line: usize) -> Vec<KnownValue> {
    let mut checker = Checker::new(program);
    checker.stop_before = Some(line);
    for statement in &program.statements {
        if statement.file() == 0 && statement.line() >= line {
            break;
        }
        checker.statement(statement);
    }
    checker.defined
}

/// What the condition of a `where` that filters a list reads from each item.
#[derive(Debug, Clone, PartialEq)]
pub enum WhereReads {
    /// These fields of a record, each by its name.
    Fields(Vec<String>),
    /// The item itself, named `it`.
    Item,
}

/// What every `where` that filters a list reads. The span covers the whole `where`.
pub fn where_reads(program: &Program) -> Vec<(Span, WhereReads)> {
    let mut checker = Checker::new(program);
    for statement in &program.statements {
        checker.statement(statement);
    }
    checker.where_reads
}

/// Whether `sorted` can put values of this kind in order.
fn in_order(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Number | Kind::Money(_) | Kind::Text | Kind::Date | Kind::Time
    )
}

/// Whether `sum` can add values of this kind. A missing one is left out.
fn is_amount(kind: &Kind) -> bool {
    match kind {
        Kind::Maybe(inner) => is_amount(inner),
        kind => matches!(kind, Kind::Number | Kind::Money(_)),
    }
}

/// The currency of every `sum` that adds money. The span covers the whole `sum`.
pub fn sum_currencies(program: &Program) -> Vec<(Span, String)> {
    let mut checker = Checker::new(program);
    for statement in &program.statements {
        checker.statement(statement);
    }
    checker.sum_currencies
}

/// The kind of `expr`, given the values that exist.
pub fn kind_of(program: &Program, expr: &Expr, known: &[KnownValue]) -> Kind {
    let mut checker = Checker::new(program);
    checker.defined = known.to_vec();
    checker.functions = function_signatures(program, &checker.types);
    checker.value(expr, None, &|_| String::new())
}

/// Rebuilds the line around a corrected value, for a suggestion.
type Rewrite<'r> = &'r dyn Fn(&Expr) -> String;

/// A function the program has written.
#[derive(Debug, Clone)]
struct KnownFn {
    name: String,
    span: Span,
    params: Vec<(String, Kind)>,
    /// Each parameter's `where` range, in the same order as `params`.
    rules: Vec<Option<Rule>>,
    /// Whether each parameter is a `whole number`, in the same order as `params`.
    whole: Vec<bool>,
    /// Whether the function gives back a `whole number`.
    whole_result: bool,
    /// Absent when the function gives nothing back.
    result: Option<Kind>,
    /// Failure names this function can leave with.
    fails: Vec<String>,
    /// `double(n: number) -> number`, for errors.
    written: String,
}

/// The lines a value lived in, once they have ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Inside {
    /// The lines under `->`.
    Case,
    Loop,
    Transaction,
}

struct Checker<'a> {
    program: &'a Program,
    /// Values created so far, in order.
    defined: Vec<KnownValue>,
    /// Values whose block under `->` has ended, so a later use can say why it's gone.
    ended: Vec<(KnownValue, Inside)>,
    /// `true` while the lines of a `transaction` are being checked: database calls
    /// there are covered by the `on DatabaseFailed` line after the block.
    in_transaction: bool,
    /// The database the transaction being checked names, when it is written as text.
    transaction_target: Option<String>,
    /// Names from outside a function, while its body is being checked.
    outer: Vec<KnownValue>,
    functions: Vec<KnownFn>,
    /// The function whose body is being checked.
    in_function: Option<String>,
    /// `true` while a call's failures are handled by `on` or passed on by `try`.
    handling: bool,
    problems: Vec<Diagnostic>,
    /// While explaining one line, stop before it and keep the names that cover it.
    stop_before: Option<usize>,
    /// Currency of each `sum` whose field is money, so an empty list still has a currency.
    sum_currencies: Vec<(Span, String)>,
    /// The values the cases of a `when VALUE` give, while it is checked.
    gives: Vec<(Kind, Expr)>,
    /// More than 0 while checking a `when VALUE` that gives a value, so suggestions
    /// give a value instead of a statement.
    giving: usize,
    /// See `where_reads`.
    where_reads: Vec<(Span, WhereReads)>,
    /// See `names_seen`. Absent when nobody asked, so a check doesn't spend time on it.
    seen: Option<Vec<Seen>>,
    /// Every `type` in the program, so a type can be used above the line that writes it.
    types: Vec<KnownType>,
    /// Every `permit`, so a call that names a file or a setting can be checked before running.
    permits: native::Permits,
    /// The Quill modules the program brings, like `http`.
    modules: Vec<String>,
}

/// The Quill modules a program brings: `bring http` brings `http`.
fn program_modules(program: &Program) -> Vec<String> {
    program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Bring {
                target,
                quoted: false,
                ..
            } if crate::bring::MODULES.contains(&target.as_str()) => Some(target.clone()),
            _ => None,
        })
        .collect()
}

/// Every `permit` the program writes.
pub fn program_permits(program: &Program) -> native::Permits {
    native::Permits {
        list: program
            .statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::Permit { access, target, .. } => Some((*access, target.clone())),
                _ => None,
            })
            .collect(),
        folder: Default::default(),
    }
}

/// The function whose answer `name` reads with `as`, as in `query(...) as list of Booking`.
fn read_call<'e>(name: &str, args: &'e [Expr]) -> Option<&'e str> {
    parser::kind_read_as(name)?;
    match args.first().map(|arg| &arg.kind) {
        Some(ExprKind::Call { name, .. }) => Some(name),
        _ => None,
    }
}

/// The fields only a time has, for a date asked for one.
const TIME_ONLY: &[&str] = &["hour", "minute", "second", "zone"];

/// Quill's own functions, as the checker knows them. A function of a module, like
/// `query` of `db`, exists only in a program that brings it, so other programs can
/// still name a value `query` or `change`.
fn native_signatures(modules: &[String]) -> Vec<KnownFn> {
    native::NATIVES
        .iter()
        .filter(|native| {
            native
                .module
                .is_none_or(|module| modules.iter().any(|brought| brought == module))
        })
        .map(|native| {
            let kind = |kind: native::Kind| match kind {
                native::Kind::Text => Kind::Text,
                native::Kind::Bool => Kind::Bool,
                native::Kind::MaybeText => Kind::Maybe(Box::new(Kind::Text)),
                // Unknown matches every kind an argument has.
                native::Kind::Any => Kind::Unknown,
                native::Kind::TextList => Kind::List(Box::new(Kind::Text)),
                native::Kind::Number => Kind::Number,
                native::Kind::Response => Kind::Record(vec![
                    FieldKind {
                        name: "status".to_string(),
                        kind: Kind::Number,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "body".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "kind".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "headers".to_string(),
                        kind: Kind::List(Box::new(Kind::Text)),
                        span: Span::default(),
                    },
                ]),
                native::Kind::Request => Kind::Record(vec![
                    FieldKind {
                        name: "method".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "path".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "query".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "body".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "headers".to_string(),
                        kind: Kind::Record(vec![]),
                        span: Span::default(),
                    },
                ]),
                native::Kind::Answer => Kind::Record(vec![
                    FieldKind {
                        name: "status".to_string(),
                        kind: Kind::Number,
                        span: Span::default(),
                    },
                    FieldKind {
                        name: "body".to_string(),
                        kind: Kind::Text,
                        span: Span::default(),
                    },
                ]),
            };
            let params: Vec<(String, Kind)> = native
                .params
                .iter()
                .map(|(name, param)| (name.to_string(), kind(*param)))
                .collect();
            let written: Vec<String> = params
                .iter()
                .map(|(name, param)| format!("{name}: {}", param.written_item()))
                .collect();
            KnownFn {
                name: native.name.to_string(),
                span: Span::default(),
                rules: vec![None; params.len()],
                whole: vec![false; params.len()],
                whole_result: false,
                params,
                result: native.result.map(kind),
                fails: native.fails.iter().map(|fail| fail.to_string()).collect(),
                written: format!("{}({})", native.name, written.join(", ")),
            }
        })
        .collect()
}

/// A `type` and its fields.
#[derive(Debug, Clone)]
pub struct KnownType {
    pub name: String,
    pub span: Span,
    pub fields: Vec<Param>,
    /// The choices of `type Status is one of pending, paid`. Empty for a type with fields.
    pub choices: Vec<String>,
    /// Where each choice is written, in the same order.
    pub choice_spans: Vec<Span>,
}

/// Every `type` written at the top of the program, and the types a brought module gives.
pub fn program_types(program: &Program) -> Vec<KnownType> {
    let mut types = written_types(program);
    if program_modules(program)
        .iter()
        .any(|module| module == "web")
    {
        let field = |name: &str, kind: SigKind| Param {
            name: name.to_string(),
            name_span: Span::default(),
            kind,
            kind_span: Span::default(),
            rule: None,
        };
        // Headers is an open record: any field is text, so request.headers.authorization works.
        types.push(KnownType {
            name: "Headers".to_string(),
            span: Span::default(),
            choices: Vec::new(),
            choice_spans: Vec::new(),
            fields: vec![],
        });
        types.push(KnownType {
            name: "Request".to_string(),
            span: Span::default(),
            choices: Vec::new(),
            choice_spans: Vec::new(),
            fields: vec![
                field("method", SigKind::Text),
                field("path", SigKind::Text),
                field("query", SigKind::Text),
                field("body", SigKind::Text),
                field("headers", SigKind::Named("Headers".to_string())),
            ],
        });
        types.push(KnownType {
            name: "Response".to_string(),
            span: Span::default(),
            choices: Vec::new(),
            choice_spans: Vec::new(),
            fields: vec![
                field("status", SigKind::Number),
                field("body", SigKind::Text),
                field("kind", SigKind::Text),
                field("headers", SigKind::List(Box::new(SigKind::Text))),
            ],
        });
    }
    types
}

fn written_types(program: &Program) -> Vec<KnownType> {
    program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Type {
                name,
                name_span,
                fields,
                choices,
                ..
            } => Some(KnownType {
                name: name.clone(),
                span: *name_span,
                fields: fields.clone(),
                choices: choices.iter().map(|(choice, _)| choice.clone()).collect(),
                choice_spans: choices.iter().map(|(_, span)| *span).collect(),
            }),
            _ => None,
        })
        .collect()
}

impl<'a> Checker<'a> {
    fn new(program: &'a Program) -> Self {
        Checker {
            program,
            defined: Vec::new(),
            ended: Vec::new(),
            in_transaction: false,
            transaction_target: None,
            outer: Vec::new(),
            functions: native_signatures(&program_modules(program)),
            in_function: None,
            handling: false,
            problems: Vec::new(),
            stop_before: None,
            sum_currencies: Vec::new(),
            gives: Vec::new(),
            giving: 0,
            where_reads: Vec::new(),
            seen: None,
            types: program_types(program),
            permits: program_permits(program),
            modules: program_modules(program),
        }
    }

    /// Keeps a name for `names_seen`.
    fn see(&mut self, name: &str, span: Span, made: Span, what: What) {
        if let Some(seen) = &mut self.seen {
            seen.push(Seen {
                name: name.to_string(),
                span,
                made: (made.line > 0).then_some(made),
                what,
            });
        }
    }

    /// Keeps a name that reads, changes or creates the value `known`.
    fn see_value(&mut self, span: Span, known: &KnownValue) {
        if self.seen.is_none() {
            return;
        }
        let made = match known.origin {
            Origin::Field(field) => field,
            Origin::Item => Span::default(),
            _ => known.span,
        };
        let what = What::Value {
            kind: known.kind.clone(),
            mutable: known.mutable,
            origin: known.origin.clone(),
        };
        self.see(&known.name, span, made, what);
    }

    /// Keeps the name of the value created last, where it is created.
    fn see_created(&mut self) {
        if self.seen.is_none() {
            return;
        }
        let Some(known) = self.defined.last().cloned() else {
            return;
        };
        // A route's parameters are placed at its whole path, or at the word route.
        let of_route = matches!(&known.origin, Origin::Parameter(function)
            if function.starts_with(parser::ROUTE));
        if !of_route {
            self.see_value(known.span, &known);
        }
    }

    fn see_function(&mut self, span: Span, func: &KnownFn) {
        // A route has no name to ask about.
        if self.seen.is_none() || func.name.starts_with(parser::ROUTE) {
            return;
        }
        let quills_own = func.span == Span::default();
        // `ask` and `as` are words, not functions with a list of parameters.
        let word = func.name == parser::ASK
            || parser::kind_asked(&func.name).is_some()
            || parser::kind_read_as(&func.name).is_some();
        let what = What::Function {
            result: func.result.clone(),
            fails: func.fails.clone(),
            written: (quills_own && !word).then(|| func.written.clone()),
        };
        self.see(&func.name, span, func.span, what);
    }

    /// Keeps a choice of the type `type_name`, as in `Status.paid` or a case `paid ->`.
    fn see_choice(&mut self, type_name: &str, choice: &str, span: Span) {
        if self.seen.is_none() {
            return;
        }
        let made = self
            .types
            .iter()
            .find(|known| known.name == type_name)
            .and_then(|known| {
                let index = known.choices.iter().position(|name| name == choice)?;
                known.choice_spans.get(index).copied()
            })
            .unwrap_or_default();
        self.see(choice, span, made, What::Choice(type_name.to_string()));
    }

    /// Checks `statement`. Returns true when the walk reached `stop_before`.
    fn statement(&mut self, statement: &Statement) -> bool {
        if self
            .stop_before
            .is_some_and(|stop| statement.file() == 0 && statement.line() >= stop)
        {
            return true;
        }
        match statement {
            Statement::Give { value, .. } => {
                let kind = self.value(value, None, &|fixed| fixed.to_string());
                self.gives.push((kind, value.clone()));
            }
            Statement::Say { value, span, .. } => {
                let kind = self.value(value, None, &|fixed| format!("say {fixed}"));
                if let Kind::Maybe(inner) = &kind {
                    self.problems.push(Diagnostic::new(
                        *span,
                        format!(
                            "say would hide that this might be missing.\n\
                             Open it with when, and handle found and missing. \
                             The value inside is {}.",
                            inner.written_kind()
                        ),
                    ));
                }
            }
            Statement::Let {
                name,
                name_span,
                value,
                mutable,
                handlers,
            } => {
                let prefix = if *mutable { "var " } else { "" };
                let bare_call = matches!(value.kind, ExprKind::Call { .. });
                if bare_call {
                    self.handling = true;
                }
                let kind = self.value(value, Some(name), &|fixed| {
                    format!("{prefix}{name} = {fixed}")
                });
                self.handling = false;
                if matches!(value.kind, ExprKind::Missing) {
                    self.problems.push(Diagnostic::new(
                        value.span,
                        "missing belongs in return, inside a function that gives a maybe back.\n\
                         return missing gives nothing back. found 1 gives a value back.",
                    ));
                }
                if bare_call {
                    self.check_handlers(value, handlers);
                } else if !handlers.is_empty() {
                    self.problems.push(Diagnostic::new(
                        handlers[0].span,
                        "on handles the failures of a call.\n\
                         The value after = has to be the call itself, like charge(amount).",
                    ));
                }
                match self.lookup(name).cloned() {
                    Some(first) if first.mutable => self.problems.push(
                        Diagnostic::new(
                            *name_span,
                            format!(
                                "{name} already exists. It was created on line {} with var.\n\
                                 To change it, use set instead of creating it again.",
                                first.span.line
                            ),
                        )
                        .suggest(format!("set {name} = {value}")),
                    ),
                    Some(first) => self.problems.push(Diagnostic::new(
                        *name_span,
                        format!(
                            "{name} already exists. It was created on line {}.\n\
                             Values in Quill can't change once they're created, \
                             so give this one a different name.",
                            first.span.line
                        ),
                    )),
                    None if self.functions.iter().any(|func| &func.name == name) => {
                        let line = self
                            .func(name)
                            .map(|func| func.span.line)
                            .unwrap_or(name_span.line);
                        let message = if line == 0 {
                            format!(
                                "{name} is one of Quill's own functions, so a value can't use \
                                 that name.\n\
                                 Give the value a name that says what it holds."
                            )
                        } else {
                            format!(
                                "{name} is already a function, written on line {line}.\n\
                                 A value needs its own name."
                            )
                        };
                        self.problems.push(Diagnostic::new(*name_span, message));
                    }
                    None => {
                        self.defined.push(KnownValue {
                            name: name.clone(),
                            span: *name_span,
                            kind,
                            mutable: *mutable,
                            loop_counter: false,
                            origin: Origin::Line,
                            created: statement.to_string(),
                        });
                        self.see_created();
                    }
                }
            }
            Statement::Set {
                name,
                name_span,
                steps,
                value,
                handlers,
                ..
            } => {
                let bare_call = matches!(value.kind, ExprKind::Call { .. });
                if bare_call {
                    self.handling = true;
                }
                self.set(name, *name_span, steps, value);
                self.handling = false;
                if bare_call {
                    self.check_handlers(value, handlers);
                }
            }
            Statement::Check {
                left,
                op,
                right,
                span,
                example,
            } => {
                let keyword = if *example { "--- example:" } else { "check" };
                let symbol = op.symbol();
                let fix_left = |fixed: &Expr| format!("{keyword} {fixed} {symbol} {right}");
                let fix_right = |fixed: &Expr| format!("{keyword} {left} {symbol} {fixed}");
                let left_kind = self.value(left, None, &fix_left);
                let right_kind = self.value(right, None, &fix_right);
                let sides = Sides {
                    left,
                    left_kind,
                    right,
                    right_kind,
                };
                if let Some(problem) = comparison_problem(*op, &sides, *span, &fix_left, &fix_right)
                {
                    self.problems.push(problem);
                }
            }
            Statement::CheckFails {
                call,
                name,
                name_span,
                reason,
                example,
                ..
            } => {
                let keyword = if *example { "--- example:" } else { "check" };
                self.check_fails(call, name, *name_span, keyword);
                if let Some(reason) = reason {
                    let kind = self.value(reason, None, &|fixed| {
                        format!("{keyword} {call} fails {name} {fixed}")
                    });
                    if kind.known() && kind != Kind::Text {
                        self.problems.push(Diagnostic::new(
                            reason.span,
                            format!(
                                "A failure's reason is text, but {reason} is {}.\n\
                                 Write the text the reason has to be, or leave it out to \
                                 test only the name.",
                                kind.with_article()
                            ),
                        ));
                    }
                }
            }
            Statement::When { arms, .. } => {
                for arm in arms {
                    if self.stop_before.is_some_and(|stop| arm.span.line >= stop) {
                        return true;
                    }
                    if let Some(condition) = &arm.condition {
                        let body = &arm.body;
                        let kind =
                            self.value(condition, None, &|fixed| format!("{fixed} -> {body}"));
                        if kind.known() && kind != Kind::Bool {
                            self.problems.push(Diagnostic::new(
                                condition.span,
                                format!(
                                    "A case of a when needs a condition that is true or false, \
                                     but {condition} is {}.\n\
                                     Compare it to something, like {}.",
                                    kind.with_article(),
                                    condition_example(condition, &kind)
                                ),
                            ));
                        }
                    }
                    if self.statement(&arm.body) {
                        return true;
                    }
                }
            }
            Statement::For {
                name,
                name_span,
                start,
                end,
                body,
                ..
            } => {
                let item_kind = match end {
                    Some(end) => {
                        self.expect_number(start, "start");
                        self.expect_number(end, "end");
                        Kind::Number
                    }
                    None => self.list_item_kind(start),
                };
                let saved = self.hide(name);
                self.defined.push(KnownValue {
                    name: name.clone(),
                    span: *name_span,
                    kind: item_kind,
                    mutable: false,
                    loop_counter: true,
                    origin: Origin::Loop,
                    created: statement.to_string(),
                });
                self.see_created();
                let known = self.defined.len();
                for statement in body {
                    if self.statement(statement) {
                        return true;
                    }
                }
                self.end_names(known, Inside::Loop);
                self.defined.pop();
                self.restore(saved);
            }
            Statement::Block { body, .. } => {
                let known = self.defined.len();
                for statement in body {
                    if self.statement(statement) {
                        return true;
                    }
                }
                self.end_names(known, Inside::Case);
            }
            Statement::Transaction {
                target,
                body,
                handler,
                span,
            } => {
                if self.transaction(target, body, handler.as_ref(), *span) {
                    return true;
                }
            }
            Statement::Function { .. } => return self.function(statement),
            Statement::Return { value, span } => self.return_value(value.as_ref(), *span),
            Statement::Call {
                name,
                name_span,
                args,
                handlers,
                ..
            } => {
                self.handling = true;
                self.call_statement(name, *name_span, args);
                self.handling = false;
                self.check_call_handlers(name, *name_span, handlers);
            }
            Statement::Match {
                subject,
                arms,
                span,
            } => {
                self.open_maybe(subject, arms, *span);
            }
            Statement::Fail { name, reason, span } => {
                self.fail_name(name, *span);
                if let Some(reason) = reason {
                    let kind = self.value(reason, None, &|fixed| format!("fail {name} {fixed}"));
                    if kind.known() && kind != Kind::Text {
                        self.problems.push(
                            Diagnostic::new(
                                reason.span,
                                format!(
                                    "A failure's reason is text, but {reason} is {}.\n\
                                     Put it inside text, so the caller can read it.",
                                    kind.with_article()
                                ),
                            )
                            .suggest(format!("fail {name} \"{{{reason}}}\"")),
                        );
                    }
                }
            }
            Statement::Type {
                name,
                name_span,
                fields,
                choices,
                ..
            } => {
                self.type_statement(name, *name_span, fields);
                for (choice, span) in choices {
                    self.see_choice(name, choice, *span);
                }
            }
            // The loader has already brought in the file's functions and types.
            Statement::Bring { .. } => {}
            Statement::Permit {
                access,
                target,
                target_span,
                ..
            } => self.permit_statement(*access, target, *target_span),
            Statement::Allow {
                target,
                target_span,
                ..
            } => self.allow_statement(target, *target_span),
            Statement::Add {
                item,
                name,
                name_span,
                steps,
                ..
            } => self.add_item(item, name, *name_span, steps),
            Statement::Seed { value, span } => {
                let kind = self.value(value, None, &|fixed| fixed.to_string());
                if kind.known() && kind != Kind::Number {
                    self.problems.push(Diagnostic::new(
                        *span,
                        format!(
                            "seed needs a whole number, but {value} is {}.\n\
                             seed 42 makes random and pick give the same answers each run.",
                            kind.with_article()
                        ),
                    ));
                }
            }
        }
        false
    }

    /// The start or end of a `for` range must be a number.
    fn expect_number(&mut self, expr: &Expr, role: &str) {
        let kind = self.value(expr, None, &|fixed| fixed.to_string());
        if kind.known() && kind != Kind::Number {
            self.problems.push(Diagnostic::new(
                expr.span,
                format!(
                    "The {role} of a for loop has to be a number, but {expr} is {}.\n\
                     for counts from one number to another, like for i in 1..3.",
                    kind.name()
                ),
            ));
        }
    }

    /// Takes a value of this name out of scope, so a `for` can use the name itself.
    /// `transaction "data/shop.db"`: checks the database, the lines, and the `on` line
    /// after them. Returns `true` when the lines stop the program.
    fn transaction(
        &mut self,
        target: &Expr,
        body: &[Statement],
        handler: Option<&Handler>,
        span: Span,
    ) -> bool {
        let kind = self.value(target, None, &|fixed| format!("transaction {fixed}"));
        if kind.known() && kind != Kind::Text {
            self.problems.push(Diagnostic::new(
                target.span,
                format!(
                    "transaction needs the database it changes as text, but {target} is {}.\n\
                     Write the path in quotes, like transaction \"data/shop.db\", or the URL \
                     of a PostgreSQL server.",
                    kind.with_article()
                ),
            ));
        }
        let named = match &target.kind {
            ExprKind::Text(text) => Some(text.trim().to_string()),
            _ => None,
        };
        match handler {
            None => self.problems.push(
                Diagnostic::new(
                    span,
                    "A transaction can fail with DatabaseFailed, so it needs an on line for \
                     that after its lines.\n\
                     The on line goes at the same column as transaction, and runs when the \
                     changes are undone.",
                )
                .suggest("on DatabaseFailed -> say \"Nothing was saved.\""),
            ),
            Some(handler) => {
                if handler.name != crate::database::FAILED {
                    self.problems.push(Diagnostic::new(
                        handler.span,
                        format!(
                            "A transaction only handles DatabaseFailed, but this on handles {}.\n\
                             Other failures inside the lines are handled under their own call.",
                            handler.name
                        ),
                    ));
                }
                if matches!(handler.body, crate::parser::Recovery::Value(_)) {
                    self.problems.push(Diagnostic::new(
                        handler.span,
                        "on DatabaseFailed under a transaction runs a statement, like say or \
                         respond, because the changes are undone rather than replaced.",
                    ));
                }
            }
        }
        for statement in body {
            self.transaction_line(statement);
        }

        let known = self.defined.len();
        let saved_transaction = std::mem::replace(&mut self.in_transaction, true);
        let saved_target = std::mem::replace(&mut self.transaction_target, named.clone());
        let mut stopped = false;
        for statement in body {
            if self.statement(statement) {
                stopped = true;
                break;
            }
        }
        self.in_transaction = saved_transaction;
        self.transaction_target = saved_target;
        self.end_names(known, Inside::Transaction);

        if let Some(handler) = handler {
            if let crate::parser::Recovery::Stop(line) = &handler.body {
                // The handler runs after the changes are undone, so it can't see the lines.
                if self.with_reason(handler, |checker| checker.statement(line)) {
                    stopped = true;
                }
                let function_gives = self
                    .in_function
                    .clone()
                    .and_then(|name| self.func(&name))
                    .is_some_and(|func| func.result.is_some());
                if function_gives && !always_returns(line) {
                    self.problems.push(Diagnostic::new(
                        handler.span,
                        "This on DatabaseFailed is the last word of a function that gives \
                         something back, so it has to return.\n\
                         A transaction that fails leaves the function here.",
                    ));
                }
            }
        }
        stopped
    }

    /// The rules for each line of a transaction: nothing that leaves early, and no
    /// `on` of its own. The database each call names is checked where the call is.
    fn transaction_line(&mut self, statement: &Statement) {
        match statement {
            Statement::Return { span, .. } => self.problems.push(Diagnostic::new(
                *span,
                "return would leave the transaction before its changes are kept.\n\
                 A transaction ends when its last line does. Write the return after it.",
            )),
            Statement::Fail { span, .. } => self.problems.push(Diagnostic::new(
                *span,
                "fail would leave the transaction before its changes are kept.\n\
                 Write the fail after the transaction, so the changes are undone first.",
            )),
            Statement::Let { handlers, .. }
            | Statement::Set { handlers, .. }
            | Statement::Call { handlers, .. } => self.transaction_handlers(handlers),
            Statement::When { arms, .. } => {
                for arm in arms {
                    self.transaction_line(&arm.body);
                }
            }
            Statement::Match { arms, .. } => {
                for arm in arms {
                    self.transaction_line(&arm.body);
                }
            }
            Statement::For { body, .. } | Statement::Block { body, .. } => {
                for line in body {
                    self.transaction_line(line);
                }
            }
            _ => {}
        }
    }

    /// A query or change inside a transaction must name the transaction's database.
    fn transaction_call(&mut self, value: &Expr, target: Option<&str>) {
        let (ExprKind::Call { name, args, .. }, Some(target)) = (&value.kind, target) else {
            return;
        };
        if name != "query" && name != "change" {
            return;
        }
        if let Some(Expr {
            kind: ExprKind::Text(path),
            ..
        }) = args.first()
        {
            if path.trim() != target {
                self.problems.push(Diagnostic::new(
                    value.span,
                    format!(
                        "{name} works on {path}, but this transaction is on {target}.\n\
                         A transaction works on one database. Write the same path or URL on \
                         the transaction line and in each call inside it."
                    ),
                ));
            }
        }
    }

    /// A failure inside a transaction goes to the `on` line after it, not to a line here.
    fn transaction_handlers(&mut self, handlers: &[Handler]) {
        for handler in handlers {
            if handler.name == crate::database::FAILED {
                self.problems.push(Diagnostic::new(
                    handler.span,
                    "A DatabaseFailed inside a transaction isn't handled here.\n\
                     The changes are undone, and the on DatabaseFailed line after the \
                     transaction runs. Remove this line.",
                ));
            }
        }
    }

    /// Checks an `on` line's work with `why` in `on Declined why -> ...` known as text.
    fn with_reason<T>(&mut self, handler: &Handler, work: impl FnOnce(&mut Self) -> T) -> T {
        let Some((name, span)) = &handler.reason else {
            return work(self);
        };
        let saved = self.hide(name);
        self.defined.push(KnownValue {
            name: name.clone(),
            span: *span,
            kind: Kind::Text,
            mutable: false,
            loop_counter: false,
            origin: Origin::Reason(handler.name.clone()),
            created: format!("on {} {name}", handler.name),
        });
        self.see_created();
        let done = work(self);
        self.defined.pop();
        self.restore(saved);
        done
    }

    /// Ends the names created since `known`, when the lines they live in end.
    fn end_names(&mut self, known: usize, inside: Inside) {
        let ended = self.defined.split_off(known);
        self.ended
            .extend(ended.into_iter().map(|value| (value, inside)));
    }

    fn hide(&mut self, name: &str) -> Option<(usize, KnownValue)> {
        let index = self.defined.iter().position(|known| known.name == name)?;
        Some((index, self.defined.remove(index)))
    }

    fn restore(&mut self, saved: Option<(usize, KnownValue)>) {
        if let Some((index, saved)) = saved {
            let index = index.min(self.defined.len());
            self.defined.insert(index, saved);
        }
    }

    /// Checks a function, then keeps it for later calls.
    fn function(&mut self, function: &Statement) -> bool {
        let Statement::Function {
            name,
            name_span,
            params,
            result,
            fails,
            contracts,
            body,
            ..
        } = function
        else {
            return false;
        };
        let (name, name_span) = (name.as_str(), *name_span);
        if name.starts_with(parser::ROUTE) && !self.modules.iter().any(|module| module == "web") {
            self.problems.push(
                Diagnostic::new(
                    name_span,
                    "route is part of Quill's web module, which this program doesn't bring.\n\
                     Add bring web at the top, so a reader sees that the program serves requests.",
                )
                .suggest("bring web"),
            );
            return false;
        }
        if self
            .functions
            .iter()
            .any(|func| func.name == name && func.span == Span::default())
        {
            self.problems.push(Diagnostic::new(
                name_span,
                format!(
                    "{name} is one of Quill's own functions, so a function you write \
                     can't use that name.\n\
                     Give yours a name that says what it does differently."
                ),
            ));
            return false;
        }
        if let Some(first) = self.functions.iter().find(|func| func.name == name) {
            let message = if name.starts_with(parser::ROUTE) {
                format!(
                    "{name} is already written on line {}.\n\
                     Each method and path has one route. Change the method or the path of one of them.",
                    first.span.line
                )
            } else {
                format!(
                    "{name} is already a function, written on line {}.\n\
                     Each function needs its own name.",
                    first.span.line
                )
            };
            self.problems.push(Diagnostic::new(name_span, message));
            return false;
        }
        if self.lookup(name).is_some() {
            self.problems.push(Diagnostic::new(
                name_span,
                format!(
                    "{name} is already a value.\n\
                     A function needs its own name."
                ),
            ));
            return false;
        }
        for param in params {
            self.known_types(&param.kind, param.kind_span);
        }
        if let Some(result) = result {
            self.known_types(result, name_span);
        }
        let known = known_function(name, name_span, params, result, fails, &self.types);
        self.see_function(name_span, &known);
        self.functions.push(known.clone());
        self.outer = std::mem::take(&mut self.defined);
        self.ended.clear();
        self.in_function = Some(name.to_string());
        for (param_name, kind) in &known.params {
            let param = params.iter().find(|param| &param.name == param_name);
            self.defined.push(KnownValue {
                name: param_name.clone(),
                span: param.map(|param| param.name_span).unwrap_or(name_span),
                kind: kind.clone(),
                mutable: false,
                loop_counter: false,
                origin: Origin::Parameter(name.to_string()),
                created: format!(
                    "{param_name}: {}",
                    param.map(|param| param.kind.written()).unwrap_or_default()
                ),
            });
            self.see_created();
        }
        for param in params {
            if let Some(rule) = &param.rule {
                self.rule(param, rule);
            }
        }
        for contract in contracts {
            self.contract(name, contract, known.result.as_ref(), params);
        }
        let mut stopped = false;
        for statement in body {
            if self.statement(statement) {
                stopped = true;
                break;
            }
        }
        if !stopped {
            if let Some(result_kind) = &known.result {
                if !body_returns(body) && name.starts_with(parser::ROUTE) {
                    self.problems.push(
                        Diagnostic::new(
                            name_span,
                            format!(
                                "{} has to respond on every path.\n\
                                 End each path with respond, like respond 200, \"OK\".",
                                name.trim_start_matches(parser::ROUTE)
                            ),
                        )
                        .suggest("respond 200, \"OK\""),
                    );
                } else if !body_returns(body) {
                    self.problems.push(
                        Diagnostic::new(
                            name_span,
                            format!(
                                "{name} has to give back {}.\n\
                             End every path with return, like return 1.",
                                result_kind.with_article()
                            ),
                        )
                        .suggest("return 1"),
                    );
                }
            }
            self.report_dead_code(body);
            self.defined = std::mem::take(&mut self.outer);
            self.ended.clear();
            self.in_function = None;
        }
        stopped
    }

    /// Reports a type name in `kind` that no `type` writes.
    fn known_types(&mut self, kind: &SigKind, span: Span) {
        let Some(name) = named_in(kind) else {
            return;
        };
        if self.types.iter().any(|known| known.name == name) {
            return;
        }
        let names = self.types.iter().map(|known| known.name.as_str());
        let closest = closest_match(name, names).map(str::to_string);
        if closest.is_none() && (name == "Int" || name == "Integer") {
            self.problems.push(
                Diagnostic::new(
                    span,
                    format!(
                        "Quill has no kind called {name}.\n\
                         A number with nothing after the point is a whole number."
                    ),
                )
                .suggest("whole number"),
            );
            return;
        }
        if name.len() == 3 && name.chars().all(|c| c.is_ascii_alphabetic()) && closest.is_none() {
            let code = name.to_uppercase();
            self.problems.push(
                Diagnostic::new(
                    span,
                    format!(
                        "A currency is written in capitals, like {code}.\n\
                         There's no type called {name}, and {code} is the same three letters, in capitals."
                    ),
                )
                .suggest(code),
            );
            return;
        }
        let problem = Diagnostic::new(
            span,
            format!(
                "There's no type called {name}.\n\
                 Write it with type {name}, then its fields on the lines below, indented."
            ),
        );
        self.problems.push(match closest {
            Some(fixed) => problem.suggest(fixed),
            None => problem.suggest(format!("type {name}\n  name: text")),
        });
    }

    /// `type Booking` and its fields: each kind exists, each `where` fits, and the type
    /// doesn't hold itself.
    fn type_statement(&mut self, name: &str, name_span: Span, fields: &[Param]) {
        if let Some(first) = self
            .types
            .iter()
            .find(|known| known.name == name && known.span != name_span)
        {
            if first.span.line == 0 {
                self.problems.push(Diagnostic::new(
                    name_span,
                    format!(
                        "{name} is a type Quill's web module gives every route.\n\
                         Give your type another name."
                    ),
                ));
                return;
            }
            if first.span.line < name_span.line {
                self.problems.push(Diagnostic::new(
                    name_span,
                    format!(
                        "{name} is already a type, written on line {}.\n\
                         Each type needs its own name.",
                        first.span.line
                    ),
                ));
                return;
            }
        }
        for field in fields {
            if self.seen.is_some() {
                let kind = sig_kind(&field.kind, &self.types);
                self.see(
                    &field.name,
                    field.name_span,
                    field.name_span,
                    What::Field(kind),
                );
            }
            self.known_types(&field.kind, field.kind_span);
            if let Some(rule) = &field.rule {
                self.rule(field, rule);
            }
            if holds(&field.kind, name, &self.types, &mut Vec::new()) {
                self.problems.push(Diagnostic::new(
                    field.kind_span,
                    format!(
                        "A {name} can't hold a {name} inside it, \
                         because that one would hold another, forever.\n\
                         Hold something that names the other {name} instead, like its id."
                    ),
                ));
            }
        }
    }

    /// `Booking venue = "Town Hall", guests = 120`: every field of the type, each of its kind.
    fn typed_kind(
        &mut self,
        name: &str,
        name_span: Span,
        record: &Expr,
        context: &Context,
    ) -> Kind {
        let ExprKind::Record { fields } = &record.kind else {
            return Kind::Unknown;
        };
        let Some(known) = self.types.iter().find(|known| known.name == name).cloned() else {
            for field in fields {
                self.infer(&field.value, context);
            }
            self.known_types(&SigKind::Named(name.to_string()), name_span);
            return Kind::Unknown;
        };
        let wanted: Vec<&str> = known
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect();
        let mut ok = true;
        // A misspelled field is reported once, not again as a missing one.
        let mut meant = Vec::new();
        for field in fields {
            let Some(expected) = known.fields.iter().find(|wanted| wanted.name == field.name)
            else {
                ok = false;
                let problem = Diagnostic::new(
                    field.name_span,
                    format!(
                        "{} has no field called {}.\nIts fields are {}.",
                        capital(&with_a(name)),
                        field.name,
                        wanted.join(", ")
                    ),
                );
                self.problems
                    .push(match closest_match(&field.name, wanted.iter().copied()) {
                        Some(fixed) => {
                            meant.push(fixed.to_string());
                            problem.suggest(fixed.to_string())
                        }
                        None => problem,
                    });
                continue;
            };
            let expected_kind = sig_kind(&expected.kind, &self.types);
            let what = What::Field(expected_kind.clone());
            self.see(&field.name, field.name_span, expected.name_span, what);
            let kind = self.infer(&field.value, context);
            let fits = matches!(field.value.kind, ExprKind::Missing)
                && matches!(expected_kind, Kind::Maybe(_));
            if !fits && kind.known() && expected_kind.known() && kind != expected_kind {
                ok = false;
                let problem = Diagnostic::new(
                    field.value.span,
                    format!(
                        "{}'s {} is {}, but {} is {}.\n\
                         Line {} says {}: {}.",
                        capital(&with_a(name)),
                        field.name,
                        expected_kind.written_kind(),
                        field.value,
                        kind.with_article(),
                        expected.name_span.line,
                        expected.name,
                        expected.kind.written()
                    ),
                );
                let choice = match &expected_kind {
                    Kind::Choice(choice) => choice_from_text(&field.value, choice),
                    _ => None,
                };
                self.problems.push(match choice {
                    Some(choice) => problem.suggest(choice.to_string()),
                    None => problem,
                });
                continue;
            }
            if expected.kind.is_whole() && !written_whole(&field.value) {
                ok = false;
                self.problems.push(Diagnostic::new(
                    field.value.span,
                    format!(
                        "{} takes {} as {}, but {} isn't whole.\n\
                         Line {} says {}: {}. Write a number with nothing after the point.",
                        capital(&with_a(name)),
                        field.name,
                        expected.kind.whole_kind(),
                        field.value,
                        expected.name_span.line,
                        field.name,
                        expected.kind.written()
                    ),
                ));
                continue;
            }
            if let (Some(rule), Some(given)) = (&expected.rule, field.value.written_amount()) {
                let below = rule.low.written_amount().is_some_and(|low| given < low);
                let above = rule.high.written_amount().is_some_and(|high| given > high);
                if below || above {
                    ok = false;
                    self.problems.push(Diagnostic::new(
                        field.value.span,
                        format!(
                            "{} takes {} {}, but this one gives {}.\n\
                             Line {} says {} {rule}.",
                            capital(&with_a(name)),
                            field.name,
                            rule.range(),
                            field.value,
                            expected.name_span.line,
                            field.name
                        ),
                    ));
                }
            }
        }
        let missing: Vec<&str> = wanted
            .iter()
            .copied()
            .filter(|wanted| !fields.iter().any(|field| field.name == *wanted))
            .filter(|wanted| !meant.iter().any(|name| name == wanted))
            .collect();
        if !missing.is_empty() {
            ok = false;
            let (word, them) = if missing.len() == 1 {
                ("field", "it")
            } else {
                ("fields", "them")
            };
            self.problems.push(Diagnostic::new(
                name_span,
                format!(
                    "This {name} is missing the {word} {}.\n\
                     Every {name} has all of its fields. Add {them}, or use missing for a maybe field.",
                    missing.join(", ")
                ),
            ));
        }
        if !ok {
            return Kind::Unknown;
        }
        sig_kind(&SigKind::Named(name.to_string()), &self.types)
    }

    /// `round x`, `round x to cents`, `round x to 2 places`: the same kind as `x`.
    fn round_kind(&mut self, value: &Expr, to: &RoundTo, context: &Context) -> Kind {
        let kind = self.infer(value, context);
        let money = matches!(kind, Kind::Money(_));
        if kind.known() && kind != Kind::Number && !money {
            self.problems.push(Diagnostic::new(
                value.span,
                format!(
                    "round works on a number or an amount of money, but {value} is {}.",
                    kind.with_article()
                ),
            ));
            return Kind::Unknown;
        }
        match to {
            RoundTo::Cents if kind == Kind::Number => {
                self.problems.push(
                    Diagnostic::new(
                        value.span,
                        format!(
                            "{value} is a number, and cents belong to money.\n\
                             Round a number to a count of places instead."
                        ),
                    )
                    .suggest(format!("round {value} to 2 places")),
                );
                return Kind::Unknown;
            }
            RoundTo::Places(places) => {
                let places_kind = self.infer(places, context);
                if places_kind.known() && places_kind != Kind::Number {
                    self.problems.push(Diagnostic::new(
                        places.span,
                        format!(
                            "The places to round to are a number, but {places} is {}.",
                            places_kind.with_article()
                        ),
                    ));
                    return Kind::Unknown;
                }
                if let Some(count) = places.written_amount() {
                    if count.whole().is_none_or(|count| !(0..=20).contains(&count)) {
                        self.problems.push(Diagnostic::new(
                            places.span,
                            format!(
                                "round keeps a whole number of places, from 0 to 20, \
                                 but this asks for {places}.\n\
                                 round x to 2 places keeps 2 digits after the point."
                            ),
                        ));
                        return Kind::Unknown;
                    }
                }
            }
            _ => {}
        }
        kind
    }

    /// `split 100 USD into 3` or `split fee by list 70, 30`: a list of money.
    fn split_kind(
        &mut self,
        amount: &Expr,
        parts: &Expr,
        by_shares: bool,
        context: &Context,
    ) -> Kind {
        let kind = self.infer(amount, context);
        let parts_kind = self.infer(parts, context);
        if kind == Kind::Text {
            return self.split_text_kind(amount, parts, &parts_kind, by_shares);
        }
        let Kind::Money(code) = &kind else {
            if kind.known() {
                self.problems.push(Diagnostic::new(
                    amount.span,
                    format!(
                        "split shares out money in whole cents, or cuts text into pieces, \
                         but {amount} is {}.\n\
                         To divide a number, use /.",
                        kind.with_article()
                    ),
                ));
            }
            return Kind::Unknown;
        };
        let wanted = if by_shares {
            Kind::List(Box::new(Kind::Number))
        } else {
            Kind::Number
        };
        if parts_kind.known() && parts_kind != wanted {
            let message = if by_shares {
                format!(
                    "split by needs a list of numbers, the shares, but {parts} is {}.\n\
                     split {amount} by list 70, 30 gives 70 parts to the first and 30 to the second.",
                    parts_kind.with_article()
                )
            } else {
                format!(
                    "split into needs how many parts, but {parts} is {}.\n\
                     split {amount} into 3 gives three parts.",
                    parts_kind.with_article()
                )
            };
            self.problems.push(Diagnostic::new(parts.span, message));
            return Kind::Unknown;
        }
        if !by_shares {
            if let Some(count) = parts.written_amount() {
                if count.whole().is_none_or(|count| count < 1) {
                    self.problems.push(Diagnostic::new(
                        parts.span,
                        format!(
                            "split makes a whole number of parts, at least 1, \
                             but this asks for {parts}."
                        ),
                    ));
                    return Kind::Unknown;
                }
            }
        }
        Kind::List(Box::new(Kind::Money(code.clone())))
    }

    /// `split line by ","`: a list of text.
    fn split_text_kind(
        &mut self,
        text: &Expr,
        separator: &Expr,
        separator_kind: &Kind,
        by: bool,
    ) -> Kind {
        if !by {
            self.problems.push(
                Diagnostic::new(
                    separator.span,
                    format!(
                        "{text} is text, and text is split by what sits between the pieces.\n\
                         split {text} by \",\" cuts it at each comma."
                    ),
                )
                .suggest(format!("split {text} by \",\"")),
            );
            return Kind::Unknown;
        }
        if separator_kind.known() && *separator_kind != Kind::Text {
            self.problems.push(
                Diagnostic::new(
                    separator.span,
                    format!(
                        "split {text} by needs the text between the pieces, but {separator} is {}.\n\
                         split {text} by \",\" cuts it at each comma.",
                        separator_kind.with_article()
                    ),
                )
                .suggest(format!("split {text} by \",\"")),
            );
            return Kind::Unknown;
        }
        if matches!(&separator.kind, ExprKind::Text(written) if written.is_empty()) {
            self.problems.push(Diagnostic::new(
                separator.span,
                "split needs the text between the pieces, and \"\" is empty.\n\
                 split line by \",\" cuts it at each comma. split line by \" \" cuts it at each space.",
            ));
            return Kind::Unknown;
        }
        Kind::List(Box::new(Kind::Text))
    }

    /// `20% of fee`: the kind of `fee`.
    fn percent_kind(&mut self, percent: &Expr, of: &Expr, span: Span, context: &Context) -> Kind {
        let percent_kind = self.infer(percent, context);
        let kind = self.infer(of, context);
        if percent_kind.known() && percent_kind != Kind::Number {
            self.problems.push(Diagnostic::new(
                percent.span,
                format!(
                    "A percent is a number, but {percent} is {}.\n\
                     20% of fee is a fifth of the fee.",
                    percent_kind.with_article()
                ),
            ));
            return Kind::Unknown;
        }
        if kind.known() && kind != Kind::Number && !matches!(kind, Kind::Money(_)) {
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "% of takes part of a number or an amount of money, but {of} is {}.",
                    kind.with_article()
                ),
            ));
            return Kind::Unknown;
        }
        kind
    }

    /// `convert 100 USD to EUR at 0.92`: money in the new currency.
    fn convert_kind(
        &mut self,
        amount: &Expr,
        currency: &str,
        currency_span: Span,
        rate: &Expr,
        context: &Context,
    ) -> Kind {
        let kind = self.infer(amount, context);
        let rate_kind = self.infer(rate, context);
        let Kind::Money(from) = &kind else {
            if kind.known() {
                self.problems.push(Diagnostic::new(
                    amount.span,
                    format!(
                        "convert changes money from one currency to another, \
                         but {amount} is {}.",
                        kind.with_article()
                    ),
                ));
            }
            return Kind::Unknown;
        };
        if from == currency {
            self.problems.push(Diagnostic::new(
                currency_span,
                format!(
                    "{amount} is already in {currency}, so there's nothing to convert.\n\
                     Use the amount as it is."
                ),
            ));
            return Kind::Unknown;
        }
        if rate_kind.known() && rate_kind != Kind::Number {
            self.problems.push(Diagnostic::new(
                rate.span,
                format!(
                    "A rate is a plain number, how many {currency} one {from} is worth, \
                     but {rate} is {}.",
                    rate_kind.with_article()
                ),
            ));
            return Kind::Unknown;
        }
        if rate
            .written_amount()
            .is_some_and(|rate| rate <= Decimal::ZERO)
        {
            self.problems.push(Diagnostic::new(
                rate.span,
                format!(
                    "A rate is more than zero, but this one is {rate}.\n\
                     at 0.92 means one {from} is worth 0.92 {currency}."
                ),
            ));
            return Kind::Unknown;
        }
        Kind::Money(currency.to_string())
    }

    /// `where 1..500` on a parameter: both ends match its kind, and the smaller comes first.
    fn rule(&mut self, param: &Param, rule: &Rule) {
        let name = &param.name;
        let kind = sig_kind(&param.kind, &self.types);
        if !matches!(kind, Kind::Number | Kind::Money(_)) {
            self.problems.push(Diagnostic::new(
                rule.span,
                format!(
                    "where gives the smallest and largest a number or an amount of money can be, \
                     but {name} is {}.\n\
                     For other rules, write require under the fn line.",
                    kind.written_kind()
                ),
            ));
            return;
        }
        let mut fits = true;
        for bound in [&rule.low, &rule.high] {
            let bound_kind = amount_kind(bound);
            if bound_kind == kind {
                continue;
            }
            fits = false;
            let problem = Diagnostic::new(
                bound.span,
                format!(
                    "{name} is {}, so each end of its range is too, but {bound} is {}.\n\
                     A rule can only compare values of the same kind.",
                    kind.written_kind(),
                    bound_kind.written_kind()
                ),
            );
            let amount = bound.written_amount().map(|amount| amount.to_string());
            self.problems.push(match (&kind, amount) {
                (Kind::Money(code), Some(amount)) => problem.suggest(format!("{amount} {code}")),
                (Kind::Number, Some(amount)) => problem.suggest(amount),
                _ => problem,
            });
        }
        let (Some(low), Some(high)) = (rule.low.written_amount(), rule.high.written_amount())
        else {
            return;
        };
        for bound in [&rule.low, &rule.high] {
            if fits && param.kind.is_whole() && !written_whole(bound) {
                self.problems.push(Diagnostic::new(
                    bound.span,
                    format!(
                        "{name} is a whole number, so each end of its range is too, \
                         but {bound} isn't whole.\n\
                         Write a number with nothing after the point."
                    ),
                ));
                return;
            }
        }
        if fits && low > high {
            self.problems.push(
                Diagnostic::new(
                    rule.span,
                    format!(
                        "{name} {rule} starts above where it ends, so no value fits it.\n\
                         Write the smallest value first, then .., then the largest."
                    ),
                )
                .suggest(format!("where {}..{}", rule.high, rule.low)),
            );
        }
    }

    /// A `require` or `ensure` line: a condition about the parameters, and for
    /// `ensure`, about `result`, the value the function gives back.
    fn contract(
        &mut self,
        name: &str,
        contract: &Contract,
        result: Option<&Kind>,
        params: &[Param],
    ) {
        let word = contract.keyword();
        let condition = &contract.condition;
        let mut added_result = false;
        if contract.ensure {
            let Some(result_kind) = result else {
                self.problems.push(Diagnostic::new(
                    contract.span,
                    format!(
                        "ensure promises something about the value {name} gives back, \
                         but {name} gives nothing back.\n\
                         Add -> and a kind to the fn line, or use require for what has to be \
                         true when {name} is called."
                    ),
                ));
                return;
            };
            if let Some(param) = params.iter().find(|param| param.name == "result") {
                self.problems.push(Diagnostic::new(
                    param.name_span,
                    format!(
                        "In an ensure, result is the value {name} gives back, \
                         so a parameter can't be called result.\n\
                         Give the parameter another name."
                    ),
                ));
                return;
            }
            self.defined.push(KnownValue {
                name: "result".to_string(),
                span: contract.span,
                kind: result_kind.clone(),
                mutable: false,
                loop_counter: false,
                origin: Origin::Result(name.to_string()),
                created: format!("the value {name} gives back"),
            });
            added_result = true;
        } else if condition.names().iter().any(|used| used == "result")
            && !params.iter().any(|param| param.name == "result")
        {
            self.problems.push(Diagnostic::new(
                contract.span,
                format!(
                    "result is the value {name} gives back, and it doesn't exist yet when \
                     {name} is called.\n\
                     Check result with ensure instead of require."
                ),
            ));
            return;
        }
        let kind = self.value(condition, None, &|fixed| format!("{word} {fixed}"));
        if added_result {
            self.defined.pop();
        }
        if kind.known() && kind != Kind::Bool {
            self.problems.push(Diagnostic::new(
                condition.span,
                format!(
                    "{word} needs a condition that is true or false, but {condition} is {}.\n\
                     Compare it to something, like {}.",
                    kind.with_article(),
                    condition_example(condition, &kind)
                ),
            ));
        }
    }

    fn return_value(&mut self, value: Option<&Expr>, span: Span) {
        let Some(name) = self.in_function.clone() else {
            self.problems.push(Diagnostic::new(
                span,
                "return only goes inside a function, to give a value back.\n\
                 On its own line, use say to show a value.",
            ));
            return;
        };
        let result = self.func(&name).and_then(|func| func.result.clone());
        if let Some(value) = value {
            let whole = self.func(&name).is_some_and(|func| func.whole_result);
            if whole && !written_whole(value) {
                self.problems.push(Diagnostic::new(
                    value.span,
                    format!(
                        "{name} gives back a whole number, but {value} isn't whole.\n\
                         Return a number with nothing after the point, or write -> number \
                         on the fn line to give back any number."
                    ),
                ));
                return;
            }
        }
        match (result, value) {
            (Some(expected), Some(value)) => {
                let kind = self.value(value, None, &|fixed| format!("return {fixed}"));
                if matches!(value.kind, ExprKind::Missing) && matches!(expected, Kind::Maybe(_)) {
                    return;
                }
                if kind.known() && kind != expected {
                    let shown = value.to_string();
                    if matches!(&expected, Kind::Maybe(inner) if **inner == kind) {
                        let problem = Diagnostic::new(
                            value.span,
                            format!(
                                "{name} gives back {}, so return has to say that {value} was found.\n\
                                 return found gives a value back, and return missing gives nothing back.",
                                expected.with_article()
                            ),
                        );
                        // found takes a calculation; anything longer needs brackets.
                        let wrap = shown.contains(' ')
                            && matches!(kind, Kind::Bool | Kind::List(_) | Kind::Record(_));
                        self.problems.push(if shown.contains('\n') {
                            problem
                        } else if wrap {
                            problem.suggest(format!("return found ({shown})"))
                        } else {
                            problem.suggest(format!("return found {shown}"))
                        });
                        return;
                    }
                    self.problems.push(Diagnostic::new(
                        value.span,
                        format!(
                            "{name} gives back {}, but {value} is {}.\n\
                             return has to give back {}.",
                            expected.with_article(),
                            kind.with_article(),
                            expected.written_kind()
                        ),
                    ));
                }
            }
            (Some(expected), None) => {
                let example = match &expected {
                    Kind::Number => Some("return 1"),
                    Kind::Text => Some("return \"Hello\""),
                    Kind::Bool => Some("return true"),
                    Kind::Maybe(_) => Some("return missing"),
                    _ => None,
                };
                let problem = Diagnostic::new(
                    span,
                    format!(
                        "{name} gives back {}, so return needs a value after it.\n\
                         The value goes on the same line as return.",
                        expected.with_article()
                    ),
                );
                self.problems.push(match example {
                    Some(example) => problem.suggest(example),
                    None => problem,
                });
            }
            (None, Some(value)) => {
                self.problems.push(Diagnostic::new(
                    value.span,
                    format!(
                        "{name} doesn't give a value back, so return stands on its own.\n\
                         To give {value} back, write what {name} gives back after ->."
                    ),
                ));
            }
            (None, None) => {}
        }
    }

    /// `check charge(0 USD) fails Declined`: the call exists, and can fail that way.
    fn check_fails(&mut self, value: &Expr, failure: &str, failure_span: Span, keyword: &str) {
        let ExprKind::Call {
            name,
            name_span,
            args,
        } = &value.kind
        else {
            return;
        };
        let func = self.call_fn(name, args);
        self.handling = true;
        if func.as_ref().is_some_and(|func| func.result.is_none()) {
            self.call_statement(name, *name_span, args);
        } else {
            self.value(value, None, &|fixed| {
                format!("{keyword} {fixed} fails {failure}")
            });
        }
        self.handling = false;
        let Some(func) = func else {
            return;
        };
        if func.fails.is_empty() {
            self.problems.push(Diagnostic::new(
                failure_span,
                format!(
                    "{name} never fails, so this {} can't pass.\n\
                     A function names its failures under the fn line, like fails {failure}. A \
                     broken require or where isn't a failure: it is a mistake in the program, \
                     and stops it.",
                    if keyword == "check" {
                        "check"
                    } else {
                        "example"
                    }
                ),
            ));
        } else if !func.fails.iter().any(|fails| fails == failure) {
            let problem = Diagnostic::new(
                failure_span,
                format!(
                    "{value} doesn't fail with {failure}.\n\
                     It fails with {}.",
                    func.fails.join(" or ")
                ),
            );
            let closest = closest_match(failure, func.fails.iter().map(String::as_str))
                .or(match func.fails.as_slice() {
                    [only] => Some(only.as_str()),
                    _ => None,
                })
                .map(|fixed| format!("{keyword} {value} fails {fixed}"));
            self.problems.push(match closest {
                Some(fixed) => problem.suggest(fixed),
                None => problem,
            });
        } else if self.in_transaction && failure == crate::database::FAILED {
            self.problems.push(Diagnostic::new(
                failure_span,
                "A DatabaseFailed inside a transaction can't be tested there.\n\
                 The changes are undone, and the on DatabaseFailed line after the \
                 transaction runs. Test the call outside the transaction.",
            ));
        }
    }

    fn call_statement(&mut self, name: &str, name_span: Span, args: &[Expr]) {
        let Some(func) = self.func(name) else {
            self.missing_function(name, name_span, args);
            return;
        };
        if let Some(result) = &func.result {
            let suggestion = format!("var result = {}", call_written(name, args));
            let message = if self.handling {
                format!(
                    "{name} gives back {}, and this call doesn't keep it.\n\
                     Write var result = {}, then handle each failure with on.",
                    result.with_article(),
                    call_written(name, args)
                )
            } else {
                format!(
                    "{name} gives back {}, so the call has to be used.\n\
                     say {} shows what it gives back.",
                    result.with_article(),
                    func.written
                )
            };
            self.problems.push(
                Diagnostic::new(name_span, message).suggest(if self.handling {
                    suggestion
                } else {
                    format!("say {}", call_written(name, args))
                }),
            );
            if !self.handling {
                return;
            }
        }
        // What handles this call doesn't handle the calls inside its parentheses.
        let saved = std::mem::replace(&mut self.handling, false);
        self.check_args(name, name_span, args, &func);
        self.handling = saved;
        self.require_handled(&func, name_span);
    }

    /// Money arithmetic, when either side is money. `None` when neither side is.
    fn money_arithmetic(
        &mut self,
        op: Arithmetic,
        expr: &Expr,
        left: &Expr,
        right: &Expr,
        left_kind: &Kind,
        right_kind: &Kind,
    ) -> Option<Kind> {
        let left_code = match left_kind {
            Kind::Money(code) => Some(code.clone()),
            _ => None,
        };
        let right_code = match right_kind {
            Kind::Money(code) => Some(code.clone()),
            _ => None,
        };
        if left_code.is_none() && right_code.is_none() {
            return None;
        }
        if let (Some(left_money), Some(right_money)) = (&left_code, &right_code) {
            if left_money == right_money && matches!(op, Arithmetic::Add | Arithmetic::Subtract) {
                return Some(Kind::Money(left_money.clone()));
            }
        }
        if op == Arithmetic::Multiply {
            if let (Some(code), Kind::Number) = (&left_code, right_kind) {
                return Some(Kind::Money(code.clone()));
            }
            if let (Some(code), Kind::Number) = (&right_code, left_kind) {
                return Some(Kind::Money(code.clone()));
            }
        }
        if let (Some(code), Kind::Number) = (&left_code, right_kind) {
            if op == Arithmetic::Divide {
                return Some(Kind::Money(code.clone()));
            }
        }
        let why = if left_code.is_some() && right_code.is_some() && left_code != right_code {
            format!(
                "Quill won't mix currencies. Change one with convert, at the rate you were given: \
                 convert {right} to {} at 0.92.",
                left_code.unwrap_or_default()
            )
        } else if matches!(op, Arithmetic::Add | Arithmetic::Subtract) {
            "Add or subtract two amounts in the same currency, like 100 USD + 50 USD.".to_string()
        } else if op == Arithmetic::Divide {
            "Divide money by a number, as in 100 USD / 2.".to_string()
        } else if op == Arithmetic::Remainder {
            "A remainder needs two numbers. Money can be added, subtracted, multiplied by a number, or divided by a number.".to_string()
        } else {
            "Multiply money by a number, as in 100 USD * 0.90.".to_string()
        };
        self.problems.push(Diagnostic::new(
            expr.span,
            format!(
                "You're {} {} ({left}) and {} ({right}).\n{why}",
                op.verb(),
                left_kind.name(),
                right_kind.name()
            ),
        ));
        Some(Kind::Unknown)
    }

    /// The function called `name`: one the program writes, one of Quill's own, or the
    /// reading that `as KIND` makes.
    fn func(&self, name: &str) -> Option<KnownFn> {
        if let Some(found) = self.functions.iter().find(|func| func.name == name) {
            return Some(found.clone());
        }
        if name == parser::ASK || parser::kind_asked(name).is_some() {
            let (result, fails) = match parser::kind_asked(name) {
                Some(kind) => (sig_kind(&kind, &self.types), vec!["ModelFailed", "Invalid"]),
                None => (Kind::Text, vec!["ModelFailed"]),
            };
            return Some(KnownFn {
                name: name.to_string(),
                span: Span::default(),
                params: vec![("the question".to_string(), Kind::Text)],
                rules: vec![None],
                whole: vec![false],
                whole_result: false,
                result: Some(result),
                fails: fails.into_iter().map(str::to_string).collect(),
                written: "ask \"a question\", or ask \"a question\" as Review".to_string(),
            });
        }
        let kind = parser::kind_read_as(name)?;
        Some(KnownFn {
            name: name.to_string(),
            span: Span::default(),
            params: vec![("the JSON".to_string(), Kind::Text)],
            rules: vec![None],
            whole: vec![false],
            whole_result: false,
            result: Some(sig_kind(&kind, &self.types)),
            fails: vec!["Invalid".to_string()],
            written: format!("as reads JSON text, like body {name}"),
        })
    }

    /// The function a call runs, with every failure the call can leave with. Reading a
    /// call's answer with `as`, like `query(...) as list of Booking`, fails the way that
    /// call fails, and with `Invalid`.
    fn call_fn(&self, name: &str, args: &[Expr]) -> Option<KnownFn> {
        let mut func = self.func(name)?;
        if let Some(read) = read_call(name, args) {
            if let Some(inner) = self.func(read) {
                let mut fails = inner.fails;
                fails.retain(|failure| !func.fails.contains(failure));
                fails.append(&mut func.fails);
                func.fails = fails;
            }
        }
        Some(func)
    }

    fn require_handled(&mut self, func: &KnownFn, span: Span) {
        if func.fails.is_empty() || self.handling {
            return;
        }
        if func.name.starts_with(parser::ASK) {
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "Asking a model can fail with {}: the model may be out of reach, \
                     or say no.\n\
                     Handle each with on under this line, or write try in front, \
                     inside a function that fails the same way.",
                    func.fails.join(" or ")
                ),
            ));
            return;
        }
        if let Some(kind) = func.name.strip_prefix(parser::AS) {
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "Reading text as {kind} fails with Invalid when the text isn't JSON \
                     of that shape.\n\
                     Handle it with on Invalid under this line, or write try in front, \
                     inside a function that fails with Invalid."
                ),
            ));
            return;
        }
        self.problems.push(Diagnostic::new(
            span,
            format!(
                "{} can fail with {}.\n\
                 Handle each failure with on under the call, or write try {}(...) \
                 inside a function that fails the same way.",
                func.name,
                func.fails.join(" or "),
                func.name
            ),
        ));
    }

    fn check_handlers(&mut self, value: &Expr, handlers: &[Handler]) {
        let ExprKind::Call {
            name,
            name_span,
            args,
        } = &value.kind
        else {
            return;
        };
        let Some(func) = self.call_fn(name, args) else {
            return;
        };
        let gives = func.result.clone();
        self.cover_failures(&func, *name_span, handlers, gives.as_ref());
    }

    /// `on Declined -> "declined"`: the value takes the place of the call's answer.
    fn recovery_value(
        &mut self,
        func: &KnownFn,
        handler: &Handler,
        value: &Expr,
        gives: Option<&Kind>,
    ) {
        let failure = &handler.name;
        let Some(expected) = gives else {
            self.problems.push(
                Diagnostic::new(
                    value.span,
                    format!(
                        "{} gives nothing back, so on {failure} can't give a value in its place.\n\
                         Write what to do instead, like say.",
                        func.name
                    ),
                )
                .suggest(format!("on {failure} -> say \"{failure}\"")),
            );
            return;
        };
        let kind = self.value(value, None, &|fixed| format!("on {failure} -> {fixed}"));
        if matches!(value.kind, ExprKind::Missing) && matches!(expected, Kind::Maybe(_)) {
            return;
        }
        if kind.known() && &kind != expected {
            self.problems.push(Diagnostic::new(
                value.span,
                format!(
                    "{} gives back {}, but {value} is {}.\n\
                     The value after -> takes the place of the call's answer, \
                     so it has to be {} too.",
                    func.name,
                    expected.with_article(),
                    kind.with_article(),
                    expected.written_kind()
                ),
            ));
        }
    }

    /// A `when` that gives a value: every condition is true/false, and every case
    /// gives the same kind of value.
    fn when_kind(&mut self, arms: &[ValueArm], context: &Context) -> Kind {
        let mut given = Vec::new();
        for arm in arms {
            if let Some(condition) = &arm.condition {
                let kind = self.infer(condition, context);
                if kind.known() && kind != Kind::Bool {
                    self.problems.push(Diagnostic::new(
                        condition.span,
                        format!(
                            "A case of a when needs a condition that is true or false, \
                             but {condition} is {}.\n\
                             Compare it to something, like {}.",
                            kind.with_article(),
                            condition_example(condition, &kind)
                        ),
                    ));
                }
            }
            let kind = self.infer(&arm.value, context);
            given.push((kind, arm.value.clone()));
        }
        self.same_kind(given)
    }

    /// The kind every case of a `when` gives. Each case gives the same kind; `missing`
    /// fits when the others are maybe values.
    fn same_kind(&mut self, given: Vec<(Kind, Expr)>) -> Kind {
        let mut first: Option<(Kind, &Expr)> = None;
        let mut saw_missing = false;
        for (kind, value) in &given {
            let kind = kind.clone();
            if matches!(value.kind, ExprKind::Missing) {
                saw_missing = true;
                continue;
            }
            if !kind.known() {
                continue;
            }
            match &first {
                None => first = Some((kind, value)),
                Some((expected, earlier)) if &kind != expected => {
                    self.problems.push(Diagnostic::new(
                        value.span,
                        format!(
                            "Every case of this when has to give the same kind of value.\n\
                             {earlier} on line {} is {}, but {} is {}.",
                            earlier.span.line,
                            expected.with_article(),
                            value,
                            kind.with_article()
                        ),
                    ));
                }
                Some(_) => {}
            }
        }
        match first {
            Some((Kind::Maybe(inner), _)) => Kind::Maybe(inner),
            Some((_, value)) if saw_missing => {
                let span = given
                    .iter()
                    .find(|(_, given)| matches!(given.kind, ExprKind::Missing))
                    .map_or(value.span, |(_, given)| given.span);
                self.problems.push(Diagnostic::new(
                    span,
                    format!(
                        "missing only fits a when whose other cases are maybe values.\n\
                         Write found before the other values, like found {value}."
                    ),
                ));
                Kind::Unknown
            }
            Some((kind, _)) => kind,
            None => Kind::Unknown,
        }
    }

    fn check_call_handlers(&mut self, name: &str, call_span: Span, handlers: &[Handler]) {
        let Some(func) = self.func(name) else {
            return;
        };
        let span = handlers
            .first()
            .map(|handler| handler.span)
            .unwrap_or(call_span);
        self.cover_failures(&func, span, handlers, None);
    }

    /// `gives` is the kind the call gives back, when its answer is kept with `=` or `set`.
    fn cover_failures(
        &mut self,
        func: &KnownFn,
        span: Span,
        handlers: &[Handler],
        gives: Option<&Kind>,
    ) {
        // Inside a transaction, a database call without its own `on` is covered by the
        // `on DatabaseFailed` line after the block.
        if self.in_transaction
            && handlers.is_empty()
            && (func.name == "query" || func.name == "change")
        {
            return;
        }
        if func.fails.is_empty() {
            if !handlers.is_empty() {
                self.problems.push(Diagnostic::new(
                    handlers[0].span,
                    format!(
                        "{} doesn't fail, so on doesn't belong here.\n\
                         on handles a failure named in fails.",
                        func.name
                    ),
                ));
            }
            return;
        }
        let mut seen = Vec::new();
        for handler in handlers {
            if !func.fails.iter().any(|name| name == &handler.name) {
                self.problems.push(Diagnostic::new(
                    handler.name_span,
                    format!(
                        "{} doesn't fail with {}.\n\
                         It fails with {}.",
                        func.name,
                        handler.name,
                        func.fails.join(" or ")
                    ),
                ));
            } else if seen.contains(&handler.name) {
                self.problems.push(Diagnostic::new(
                    handler.name_span,
                    format!(
                        "{} is already handled.\n\
                         Each failure needs one on.",
                        handler.name
                    ),
                ));
            } else {
                seen.push(handler.name.clone());
            }
            let body = match &handler.body {
                Recovery::Stop(body) => body,
                Recovery::Value(value) => {
                    self.with_reason(handler, |checker| {
                        checker.recovery_value(func, handler, value, gives)
                    });
                    continue;
                }
            };
            if self.in_function.is_some() {
                if let Some(result) = self
                    .functions
                    .iter()
                    .find(|outer| self.in_function.as_deref() == Some(outer.name.as_str()))
                    .and_then(|outer| outer.result.clone())
                {
                    if !always_returns(body) {
                        self.problems.push(Diagnostic::new(
                            handler.span,
                            format!(
                                "This on has to give back {}, or the function stops without a value.\n\
                                 End it with return.",
                                result.with_article()
                            ),
                        ));
                    }
                }
            }
            let _ = self.with_reason(handler, |checker| checker.statement(body));
        }
        for name in &func.fails {
            if !seen.contains(name) {
                self.problems.push(
                    Diagnostic::new(
                        span,
                        format!(
                            "{name} isn't handled.\n\
                             {} can fail with {name}, so the call needs on {name}.",
                            match func.name.strip_prefix(parser::AS) {
                                Some(kind) => format!("Reading text as {kind}"),
                                None => func.name.clone(),
                            }
                        ),
                    )
                    .suggest(format!("on {name} -> say \"{name}\"")),
                );
            }
        }
    }

    /// `booking with paid = true`: the same kind as `booking`, whose fields the changes
    /// name, each with a value of that field's kind.
    fn changed_copy(&mut self, record: &Expr, fields: &[parser::Field], context: &Context) -> Kind {
        let kind = self.infer(record, context);
        let known = match &kind {
            Kind::Record(known) => known.clone(),
            Kind::Unknown => {
                for field in fields {
                    self.infer(&field.value, context);
                }
                return Kind::Unknown;
            }
            other => {
                self.problems.push(Diagnostic::new(
                    record.span,
                    format!(
                        "with changes fields of a record, but {record} is {}.\n\
                         booking with paid = true is a copy of the record booking, with paid changed.",
                        other.with_article()
                    ),
                ));
                return Kind::Unknown;
            }
        };
        let names: Vec<&str> = known.iter().map(|field| field.name.as_str()).collect();
        for field in fields {
            let value_kind = self.infer(&field.value, context);
            let Some(expected) = known.iter().find(|known| known.name == field.name) else {
                let problem = Diagnostic::new(
                    field.name_span,
                    format!(
                        "{record} has no field called {}.\n\
                         Its fields are {}. with changes fields a record already has.",
                        field.name,
                        names.join(", ")
                    ),
                );
                self.problems
                    .push(match closest_match(&field.name, names.iter().copied()) {
                        Some(fixed) => problem.suggest(fixed.to_string()),
                        None => problem,
                    });
                continue;
            };
            let what = What::Field(expected.kind.clone());
            self.see(&field.name, field.name_span, expected.span, what);
            let fits = matches!(field.value.kind, ExprKind::Missing)
                && matches!(expected.kind, Kind::Maybe(_));
            if !fits && value_kind.known() && expected.kind.known() && value_kind != expected.kind {
                self.problems.push(Diagnostic::new(
                    field.value.span,
                    format!(
                        "{record}.{} is {}, but {} is {}.\n\
                         A copy keeps the kind of each field.",
                        field.name,
                        expected.kind.written_kind(),
                        field.value,
                        value_kind.with_article()
                    ),
                ));
            }
        }
        kind
    }

    /// The choices of the type `name`, when it is a choice type.
    fn choices_of(&self, name: &str) -> Option<Vec<String>> {
        self.types
            .iter()
            .find(|known| known.name == name && !known.choices.is_empty())
            .map(|known| known.choices.clone())
    }

    /// `Status.paid`, when `Status` is a choice type and not a value. `None` when the
    /// dot reads a field of a value instead.
    fn choice_value(&mut self, record: &Expr, name: &str, name_span: Span) -> Option<Kind> {
        let ExprKind::Name(type_name) = &record.kind else {
            return None;
        };
        if self.lookup(type_name).is_some() {
            return None;
        }
        let choices = self.choices_of(type_name)?;
        if !choices.iter().any(|choice| choice == name) {
            let problem = Diagnostic::new(
                name_span,
                format!(
                    "{type_name} has no choice called {name}.\n\
                     Its choices are {}.",
                    choices.join(", ")
                ),
            );
            self.problems.push(
                match closest_match(name, choices.iter().map(String::as_str)) {
                    Some(fixed) => problem.suggest(format!("{type_name}.{fixed}")),
                    None => problem,
                },
            );
            return Some(Kind::Unknown);
        }
        self.see_choice(type_name, name, name_span);
        let made = self
            .types
            .iter()
            .find(|known| &known.name == type_name)
            .map_or(Span::default(), |known| known.span);
        self.see(type_name, record.span, made, What::Type);
        Some(Kind::Choice(type_name.clone()))
    }

    /// `when order.status`, then a case for each choice of its type, or `else`.
    fn open_choice(&mut self, subject: &Expr, type_name: &str, arms: &[Catch], span: Span) {
        let choices = self.choices_of(type_name).unwrap_or_default();
        let listed = choices.join(", ");
        let mut handled: Vec<(String, Span)> = Vec::new();
        let mut otherwise: Option<Span> = None;
        let mut told_maybe = false;
        for arm in arms {
            match &arm.case {
                Case::Found(..) | Case::Missing if told_maybe => {}
                Case::Found(..) | Case::Missing => {
                    told_maybe = true;
                    self.problems.push(Diagnostic::new(
                        arm.span,
                        format!(
                            "{subject} is {}, not a maybe, so it is never found or missing.\n\
                         Its cases are its choices: {listed}.",
                            with_a(type_name)
                        ),
                    ));
                }
                Case::Choices(names) => {
                    if let Some(at) = otherwise {
                        self.problems.push(Diagnostic::new(
                            arm.span,
                            format!(
                                "This case comes after else, on line {}, so it can never run.\n\
                                 Move else to the end.",
                                at.line
                            ),
                        ));
                    }
                    for (name, name_span) in names {
                        if !choices.contains(name) {
                            let problem = Diagnostic::new(
                                *name_span,
                                format!(
                                    "{type_name} has no choice called {name}.\n\
                                     Its choices are {listed}."
                                ),
                            );
                            self.problems.push(
                                match closest_match(name, choices.iter().map(String::as_str)) {
                                    Some(fixed) => problem.suggest(fixed.to_string()),
                                    None => problem,
                                },
                            );
                        } else if let Some((_, first)) =
                            handled.iter().find(|(known, _)| known == name)
                        {
                            self.problems.push(Diagnostic::new(
                                *name_span,
                                format!(
                                    "{name} is already handled on line {}.\n\
                                     Each choice has one case.",
                                    first.line
                                ),
                            ));
                        } else {
                            self.see_choice(type_name, name, *name_span);
                            handled.push((name.clone(), *name_span));
                        }
                    }
                }
                Case::Else => {
                    if otherwise.is_some() {
                        self.problems.push(Diagnostic::new(
                            arm.span,
                            "This when already has an else.\nA when has one else, at the end.",
                        ));
                    }
                    otherwise = Some(arm.span);
                }
            }
            let _ = self.statement(&arm.body);
        }
        let left: Vec<&str> = choices
            .iter()
            .filter(|choice| !handled.iter().any(|(known, _)| known == *choice))
            .map(String::as_str)
            .collect();
        // A found or missing case is already reported; one mistake gives one problem.
        let maybe_cases = arms
            .iter()
            .any(|arm| matches!(arm.case, Case::Found(..) | Case::Missing));
        match otherwise {
            None if !left.is_empty() && !maybe_cases => {
                let (word, them) = if left.len() == 1 {
                    ("choice", "it")
                } else {
                    ("choices", "them")
                };
                self.problems.push(
                    Diagnostic::new(
                        span,
                        format!(
                            "This when doesn't handle the {word} {} of {type_name}.\n\
                             A when on {} handles every choice, so none is forgotten. \
                             Add a case for {them}, or end with else.",
                            left.join(", "),
                            with_a(type_name)
                        ),
                    )
                    .suggest(format!(
                        "{} -> {}",
                        left.join(", "),
                        self.case_body()
                    )),
                );
            }
            Some(at) if left.is_empty() && !choices.is_empty() => {
                self.problems.push(Diagnostic::new(
                    at,
                    format!(
                        "Every choice of {type_name} is handled above, so else can never run.\n\
                         Take else away."
                    ),
                ));
            }
            _ => {}
        }
    }

    fn open_maybe(&mut self, subject: &Expr, arms: &[Catch], span: Span) {
        let kind = self.value(subject, None, &|fixed| format!("when {fixed}"));
        if let Kind::Choice(type_name) = &kind {
            self.open_choice(subject, type_name, arms, span);
            return;
        }
        if let Some(arm) = arms
            .iter()
            .find(|arm| matches!(arm.case, Case::Choices(_) | Case::Else))
        {
            if kind.known() && !matches!(kind, Kind::Maybe(_)) {
                self.problems.push(Diagnostic::new(
                    subject.span,
                    format!(
                        "when {subject} names cases, but {subject} is {}.\n\
                         Cases like paid -> go under a when on a choice, written \
                         type Status is one of pending, paid. For other values, write a \
                         condition in each case: when, then {subject} == ... -> ....",
                        kind.with_article()
                    ),
                ));
            } else if kind.known() {
                self.problems.push(Diagnostic::new(
                    arm.span,
                    format!(
                        "{subject} is a maybe, so its cases are found and missing.\n\
                         found name -> ... uses the value when it is there."
                    ),
                ));
            }
            for arm in arms {
                let _ = self.statement(&arm.body);
            }
            return;
        }
        let inner = match kind {
            Kind::Maybe(inner) => *inner,
            Kind::Unknown => Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    subject.span,
                    format!(
                        "when opens a maybe here, but {subject} is {}.\n\
                         A maybe comes back from a function written -> maybe, \
                         and the cases below are found and missing.",
                        other.with_article()
                    ),
                ));
                Kind::Unknown
            }
        };
        let mut saw_found = false;
        let mut saw_missing = false;
        for arm in arms {
            match &arm.case {
                Case::Found(name, name_span) => {
                    if saw_found {
                        self.problems.push(Diagnostic::new(
                            *name_span,
                            "found is already handled above.\n\
                             A maybe has one found case and one missing case.",
                        ));
                    }
                    saw_found = true;
                    let saved = self.hide(name);
                    self.defined.push(KnownValue {
                        name: name.clone(),
                        span: *name_span,
                        kind: inner.clone(),
                        mutable: false,
                        loop_counter: false,
                        origin: Origin::Found,
                        created: format!("found {name}"),
                    });
                    self.see_created();
                    let _ = self.statement(&arm.body);
                    self.defined.pop();
                    self.restore(saved);
                }
                Case::Choices(_) | Case::Else => {}
                Case::Missing => {
                    if saw_missing {
                        self.problems.push(Diagnostic::new(
                            arm.span,
                            "missing is already handled above.\n\
                             A maybe has one found case and one missing case.",
                        ));
                    }
                    saw_missing = true;
                    let _ = self.statement(&arm.body);
                }
            }
        }
        if !saw_found {
            self.problems.push(
                Diagnostic::new(
                    span,
                    "This when doesn't handle found.\n\
                     found name -> ... uses the value when it is there.",
                )
                .suggest(if self.giving > 0 {
                    "found value -> value"
                } else {
                    "found value -> say value"
                }),
            );
        }
        if !saw_missing {
            self.problems.push(
                Diagnostic::new(
                    span,
                    "This when doesn't handle missing.\n\
                     A maybe can be missing, and that case has to be handled too.",
                )
                .suggest(if self.giving > 0 {
                    "missing -> \"...\""
                } else {
                    "missing -> say \"none\""
                }),
            );
        }
    }

    /// What a suggested case does: a value in a `when` that gives one, else a `say`.
    fn case_body(&self) -> &'static str {
        if self.giving > 0 {
            "\"...\""
        } else {
            "say \"...\""
        }
    }

    fn fail_name(&mut self, name: &str, span: Span) {
        let Some(function) = self.in_function.clone() else {
            self.problems.push(Diagnostic::new(
                span,
                "fail only goes inside a function that declares fails.",
            ));
            return;
        };
        let declared = self
            .func(&function)
            .map(|func| func.fails.clone())
            .unwrap_or_default();
        if !declared.iter().any(|failure| failure == name) {
            let listed = if declared.is_empty() {
                format!("{function} doesn't declare any failures. Add fails {name} under fn.")
            } else {
                format!("{function} fails with {}.", declared.join(" or "))
            };
            self.problems.push(Diagnostic::new(
                span,
                format!("{function} doesn't fail with {name}.\n{listed}"),
            ));
        }
    }

    fn try_call(&mut self, inner: &Expr) -> Kind {
        let ExprKind::Call { name, args, .. } = &inner.kind else {
            self.problems.push(Diagnostic::new(
                inner.span,
                "try needs a call after it.\n\
                 try charge(amount) runs charge and passes its failures upward.",
            ));
            return Kind::Unknown;
        };
        let Some(function) = self.in_function.clone() else {
            self.problems.push(Diagnostic::new(
                inner.span,
                "try goes inside a function that fails the same way.\n\
                 At the top of the program, handle each failure with on.",
            ));
            return Kind::Unknown;
        };
        let saved = self.handling;
        self.handling = true;
        let kind = self.value(inner, None, &|fixed| format!("try {fixed}"));
        self.handling = saved;
        let callee = self.call_fn(name, args);
        let caller = self.func(&function);
        if let (Some(callee), Some(caller)) = (callee, caller) {
            if callee.fails.is_empty() {
                self.problems.push(Diagnostic::new(
                    inner.span,
                    format!(
                        "try is for a call that can fail.\n\
                         {name} doesn't fail, so call it without try."
                    ),
                ));
            }
            for failure in &callee.fails {
                if !caller.fails.iter().any(|name| name == failure) {
                    self.problems.push(Diagnostic::new(
                        inner.span,
                        format!(
                            "{function} doesn't fail with {failure}, so it can't pass that failure on.\n\
                             Add {failure} after fails, or handle it with on."
                        ),
                    ));
                }
            }
        }
        kind
    }

    fn missing_function(&mut self, name: &str, span: Span, args: &[Expr]) {
        if let Some(later) = self.function_later(name, span.line) {
            let in_example = self.program.statements.iter().any(|statement| {
                matches!(
                    statement,
                    Statement::Check { example: true, span: at, .. }
                    | Statement::CheckFails { example: true, span: at, .. }
                        if at.line == span.line
                )
            });
            let fix = if in_example {
                format!(
                    "An example runs after the fn right below it. Move this example \
                     directly above fn {name}, with no other lines between them."
                )
            } else {
                "Write the function above the line that calls it.".to_string()
            };
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "{name} is used here, but the function isn't written until line {}.\n{fix}",
                    later.line
                ),
            ));
            return;
        }
        if matches!(
            name,
            "trim" | "uppercase" | "lowercase" | "join" | "replace" | "length"
        ) {
            let example = match name {
                "join" => "join names with \", \"",
                "replace" => "replace \"-\" with \" \" in code",
                "length" => "length of name",
                _ => "",
            };
            let example = if example.is_empty() {
                format!("{name} name")
            } else {
                example.to_string()
            };
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "There's no function called {name}, and the text tool {name} takes no brackets.\n\
                     Write {example}. For a longer value, put a space before the bracket: \
                     {} (parts at 1).",
                    if name == "length" { "length of" } else { name }
                ),
            ));
            return;
        }
        if let Some(module) = native::find(name).and_then(|(_, native)| native.module) {
            self.problems.push(
                Diagnostic::new(
                    span,
                    format!(
                        "{name} is part of Quill's {module} module, \
                         which this program doesn't bring.\n\
                         Add bring {module} at the top, so a reader sees what the program uses."
                    ),
                )
                .suggest(format!("bring {module}")),
            );
            return;
        }
        let problem = Diagnostic::new(
            span,
            format!(
                "There's no function called {name}.\n\
                 Write it with fn {name}(...) above this line."
            ),
        );
        let names = self.functions.iter().map(|func| func.name.as_str());
        let closest = closest_match(name, names);
        if closest.is_none() {
            if let Some(why) = habits::statement_word(name) {
                let problem = Diagnostic::new(span, why);
                self.problems.push(match args {
                    [value] if habits::shows(name) => problem.suggest(format!("say {value}")),
                    _ => problem,
                });
                return;
            }
        }
        self.problems.push(match closest {
            Some(fixed) => problem.suggest(fixed.to_string()),
            None => problem.suggest(format!("fn {name}() -> number\n  return 1")),
        });
    }

    fn check_args(&mut self, name: &str, span: Span, args: &[Expr], func: &KnownFn) {
        self.see_function(span, func);
        let optional = func.span == Span::default()
            && native::last_is_optional(name)
            && args.len() + 1 == func.params.len();
        if args.len() != func.params.len() && !optional {
            let count = func.params.len();
            let word = if count == 1 { "value" } else { "values" };
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "{name} takes {count} {word}, but this call has {}.\n\
                     {}.",
                    args.len(),
                    func.written
                ),
            ));
        }
        for (index, arg) in args.iter().enumerate() {
            let kind = self.value(arg, None, &|fixed| {
                let mut args = args.to_vec();
                if let Some(slot) = args.get_mut(index) {
                    *slot = fixed.clone();
                }
                call_written(name, &args)
            });
            if let Some((param, expected)) = func.params.get(index) {
                if matches!(arg.kind, ExprKind::Missing) && matches!(expected, Kind::Maybe(_)) {
                    continue;
                }
                if kind.known() && expected.known() && kind != *expected {
                    self.problems.push(Diagnostic::new(
                        arg.span,
                        format!(
                            "{name} needs {} for {param}, but {arg} is {}.\n\
                             {}.",
                            expected.written_kind(),
                            kind.with_article(),
                            func.written
                        ),
                    ));
                    continue;
                }
                if func.whole.get(index) == Some(&true) && !written_whole(arg) {
                    self.problems.push(Diagnostic::new(
                        arg.span,
                        format!(
                            "{name} takes {param} as a whole number, but {arg} isn't whole.\n\
                             Line {} says {}. Give {name} a number with nothing after the point.",
                            func.span.line, func.written
                        ),
                    ));
                    continue;
                }
                let rule = func.rules.get(index).and_then(Option::as_ref);
                if let (Some(rule), Some(given)) = (rule, arg.written_amount()) {
                    let low = rule.low.written_amount();
                    let high = rule.high.written_amount();
                    let outside =
                        low.is_some_and(|low| given < low) || high.is_some_and(|high| given > high);
                    if outside {
                        self.problems.push(Diagnostic::new(
                            arg.span,
                            format!(
                                "{name} takes {param} {}, but this call gives {arg}.\n\
                                 Line {} says {param} {rule}. \
                                 Give {name} a value in that range.",
                                rule.range(),
                                func.span.line
                            ),
                        ));
                    }
                }
            }
        }
        self.permitted(name, span, args);
    }

    /// `ask` needs `bring ai`, and a permit for a model's key (and, for Claude, its host).
    fn can_ask(&mut self, span: Span) {
        if !self.modules.iter().any(|module| module == "ai") {
            self.problems.push(
                Diagnostic::new(
                    span,
                    "ask is part of Quill's ai module, which this program doesn't bring.\n\
                     Add bring ai at the top, so a reader sees that the program asks a model.",
                )
                .suggest("bring ai"),
            );
            return;
        }
        let claude = self.permits.allows(Permission::Env, crate::ai::CLAUDE_KEY);
        let openai = self.permits.allows(Permission::Env, crate::ai::OPENAI_KEY);
        if !claude && !openai {
            self.problems.push(
                Diagnostic::new(
                    span,
                    format!(
                        "ask needs a key for a model, and the program permits none.\n\
                         Add permit env \"{}\" to ask Claude, or permit env \"{}\" for an \
                         OpenAI-compatible service. The key itself stays in the setting, out of the code.",
                        crate::ai::CLAUDE_KEY,
                        crate::ai::OPENAI_KEY
                    ),
                )
                .suggest(format!("permit env \"{}\"", crate::ai::CLAUDE_KEY)),
            );
            return;
        }
        let any_host = self
            .permits
            .list
            .iter()
            .any(|(access, _)| *access == Permission::Net);
        if claude && !any_host {
            self.problems.push(
                Diagnostic::new(
                    span,
                    "ask sends the question to Claude at api.anthropic.com, \
                     and the program has no permit to reach it.\n\
                     Add a permit for the host at the top of the program.",
                )
                .suggest("permit net \"api.anthropic.com\""),
            );
        }
    }

    /// A native call that names a file, a host or a setting in the call itself needs
    /// a permit for it, found before the program runs.
    fn permitted(&mut self, name: &str, span: Span, args: &[Expr]) {
        let Some((_, native)) = native::find(name) else {
            return;
        };
        // A function the program wrote, like its own fetch when it doesn't bring http.
        if self
            .functions
            .iter()
            .any(|func| func.name == name && func.span != Span::default())
        {
            return;
        }
        if let Some(module) = native.module {
            if !self.modules.iter().any(|brought| brought == module) {
                self.problems.push(
                    Diagnostic::new(
                        span,
                        format!(
                            "{name} is part of Quill's {module} module, \
                             which this program doesn't bring.\n\
                             Add bring {module} at the top, so a reader sees what the program uses."
                        ),
                    )
                    .suggest(format!("bring {module}")),
                );
                return;
            }
        }
        if native::last_is_optional(name) {
            if let Some(values) = args.get(2) {
                let kind = self.value(values, None, &|fixed| fixed.to_string());
                if kind.known() && !matches!(kind, Kind::Record(_)) {
                    self.problems.push(Diagnostic::new(
                        values.span,
                        format!(
                            "{name}'s values are a record, one field for each :name in the SQL, \
                             but {values} is {}.\n\
                             Write record id = 7 to fill :id, or leave the values out when the SQL \
                             has no :name.",
                            kind.with_article()
                        ),
                    ));
                }
            }
        }
        if name == "respond" {
            if let Some(status) = args.first() {
                let fits = status
                    .written_amount()
                    .map(|code| code.whole().is_some_and(|code| (100..=599).contains(&code)));
                if fits == Some(false) {
                    self.problems.push(Diagnostic::new(
                        status.span,
                        format!(
                            "respond needs a status from 100 through 599, but this one is {status}.\n\
                             200 means it worked, 201 that something was made, 400 that the \
                             request was wrong, 404 that it wasn't found."
                        ),
                    ));
                }
            }
            if let Some(headers) = args.get(2) {
                let kind = self.value(headers, None, &|fixed| fixed.to_string());
                if kind.known() && kind != Kind::List(Box::new(Kind::Text)) {
                    self.problems.push(Diagnostic::new(
                        headers.span,
                        format!(
                            "respond's headers are a list of text, but {headers} is {}.\n\
                             Each header looks like \"Authorization: Bearer KEY\".",
                            kind.with_article()
                        ),
                    ));
                }
            }
            return;
        }
        if name == "query" || name == "change" {
            let access = if name == "query" {
                Permission::Read
            } else {
                Permission::Write
            };
            let Some(arg) = args.first() else {
                return;
            };
            match &arg.kind {
                ExprKind::Text(target) if crate::database::is_postgres(target) => {
                    if self.permits.allows(Permission::Net, target) {
                        return;
                    }
                    self.problems.push(
                        Diagnostic::new(
                            arg.span,
                            format!(
                                "{name} can't reach {}, because the program has no permit for it.\n\
                                 A program touches only what its permits allow. If it should, add this \
                                 at the top of the program.",
                                native::host_of(target)
                            ),
                        )
                        .suggest(native::permit_for(Permission::Net, target)),
                    );
                }
                ExprKind::Text(target) => {
                    if self.permits.allows(access, target) {
                        return;
                    }
                    self.problems.push(
                        Diagnostic::new(
                            arg.span,
                            format!(
                                "{name} can't {} {target}, because the program has no permit for it.\n\
                                 A program touches only what its permits allow. If it should, add this \
                                 at the top of the program.",
                                native::verb(access)
                            ),
                        )
                        .suggest(native::permit_for(access, target)),
                    );
                }
                _ => {}
            }
            return;
        }
        let Some((access, at)) = native.guard else {
            return;
        };
        let Some(arg) = args.get(at) else {
            return;
        };
        let ExprKind::Text(target) = &arg.kind else {
            return;
        };
        if access == Permission::Net
            && !(target.starts_with("https://") || target.starts_with("http://"))
        {
            self.problems.push(Diagnostic::new(
                arg.span,
                format!(
                    "{target} isn't a web address.\n\
                     A web address starts with https:// or http://, like https://api.example.com/rates."
                ),
            ));
            return;
        }
        if self.permits.allows(access, target) {
            return;
        }
        self.problems.push(
            Diagnostic::new(
                arg.span,
                format!(
                    "{name} can't {} {target}, because the program has no permit for it.\n\
                     A program touches only what its permits allow. If it should, add this \
                     at the top of the program.",
                    native::verb(access)
                ),
            )
            .suggest(native::permit_for(access, target)),
        );
    }

    /// `allow origin "https://kopsala.app"` needs `bring web`, and a real site or `*`.
    fn allow_statement(&mut self, target: &str, span: Span) {
        if !self.modules.iter().any(|module| module == "web") {
            self.problems.push(
                Diagnostic::new(
                    span,
                    "allow origin is part of Quill's web module, which this program doesn't bring.\n\
                     Add bring web at the top, so a reader sees that the program serves requests.",
                )
                .suggest("bring web"),
            );
            return;
        }
        if target != "*" && !(target.starts_with("https://") || target.starts_with("http://")) {
            self.problems.push(Diagnostic::new(
                span,
                format!(
                    "{target} isn't a site address.\n\
                     allow origin needs a site that starts with https:// or http://, \
                     or * for every site."
                ),
            ));
        }
    }

    /// `permit net "api.stripe.com"` names a host; `permit env "STRIPE_KEY"` names a setting.
    fn permit_statement(&mut self, access: Permission, target: &str, span: Span) {
        match access {
            Permission::Net if target.contains("://") || target.contains('/') => {
                let host = native::host_of(target);
                self.problems.push(
                    Diagnostic::new(
                        span,
                        "permit net names a host, like api.stripe.com, \
                         without https:// or a path.\n\
                         Every path on that host is allowed.",
                    )
                    .suggest(format!("permit net \"{host}\"")),
                );
            }
            Permission::Env
                if !target
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                self.problems.push(Diagnostic::new(
                    span,
                    format!(
                        "permit env names one setting, like STRIPE_KEY, \
                         but {target:?} has other characters.\n\
                         A setting's name has letters, digits and _."
                    ),
                ));
            }
            _ => {}
        }
    }

    fn function_later(&self, name: &str, after_line: usize) -> Option<Span> {
        self.program.statements.iter().find_map(|statement| {
            if let Statement::Function {
                name: created,
                name_span,
                ..
            } = statement
            {
                if created == name && name_span.line > after_line {
                    return Some(*name_span);
                }
            }
            None
        })
    }

    fn report_dead_code(&mut self, body: &[Statement]) {
        for pair in body.windows(2) {
            if always_returns(&pair[0]) {
                self.problems.push(Diagnostic::new(
                    span_of(&pair[1]),
                    "This line can never run.\n\
                     return already left the function.",
                ));
            }
        }
        for statement in body {
            match statement {
                Statement::When { arms, .. } => {
                    for arm in arms {
                        self.report_dead_code(std::slice::from_ref(arm.body.as_ref()));
                    }
                }
                Statement::Match { arms, .. } => {
                    for arm in arms {
                        self.report_dead_code(std::slice::from_ref(arm.body.as_ref()));
                    }
                }
                Statement::For { body, .. }
                | Statement::Function { body, .. }
                | Statement::Block { body, .. }
                | Statement::Transaction { body, .. } => {
                    self.report_dead_code(body);
                }
                _ => {}
            }
        }
    }

    /// The kind held at `name` and its steps, when `name` is a value created with `var`
    /// that this line may change. Otherwise says why not, and gives `None`.
    /// `word` is `set` or `add`; `rename` writes the line with another name, and `create`
    /// is the line that would create the value.
    fn changeable(
        &mut self,
        word: &str,
        name: &str,
        name_span: Span,
        steps: &[Access],
        rename: &dyn Fn(&str) -> String,
        create: String,
    ) -> Option<Kind> {
        let Some(target) = self.lookup(name).cloned() else {
            let problem = if let Some(later) = self.created_later(name, name_span.line) {
                Diagnostic::new(
                    name_span,
                    format!(
                        "{name} is changed here, but it isn't created until line {}.\n\
                         Quill reads from top to bottom, so create values before changing them.",
                        later.line
                    ),
                )
            } else {
                let problem = Diagnostic::new(
                    name_span,
                    format!(
                        "There's no value called {name}.\n\
                         {word} changes a value that was created with var, so create it first."
                    ),
                );
                let changeable = self
                    .defined
                    .iter()
                    .filter(|known| known.mutable)
                    .map(|known| known.name.as_str());
                match closest_match(name, changeable) {
                    Some(fixed) => problem.suggest(rename(fixed)),
                    None => problem.suggest(create.clone()),
                }
            };
            self.problems.push(problem);
            return None;
        };

        self.see_value(name_span, &target);
        if target.loop_counter {
            self.problems.push(Diagnostic::new(
                name_span,
                format!(
                    "{name} changes on its own, once each time through the for.\n\
                     The for on line {} moves {name} on to the next one. \
                     To keep a total, create a var before the for and change that with set.",
                    target.span.line
                ),
            ));
            return None;
        }

        if !target.mutable {
            self.problems.push(Diagnostic::new(
                name_span,
                format!(
                    "{name} can't change, because it isn't marked var.\n\
                     It was created on line {} as a value that stays the same. \
                     To let it change, write line {} as:\n\n    var {}",
                    target.span.line, target.span.line, target.created
                ),
            ));
            return None;
        }

        let mut slot_kind = target.kind.clone();
        for step in steps {
            slot_kind = self.follow(step, &slot_kind, name);
        }
        Some(slot_kind)
    }

    fn set(&mut self, name: &str, name_span: Span, steps: &[Access], value: &Expr) {
        let place = access_text(steps);
        let kind = self.value(value, None, &|fixed| format!("set {name}{place} = {fixed}"));
        let Some(slot_kind) = self.changeable(
            "set",
            name,
            name_span,
            steps,
            &|fixed| format!("set {fixed} = {value}"),
            format!("var {name} = {value}"),
        ) else {
            return;
        };
        if slot_kind.known() && kind.known() && slot_kind != kind {
            let problem = Diagnostic::new(
                value.span,
                format!(
                    "{name}{place} holds {}, so it can't be set to {} ({value}).\n\
                     A value keeps the same kind for the whole program.",
                    slot_kind.with_article(),
                    kind.name()
                ),
            );
            self.problems.push(match number_from_text(value) {
                Some(number) if slot_kind == Kind::Number => {
                    problem.suggest(format!("set {name}{place} = {number}"))
                }
                _ => problem,
            });
        }
    }

    /// `add item to orders`: `orders` is a list created with `var`, and `item` is the kind
    /// of its items.
    fn add_item(&mut self, item: &Expr, name: &str, name_span: Span, steps: &[Access]) {
        let place = access_text(steps);
        let kind = self.value(item, None, &|fixed| format!("add {fixed} to {name}{place}"));
        let Some(slot_kind) = self.changeable(
            "add",
            name,
            name_span,
            steps,
            &|fixed| format!("add {item} to {fixed}"),
            format!("var {name} = list {item}"),
        ) else {
            return;
        };
        match &slot_kind {
            Kind::List(inner) => {
                if inner.known() && kind.known() && **inner != kind {
                    self.problems.push(Diagnostic::new(
                        item.span,
                        format!(
                            "{name}{place} is {}, so {item} can't go in it: it is {}.\n\
                             Every item of a list has the same kind.",
                            slot_kind.name(),
                            kind.with_article()
                        ),
                    ));
                }
            }
            Kind::Unknown => {}
            other => self.problems.push(
                Diagnostic::new(
                    name_span,
                    format!(
                        "add puts an item at the end of a list, but {name}{place} is {}.\n\
                         To change it, use set.",
                        other.with_article()
                    ),
                )
                .suggest(format!("set {name}{place} = {name}{place} + {item}")),
            ),
        }
    }

    /// `+` with a list on either side. Two lists of the same kind are joined; anything
    /// else is a mistake that says how to grow a list.
    fn list_arithmetic(
        &mut self,
        op: Arithmetic,
        expr: &Expr,
        left: &Expr,
        right: &Expr,
        kinds: (&Kind, &Kind),
        context: &Context,
    ) -> Kind {
        let (left_kind, right_kind) = kinds;
        match (op, left_kind, right_kind) {
            (Arithmetic::Add, Kind::List(l), Kind::List(r)) => {
                if !l.known() {
                    return right_kind.clone();
                }
                if !r.known() || l == r {
                    return left_kind.clone();
                }
                self.problems.push(Diagnostic::new(
                    expr.span,
                    format!(
                        "You're joining {} ({left}) and {} ({right}).\n\
                         Every item of a list has the same kind, so both lists need the \
                         same kind of item.",
                        left_kind.name(),
                        right_kind.name()
                    ),
                ));
                Kind::Unknown
            }
            (Arithmetic::Add, Kind::List(inner), item) if **inner == *item || !inner.known() => {
                let one = Expr {
                    kind: ExprKind::List {
                        items: vec![(*right).clone()],
                        empty: None,
                    },
                    span: right.span,
                };
                let fixed = replace(context.top, right.span, &one);
                self.problems.push(
                    Diagnostic::new(
                        right.span,
                        format!(
                            "{right} is one item, and + joins two lists.\n\
                             Make it a list of one, or put it in with add {right} to {left}."
                        ),
                    )
                    .suggest((context.rewrite)(&fixed)),
                );
                left_kind.clone()
            }
            (Arithmetic::Add, item, Kind::List(inner)) if **inner == *item || !inner.known() => {
                let one = Expr {
                    kind: ExprKind::List {
                        items: vec![(*left).clone()],
                        empty: None,
                    },
                    span: left.span,
                };
                let fixed = replace(context.top, left.span, &one);
                self.problems.push(
                    Diagnostic::new(
                        left.span,
                        format!(
                            "{left} is one item, and + joins two lists.\n\
                             Make it a list of one: list {left}."
                        ),
                    )
                    .suggest((context.rewrite)(&fixed)),
                );
                right_kind.clone()
            }
            _ => {
                let word = match op {
                    Arithmetic::Add => "added to",
                    Arithmetic::Subtract => "subtracted",
                    Arithmetic::Multiply => "multiplied",
                    Arithmetic::Divide => "divided",
                    Arithmetic::Remainder => "divided",
                };
                let (list, other) = if matches!(left_kind, Kind::List(_)) {
                    (left, right_kind)
                } else {
                    (right, left_kind)
                };
                let why = if matches!(op, Arithmetic::Add) {
                    format!(
                        "{} ({}) doesn't fit in it",
                        other.name(),
                        if matches!(left_kind, Kind::List(_)) {
                            right
                        } else {
                            left
                        }
                    )
                } else {
                    format!("a list can't be {word}")
                };
                self.problems.push(Diagnostic::new(
                    expr.span,
                    format!(
                        "{list} is a list, and {why}.\n\
                         A list grows with + and another list of the same kind, like \
                         orders + list item. To keep only some items, use where."
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// Checks a whole value and returns its kind.
    /// `creating` is the name the surrounding line creates, if any.
    fn value(&mut self, top: &Expr, creating: Option<&str>, rewrite: Rewrite) -> Kind {
        self.infer(
            top,
            &Context {
                top,
                creating,
                rewrite,
            },
        )
    }

    fn infer(&mut self, expr: &Expr, context: &Context) -> Kind {
        match &expr.kind {
            ExprKind::Text(_) => Kind::Text,
            ExprKind::Template(parts) => {
                for part in parts {
                    if let Part::Value(value) = part {
                        self.infer(value, context);
                    }
                }
                Kind::Text
            }
            ExprKind::Number(number) => {
                if Decimal::parse(number).is_none() {
                    self.problems.push(too_many_digits(number, expr.span));
                }
                Kind::Number
            }
            ExprKind::Bool(_) => Kind::Bool,
            ExprKind::Name(name) => self.name(expr, name, context),
            ExprKind::Group(inner) => self.infer(inner, context),
            ExprKind::Negate(inner) => {
                let kind = self.infer(inner, context);
                if let Kind::Money(code) = &kind {
                    return Kind::Money(code.clone());
                }
                if kind.known() && kind != Kind::Number {
                    self.problems.push(Diagnostic::new(
                        expr.span,
                        format!(
                            "- makes a number negative, but {inner} is {}.\n\
                             Only numbers can be negative.",
                            kind.name()
                        ),
                    ));
                    return Kind::Unknown;
                }
                Kind::Number
            }
            ExprKind::Not(inner) => {
                let kind = self.infer(inner, context);
                if kind.known() && kind != Kind::Bool {
                    self.problems.push(Diagnostic::new(
                        expr.span,
                        format!(
                            "not turns true into false and false into true, but {inner} is {}.\n\
                             To use it as a condition, compare it to something, like {}.",
                            kind.name(),
                            condition_example(inner, &kind)
                        ),
                    ));
                }
                Kind::Bool
            }
            ExprKind::Arithmetic {
                op, left, right, ..
            } => self.arithmetic(*op, expr, left, right, context),
            ExprKind::Compare {
                op, left, right, ..
            } => {
                let left_kind = self.infer(left, context);
                let right_kind = self.infer(right, context);
                let sides = Sides {
                    left,
                    left_kind,
                    right,
                    right_kind,
                };
                let fix_left =
                    |fixed: &Expr| (context.rewrite)(&replace(context.top, left.span, fixed));
                let fix_right =
                    |fixed: &Expr| (context.rewrite)(&replace(context.top, right.span, fixed));
                if let Some(problem) =
                    comparison_problem(*op, &sides, expr.span, &fix_left, &fix_right)
                {
                    self.problems.push(problem);
                }
                Kind::Bool
            }
            ExprKind::Logic {
                op, left, right, ..
            } => {
                for side in [left, right] {
                    let kind = self.infer(side, context);
                    if kind.known() && kind != Kind::Bool {
                        self.problems.push(Diagnostic::new(
                            side.span,
                            format!(
                                "{} joins conditions that are true or false, but {side} is {}.\n\
                                 To use it as a condition, compare it to something, like {}.",
                                op.word(),
                                kind.with_article(),
                                condition_example(side, &kind)
                            ),
                        ));
                    }
                }
                Kind::Bool
            }
            ExprKind::List { items, empty } => self.list_kind(items, empty.as_ref(), expr.span),
            ExprKind::Typed {
                name,
                name_span,
                record,
            } => self.typed_kind(name, *name_span, record, context),
            ExprKind::Round { value, to, .. } => self.round_kind(value, to, context),
            ExprKind::Split {
                amount,
                parts,
                by_shares,
            } => self.split_kind(amount, parts, *by_shares, context),
            ExprKind::Percent {
                percent,
                of,
                percent_span,
            } => self.percent_kind(percent, of, *percent_span, context),
            ExprKind::Convert {
                amount,
                currency,
                currency_span,
                rate,
            } => self.convert_kind(amount, currency, *currency_span, rate, context),
            ExprKind::Record { fields } => {
                let mut kinds = Vec::new();
                for field in fields {
                    let kind = self.infer(&field.value, context);
                    let what = What::Field(kind.clone());
                    self.see(&field.name, field.name_span, field.name_span, what);
                    kinds.push(FieldKind {
                        name: field.name.clone(),
                        kind,
                        span: field.name_span,
                    });
                }
                Kind::Record(kinds)
            }
            ExprKind::At {
                list,
                index,
                at_span,
            } => {
                let kind = self.infer(list, context);
                self.expect_position(index);
                match &kind {
                    Kind::List(item) => {
                        self.position_in_range(list, index);
                        (**item).clone()
                    }
                    Kind::Unknown => Kind::Unknown,
                    _ => {
                        self.problems.push(Diagnostic::new(
                            *at_span,
                            format!(
                                "{list} is {}, so it has no item at a position.\n\
                                 at picks an item from a list, like hobbies at 1. Lists count from 1.",
                                kind.name()
                            ),
                        ));
                        Kind::Unknown
                    }
                }
            }
            ExprKind::Money { amount, currency } => {
                if Decimal::parse(amount).is_none() {
                    self.problems.push(too_many_digits(amount, expr.span));
                }
                Kind::Money(currency.clone())
            }
            ExprKind::Found(inner) => Kind::Maybe(Box::new(self.infer(inner, context))),
            ExprKind::Missing => Kind::Maybe(Box::new(Kind::Unknown)),
            ExprKind::Try(inner) => self.try_call(inner),
            ExprKind::Call {
                name,
                name_span,
                args,
            } => {
                if let Some(kind) = parser::kind_read_as(name) {
                    self.known_types(&kind, *name_span);
                }
                if name == parser::ASK || parser::kind_asked(name).is_some() {
                    if let Some(kind) = parser::kind_asked(name) {
                        self.known_types(&kind, *name_span);
                    }
                    self.can_ask(*name_span);
                }
                let Some(func) = self.call_fn(name, args) else {
                    self.missing_function(name, *name_span, args);
                    return Kind::Unknown;
                };
                // The call read with `as` is handled by what handles the whole line. Any
                // other call inside this one has to handle its own failures.
                let saved = self.handling;
                self.handling = read_call(name, args).is_some();
                self.check_args(name, *name_span, args, &func);
                self.handling = saved;
                // Inside a transaction, a database call anywhere in a line is covered by
                // the on DatabaseFailed line after the block.
                if self.in_transaction && (name == "query" || name == "change") {
                    self.transaction_call(expr, self.transaction_target.clone().as_deref());
                } else {
                    self.require_handled(&func, *name_span);
                }
                match func.result.clone() {
                    Some(kind) => kind,
                    None => {
                        self.problems.push(Diagnostic::new(
                            *name_span,
                            format!(
                                "{name} doesn't give a value back.\n\
                                 Write {name}(...) on its own line. It runs, and nothing comes back."
                            ),
                        ));
                        Kind::Unknown
                    }
                }
            }
            ExprKind::Sum {
                field,
                field_span,
                list,
                ..
            } => self.sum_kind(expr.span, field, *field_span, list, context),
            ExprKind::Total { average, list, .. } => {
                self.total_kind(expr.span, *average, list, context)
            }
            ExprKind::Get { fields, list, .. } => self.get_kind(fields, list, context),
            ExprKind::When(arms) => self.when_kind(arms, context),
            ExprKind::WhenOf { subject, arms } => {
                // The cases are checked as a when statement is: every choice, or found
                // and missing. Each case's Give leaves its value's kind in `gives`.
                let before = self.gives.len();
                self.giving += 1;
                self.open_maybe(subject, arms, expr.span);
                self.giving -= 1;
                let given = self.gives.split_off(before);
                self.same_kind(given)
            }
            ExprKind::Where {
                list,
                condition,
                where_span,
            } => self.where_kind(expr.span, list, condition, *where_span, context),
            ExprKind::GetWith {
                field,
                field_span,
                nested,
                nested_span,
                source,
            } => self.gather_kind(field, *field_span, nested, *nested_span, source, context),
            ExprKind::Count { list, .. } => self.count_kind(list, context),
            ExprKind::First { list, .. } => self.first_kind(list, context),
            ExprKind::Grouped {
                amount,
                average,
                by,
                by_span,
                list,
            } => self.group_kind(
                expr.span,
                amount.as_ref(),
                *average,
                (by, *by_span),
                list,
                context,
            ),
            ExprKind::Bearer {
                request, word_span, ..
            } => self.bearer_kind(request, *word_span, context),
            ExprKind::Average {
                field,
                field_span,
                list,
                ..
            } => self.average_kind(field, *field_span, list, context),
            ExprKind::Sorted {
                list,
                field,
                field_span,
                sorted_span,
                highest,
                ..
            } => self.sorted_kind(
                list,
                field.as_deref(),
                *field_span,
                *highest,
                *sorted_span,
                context,
            ),
            ExprKind::Tool {
                tool,
                value,
                args,
                word_span,
            } => self.text_kind(*tool, value, args, *word_span, context),
            ExprKind::Random { low, high, .. } => {
                for (side, role) in [(low, "start"), (high, "end")] {
                    let kind = self.value(side, None, &|fixed| fixed.to_string());
                    if kind.known() && kind != Kind::Number {
                        self.problems.push(Diagnostic::new(
                            side.span,
                            format!(
                                "The {role} of a random range has to be a number, but {side} is {}.\n\
                                 random 1..100 draws a whole number from 1 through 100.",
                                kind.with_article()
                            ),
                        ));
                    }
                }
                Kind::Number
            }
            ExprKind::PickFrom { list, word_span } => {
                let kind = self.value(list, None, &|fixed| format!("pick from {fixed}"));
                match kind {
                    Kind::List(item) => *item,
                    Kind::Unknown => Kind::Unknown,
                    other => {
                        self.problems.push(Diagnostic::new(
                            *word_span,
                            format!(
                                "pick from needs a list, but {list} is {}.\n\
                                 pick from names chooses one name from the list.",
                                other.with_article()
                            ),
                        ));
                        Kind::Unknown
                    }
                }
            }
            ExprKind::Clock {
                part,
                args,
                word_span,
            } => self.clock_kind(*part, args, *word_span),
            ExprKind::Hash { value, word_span } => {
                let kind = self.value(value, None, &|fixed| format!("hash {fixed}"));
                if kind.known() && kind != Kind::Text {
                    self.problems.push(Diagnostic::new(
                        *word_span,
                        format!(
                            "hash needs text, but {value} is {}.\n\
                             hash secret turns that text into 64 hex letters.",
                            kind.with_article()
                        ),
                    ));
                }
                Kind::Text
            }
            ExprKind::With { record, fields, .. } => self.changed_copy(record, fields, context),
            ExprKind::Field {
                record,
                name,
                name_span,
            } => {
                if let Some(kind) = self.choice_value(record, name, *name_span) {
                    return kind;
                }
                let kind = self.infer(record, context);
                match &kind {
                    Kind::Record(fields) => self.field_kind(fields, name, *name_span),
                    Kind::Date | Kind::Time => self.clock_field(&kind, record, name, *name_span),
                    Kind::Unknown => Kind::Unknown,
                    _ => {
                        self.problems.push(Diagnostic::new(
                            *name_span,
                            format!(
                                "{record} is {}, so it has no fields.\n\
                                 A dot reads a field of a record, like address.city.",
                                kind.name()
                            ),
                        ));
                        Kind::Unknown
                    }
                }
            }
        }
    }

    /// The kind of the items when `for` walks a list.
    fn list_item_kind(&mut self, list: &Expr) -> Kind {
        let kind = self.value(list, None, &|fixed| fixed.to_string());
        match kind {
            Kind::List(item) => *item,
            Kind::Unknown => Kind::Unknown,
            Kind::Number => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "for walks a list here, but {list} is a Number.\n\
                         To count from one number through another, write .. between them, like for i in 1..3."
                    ),
                ));
                Kind::Unknown
            }
            other => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "for walks a list here, but {list} is {}.\n\
                         A list holds values of one kind. To count, use a range: for i in 1..3.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    fn list_kind(&mut self, items: &[Expr], empty: Option<&SigKind>, span: Span) -> Kind {
        let Some(first) = items.first() else {
            return match empty {
                Some(kind) => {
                    self.known_types(kind, span);
                    Kind::List(Box::new(sig_kind(kind, &self.types)))
                }
                None => Kind::Unknown,
            };
        };
        let item_kind = self.value(first, None, &|fixed| fixed.to_string());
        for item in items.iter().skip(1) {
            let kind = self.value(item, None, &|fixed| fixed.to_string());
            if item_kind.known() && kind.known() && kind != item_kind {
                self.problems.push(Diagnostic::new(
                    item.span,
                    format!(
                        "Every item in a list has to be the same kind.\n\
                         This list holds {}, but {item} is {}.",
                        item_kind.name(),
                        kind.name()
                    ),
                ));
            }
        }
        if item_kind.known() {
            Kind::List(Box::new(item_kind))
        } else {
            Kind::Unknown
        }
    }

    /// Walk one `set` step and return the kind that step reaches.
    fn follow(&mut self, step: &Access, kind: &Kind, root: &str) -> Kind {
        if !kind.known() {
            return Kind::Unknown;
        }
        match step {
            Access::Field { name, span } => match kind {
                Kind::Record(fields) => self.field_kind(fields, name, *span),
                _ => {
                    self.problems.push(Diagnostic::new(
                        *span,
                        format!(
                            "{root} is {}, so it has no field called {name}.\n\
                             A dot reads a field of a record, like address.city.",
                            kind.name()
                        ),
                    ));
                    Kind::Unknown
                }
            },
            Access::At { index, span } => {
                self.expect_position(index);
                match kind {
                    Kind::List(item) => (**item).clone(),
                    _ => {
                        self.problems.push(Diagnostic::new(
                            *span,
                            format!(
                                "{root} is {}, so it has no item at a position.\n\
                                 at picks an item from a list, like hobbies at 1.",
                                kind.name()
                            ),
                        ));
                        Kind::Unknown
                    }
                }
            }
        }
    }

    /// The fields of each record in a list. `word` is `get` or `sum`, for the error.
    fn records_in(&mut self, kind: Kind, list: &Expr, word: &str) -> Option<Vec<FieldKind>> {
        match kind {
            Kind::List(item) => match *item {
                Kind::Record(fields) => Some(fields),
                Kind::Unknown => None,
                other => {
                    self.problems.push(Diagnostic::new(
                        list.span,
                        format!(
                            "{list} holds {}, and {word} needs a record or a list of records.\n\
                             {word} fees of school reads that one amount. \
                             {word} fee of roster reads the fee of each record.",
                            other.name()
                        ),
                    ));
                    None
                }
            },
            Kind::Record(fields) => Some(fields),
            Kind::Unknown => None,
            other => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is {}, and {word} needs a record or a list of records.\n\
                         {word} fees of school reads that one amount. \
                         {word} fee of roster reads the fee of each record.",
                        other.name()
                    ),
                ));
                None
            }
        }
    }

    /// `get fee of roster` is a list of that field. `get name, fee of roster` is a list of
    /// records that keep only those fields.
    fn get_kind(&mut self, asked: &[crate::parser::Asked], list: &Expr, context: &Context) -> Kind {
        let source = self.infer(list, context);
        let (fields, one_record) = match source {
            Kind::List(item) => match *item {
                Kind::Record(fields) => (fields, false),
                Kind::Unknown => return Kind::Unknown,
                other => {
                    self.problems.push(Diagnostic::new(
                        list.span,
                        format!(
                            "{list} holds {}, and get needs a record or a list of records.\n\
                             get name, fee of roster reads those fields.",
                            other.name()
                        ),
                    ));
                    return Kind::Unknown;
                }
            },
            Kind::Record(fields) => (fields, true),
            Kind::Unknown => return Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is {}, and get needs a record or a list of records.\n\
                         get name, fee of school reads those fields of one record. \
                         get name, fee of roster reads them from each record in a list.",
                        other.name()
                    ),
                ));
                return Kind::Unknown;
            }
        };
        if asked.len() == 1 {
            let field = &asked[0];
            let kind = self.field_kind(&fields, &field.name, field.span);
            if one_record {
                return kind;
            }
            return match kind {
                Kind::Maybe(inner) => Kind::List(inner),
                Kind::Unknown => Kind::Unknown,
                kind => Kind::List(Box::new(kind)),
            };
        }
        let mut kinds = Vec::new();
        let mut seen = Vec::new();
        for field in asked {
            if seen.iter().any(|name| name == &field.name) {
                self.problems.push(Diagnostic::new(
                    field.span,
                    format!(
                        "{name} is already in this get.\n\
                         Name each field once: get name, fee of roster.",
                        name = field.name
                    ),
                ));
                return Kind::Unknown;
            }
            seen.push(field.name.clone());
            kinds.push(FieldKind {
                name: field.name.clone(),
                kind: self.field_kind(&fields, &field.name, field.span),
                span: written_at(&fields, &field.name),
            });
        }
        if kinds.iter().any(|field| !field.kind.known()) {
            return Kind::Unknown;
        }
        let record = Kind::Record(kinds);
        if one_record {
            record
        } else {
            Kind::List(Box::new(record))
        }
    }

    /// `students where score >= 50`: the same list, keeping the records whose condition is
    /// true. Each field of the records is a name inside the condition.
    fn where_kind(
        &mut self,
        span: Span,
        list: &Expr,
        condition: &Expr,
        where_span: Span,
        context: &Context,
    ) -> Kind {
        let list_kind = self.infer(list, context);
        let item = match &list_kind {
            Kind::List(item) => item.as_ref(),
            Kind::Unknown => return Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    where_span,
                    format!(
                        "where keeps some items of a list, but {list} is {}.\n\
                         Use where on a list, like students where score >= 50, or prices where it > 100.",
                        other.name()
                    ),
                ));
                return Kind::Unknown;
            }
        };
        // A plain list has one name to read, `it`, where a record has its fields.
        let (fields, plain) = match item {
            Kind::Record(fields) => (fields.clone(), false),
            Kind::Unknown => return Kind::Unknown,
            item => {
                let it = FieldKind {
                    name: IT.to_string(),
                    kind: item.clone(),
                    span: Span::default(),
                };
                (vec![it], true)
            }
        };
        let used = condition.names();
        let field_names = || fields.iter().map(|field| field.name.as_str());
        if let Some(unknown) = used.iter().find(|name| {
            !field_names().any(|field| field == *name)
                && self.lookup(name).is_none()
                && self.choices_of(name).is_none()
        }) {
            if plain {
                let problem = Diagnostic::new(
                    where_span,
                    format!(
                        "{list} holds {}, so its items have no {unknown}, \
                         and there's no value called {unknown}.\n\
                         Inside where, each item of the list is called it.",
                        item.name()
                    ),
                );
                self.problems
                    .push(match compared_to_it(condition, unknown) {
                        Some(fixed) => problem.suggest(format!("{list} where {fixed}")),
                        None => problem,
                    });
                return Kind::Unknown;
            }
            // `roster where it.fee > 100` reads a record the way a plain list is read.
            if unknown == IT {
                self.problems.push(Diagnostic::new(
                    where_span,
                    format!(
                        "{list} holds records, and where reads their fields by name, without it.\n\
                         Their fields are {}. it is each item of a list with no records.",
                        field_names().collect::<Vec<_>>().join(", ")
                    ),
                ));
                return Kind::Unknown;
            }
            let problem = Diagnostic::new(
                where_span,
                format!(
                    "The records in {list} have no field called {unknown}, \
                     and there's no value called {unknown}.\n\
                     Their fields are {}.",
                    field_names().collect::<Vec<_>>().join(", ")
                ),
            );
            self.problems
                .push(match closest_match(unknown, field_names()) {
                    Some(field) => problem.suggest(field.to_string()),
                    None => problem,
                });
            return Kind::Unknown;
        }
        // `scores where scores > 50` compares the whole list instead of each item.
        if let (true, ExprKind::Name(name)) = (plain, &list.kind) {
            if let Some(fixed) = compared_to_it(condition, name) {
                self.problems.push(
                    Diagnostic::new(
                        where_span,
                        format!(
                            "{name} is the whole list here, not one item of it.\n\
                             Inside where, each item of the list is called it."
                        ),
                    )
                    .suggest(format!("{list} where {fixed}")),
                );
                return Kind::Unknown;
            }
        }
        let mut hidden = Vec::new();
        let mut read = Vec::new();
        for field in &fields {
            hidden.push(self.hide(&field.name));
            self.defined.push(KnownValue {
                name: field.name.clone(),
                span: where_span,
                kind: field.kind.clone(),
                mutable: false,
                loop_counter: false,
                origin: if plain {
                    Origin::Item
                } else {
                    Origin::Field(field.span)
                },
                created: if plain {
                    format!("each item in {list}")
                } else {
                    format!("a field of each record in {list}")
                },
            });
            if used.contains(&field.name) {
                read.push(field.name.clone());
            }
        }
        let kind = self.infer(condition, context);
        for _ in &fields {
            self.defined.pop();
        }
        for saved in hidden.into_iter().rev() {
            self.restore(saved);
        }
        let reads = if plain {
            WhereReads::Item
        } else {
            WhereReads::Fields(read)
        };
        self.where_reads.push((span, reads));
        if kind.known() && kind != Kind::Bool {
            self.problems.push(Diagnostic::new(
                condition.span,
                format!(
                    "where needs a condition that is true or false, but {condition} is {}.\n\
                     Compare {} to something, like {}.",
                    kind.with_article(),
                    if plain { IT } else { "a field" },
                    condition_example(condition, &kind)
                ),
            ));
            return Kind::Unknown;
        }
        list_kind
    }

    /// `sum fee of roster`: a number, or money in one currency. One record gives that one amount.
    /// A maybe amount counts when it is found.
    /// `sum of prices` or `average of prices`: the kind of its items, without the maybe.
    fn total_kind(&mut self, span: Span, average: bool, list: &Expr, context: &Context) -> Kind {
        let word = parser::total_word(average);
        let kind = self.infer(list, context);
        let item = match &kind {
            Kind::List(item) => match &**item {
                Kind::Maybe(inner) => &**inner,
                item => item,
            },
            Kind::Unknown => return Kind::Unknown,
            other => other,
        };
        match (&kind, item) {
            (_, Kind::Unknown) => Kind::Unknown,
            (Kind::List(_), Kind::Number) => Kind::Number,
            (Kind::List(_), Kind::Money(code)) => {
                if !average {
                    self.sum_currencies.push((span, code.clone()));
                }
                Kind::Money(code.clone())
            }
            (whole, Kind::Record(fields)) => {
                let holds = match whole {
                    Kind::List(_) => "holds records",
                    _ => "is a record",
                };
                let problem = Diagnostic::new(
                    list.span,
                    format!(
                        "{list} {holds}, so {word} needs a field before of.\n\
                         {word} fee of roster reads the fee of each record."
                    ),
                );
                let field = fields.iter().find(|field| is_amount(&field.kind));
                self.problems.push(match field {
                    Some(field) => problem.suggest(format!("{word} {} of {list}", field.name)),
                    None => problem,
                });
                Kind::Unknown
            }
            (Kind::List(_), other) => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{word} of works with amounts, but {list} holds {}.\n\
                         {word} of prices takes a list of numbers, or of money in one currency.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
            (_, other) => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is {}, and {word} of reads the items of a list.\n\
                         {word} of prices takes a list of numbers, or of money in one currency.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// `sum price of prices`, where prices holds the amounts themselves, is a mistake.
    fn holds_amounts(
        &mut self,
        kind: &Kind,
        word: &str,
        field: &str,
        field_span: Span,
        list: &Expr,
    ) -> bool {
        if !matches!(kind, Kind::List(item) if is_amount(item)) {
            return false;
        }
        self.problems.push(
            Diagnostic::new(
                field_span,
                format!(
                    "{list} holds the amounts themselves, so there's no {field} to read.\n\
                     {word} of reads the items of a list."
                ),
            )
            .suggest(format!("{word} of {list}")),
        );
        true
    }

    fn sum_kind(
        &mut self,
        span: Span,
        field: &str,
        field_span: Span,
        list: &Expr,
        context: &Context,
    ) -> Kind {
        let kind = self.infer(list, context);
        if self.holds_amounts(&kind, "sum", field, field_span, list) {
            return Kind::Unknown;
        }
        let Some(fields) = self.records_in(kind, list, "sum") else {
            return Kind::Unknown;
        };
        let amount = match self.field_kind(&fields, field, field_span) {
            Kind::Maybe(inner) => *inner,
            other => other,
        };
        match amount {
            Kind::Number => Kind::Number,
            Kind::Money(code) => {
                self.sum_currencies.push((span, code.clone()));
                Kind::Money(code)
            }
            Kind::Unknown => Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    field_span,
                    format!(
                        "sum adds amounts, but {field} is {}.\n\
                         Name a number or an amount of money: sum fee of roster.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// `trim name` and the other text tools.
    fn text_kind(
        &mut self,
        tool: TextTool,
        value: &Expr,
        args: &[Expr],
        word_span: Span,
        context: &Context,
    ) -> Kind {
        let kind = self.infer(value, context);
        let arg_kinds: Vec<Kind> = args.iter().map(|arg| self.infer(arg, context)).collect();
        if !kind.known() || arg_kinds.iter().any(|kind| !kind.known()) {
            return Kind::Unknown;
        }
        let word = tool.word();
        match tool {
            TextTool::Length => match kind {
                Kind::Text => Kind::Number,
                Kind::List(_) => {
                    self.problems.push(
                        Diagnostic::new(
                            value.span,
                            format!(
                                "{value} is a list, and length of counts the letters in text.\n\
                                 count of {value} is how many items the list has."
                            ),
                        )
                        .suggest(format!("count of {value}")),
                    );
                    Kind::Unknown
                }
                other => self.needs_text(value, &other, word, word_span),
            },
            TextTool::Trim | TextTool::Uppercase | TextTool::Lowercase => match kind {
                Kind::Text => Kind::Text,
                other => self.needs_text(value, &other, word, word_span),
            },
            TextTool::StartsWith | TextTool::EndsWith => {
                if kind != Kind::Text {
                    return self.needs_text(value, &kind, word, word_span);
                }
                if arg_kinds[0] != Kind::Text {
                    return self.needs_text(&args[0], &arg_kinds[0], word, word_span);
                }
                Kind::Bool
            }
            TextTool::Contains => match &kind {
                Kind::Text if arg_kinds[0] == Kind::Text => Kind::Bool,
                Kind::Text => self.needs_text(&args[0], &arg_kinds[0], word, word_span),
                Kind::List(item) if **item == arg_kinds[0] => Kind::Bool,
                Kind::List(item) => {
                    self.problems.push(Diagnostic::new(
                        args[0].span,
                        format!(
                            "{value} holds {}, but {} is {}.\n\
                             contains looks for an item of the same kind as the list's items.",
                            item.name(),
                            args[0],
                            arg_kinds[0].with_article()
                        ),
                    ));
                    Kind::Unknown
                }
                other => {
                    self.problems.push(Diagnostic::new(
                        value.span,
                        format!(
                            "contains looks inside text or a list, but {value} is {}.\n\
                             name contains \"Dr\" looks in text. hobbies contains \"coding\" looks in a list.",
                            other.with_article()
                        ),
                    ));
                    Kind::Unknown
                }
            },
            TextTool::Join => {
                let joinable = matches!(
                    &kind,
                    Kind::List(item) if matches!(
                        item.as_ref(),
                        Kind::Text | Kind::Number | Kind::Money(_) | Kind::Bool
                    )
                );
                if !joinable {
                    self.problems.push(Diagnostic::new(
                        value.span,
                        format!(
                            "join puts the items of a list into one text, but {value} is {}.\n\
                             join names with \", \" works on a list of text, numbers, or money.",
                            kind.with_article()
                        ),
                    ));
                    return Kind::Unknown;
                }
                if arg_kinds[0] != Kind::Text {
                    return self.needs_text(&args[0], &arg_kinds[0], word, word_span);
                }
                Kind::Text
            }
            TextTool::Replace => {
                for (expr, kind) in args.iter().zip(&arg_kinds).chain([(value, &kind)]) {
                    if *kind != Kind::Text {
                        return self.needs_text(expr, kind, word, word_span);
                    }
                }
                if matches!(&args[0].kind, ExprKind::Text(text) if text.is_empty()) {
                    self.problems.push(Diagnostic::new(
                        args[0].span,
                        "replace needs the text to look for, and \"\" is empty.\n\
                         replace \"-\" with \" \" in code changes every - to a space.",
                    ));
                    return Kind::Unknown;
                }
                Kind::Text
            }
        }
    }

    /// A text tool was given something that isn't text.
    fn needs_text(&mut self, expr: &Expr, kind: &Kind, word: &str, word_span: Span) -> Kind {
        let hint = match kind {
            Kind::Number | Kind::Money(_) | Kind::Bool => {
                format!("Put it inside text first, like \"{{{expr}}}\".")
            }
            Kind::List(_) => format!("A list holds many texts. Pick one first, like {expr} at 1."),
            _ => "Use text in quotes, or a value that holds text.".to_string(),
        };
        let span = if expr.span.file == word_span.file {
            expr.span
        } else {
            word_span
        };
        self.problems.push(Diagnostic::new(
            span,
            format!(
                "{word} works on text, but {expr} is {}.\n{hint}",
                kind.with_article()
            ),
        ));
        Kind::Unknown
    }

    /// `count of roster`: a number.
    fn bearer_kind(&mut self, request: &Expr, word_span: Span, context: &Context) -> Kind {
        if !self.modules.iter().any(|module| module == "sessions") {
            self.problems.push(
                Diagnostic::new(
                    word_span,
                    "bearer of is part of Quill's sessions module, which this program doesn't bring.\n\
                     Add bring sessions at the top, so a reader sees that the program keeps people signed in.",
                )
                .suggest("bring sessions"),
            );
            let _ = self.infer(request, context);
            return Kind::Maybe(Box::new(Kind::Text));
        }
        let kind = self.infer(request, context);
        let is_request = match &kind {
            Kind::Record(fields) => fields.iter().any(|field| field.name == "headers"),
            Kind::Unknown => true,
            _ => false,
        };
        if !is_request {
            self.problems.push(Diagnostic::new(
                request.span,
                format!(
                    "bearer of needs the request a route gets, but {request} is {}.\n\
                     Write bearer of request inside a route.",
                    kind.name()
                ),
            ));
        }
        Kind::Maybe(Box::new(Kind::Text))
    }

    fn count_kind(&mut self, list: &Expr, context: &Context) -> Kind {
        let kind = self.infer(list, context);
        match kind {
            Kind::List(_) => Kind::Number,
            Kind::Unknown => Kind::Unknown,
            Kind::Record(_) => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is one record, and count of counts the items in a list.\n\
                         count of roster is how many records roster has."
                    ),
                ));
                Kind::Unknown
            }
            other => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is {}, and count of counts the items in a list.\n\
                         count of roster is how many records roster has.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// `sum fee of orders by status`: a list of records, each with the status and the total
    /// fee. `count of orders by status`: each with the status and the count.
    fn group_kind(
        &mut self,
        span: Span,
        amount: Option<&(String, Span)>,
        average: bool,
        (by, by_span): (&str, Span),
        list: &Expr,
        context: &Context,
    ) -> Kind {
        let word = if average { "average" } else { "sum" };
        let example = match amount {
            Some((amount, _)) => format!("{word} {amount} of orders by status"),
            None => "count of orders by status".to_string(),
        };
        let fields = match self.infer(list, context) {
            Kind::List(item) => match *item {
                Kind::Record(fields) => fields,
                Kind::Unknown => return Kind::Unknown,
                other => {
                    self.problems.push(Diagnostic::new(
                        list.span,
                        format!(
                            "{list} holds {}, and by groups the records of a list by one of their fields.\n\
                             {example} gives one row for each status.",
                            other.name()
                        ),
                    ));
                    return Kind::Unknown;
                }
            },
            Kind::Unknown => return Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is {}, and by groups the records of a list by one of their fields.\n\
                         {example} gives one row for each status.",
                        other.with_article()
                    ),
                ));
                return Kind::Unknown;
            }
        };
        // A record whose value is missing is left out, as `sum` leaves out a missing amount.
        let key = match self.field_kind(&fields, by, by_span) {
            Kind::Maybe(inner) => *inner,
            other => other,
        };
        match &key {
            Kind::Unknown => return Kind::Unknown,
            Kind::List(_) | Kind::Record(_) => {
                self.problems.push(Diagnostic::new(
                    by_span,
                    format!(
                        "{by} is {}, and by groups by one value, like a name, a number or a choice.\n\
                         {example} gives one row for each status.",
                        key.with_article()
                    ),
                ));
                return Kind::Unknown;
            }
            _ => {}
        }
        let (name, value) = match amount {
            None => ("count".to_string(), Kind::Number),
            Some((amount, amount_span)) => {
                let kind = match self.field_kind(&fields, amount, *amount_span) {
                    Kind::Maybe(inner) => *inner,
                    other => other,
                };
                let kind = match kind {
                    Kind::Number => Kind::Number,
                    Kind::Money(code) => {
                        if !average {
                            self.sum_currencies.push((span, code.clone()));
                        }
                        Kind::Money(code)
                    }
                    Kind::Unknown => return Kind::Unknown,
                    other => {
                        let does = if average {
                            "average works out a typical amount"
                        } else {
                            "sum adds amounts"
                        };
                        self.problems.push(Diagnostic::new(
                            *amount_span,
                            format!(
                                "{does}, but {amount} is {}.\n\
                                 Name a number or an amount of money: {word} fee of orders by status.",
                                other.name()
                            ),
                        ));
                        return Kind::Unknown;
                    }
                };
                (amount.clone(), kind)
            }
        };
        if name == by {
            self.problems.push(Diagnostic::new(
                by_span,
                format!(
                    "This groups by {by} and also gives the {name} of each group, and a row can't \
                     have two fields called {by}.\n\
                     Group by another field: {example}."
                ),
            ));
            return Kind::Unknown;
        }
        Kind::List(Box::new(Kind::Record(vec![
            FieldKind {
                name: by.to_string(),
                kind: key,
                span: written_at(&fields, by),
            },
            FieldKind {
                span: written_at(&fields, &name),
                name,
                kind: value,
            },
        ])))
    }

    /// `first of orders`: a maybe of the list's item.
    fn first_kind(&mut self, list: &Expr, context: &Context) -> Kind {
        let kind = self.infer(list, context);
        match kind {
            Kind::List(item) => Kind::Maybe(item),
            Kind::Unknown => Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    list.span,
                    format!(
                        "{list} is {}, and first of takes the first item of a list.\n\
                         first of orders where id == 7 is the first order whose id is 7.",
                        other.with_article()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// `average fee of roster`: a number, or money in one currency.
    fn average_kind(
        &mut self,
        field: &str,
        field_span: Span,
        list: &Expr,
        context: &Context,
    ) -> Kind {
        let kind = self.infer(list, context);
        if self.holds_amounts(&kind, "average", field, field_span, list) {
            return Kind::Unknown;
        }
        let Some(fields) = self.records_in(kind, list, "average") else {
            return Kind::Unknown;
        };
        let amount = match self.field_kind(&fields, field, field_span) {
            Kind::Maybe(inner) => *inner,
            other => other,
        };
        match amount {
            Kind::Number | Kind::Money(_) | Kind::Unknown => amount,
            other => {
                self.problems.push(Diagnostic::new(
                    field_span,
                    format!(
                        "average works out a typical amount, but {field} is {}.\n\
                         Name a number or an amount of money: average fee of roster.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// `roster sorted by fee`: the same list, in order of one field.
    fn sorted_kind(
        &mut self,
        list: &Expr,
        field: Option<&str>,
        field_span: Span,
        highest: bool,
        sorted_span: Span,
        context: &Context,
    ) -> Kind {
        let list_kind = self.infer(list, context);
        let item = match &list_kind {
            Kind::List(item) => item.as_ref(),
            Kind::Unknown => return Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    sorted_span,
                    format!(
                        "sorted puts the items of a list in order, but {list} is {}.\n\
                         Sort a list, like prices sorted, or roster sorted by fee.",
                        other.name()
                    ),
                ));
                return Kind::Unknown;
            }
        };
        let fields = match item {
            Kind::Record(fields) => fields.clone(),
            Kind::Unknown => return Kind::Unknown,
            item => {
                let sorts = in_order(item);
                let problem = match (item, field) {
                    (_, None | Some("highest" | "lowest")) if sorts && !highest => return list_kind,
                    (_, Some(field)) if sorts => {
                        let fixed = if highest { "sorted by highest" } else { "sorted" };
                        Diagnostic::new(
                            field_span,
                            format!(
                                "{list} holds {}, so there's no {field} to sort by.\n\
                                 {list} {fixed} puts the items themselves in order.",
                                item.name()
                            ),
                        )
                        .suggest(format!("{list} {fixed}"))
                    }
                    (Kind::Maybe(_), _) => Diagnostic::new(
                        sorted_span,
                        format!(
                            "An item of {list} might be missing, so sorted can't put every item in order.\n\
                             Sort a list whose items are all there."
                        ),
                    ),
                    _ => Diagnostic::new(
                        sorted_span,
                        format!(
                            "sorted puts numbers, money, text, dates or times in order, but {list} holds {}.\n\
                             Sort a list like prices sorted, or records by a field: roster sorted by fee.",
                            item.name()
                        ),
                    ),
                };
                self.problems.push(problem);
                return Kind::Unknown;
            }
        };
        // `roster sorted`, or `roster sorted by highest` with no field called highest.
        let order = match field {
            None => Some(""),
            Some("highest") if !fields.iter().any(|known| known.name == "highest") => {
                Some("highest ")
            }
            Some("lowest") if !fields.iter().any(|known| known.name == "lowest") => Some(""),
            _ => None,
        };
        // Request headers have no fixed fields, so there any name is a field.
        let order = order.filter(|_| field.is_none() || !fields.is_empty());
        let (None, Some(field)) = (order, field) else {
            let order = order.unwrap_or_default();
            let problem = Diagnostic::new(
                sorted_span,
                format!(
                    "{list} holds records, so sorted needs by and the field to put in order.\n\
                     roster sorted by fee puts the lowest fee first, and \
                     roster sorted by highest fee the highest."
                ),
            );
            let known = fields.iter().find(|known| in_order(&known.kind));
            self.problems.push(match known {
                Some(known) => problem.suggest(format!("{list} sorted by {order}{}", known.name)),
                None => problem,
            });
            return Kind::Unknown;
        };
        match self.field_kind(&fields, field, field_span) {
            kind if in_order(&kind) => list_kind,
            Kind::Unknown => Kind::Unknown,
            Kind::Maybe(_) => {
                self.problems.push(Diagnostic::new(
                    field_span,
                    format!(
                        "{field} might be missing, so sorted by can't put every record in order.\n\
                         Sort by a field every record has, such as name."
                    ),
                ));
                Kind::Unknown
            }
            other => {
                self.problems.push(Diagnostic::new(
                    field_span,
                    format!(
                        "sorted by puts numbers, money, or text in order, but {field} is {}.\n\
                         Sort by a field like fee or name: roster sorted by fee.",
                        other.name()
                    ),
                ));
                Kind::Unknown
            }
        }
    }

    /// `get bookings with acts in roster`. The result is the list of bookings.
    fn gather_kind(
        &mut self,
        field: &str,
        field_span: Span,
        nested: &str,
        nested_span: Span,
        source: &Expr,
        context: &Context,
    ) -> Kind {
        let source_kind = self.infer(source, context);
        let outer = match &source_kind {
            Kind::Record(fields) => self.field_kind(fields, field, field_span),
            Kind::List(item) => match item.as_ref() {
                Kind::Record(fields) => self.field_kind(fields, field, field_span),
                Kind::Unknown => return Kind::Unknown,
                other => {
                    self.problems.push(Diagnostic::new(
                        source.span,
                        format!(
                            "{source} holds {}, and get needs a record or a list of records.\n\
                             get bookings with acts in roster brings the bookings and their acts.",
                            other.name()
                        ),
                    ));
                    return Kind::Unknown;
                }
            },
            Kind::Unknown => return Kind::Unknown,
            other => {
                self.problems.push(Diagnostic::new(
                    source.span,
                    format!(
                        "{source} is {}, and get needs a record or a list of records.\n\
                         get bookings with acts in roster brings the bookings and their acts.",
                        other.name()
                    ),
                ));
                return Kind::Unknown;
            }
        };
        let Kind::List(item) = outer else {
            if outer.known() {
                self.problems.push(Diagnostic::new(
                    field_span,
                    format!(
                        "{field} is {}, and get with needs a list of records.\n\
                         get bookings with acts in roster brings each booking and its acts.",
                        outer.name()
                    ),
                ));
            }
            return Kind::Unknown;
        };
        let Kind::Record(fields) = item.as_ref() else {
            if item.known() {
                self.problems.push(Diagnostic::new(
                    field_span,
                    format!(
                        "{field} holds {}, and each one has to be a record.\n\
                         get bookings with acts in roster brings each booking and its acts.",
                        item.name()
                    ),
                ));
            }
            return Kind::Unknown;
        };
        let nested_kind = self.field_kind(fields, nested, nested_span);
        if !nested_kind.known() {
            return Kind::Unknown;
        }
        Kind::List(item)
    }

    fn field_kind(&mut self, fields: &[FieldKind], name: &str, span: Span) -> Kind {
        if let Some(field) = fields.iter().find(|field| field.name == name) {
            self.see(name, span, field.span, What::Field(field.kind.clone()));
            return field.kind.clone();
        }
        // An open record (request headers) accepts any field as text.
        if fields.is_empty() {
            self.see(name, span, Span::default(), What::Field(Kind::Text));
            return Kind::Text;
        }
        let known = fields.iter().map(|field| field.name.as_str());
        let problem = Diagnostic::new(
            span,
            format!(
                "This record has no field called {name}.\n\
                 Its fields are {}.",
                fields
                    .iter()
                    .map(|field| field.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
        self.problems.push(match closest_match(name, known) {
            Some(fixed) => problem.suggest(fixed),
            None => problem,
        });
        Kind::Unknown
    }

    /// A list position is a whole number, and 1 is the first item.
    fn expect_position(&mut self, index: &Expr) {
        let kind = self.value(index, None, &|fixed| fixed.to_string());
        if kind.known() && kind != Kind::Number {
            self.problems.push(Diagnostic::new(
                index.span,
                format!(
                    "A list position has to be a number, but {index} is {}.\n\
                     Lists count from 1: hobbies at 1 is the first hobby.",
                    kind.name()
                ),
            ));
            return;
        }
        let ExprKind::Number(written) = &index.ungrouped().kind else {
            return;
        };
        let Some(number) = Decimal::parse(written) else {
            return;
        };
        match number.whole() {
            Some(position) if position >= 1 => {}
            Some(position) => self.problems.push(Diagnostic::new(
                index.span,
                format!(
                    "Lists count from 1, so {position} isn't a position.\n\
                     The first item is at 1."
                ),
            )),
            None => self.problems.push(Diagnostic::new(
                index.span,
                format!(
                    "A list position has to be a whole number, but {written} isn't.\n\
                     Lists count from 1: hobbies at 1 is the first hobby."
                ),
            )),
        }
    }

    /// When both the list and the position are written out, reject a position past the end.
    fn position_in_range(&mut self, list: &Expr, index: &Expr) {
        let ExprKind::List { items, empty: None } = &list.ungrouped().kind else {
            return;
        };
        let ExprKind::Number(written) = &index.ungrouped().kind else {
            return;
        };
        let Some(number) = Decimal::parse(written) else {
            return;
        };
        let Some(position) = number.whole() else {
            return;
        };
        let Some(position) = usize::try_from(position).ok() else {
            return;
        };
        if position > items.len() {
            let last = items.len();
            self.problems.push(Diagnostic::new(
                index.span,
                format!(
                    "This list has {last} {}, so {position} is past the end.\n\
                     The last item is at {last}.",
                    if last == 1 { "item" } else { "items" }
                ),
            ));
        }
    }

    /// `date.weekday`, `moment.hour`: the parts of a date or a time.
    fn clock_field(&mut self, kind: &Kind, record: &Expr, name: &str, span: Span) -> Kind {
        let found = |fields: &[(&str, &str)]| fields.iter().any(|(field, _)| *field == name);
        let is_time = *kind == Kind::Time;
        if found(clock::DATE_FIELDS) || (is_time && found(clock::TIME_FIELDS)) {
            let kind = match name {
                "date" => Kind::Date,
                "weekday" | "zone" => Kind::Text,
                _ => Kind::Number,
            };
            self.see(name, span, Span::default(), What::Field(kind.clone()));
            return kind;
        }
        let mut fields: Vec<&str> = clock::DATE_FIELDS.iter().map(|(field, _)| *field).collect();
        if is_time {
            fields.extend(clock::TIME_FIELDS.iter().map(|(field, _)| *field));
        }
        let mut problem = Diagnostic::new(
            span,
            format!(
                "{record} is {}, which has no field called {name}.\n\
                 {} {}.",
                kind.name(),
                if is_time { "A time has" } else { "A date has" },
                fields.join(", ")
            ),
        );
        if !is_time && TIME_ONLY.contains(&name) {
            problem = Diagnostic::new(
                span,
                format!(
                    "{record} is a date, which has no time of day, so it has no {name}.\n\
                     Use a time for hours and minutes, like now.{name}."
                ),
            );
        } else if let Some(close) = closest_match(name, fields.iter().copied()) {
            problem = problem.suggest(format!("{record}.{close}"));
        }
        self.problems.push(problem);
        Kind::Unknown
    }

    /// `today`, `now in "Asia/Dubai"`, `date "..."`, `3 days`, `days between a and b`.
    fn clock_kind(&mut self, part: ClockPart, args: &[Expr], word_span: Span) -> Kind {
        let kinds: Vec<Kind> = args
            .iter()
            .map(|arg| self.value(arg, None, &|fixed| fixed.to_string()))
            .collect();
        let literal = |at: usize| match args.get(at).map(|arg| &arg.kind) {
            Some(ExprKind::Text(text)) => Some(text.clone()),
            _ => None,
        };
        // A time zone: text, and a name Quill knows when it is written in the code.
        let zone_at = |checker: &mut Self, at: usize| {
            let Some(zone) = args.get(at) else {
                return;
            };
            if kinds[at].known() && kinds[at] != Kind::Text {
                checker.problems.push(Diagnostic::new(
                    zone.span,
                    format!(
                        "A time zone is text, like \"Asia/Dubai\", but {zone} is {}.",
                        kinds[at].with_article()
                    ),
                ));
            } else if let Some(name) = literal(at) {
                if let Err(message) = clock::zone(&name) {
                    checker.problems.push(Diagnostic::new(zone.span, message));
                }
            }
        };
        let text_at = |checker: &mut Self, at: usize, what: &str, example: &str| {
            if let Some(arg) = args.get(at) {
                if kinds[at].known() && kinds[at] != Kind::Text {
                    checker.problems.push(Diagnostic::new(
                        arg.span,
                        format!(
                            "{what} is written as text, like {example}, but {arg} is {}.",
                            kinds[at].with_article()
                        ),
                    ));
                }
            }
        };
        match part {
            ClockPart::Today => {
                zone_at(self, 0);
                Kind::Date
            }
            ClockPart::Now => {
                zone_at(self, 0);
                Kind::Time
            }
            ClockPart::Date => {
                text_at(self, 0, "A date", "date \"2026-12-04\"");
                if let Some(text) = literal(0) {
                    if let Err(message) = clock::parse_date(&text) {
                        self.problems.push(Diagnostic::new(args[0].span, message));
                    }
                }
                Kind::Date
            }
            ClockPart::Time => {
                text_at(self, 0, "A time", "time \"2026-12-04 18:30\"");
                zone_at(self, 1);
                if let Some(text) = literal(0) {
                    let zone = literal(1);
                    // A misspelled zone was reported just above.
                    let zone_ok = zone.as_deref().is_none_or(|name| clock::zone(name).is_ok());
                    if zone_ok && (args.len() == 1 || zone.is_some()) {
                        if let Err(message) = clock::parse_time(&text, zone.as_deref()) {
                            self.problems.push(Diagnostic::new(args[0].span, message));
                        }
                    }
                }
                Kind::Time
            }
            ClockPart::Duration(unit) => {
                let count = &args[0];
                if kinds[0].known() && kinds[0] != Kind::Number {
                    self.problems.push(Diagnostic::new(
                        count.span,
                        format!(
                            "{} counts a number of {}, but {count} is {}.\n\
                             Write a whole number before the unit, like 3 {}.",
                            unit.word(2),
                            unit.word(2),
                            kinds[0].with_article(),
                            unit.word(2)
                        ),
                    ));
                } else if let Some(amount) = count.written_amount() {
                    if amount.whole().is_none() {
                        self.problems.push(Diagnostic::new(
                            count.span,
                            format!(
                                "A duration counts whole {}, but this is {amount}.\n\
                                 Use a smaller unit for a part: 90 minutes, not 1.5 hours.",
                                unit.word(2)
                            ),
                        ));
                    }
                }
                Kind::Duration
            }
            ClockPart::Between(unit) => {
                let word = unit.word(2);
                match (&kinds[0], &kinds[1]) {
                    (Kind::Date, Kind::Date) if unit == clock::Unit::Day => {}
                    (Kind::Date, Kind::Date) => self.problems.push(Diagnostic::new(
                        word_span,
                        format!(
                            "Dates have no time of day, so Quill counts days between them, \
                             not {word}.\n\
                             Write days between {} and {}.",
                            args[0], args[1]
                        ),
                    )),
                    (Kind::Time, Kind::Time) => {}
                    (Kind::Unknown, _) | (_, Kind::Unknown) => {}
                    (left, right) => self.problems.push(Diagnostic::new(
                        word_span,
                        format!(
                            "{word} between counts from one date to another, or one time to \
                             another, but this is {} and {}.\n\
                             Write {word} between start and end, with both dates or both times.",
                            left.name(),
                            right.name()
                        ),
                    )),
                }
                Kind::Number
            }
            ClockPart::InZone => {
                zone_at(self, 1);
                match &kinds[0] {
                    Kind::Time | Kind::Unknown => {}
                    Kind::Date => self.problems.push(Diagnostic::new(
                        word_span,
                        format!(
                            "{} is a date, and a date has no time zone: it is the same day \
                             everywhere.\n\
                             For the date in a zone, write today in {}, or the date of a time: \
                             (moment in {}).date.",
                            args[0], args[1], args[1]
                        ),
                    )),
                    other => self.problems.push(Diagnostic::new(
                        word_span,
                        format!(
                            "in shows a time in another time zone, but {} is {}.\n\
                             now in \"Asia/Dubai\" is the time now in Dubai.",
                            args[0],
                            other.with_article()
                        ),
                    )),
                }
                Kind::Time
            }
        }
    }

    /// `today + 3 days`, `booking.starts - 2 hours`. `None` when it isn't about dates.
    fn clock_arithmetic(
        &mut self,
        op: Arithmetic,
        expr: &Expr,
        left: &Expr,
        right: &Expr,
        left_kind: &Kind,
        right_kind: &Kind,
    ) -> Option<Kind> {
        let moving = matches!(op, Arithmetic::Add | Arithmetic::Subtract);
        let (moment, moment_kind, duration) = match (left_kind, right_kind) {
            (Kind::Date | Kind::Time, Kind::Duration) if moving => (left, left_kind, right),
            (Kind::Duration, Kind::Date | Kind::Time) if op == Arithmetic::Add => {
                (right, right_kind, left)
            }
            (Kind::Date, Kind::Date) | (Kind::Time, Kind::Time) if op == Arithmetic::Subtract => {
                let unit = if *left_kind == Kind::Date {
                    "days"
                } else {
                    "hours"
                };
                self.problems.push(
                    Diagnostic::new(
                        expr.span,
                        format!(
                            "Quill doesn't subtract {} from each other.\n\
                             Say what to count: {unit} between {right} and {left}.",
                            if *left_kind == Kind::Date {
                                "dates"
                            } else {
                                "times"
                            }
                        ),
                    )
                    .suggest(format!("{unit} between {right} and {left}")),
                );
                return Some(Kind::Number);
            }
            (Kind::Date | Kind::Time | Kind::Duration, _)
            | (_, Kind::Date | Kind::Time | Kind::Duration) => {
                let doing = match op {
                    Arithmetic::Add => format!(
                        "adding {} ({left}) to {} ({right})",
                        left_kind.name(),
                        right_kind.name()
                    ),
                    Arithmetic::Subtract => format!(
                        "subtracting {} ({right}) from {} ({left})",
                        right_kind.name(),
                        left_kind.name()
                    ),
                    Arithmetic::Multiply => format!(
                        "multiplying {} ({left}) by {} ({right})",
                        left_kind.name(),
                        right_kind.name()
                    ),
                    Arithmetic::Divide => format!(
                        "dividing {} ({left}) by {} ({right})",
                        left_kind.name(),
                        right_kind.name()
                    ),
                    Arithmetic::Remainder => format!(
                        "taking the remainder of {} ({left}) divided by {} ({right})",
                        left_kind.name(),
                        right_kind.name()
                    ),
                };
                self.problems.push(Diagnostic::new(
                    expr.span,
                    format!(
                        "You're {doing}.\n\
                         A date or a time moves by a duration: today + 3 days, now - 2 hours."
                    ),
                ));
                return Some(Kind::Unknown);
            }
            _ => return None,
        };
        if *moment_kind == Kind::Date {
            if let ExprKind::Clock {
                part: ClockPart::Duration(unit),
                ..
            } = &duration.kind
            {
                if !unit.moves_a_date() {
                    self.problems.push(Diagnostic::new(
                        duration.span,
                        format!(
                            "{moment} is a date, which has no time of day, so it can't move \
                             by {}.\n\
                             Move a date by days, weeks, months or years, or use a time, \
                             like now + {duration}.",
                            unit.word(2)
                        ),
                    ));
                    return Some(Kind::Unknown);
                }
            }
        }
        Some(moment_kind.clone())
    }

    fn arithmetic(
        &mut self,
        op: Arithmetic,
        expr: &Expr,
        left: &Expr,
        right: &Expr,
        context: &Context,
    ) -> Kind {
        let left_kind = self.infer(left, context);
        let right_kind = self.infer(right, context);

        if matches!(op, Arithmetic::Divide | Arithmetic::Remainder) && is_zero(right) {
            self.problems.push(Diagnostic::new(
                right.span,
                format!(
                    "This {} by zero, which has no answer.\n\
                     Dividing by zero isn't allowed, so use a number other than 0.",
                    if op == Arithmetic::Divide {
                        "divides"
                    } else {
                        "takes the remainder of dividing"
                    }
                ),
            ));
            return Kind::Number;
        }
        if !left_kind.known() || !right_kind.known() {
            return Kind::Unknown;
        }
        if let Some(kind) = self.money_arithmetic(op, expr, left, right, &left_kind, &right_kind) {
            return kind;
        }
        if let Some(kind) = self.clock_arithmetic(op, expr, left, right, &left_kind, &right_kind) {
            return kind;
        }
        if matches!(left_kind, Kind::List(_)) || matches!(right_kind, Kind::List(_)) {
            return self.list_arithmetic(op, expr, left, right, (&left_kind, &right_kind), context);
        }
        if left_kind == Kind::Number && right_kind == Kind::Number {
            return Kind::Number;
        }

        let l = format!("{} ({left})", left_kind.name());
        let r = format!("{} ({right})", right_kind.name());
        let doing = match op {
            Arithmetic::Add => format!("adding {l} to {r}"),
            Arithmetic::Subtract => format!("subtracting {r} from {l}"),
            Arithmetic::Multiply => format!("multiplying {l} by {r}"),
            Arithmetic::Divide => format!("dividing {l} by {r}"),
            Arithmetic::Remainder => format!("taking the remainder of {l} divided by {r}"),
        };
        let has_text = left_kind == Kind::Text || right_kind == Kind::Text;
        let why = if op == Arithmetic::Add && has_text {
            "Quill won't guess which one you meant."
        } else {
            "Calculations only work on numbers."
        };
        // Underline the side that isn't a number, or both if neither is.
        let at = match (left_kind == Kind::Number, right_kind == Kind::Number) {
            (true, false) => right.span,
            (false, true) => left.span,
            _ => expr.span,
        };
        let problem = Diagnostic::new(at, format!("You're {doing}.\n{why}"));

        // A number written as text: "5" next to a number.
        let fixed_side = match (left_kind, right_kind) {
            (Kind::Number, Kind::Text) => number_from_text(right).map(|n| (right.span, n)),
            (Kind::Text, Kind::Number) => number_from_text(left).map(|n| (left.span, n)),
            _ => None,
        };
        let problem = if let Some((span, number)) = fixed_side {
            problem.suggest((context.rewrite)(&replace(context.top, span, &number)))
        } else if op == Arithmetic::Add && has_text {
            let joined = Expr {
                kind: ExprKind::Template(joined_text(left, right)),
                span: expr.span,
            };
            problem.suggest((context.rewrite)(&replace(context.top, expr.span, &joined)))
        } else {
            problem
        };
        self.problems.push(problem);
        Kind::Unknown
    }

    fn name(&mut self, expr: &Expr, name: &str, context: &Context) -> Kind {
        if let Some(known) = self.lookup(name) {
            let kind = known.kind.clone();
            if self.seen.is_some() {
                let known = known.clone();
                self.see_value(expr.span, &known);
            }
            return kind;
        }
        if let Some(choices) = self.choices_of(name) {
            let first = choices.first().cloned().unwrap_or_default();
            let fixed = Expr {
                kind: ExprKind::Field {
                    record: Box::new(expr.clone()),
                    name: first.clone(),
                    name_span: expr.span,
                },
                span: expr.span,
            };
            self.problems.push(
                Diagnostic::new(
                    expr.span,
                    format!(
                        "{name} is a type, not a value.\n\
                         A {name} is one of its choices, written with a dot: {name}.{first}."
                    ),
                )
                .suggest((context.rewrite)(&replace(
                    context.top,
                    expr.span,
                    &fixed,
                ))),
            );
            return Kind::Unknown;
        }
        if let Some(func) = self.functions.iter().find(|func| func.name == name) {
            self.problems.push(
                Diagnostic::new(
                    expr.span,
                    format!(
                        "{name} is a function, so it has to be called.\n\
                         {}.",
                        func.written
                    ),
                )
                .suggest(func.written.clone()),
            );
            return Kind::Unknown;
        }
        if self.in_function.is_some() && self.outer.iter().any(|known| known.name == name) {
            let function = self.in_function.clone().unwrap_or_default();
            self.problems.push(Diagnostic::new(
                expr.span,
                format!(
                    "{name} is outside {function}.\n\
                     A function uses its parameters and the names it creates inside it. \
                     Pass {name} in as a parameter."
                ),
            ));
            return Kind::Unknown;
        }

        let problem = if context.creating == Some(name) {
            Diagnostic::new(
                expr.span,
                format!(
                    "{name} is being created on this line, so it doesn't have a value yet.\n\
                     A value can't be made from itself."
                ),
            )
        } else if let Some(later) = self.created_later(name, expr.span.line) {
            Diagnostic::new(
                expr.span,
                format!(
                    "{name} is used here, but it isn't created until line {}.\n\
                     Quill reads from top to bottom, so create values before using them.",
                    later.line
                ),
            )
        } else if let Some(gone) = self
            .ended
            .iter()
            .rev()
            .find(|(known, _)| known.name == name)
        {
            let (gone, inside) = gone;
            let (lines, word) = match inside {
                Inside::Case => ("the lines under ->", "when"),
                Inside::Loop => ("a for loop", "for"),
                Inside::Transaction => ("a transaction", "transaction"),
            };
            let again = match inside {
                Inside::Loop => "It is created again on every pass. ",
                _ => "",
            };
            Diagnostic::new(
                expr.span,
                format!(
                    "{name} was created on line {} inside {lines}, so it only \
                     exists there.\n\
                     {again}To use it after the {word}, create it before the {word} with \
                     var {name} = ..., then change it inside with set.",
                    gone.span.line
                ),
            )
        } else if let Some(truth) = habits::truth(name) {
            let fixed = Expr {
                kind: ExprKind::Bool(truth),
                span: expr.span,
            };
            Diagnostic::new(
                expr.span,
                format!("Quill writes {truth} in small letters.\nCapitals matter in every name."),
            )
            .suggest((context.rewrite)(&replace(context.top, expr.span, &fixed)))
        } else if habits::means_missing(name) {
            self.other_missing(name, expr, context)
        } else {
            let problem = Diagnostic::new(
                expr.span,
                format!(
                    "There's no value called {name}.\n\
                     Values must be created with {name} = ... before they can be used."
                ),
            );
            let known = self.defined.iter().map(|known| known.name.as_str());
            match closest_match(name, known) {
                Some(fixed) => {
                    let fixed = Expr {
                        kind: ExprKind::Name(fixed.to_string()),
                        span: expr.span,
                    };
                    problem.suggest((context.rewrite)(&replace(context.top, expr.span, &fixed)))
                }
                None => problem,
            }
        };
        self.problems.push(problem);
        Kind::Unknown
    }

    /// `null` and its relatives. The line is only rewritten where `missing` can stand:
    /// in a comparison, or in the return of a function that gives a maybe back.
    fn other_missing(&self, name: &str, expr: &Expr, context: &Context) -> Diagnostic {
        let problem = Diagnostic::new(
            expr.span,
            format!(
                "Quill has no {name}. A value that might not be there is a maybe.\n\
                 A function that gives back maybe number ends with return found 5 or return missing, \
                 and price == missing asks whether there is a price."
            ),
        );
        let fixed = Expr {
            kind: ExprKind::Missing,
            span: expr.span,
        };
        let line = (context.rewrite)(&replace(context.top, expr.span, &fixed));
        let gives_maybe = self
            .in_function
            .as_ref()
            .and_then(|name| self.func(name))
            .is_some_and(|func| matches!(func.result, Some(Kind::Maybe(_))));
        let compares = matches!(context.top.kind, ExprKind::Compare { .. });
        if compares || (gives_maybe && line == "return missing") {
            problem.suggest(line)
        } else {
            problem
        }
    }

    fn lookup(&self, name: &str) -> Option<&KnownValue> {
        self.defined.iter().find(|known| known.name == name)
    }

    fn created_later(&self, name: &str, after_line: usize) -> Option<Span> {
        self.program
            .statements
            .iter()
            .find_map(|statement| match statement {
                Statement::Let {
                    name: created,
                    name_span,
                    ..
                } if created == name && name_span.line > after_line => Some(*name_span),
                Statement::Function {
                    name: created,
                    name_span,
                    ..
                } if created == name && name_span.line > after_line => Some(*name_span),
                _ => None,
            })
    }
}

/// Where the field `name` was written. See `FieldKind::span`.
fn written_at(fields: &[FieldKind], name: &str) -> Span {
    fields
        .iter()
        .find(|field| field.name == name)
        .map_or(Span::default(), |field| field.span)
}

fn known_function(
    name: &str,
    span: Span,
    params: &[Param],
    result: &Option<SigKind>,
    fails: &[(String, Span)],
    types: &[KnownType],
) -> KnownFn {
    let written_params: Vec<String> = params
        .iter()
        .map(|param| format!("{}: {}", param.name, param.kind.written()))
        .collect();
    KnownFn {
        name: name.to_string(),
        span,
        params: params
            .iter()
            .map(|param| (param.name.clone(), sig_kind(&param.kind, types)))
            .collect(),
        rules: params.iter().map(|param| param.rule.clone()).collect(),
        whole: params.iter().map(|param| param.kind.is_whole()).collect(),
        whole_result: result.as_ref().is_some_and(SigKind::is_whole),
        result: result.as_ref().map(|kind| sig_kind(kind, types)),
        fails: fails.iter().map(|(name, _)| name.clone()).collect(),
        written: format!("{name}({})", written_params.join(", ")),
    }
}

fn function_signatures(program: &Program, types: &[KnownType]) -> Vec<KnownFn> {
    let mut natives = native_signatures(&program_modules(program));
    let written = program.statements.iter().filter_map(|statement| {
        let Statement::Function {
            name,
            name_span,
            params,
            result,
            fails,
            ..
        } = statement
        else {
            return None;
        };
        Some(known_function(
            name, *name_span, params, result, fails, types,
        ))
    });
    natives.extend(written);
    natives
}

/// `false` for a written number with something after the point, like `1.5`. Any other
/// value is tested as the program runs.
fn written_whole(expr: &Expr) -> bool {
    amount_kind(expr) != Kind::Number
        || expr
            .written_amount()
            .is_none_or(|amount| amount.whole().is_some())
}

/// The kind of a written number or amount of money, like `500` or `0 USD`.
fn amount_kind(expr: &Expr) -> Kind {
    match &expr.kind {
        ExprKind::Number(_) => Kind::Number,
        ExprKind::Money { currency, .. } => Kind::Money(currency.clone()),
        ExprKind::Negate(inner) | ExprKind::Group(inner) => amount_kind(inner),
        _ => Kind::Unknown,
    }
}

/// The kind a function or type writes. A type's name becomes a record with its fields.
pub fn sig_kind(kind: &SigKind, types: &[KnownType]) -> Kind {
    sig_kind_inside(kind, types, &mut Vec::new())
}

/// `inside` holds the types being opened, so a type that holds itself stops.
fn sig_kind_inside(kind: &SigKind, types: &[KnownType], inside: &mut Vec<String>) -> Kind {
    match kind {
        SigKind::Text => Kind::Text,
        // A whole number is a number everywhere. The program tests that it is whole.
        SigKind::Number | SigKind::Whole => Kind::Number,
        SigKind::Bool => Kind::Bool,
        SigKind::List(item) => Kind::List(Box::new(sig_kind_inside(item, types, inside))),
        SigKind::Money(code) => Kind::Money(code.clone()),
        SigKind::Date => Kind::Date,
        SigKind::Time => Kind::Time,
        SigKind::Maybe(inner) => Kind::Maybe(Box::new(sig_kind_inside(inner, types, inside))),
        SigKind::Named(name) => {
            let Some(known) = types.iter().find(|known| &known.name == name) else {
                return Kind::Unknown;
            };
            if !known.choices.is_empty() {
                return Kind::Choice(name.clone());
            }
            if inside.contains(name) {
                return Kind::Unknown;
            }
            inside.push(name.clone());
            let fields = known
                .fields
                .iter()
                .map(|field| FieldKind {
                    name: field.name.clone(),
                    kind: sig_kind_inside(&field.kind, types, inside),
                    span: field.name_span,
                })
                .collect();
            inside.pop();
            Kind::Record(fields)
        }
    }
}

/// Whether `kind` holds the type `name`, directly, in a list or maybe, or through other
/// types' fields.
fn holds(kind: &SigKind, name: &str, types: &[KnownType], seen: &mut Vec<String>) -> bool {
    match kind {
        SigKind::Named(inner) => {
            if inner == name {
                return true;
            }
            if seen.contains(inner) {
                return false;
            }
            seen.push(inner.clone());
            types
                .iter()
                .filter(|known| &known.name == inner)
                .flat_map(|known| known.fields.iter())
                .any(|field| holds(&field.kind, name, types, seen))
        }
        SigKind::Maybe(inner) | SigKind::List(inner) => holds(inner, name, types, seen),
        _ => false,
    }
}

/// The type names a kind refers to, such as `Act` in `list of Act`.
fn named_in(kind: &SigKind) -> Option<&str> {
    match kind {
        SigKind::Named(name) => Some(name),
        SigKind::List(inner) | SigKind::Maybe(inner) => named_in(inner),
        _ => None,
    }
}

fn call_written(name: &str, args: &[Expr]) -> String {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    format!("{name}({})", args.join(", "))
}

fn body_returns(body: &[Statement]) -> bool {
    body.last().is_some_and(always_returns)
}

fn always_returns(statement: &Statement) -> bool {
    match statement {
        Statement::Return { .. } | Statement::Fail { .. } => true,
        Statement::Block { body, .. } => body_returns(body),
        Statement::Match { arms, .. } => arms.iter().all(|arm| always_returns(&arm.body)),
        Statement::When { arms, .. } => {
            arms.iter().any(|arm| arm.condition.is_none())
                && arms.iter().all(|arm| always_returns(&arm.body))
        }
        _ => false,
    }
}

fn span_of(statement: &Statement) -> Span {
    match statement {
        Statement::Say { span, .. }
        | Statement::Give { span, .. }
        | Statement::Set { span, .. }
        | Statement::Check { span, .. }
        | Statement::CheckFails { span, .. }
        | Statement::When { span, .. }
        | Statement::For { span, .. }
        | Statement::Function { span, .. }
        | Statement::Return { span, .. }
        | Statement::Call { span, .. } => *span,
        Statement::Let { name_span, .. } => *name_span,
        Statement::Match { span, .. } | Statement::Fail { span, .. } => *span,
        Statement::Type { span, .. }
        | Statement::Bring { span, .. }
        | Statement::Permit { span, .. }
        | Statement::Allow { span, .. }
        | Statement::Seed { span, .. }
        | Statement::Add { span, .. }
        | Statement::Block { span, .. }
        | Statement::Transaction { span, .. } => *span,
    }
}

/// What a value is part of, so a suggestion can rewrite the whole line.
struct Context<'c> {
    /// The whole value on the line.
    top: &'c Expr,
    creating: Option<&'c str>,
    rewrite: Rewrite<'c>,
}

/// The two sides of a comparison and their kinds.
struct Sides<'s> {
    left: &'s Expr,
    left_kind: Kind,
    right: &'s Expr,
    right_kind: Kind,
}

/// Whether a comparison's two sides can be compared. `fix_left` and
/// `fix_right` rebuild the line with one side replaced, for a suggestion.
fn comparison_problem(
    op: Comparison,
    sides: &Sides,
    span: Span,
    fix_left: &dyn Fn(&Expr) -> String,
    fix_right: &dyn Fn(&Expr) -> String,
) -> Option<Diagnostic> {
    let left = sides.left;
    let right = sides.right;
    let left_kind = sides.left_kind.clone();
    let right_kind = sides.right_kind.clone();
    if !left_kind.known() || !right_kind.known() {
        return None;
    }

    if op.orders() {
        if let (Kind::Money(left_code), Kind::Money(right_code)) = (&left_kind, &right_kind) {
            if left_code == right_code {
                return None;
            }
            return Some(Diagnostic::new(
                span,
                format!(
                    "{} compares money in {left_code} ({left}) to money in {right_code} ({right}).\n\
                     Quill won't mix currencies. Compare two amounts in the same currency.",
                    op.symbol()
                ),
            ));
        }
        if matches!(
            (&left_kind, &right_kind),
            (Kind::Date, Kind::Date) | (Kind::Time, Kind::Time)
        ) {
            return None;
        }
        if matches!(
            (&left_kind, &right_kind),
            (Kind::Date, Kind::Time) | (Kind::Time, Kind::Date)
        ) {
            return Some(Diagnostic::new(
                span,
                format!(
                    "{} compares {} ({left}) to {} ({right}).\n\
                     A date is a whole day and a time is one moment, so neither comes first. \
                     Compare the time's date instead, like moment.date.",
                    op.symbol(),
                    left_kind.name(),
                    right_kind.name()
                ),
            ));
        }
        let (side, kind, fix) = if left_kind != Kind::Number {
            (left, left_kind, fix_left)
        } else if right_kind != Kind::Number {
            (right, right_kind, fix_right)
        } else {
            return None;
        };
        let problem = Diagnostic::new(
            side.span,
            format!(
                "{} compares numbers, but {side} is {}.\n\
                 Only numbers can be bigger or smaller than each other.",
                op.symbol(),
                kind.name()
            ),
        );
        return Some(match number_from_text(side) {
            Some(number) => problem.suggest(fix(&number)),
            None => problem,
        });
    }

    // `city == missing` and `city != missing` ask whether a maybe has a value.
    let missing_side = match (&left.kind, &right.kind) {
        (ExprKind::Missing, ExprKind::Missing) => None,
        (ExprKind::Missing, _) => Some((right, &right_kind)),
        (_, ExprKind::Missing) => Some((left, &left_kind)),
        _ => None,
    };
    if let Some((side, kind)) = missing_side {
        if matches!(kind, Kind::Maybe(_)) {
            return None;
        }
        return Some(Diagnostic::new(
            side.span,
            format!(
                "{side} is {}, so it is always there and never missing.\n\
                 Only a maybe can be missing, like a field written maybe text.",
                kind.with_article()
            ),
        ));
    }
    if left_kind == right_kind {
        return None;
    }
    let problem = Diagnostic::new(
        span,
        format!(
            "This compares {} ({left}) to {} ({right}).\n\
             Both sides have to be the same kind of value, and Quill won't turn one into the other.",
            left_kind.name(),
            right_kind.name()
        ),
    );
    let suggestion = match (left_kind, right_kind) {
        (Kind::Text, Kind::Number) => number_from_text(left).map(|n| fix_left(&n)),
        (Kind::Number, Kind::Text) => number_from_text(right).map(|n| fix_right(&n)),
        (Kind::Text, Kind::Choice(name)) => choice_from_text(left, &name).map(|c| fix_left(&c)),
        (Kind::Choice(name), Kind::Text) => choice_from_text(right, &name).map(|c| fix_right(&c)),
        _ => None,
    };
    Some(match suggestion {
        Some(suggestion) => problem.suggest(suggestion),
        None => problem,
    })
}

/// `"paid"` written where a choice of `Status` belongs: `Status.paid`.
fn choice_from_text(expr: &Expr, type_name: &str) -> Option<Expr> {
    let ExprKind::Text(text) = &expr.kind else {
        return None;
    };
    let mut letters = text.chars();
    let starts = letters
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_');
    if !starts || !letters.all(|letter| letter.is_alphanumeric() || letter == '_') {
        return None;
    }
    Some(Expr {
        kind: ExprKind::Field {
            record: Box::new(Expr {
                kind: ExprKind::Name(type_name.to_string()),
                span: expr.span,
            }),
            name: text.clone(),
            name_span: expr.span,
        },
        span: expr.span,
    })
}

/// A condition built from a value that isn't true/false, for an error message.
/// `price > 100` with `it` in place of the name `word`, when `word` stands alone on the left.
fn compared_to_it(condition: &Expr, word: &str) -> Option<String> {
    let ExprKind::Compare { left, .. } = &condition.kind else {
        return None;
    };
    if !matches!(&left.kind, ExprKind::Name(name) if name == word) {
        return None;
    }
    let it = Expr {
        kind: ExprKind::Name(IT.to_string()),
        span: left.span,
    };
    Some(replace(condition, left.span, &it).to_string())
}

fn condition_example(expr: &Expr, kind: &Kind) -> String {
    match kind {
        Kind::Text => format!("{expr} == \"yes\""),
        _ => format!("{expr} > 0"),
    }
}

fn access_text(steps: &[Access]) -> String {
    let mut out = String::new();
    for step in steps {
        match step {
            Access::Field { name, .. } => out.push_str(&format!(".{name}")),
            Access::At { index, .. } => out.push_str(&format!(" at {index}")),
        }
    }
    out
}

/// The number inside a text like "5", as a number.
fn number_from_text(expr: &Expr) -> Option<Expr> {
    let ExprKind::Text(text) = &expr.ungrouped().kind else {
        return None;
    };
    let text = text.trim();
    Decimal::parse(text)?;
    Some(Expr {
        kind: ExprKind::Number(text.to_string()),
        span: expr.span,
    })
}

fn is_zero(expr: &Expr) -> bool {
    matches!(
        &expr.ungrouped().kind,
        ExprKind::Number(number) if Decimal::parse(number).is_some_and(|n| n.is_zero())
    )
}

/// `left` and `right` joined into one text, for the suggestion `"{a}{b}"`.
fn joined_text(left: &Expr, right: &Expr) -> Vec<Part> {
    let mut parts = Vec::new();
    for side in [left, right] {
        match &side.ungrouped().kind {
            ExprKind::Text(text) => parts.push(Part::Text(text.clone())),
            ExprKind::Template(inner) => parts.extend(inner.iter().cloned()),
            _ => parts.push(Part::Value(side.clone())),
        }
    }
    parts
}

/// A copy of `expr` with the part at `span` replaced by `with`.
fn replace(expr: &Expr, span: Span, with: &Expr) -> Expr {
    if expr.span == span {
        return with.clone();
    }
    let swap = |inner: &Expr| Box::new(replace(inner, span, with));
    let kind = match &expr.kind {
        ExprKind::Template(parts) => ExprKind::Template(
            parts
                .iter()
                .map(|part| match part {
                    Part::Value(value) => Part::Value(replace(value, span, with)),
                    text => text.clone(),
                })
                .collect(),
        ),
        ExprKind::Negate(inner) => ExprKind::Negate(swap(inner)),
        ExprKind::Not(inner) => ExprKind::Not(swap(inner)),
        ExprKind::Group(inner) => ExprKind::Group(swap(inner)),
        ExprKind::Arithmetic {
            op,
            left,
            right,
            op_span,
        } => ExprKind::Arithmetic {
            op: *op,
            left: swap(left),
            right: swap(right),
            op_span: *op_span,
        },
        ExprKind::Compare {
            op,
            left,
            right,
            op_span,
        } => ExprKind::Compare {
            op: *op,
            left: swap(left),
            right: swap(right),
            op_span: *op_span,
        },
        ExprKind::Logic {
            op,
            left,
            right,
            op_span,
        } => ExprKind::Logic {
            op: *op,
            left: swap(left),
            right: swap(right),
            op_span: *op_span,
        },
        ExprKind::List { items, empty } => ExprKind::List {
            items: items.iter().map(|item| replace(item, span, with)).collect(),
            empty: empty.clone(),
        },
        ExprKind::Record { fields } => ExprKind::Record {
            fields: fields
                .iter()
                .map(|field| crate::parser::Field {
                    name: field.name.clone(),
                    name_span: field.name_span,
                    value: replace(&field.value, span, with),
                })
                .collect(),
        },
        ExprKind::At {
            list,
            index,
            at_span,
        } => ExprKind::At {
            list: swap(list),
            index: swap(index),
            at_span: *at_span,
        },
        ExprKind::Field {
            record,
            name,
            name_span,
        } => ExprKind::Field {
            record: swap(record),
            name: name.clone(),
            name_span: *name_span,
        },
        ExprKind::Sum {
            field,
            field_span,
            of_span,
            list,
        } => ExprKind::Sum {
            field: field.clone(),
            field_span: *field_span,
            of_span: *of_span,
            list: swap(list),
        },
        ExprKind::Total {
            average,
            of_span,
            list,
        } => ExprKind::Total {
            average: *average,
            of_span: *of_span,
            list: swap(list),
        },
        ExprKind::Get {
            fields,
            of_span,
            list,
        } => ExprKind::Get {
            fields: fields.clone(),
            of_span: *of_span,
            list: swap(list),
        },
        ExprKind::GetWith {
            field,
            field_span,
            nested,
            nested_span,
            source,
        } => ExprKind::GetWith {
            field: field.clone(),
            field_span: *field_span,
            nested: nested.clone(),
            nested_span: *nested_span,
            source: swap(source),
        },
        ExprKind::Call {
            name,
            name_span,
            args,
        } => ExprKind::Call {
            name: name.clone(),
            name_span: *name_span,
            args: args.iter().map(|arg| replace(arg, span, with)).collect(),
        },
        ExprKind::Where {
            list,
            condition,
            where_span,
        } => ExprKind::Where {
            list: swap(list),
            condition: swap(condition),
            where_span: *where_span,
        },
        ExprKind::Tool {
            tool,
            value,
            args,
            word_span,
        } => ExprKind::Tool {
            tool: *tool,
            value: swap(value),
            args: args.iter().map(|arg| replace(arg, span, with)).collect(),
            word_span: *word_span,
        },
        ExprKind::Count { of_span, list } => ExprKind::Count {
            of_span: *of_span,
            list: swap(list),
        },
        ExprKind::First { of_span, list } => ExprKind::First {
            of_span: *of_span,
            list: swap(list),
        },
        ExprKind::Grouped {
            amount,
            average,
            by,
            by_span,
            list,
        } => ExprKind::Grouped {
            amount: amount.clone(),
            average: *average,
            by: by.clone(),
            by_span: *by_span,
            list: swap(list),
        },
        ExprKind::Bearer {
            of_span,
            request,
            word_span,
        } => ExprKind::Bearer {
            of_span: *of_span,
            request: swap(request),
            word_span: *word_span,
        },
        ExprKind::Average {
            field,
            field_span,
            of_span,
            list,
        } => ExprKind::Average {
            field: field.clone(),
            field_span: *field_span,
            of_span: *of_span,
            list: swap(list),
        },
        ExprKind::Sorted {
            list,
            field,
            field_span,
            highest,
            sorted_span,
        } => ExprKind::Sorted {
            list: swap(list),
            field: field.clone(),
            field_span: *field_span,
            highest: *highest,
            sorted_span: *sorted_span,
        },
        ExprKind::Random {
            low,
            high,
            word_span,
        } => ExprKind::Random {
            low: swap(low),
            high: swap(high),
            word_span: *word_span,
        },
        ExprKind::PickFrom { list, word_span } => ExprKind::PickFrom {
            list: swap(list),
            word_span: *word_span,
        },
        ExprKind::Hash { value, word_span } => ExprKind::Hash {
            value: swap(value),
            word_span: *word_span,
        },
        other => other.clone(),
    };
    Expr {
        kind,
        span: expr.span,
    }
}

/// `An Order` at the start of a sentence.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// `a Status`, `an Order`: the name with the article English needs.
pub(crate) fn with_a(name: &str) -> String {
    let vowel = name
        .chars()
        .next()
        .is_some_and(|first| "AEIOUaeiou".contains(first));
    if vowel {
        format!("an {name}")
    } else {
        format!("a {name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;

    fn problems(source: &str) -> Vec<Diagnostic> {
        let program = parse(&lex(source).unwrap()).unwrap();
        match check(&program) {
            Ok(()) => Vec::new(),
            Err(problems) => problems,
        }
    }

    /// The single problem in `source`.
    fn problem(source: &str) -> Diagnostic {
        let mut found = problems(source);
        assert_eq!(found.len(), 1, "expected one problem, got {found:#?}");
        found.remove(0)
    }

    #[test]
    fn valid_program_has_no_problems() {
        assert_eq!(
            problems("greeting = \"Hi\"\ncopy = greeting\nsay copy\nsay 5\nsay \"x\""),
            vec![]
        );
    }

    #[test]
    fn sum_of_a_plain_list() {
        let good = "prices = list 2, 3\nsay sum of prices + 1\nsay average of prices + 1\n\
                    fn till(fees: list of USD) -> USD\n  return sum of fees\n\
                    say till(list 2 USD, 3 USD) + 1 USD\n\
                    event = record of = 1\nevents = list event\nsay sum of of events\n";
        assert_eq!(problems(good), vec![]);

        for (line, says, fixed) in [
            ("sum of names", "names holds Text", None),
            ("sum of 5", "5 is Number", None),
            (
                "sum of people",
                "people holds records",
                Some("sum age of people"),
            ),
            (
                "sum of person",
                "person is a record",
                Some("sum age of person"),
            ),
            (
                "sum price of prices",
                "no price to read",
                Some("sum of prices"),
            ),
            ("average of names", "names holds Text", None),
            (
                "average of people",
                "people holds records",
                Some("average age of people"),
            ),
            (
                "average price of prices",
                "no price to read",
                Some("average of prices"),
            ),
        ] {
            let found = problem(&format!(
                "prices = list 2, 3\nnames = list \"a\", \"b\"\n\
                 person = record name = \"Amina\", age = 30\npeople = list person\nsay {line}\n"
            ));
            assert!(found.message.contains(says), "{line}: {}", found.message);
            assert_eq!(found.suggestion.as_deref(), fixed, "{line}");
        }
    }

    #[test]
    fn unknown_name_suggests_close_match() {
        let found = problems("greeting = \"Hi\"\nsay greting");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].line, found[0].column, found[0].length), (2, 5, 7));
        assert!(found[0].message.contains("There's no value called greting"));
        assert_eq!(found[0].suggestion.as_deref(), Some("say greeting"));
    }

    #[test]
    fn unknown_name_in_let_rewrites_the_whole_line() {
        let found = problems("visits = 1\ntotal = vistis");
        assert_eq!(found[0].suggestion.as_deref(), Some("total = visits"));
    }

    #[test]
    fn unknown_name_without_close_match_has_no_suggestion() {
        let found = problems("say price");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].suggestion, None);
    }

    #[test]
    fn using_a_value_before_it_is_created() {
        let found = problems("say name\nname = \"Amina\"");
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("it isn't created until line 2"));
    }

    #[test]
    fn a_value_cannot_be_made_from_itself() {
        let found = problems("x = x");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].column, 5);
        assert!(found[0].message.contains("being created on this line"));
    }

    #[test]
    fn values_cannot_be_created_twice() {
        let found = problems("name = \"Amina\"\nname = \"Omar\"");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].line, found[0].column), (2, 1));
        assert!(found[0].message.contains("created on line 1"));
    }

    #[test]
    fn reports_every_problem_not_just_the_first() {
        let found = problems("say a\nsay b\nx = 1\nx = 2");
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn check_rewrites_the_side_that_is_wrong() {
        let found = problems("greeting = \"Hi\"\ncheck greting == \"Hi\"");
        assert_eq!(
            found[0].suggestion.as_deref(),
            Some("check greeting == \"Hi\"")
        );
        let found = problems("greeting = \"Hi\"\ncheck greeting == greting");
        assert_eq!(
            found[0].suggestion.as_deref(),
            Some("check greeting == greeting")
        );
    }

    #[test]
    fn a_bad_value_still_creates_the_name() {
        // Only the first line is wrong; `say total` shouldn't be reported too.
        let found = problems("total = nowhere\nsay total");
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn calculations_with_numbers_are_fine() {
        assert_eq!(
            problems(
                "price = 10\nqty = 3\ntotal = price * qty + 1.5\nsay -total % 4\n\
                 ok = total > 30 and not (qty == 0)\nsay \"Total: {total}, ok: {ok}\""
            ),
            vec![]
        );
    }

    #[test]
    fn adding_text_to_a_number_follows_the_readme() {
        let found = problem("price = 100\ntotal = price + \"5\"");
        assert_eq!((found.line, found.column, found.length), (2, 17, 3));
        assert_eq!(
            found.message,
            "You're adding Number (price) to Text (\"5\").\nQuill won't guess which one you meant."
        );
        assert_eq!(found.suggestion.as_deref(), Some("total = price + 5"));
    }

    #[test]
    fn adding_two_texts_suggests_joining_them() {
        let found = problem("first = \"Amina\"\nsay \"Hi \" + first");
        assert!(found
            .message
            .contains("You're adding Text (\"Hi \") to Text (first)"));
        assert_eq!(found.suggestion.as_deref(), Some("say \"Hi {first}\""));
    }

    #[test]
    fn other_calculations_need_numbers() {
        let found = problem("name = \"Amina\"\nsay name * 2");
        assert_eq!(found.column, 5);
        assert_eq!(
            found.message,
            "You're multiplying Text (name) by Number (2).\nCalculations only work on numbers."
        );
        let found = problem("say 10 - true");
        assert!(found
            .message
            .contains("subtracting true/false (true) from Number (10)"));
    }

    #[test]
    fn one_mistake_gives_one_error() {
        // `bad` is unknown, so the + and the comparison aren't reported too.
        let found = problems("x = bad + 1 > 2");
        assert_eq!(found.len(), 1);
        // A failed calculation isn't reported again where it is used.
        let found = problems("x = \"a\" * 2\nsay x + 1");
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn dividing_by_zero_is_caught_before_running() {
        let found = problem("say 10 / 0");
        assert_eq!(found.column, 10);
        assert!(found.message.contains("divides by zero"));
        assert!(problem("say 10 % (0.0)").message.contains("remainder"));
    }

    #[test]
    fn numbers_with_too_many_digits() {
        let found = problem(&format!("x = {}", "9".repeat(40)));
        assert!(found
            .message
            .contains("more digits than a Quill number can hold"));
    }

    #[test]
    fn math_is_a_module() {
        assert!(
            problems("bring math\nsay sqrt(16) + sin(radians(30))\nsay atan2(1, 1)\n").is_empty()
        );
        assert!(
            problems("var tan = 3\nfn sqrt(n: number) -> number\n  return n\nsay sqrt(tan)\n")
                .is_empty()
        );
        assert!(problem("say sqrt(16)\n")
            .message
            .starts_with("sqrt is part of Quill's math module"));
        assert!(problem("bring math\nsay sqrt(\"4\")\n")
            .message
            .starts_with("sqrt needs a number"));
    }

    #[test]
    fn dates_and_times_explain_their_mistakes() {
        assert!(problems("say today + 3 days\nsay now - 90 minutes\nsay now.hour\nsay days between today and date \"2026-12-25\"\nsay today < date \"2027-01-01\"\n").is_empty());
        let starts = |source: &str, start: &str| {
            let found = problem(source);
            assert!(found.message.starts_with(start), "{}", found.message);
        };
        starts(
            "say today in \"Asia/Dubay\"\n",
            "\"Asia/Dubay\" isn't a time zone Quill knows. Did you mean \"Asia/Dubai\"?",
        );
        starts("say date \"2026-13-01\"\n", "\"2026-13-01\" isn't a date");
        starts(
            "say today + 2 hours\n",
            "today is a date, which has no time of day",
        );
        starts(
            "say today - date \"2026-01-01\"\n",
            "Quill doesn't subtract dates",
        );
        starts(
            "say today.hour\n",
            "today is a date, which has no time of day, so it has no hour.",
        );
        starts(
            "say now.weekdy\n",
            "now is a time, which has no field called weekdy.",
        );
        starts(
            "say 1.5 hours\n",
            "A duration counts whole hours, but this is 1.5.",
        );
        starts(
            "say today > now\n",
            "> compares a date (today) to a time (now).",
        );
        starts(
            "say date \"2026-12-04\" in \"UTC\"\n",
            "date \"2026-12-04\" is a date, and a date has no time zone",
        );
        starts("say time \"2026-12-04\"\n", "\"2026-12-04\" isn't a time");
        starts(
            "say hours between today and today\n",
            "Dates have no time of day",
        );
        starts("say \"x\" days\n", "days counts a number of days");
        assert_eq!(
            problem("say now.weekdy\n").suggestion.as_deref(),
            Some("now.weekday")
        );
    }

    #[test]
    fn comparisons_need_matching_kinds() {
        let found = problem("say 5 == \"5\"");
        assert!(found
            .message
            .contains("compares Number (5) to Text (\"5\")"));
        assert_eq!(found.suggestion.as_deref(), Some("say 5 == 5"));

        let found = problem("name = \"Amina\"\nsay name > 3");
        assert_eq!(found.column, 5);
        assert!(found
            .message
            .contains("> compares numbers, but name is Text"));
    }

    #[test]
    fn checks_need_matching_kinds() {
        let found = problem("total = 3\ncheck total == \"3\"");
        assert_eq!((found.line, found.column), (2, 1));
        assert_eq!(found.suggestion.as_deref(), Some("check total == 3"));
        assert_eq!(
            problems("check 1 + 2 == 3\ncheck 2 < 3\ncheck \"a\" != \"b\""),
            vec![]
        );
    }

    #[test]
    fn conditions_must_be_true_or_false() {
        let found = problem("count = 3\nwhen\n  count -> say 1");
        assert_eq!((found.line, found.column), (3, 3));
        assert!(found.message.contains("count is a Number"));
        assert!(found.message.contains("like count > 0"));

        let found = problem("say 1 and true");
        assert!(found.message.contains("and joins conditions"));
        let found = problem("say not \"x\"");
        assert!(found.message.contains("not turns true into false"));
        let found = problem("say -\"x\"");
        assert!(found.message.contains("Only numbers can be negative"));
    }

    #[test]
    fn names_inside_text_are_checked() {
        let found = problem("name = \"Amina\"\nsay \"Hi {nme}!\"");
        assert_eq!((found.line, found.column), (2, 10));
        assert_eq!(found.suggestion.as_deref(), Some("say \"Hi {name}!\""));
    }

    #[test]
    fn typo_inside_a_calculation_rewrites_the_line() {
        let found = problem("price = 2\ntotal = prise * 3 + 1");
        assert_eq!(found.suggestion.as_deref(), Some("total = price * 3 + 1"));
    }

    #[test]
    fn var_values_can_be_set() {
        assert_eq!(
            problems("var visits = 0\nset visits = visits + 1\nsay visits"),
            vec![]
        );
    }

    #[test]
    fn set_needs_a_var_value_like_the_readme_says() {
        let found = problem("name = \"Amina\"\nset name = \"Omar\"");
        assert_eq!((found.line, found.column), (2, 5));
        assert!(found
            .message
            .contains("name can't change, because it isn't marked var"));
        assert!(found.message.contains("var name = \"Amina\""));
    }

    #[test]
    fn set_on_a_misspelled_name_suggests_the_var() {
        let found = problem("var visits = 0\nset vistis = 2");
        assert!(found.message.contains("There's no value called vistis"));
        assert_eq!(found.suggestion.as_deref(), Some("set visits = 2"));
    }

    #[test]
    fn set_on_an_unknown_name_suggests_var() {
        let found = problem("set total = 5");
        assert_eq!(found.suggestion.as_deref(), Some("var total = 5"));
    }

    #[test]
    fn set_before_the_var_is_created() {
        let found = problem("set count = 1\nvar count = 0");
        assert!(found.message.contains("isn't created until line 2"));
    }

    #[test]
    fn set_keeps_the_kind() {
        let found = problem("var total = 0\nset total = \"10\"");
        assert_eq!((found.line, found.column), (2, 13));
        assert!(found
            .message
            .contains("total holds a Number, so it can't be set to Text"));
        assert_eq!(found.suggestion.as_deref(), Some("set total = 10"));
    }

    #[test]
    fn creating_a_var_again_suggests_set() {
        let found = problem("var count = 0\ncount = 5");
        assert!(found.message.contains("To change it, use set"));
        assert_eq!(found.suggestion.as_deref(), Some("set count = 5"));
    }

    #[test]
    fn when_cases_are_checked() {
        let found =
            problem("var label = \"\"\nn = 5\nwhen\n  n > 3 -> set label = big\n  else -> say n");
        assert!(found.message.contains("There's no value called big"));
        assert_eq!(
            problems("n = 5\nwhen\n  n % 2 == 0 -> say \"even\"\n  else -> say \"odd\""),
            vec![]
        );
    }

    #[test]
    fn typo_in_a_when_condition_rewrites_the_case() {
        let found = problem("count = 1\nwhen\n  cout > 0 -> say 1");
        assert_eq!(found.suggestion.as_deref(), Some("count > 0 -> say 1"));
    }

    #[test]
    fn values_before_a_line_have_kinds() {
        let program = parse(&lex("a = 1\nvar b = \"x\"\nc = a > 0\nsay a").unwrap()).unwrap();
        let known = values_before(&program, 4);
        let summary: Vec<(String, Kind, bool)> = known
            .iter()
            .map(|k| (k.name.clone(), k.kind.clone(), k.mutable))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("a".to_string(), Kind::Number, false),
                ("b".to_string(), Kind::Text, true),
                ("c".to_string(), Kind::Bool, false),
            ]
        );
    }

    #[test]
    fn a_for_loop_gives_its_name_only_to_the_body() {
        assert_eq!(problems("for i in 1..3\n  say i\nsay \"done\""), vec![]);
        let found = problem("for i in 1..3\n  say i\nsay i");
        assert!(found.message.contains("There's no value called i"));
        let found = problem("for i in 1..\"3\"\n  say i");
        assert!(found
            .message
            .contains("The end of a for loop has to be a number"));
        let found = problem("var total = 0\nfor i in 1..3\n  set i = i + 1");
        assert!(found.message.contains("changes on its own"));
    }

    #[test]
    fn a_for_loop_can_reuse_an_outer_name() {
        assert_eq!(problems("i = 10\nfor i in i..12\n  say i\nsay i"), vec![]);
    }

    #[test]
    fn a_list_holds_one_kind_and_a_record_names_its_fields() {
        assert_eq!(
            problems("hobbies = list \"coding\", \"reading\"\nsay hobbies at 1"),
            vec![]
        );
        let found = problem("hobbies = list \"coding\", 2");
        assert!(found.message.contains("same kind"));
        let found = problem("hobbies = list \"coding\"\nsay hobbies.city");
        assert!(found.message.contains("has no fields"));
        let found = problem("address = record city = \"Anytown\"\nsay address.street");
        assert!(found.message.contains("no field called street"));
        let found = problem("hobbies = list \"coding\", \"reading\"\nsay hobbies at 0");
        assert!(found.message.contains("count from 1"));
        assert_eq!(
            problems("var hobbies = list of text\nset hobbies = list \"coding\""),
            vec![]
        );
        let found =
            problem("address = record city = \"Anytown\"\nset address.city = \"Springfield\"");
        assert!(found.message.contains("isn't marked var"));
        assert_eq!(
            problems("var address = record city = \"Anytown\"\nset address.city = \"Springfield\""),
            vec![]
        );
        let found = problem("for hobby in 1\n  say hobby");
        assert!(found.message.contains("for i in 1..3"));
    }

    #[test]
    fn a_function_gives_back_the_kind_it_names() {
        assert_eq!(
            problems("fn double(n: number) -> number\n  return n * 2\nsay double(4)"),
            vec![]
        );
        let found = problem("fn double(n: number) -> number\n  return n * 2\nsay double(\"4\")");
        assert!(found.message.contains("needs a number"));
        let found = problem("fn double(n: number) -> number\n  say n");
        assert!(found.message.contains("has to give back"));
    }

    #[test]
    fn sum_and_get_need_a_real_field() {
        let roster = "\
roster = list record name = \"Nchang Sisters\", fee = 80000 USD
";
        assert_eq!(problems(&format!("{roster}say sum fee of roster")), vec![]);
        assert_eq!(problems(&format!("{roster}say get fee of roster")), vec![]);
        let found = problem(&format!("{roster}say sum name of roster"));
        assert!(found.message.contains("sum adds amounts"));
        assert_eq!(
            problems(&format!("{roster}say get name, fee of roster")),
            vec![]
        );
        let found = problem(&format!("{roster}say get name, name of roster"));
        assert!(found.message.contains("already in this get"));
        let found = problem("say sum fee of 1");
        assert!(found.message.contains("record or a list of records"));
        assert_eq!(
            problems("school = record fees = 10000\nsay sum fees of school"),
            vec![]
        );
        let found = problem(
            "\
up = record place = \"Up Station\", acts = list \"Bamenda Brass\"
roster = record bookings = list up
say get bookings with guest in roster
",
        );
        assert!(found.message.contains("no field called guest"));
    }

    #[test]
    fn count_average_and_sorted_by_are_checked_before_running() {
        let roster = "\
roster = list record name = \"Nchang Sisters\", fee = 80000 USD, open = true
";
        for line in [
            "say count of roster",
            "say count of roster where open",
            "say average fee of roster",
            "say get name of roster sorted by fee",
            "say get name of roster sorted by highest name",
            "say get name of roster where open sorted by lowest fee",
        ] {
            assert_eq!(problems(&format!("{roster}{line}")), vec![], "{line}");
        }
        let found = problem(&format!("{roster}say count of roster at 1"));
        assert!(found
            .message
            .contains("count of counts the items in a list"));
        let found = problem(&format!("{roster}say average name of roster"));
        assert!(found.message.contains("average works out a typical amount"));
        let found = problem(&format!("{roster}say roster sorted by open"));
        assert!(found.message.contains("is true/false"));
        let found = problem(&format!("{roster}say roster sorted by feee"));
        assert!(found.message.contains("no field called feee"));
        for (line, says, fixed) in [
            (
                "xs sorted by price",
                "no price to sort by",
                Some("xs sorted"),
            ),
            (
                "xs sorted by highest price",
                "no price to sort by",
                Some("xs sorted by highest"),
            ),
            ("5 sorted", "5 is Number", None),
            ("flags sorted", "flags holds true/false", None),
            (
                "roster sorted",
                "holds records",
                Some("roster sorted by name"),
            ),
            (
                "roster sorted by highest",
                "holds records",
                Some("roster sorted by highest name"),
            ),
        ] {
            let found = problem(&format!(
                "{roster}xs = list 3, 1\nflags = list true, false\nsay {line}"
            ));
            assert!(found.message.contains(says), "{line}: {}", found.message);
            assert_eq!(found.suggestion.as_deref(), fixed, "{line}");
        }
        // A field may be called highest, and then sorted by highest reads it.
        let named = "a = record highest = 3\nxs = list a\nsay get highest of xs sorted by highest";
        assert_eq!(problems(named), vec![]);
    }

    #[test]
    fn text_tools_are_checked_before_running() {
        for line in [
            "say trim \" a \"",
            "say length of \"abc\"",
            "say uppercase \"a\" contains \"A\"",
            "say split \"a,b\" by \",\"",
            "say join list \"a\", \"b\" with \", \"",
            "say join list 1, 2 with \"+\"",
            "say list \"a\" contains \"a\"",
            "say replace \"a\" with \"b\" in \"abc\"",
            "say \"abc\" starts with \"a\" and \"abc\" ends with \"c\"",
        ] {
            assert_eq!(problems(line), vec![], "{line}");
        }
        let found = problem("hobbies = list \"a\"\nsay length of hobbies");
        assert_eq!(found.suggestion.as_deref(), Some("count of hobbies"));
        let found = problem("say uppercase 5");
        assert!(found
            .message
            .contains("uppercase works on text, but 5 is a Number"));
        let found = problem("say split \"a,b\" into 2");
        assert!(found.message.contains("text is split by what sits between"));
        let found = problem("say split \"a,b\" by \"\"");
        assert!(found.message.contains("\"\" is empty"));
        let found = problem("say list \"a\" contains 5");
        assert!(found.message.contains("same kind as the list's items"));
        let found = problem("say replace \"\" with \"b\" in \"abc\"");
        assert!(found.message.contains("\"\" is empty"));
        let found = problem("a = record x = 1\nsay join list a with \", \"");
        assert!(found
            .message
            .contains("join puts the items of a list into one text"));
    }

    #[test]
    fn a_text_tool_with_a_space_before_its_bracket_is_the_tool() {
        assert_eq!(
            problems("parts = list \" a \"\nsay trim (parts at 1)"),
            vec![]
        );
        let found = problem("parts = list \" a \"\nsay trim(parts at 1)");
        assert!(found
            .message
            .contains("the text tool trim takes no brackets"));
        assert_eq!(
            problems("fn trim(t: text) -> text\n  return t\nsay trim(\" a \")"),
            vec![]
        );
    }

    #[test]
    fn text_tool_words_stay_free_as_names() {
        assert_eq!(
            problems(
                "\
var trim = 1
var length = 2
contains = 3
fn join(a: text, b: text) -> text
  return \"{a}{b}\"
say join(\"a\", \"b\")
say trim + length + contains
"
            ),
            vec![]
        );
    }

    #[test]
    fn count_and_average_stay_free_as_names() {
        assert_eq!(
            problems(
                "\
var count = 0
set count = count + 1
fn average(total: number, many: number) -> number
  return total / many
say average(240, 3)
say count
"
            ),
            vec![]
        );
    }

    #[test]
    fn contracts_read_the_parameters_and_result() {
        assert_eq!(
            problems(
                "fn withdraw(balance: USD, amount: USD) -> USD\n  require amount > 0 USD and amount <= balance\n  ensure result >= 0 USD\n  return balance - amount\n"
            ),
            vec![]
        );
    }

    #[test]
    fn a_contract_must_be_true_or_false() {
        let found = problem("fn f(n: number) -> number\n  require n\n  return n\n");
        assert!(found
            .message
            .starts_with("require needs a condition that is true or false"));
    }

    #[test]
    fn ensure_needs_a_value_given_back() {
        let found = problem("fn greet(name: text)\n  ensure name != \"\"\n  say name\n");
        assert!(found.message.contains("but greet gives nothing back"));
    }

    #[test]
    fn require_cant_read_result() {
        let found = problem("fn f(n: number) -> number\n  require result > 0\n  return n\n");
        assert!(found
            .message
            .contains("Check result with ensure instead of require."));
    }

    #[test]
    fn a_parameter_called_result_clashes_with_ensure() {
        let found = problem("fn f(result: number) -> number\n  ensure result > 0\n  return 1\n");
        assert!(found.message.contains("a parameter can't be called result"));
    }

    #[test]
    fn result_only_exists_inside_ensure() {
        let found = problem("fn f(n: number) -> number\n  ensure result > 0\n  return result\n");
        assert!(
            found.message.contains("no value called result"),
            "{}",
            found.message
        );
    }

    #[test]
    fn a_contract_checks_its_kinds() {
        let found = problem("fn f(amount: USD) -> USD\n  require amount > 0\n  return amount\n");
        assert_eq!(found.line, 2);
    }

    #[test]
    fn a_range_fits_its_parameter() {
        assert!(problems(
            "fn f(a: USD where 0 USD..10 USD, n: number where -3..3) -> USD\n  return a\n"
        )
        .is_empty());
        let text = problem("fn f(name: text where 1..5) -> text\n  return name\n");
        assert!(text.message.contains("but name is text"));
        let kinds = problem("fn f(a: USD where 0..10 USD) -> USD\n  return a\n");
        assert!(kinds.message.contains("but 0 is a number"));
        assert_eq!(kinds.suggestion.as_deref(), Some("0 USD"));
        let backwards = problem("fn f(n: number where 500..1) -> number\n  return n\n");
        assert!(backwards.message.contains("starts above where it ends"));
        assert_eq!(backwards.suggestion.as_deref(), Some("where 1..500"));
    }

    #[test]
    fn a_written_value_outside_the_range_is_caught_before_running() {
        let source = "fn book(guests: number where 1..500) -> text\n  return \"ok\"\nsay book(500)\nsay book(600)\n";
        let found = problem(source);
        assert_eq!(found.line, 4);
        assert_eq!(
            found.message,
            "book takes guests from 1 through 500, but this call gives 600.\n\
             Line 1 says guests where 1..500. Give book a value in that range."
        );
        let below = problem("fn t(c: number where -40..60) -> number\n  return c\nsay t(-41)\n");
        assert!(below.message.contains("but this call gives -41"));
    }

    #[test]
    fn where_on_a_plain_list_explains_it() {
        let before = "xs = list 3, 1\nperson = record age = 30\npeople = list person\n";
        for (line, says, fixed) in [
            ("xs where xs > 2", "the whole list", Some("xs where it > 2")),
            ("xs where price > 2", "called it", Some("xs where it > 2")),
            ("xs where it", "Compare it to something, like it > 0", None),
            ("5 where it > 2", "5 is Number", None),
            ("people where it.age > 2", "without it", None),
        ] {
            let found = problem(&format!("{before}say {line}\n"));
            assert!(found.message.contains(says), "{line}: {}", found.message);
            assert_eq!(found.suggestion.as_deref(), fixed, "{line}");
        }
        let text = problem("xs = list 3, 1\nsay xs where it > \"2\"\n");
        assert!(text.message.contains("is Text"), "{}", text.message);
    }

    #[test]
    fn where_reads_the_fields_of_records() {
        let roster = "a = record name = \"Amina\", score = 80, fee = 500 USD, paid = true\no = record name = \"Omar\", score = 64, fee = 300 USD, paid = false\nj = record name = \"John\", score = 45, fee = 200 USD, paid = false\nstudents = list a, o, j\n";
        assert!(problems(&format!(
            "{roster}say students where score >= 50 and paid\n"
        ))
        .is_empty());
        let numbers = problem("n = list 1, 2\nsay n where n > 1\n");
        assert!(numbers
            .message
            .contains("each item of the list is called it"));
        let typo = problem(&format!("{roster}say students where scor > 1\n"));
        assert!(typo.message.contains("have no field called scor"));
        assert!(typo
            .message
            .contains("Their fields are name, score, fee, paid."));
        assert_eq!(typo.suggestion.as_deref(), Some("score"));
        let not_a_condition = problem(&format!("{roster}say students where score\n"));
        assert!(not_a_condition
            .message
            .starts_with("where needs a condition that is true or false"));
        let outer = problems(&format!(
            "{roster}mark = 60\nsay students where score >= mark\n"
        ));
        assert!(outer.is_empty());
    }

    #[test]
    fn a_typed_record_has_every_field_of_its_kind() {
        let types =
            "type Booking\n  venue: text\n  guests: number where 1..500\n  note: maybe text\n";
        assert!(problems(&format!("{types}fn f(b: Booking) -> text\n  return b.venue\nb = Booking venue = \"Hall\", guests = 9, note = missing\nsay f(b)\n")).is_empty());
        let extra = problem(&format!(
            "{types}b = Booking venue = \"x\", guests = 1, note = missing, vneue = 1\n"
        ));
        assert!(extra
            .message
            .starts_with("A Booking has no field called vneue."));
        let short = problem(&format!("{types}b = Booking venue = \"x\"\n"));
        assert!(short
            .message
            .starts_with("This Booking is missing the fields guests, note."));
        let wrong = problem(&format!(
            "{types}b = Booking venue = 5, guests = 1, note = missing\n"
        ));
        assert!(wrong
            .message
            .starts_with("A Booking's venue is text, but 5 is a Number."));
        let range = problem(&format!(
            "{types}b = Booking venue = \"x\", guests = 900, note = missing\n"
        ));
        assert!(range
            .message
            .starts_with("A Booking takes guests from 1 through 500, but this one gives 900."));
    }

    #[test]
    fn written_values_for_whole_numbers_are_checked() {
        let guest = "type Guest\n  tickets: whole number where 1..10\n";
        assert!(problems(&format!("{guest}g = Guest tickets = 2.0\n")).is_empty());
        let field = problem(&format!("{guest}g = Guest tickets = 1.5\n"));
        assert_eq!((field.line, field.column), (3, 21));
        assert_eq!(
            field.message,
            "A Guest takes tickets as a whole number, but 1.5 isn't whole.\n\
             Line 2 says tickets: whole number. Write a number with nothing after the point."
        );
        let argument = problem("fn f(n: whole number)\n  say n\nf(-1.5)\n");
        assert!(argument
            .message
            .starts_with("f takes n as a whole number, but -1.5 isn't whole."));
        let result = problem("fn f() -> whole number\n  return 1.5\n");
        assert!(result
            .message
            .starts_with("f gives back a whole number, but 1.5 isn't whole."));
        let range = problem("fn f(n: whole number where 0.5..3)\n  say n\n");
        assert!(range.message.contains("but 0.5 isn't whole."));
        let text = problem("fn f(n: whole number)\n  say n\nf(\"1\")\n");
        assert!(text.message.starts_with("f needs a number for n"));
    }

    const HALF: &str = "fn half(n: number) -> number\n  fails Odd, TooBig\n  when\n    n > 100 -> fail TooBig \"{n} is over 100\"\n    n % 2 == 1 -> fail Odd\n  return n / 2\n";

    #[test]
    fn a_call_inside_a_handled_call_handles_its_own_failures() {
        let inside = problem(&format!(
            "{HALF}x = half(half(3))\n  on Odd -> 0\n  on TooBig -> 1\nsay x\n"
        ));
        assert_eq!((inside.line, inside.column), (7, 10));
        assert!(inside
            .message
            .starts_with("half can fail with Odd or TooBig."));
        let work = "fn show(n: number)\n  fails Odd\n  say n\n";
        let statement = problem(&format!("{HALF}{work}show(half(3))\n  on Odd -> say 1\n"));
        assert!(statement.message.starts_with("half can fail"));
        let tested = problem(&format!("{HALF}check half(half(3)) fails Odd\n"));
        assert!(tested.message.starts_with("half can fail"));
    }

    #[test]
    fn a_check_names_a_failure_the_call_has() {
        assert!(problems(&format!(
            "{HALF}check half(3) fails Odd\ncheck half(300) fails TooBig \"300 is over 100\"\ncheck (half(3)) fails Odd\n"
        ))
        .is_empty());

        let other = problem(&format!("{HALF}check half(3) fails Od\n"));
        assert_eq!((other.line, other.column), (7, 21));
        assert_eq!(
            other.message,
            "half(3) doesn't fail with Od.\nIt fails with Odd or TooBig."
        );
        assert_eq!(other.suggestion.as_deref(), Some("check half(3) fails Odd"));
        let never = problem("fn f() -> number\n  return 1\ncheck f() fails Odd\n");
        assert!(never
            .message
            .starts_with("f never fails, so this check can't pass."));
        let reason = problem(&format!("{HALF}check half(3) fails Odd 5\n"));
        assert!(reason
            .message
            .starts_with("A failure's reason is text, but 5"));
        let argument = problem(&format!("{HALF}check half(\"a\") fails Odd\n"));
        assert!(argument.message.starts_with("half needs a number for n"));
        let missing = problem(&format!("{HALF}check hlf(3) fails Odd\n"));
        assert!(missing
            .message
            .starts_with("There's no function called hlf."));
        let early = problem("--- example: f(3) fails Odd\nsay 1\nfn f(n: number) -> number\n  fails Odd\n  fail Odd\n");
        assert!(early.message.contains("An example runs after the fn"));
    }

    #[test]
    fn a_name_created_in_a_loop_lives_for_one_pass() {
        assert!(problems(
            "var total = 0\nfor i in 1..3\n  twice = i * 2\n  var left = twice\n  set left = left - 1\n  set total = total + left\nfor i in 1..2\n  twice = \"{i}\"\n  say twice\nsay total\n"
        )
        .is_empty());

        let after = problem("for i in 1..3\n  twice = i * 2\nsay twice\n");
        assert_eq!((after.line, after.column), (3, 5));
        assert_eq!(
            after.message,
            "twice was created on line 2 inside a for loop, so it only exists there.\n\
             It is created again on every pass. To use it after the for, create it before the \
             for with var twice = ..., then change it inside with set."
        );

        let again = problem("var total = 0\nfor i in 1..3\n  total = total + i\nsay total\n");
        assert_eq!(again.suggestion.as_deref(), Some("set total = total + i"));
        let counter = problem("for i in 1..3\n  i = 5\n");
        assert!(counter.message.starts_with("i already exists."));
        let fixed = problem("for i in 1..3\n  twice = i\n  set twice = 5\n");
        assert!(fixed.message.contains("twice"));
    }

    #[test]
    fn a_whole_number_is_a_number_everywhere() {
        assert!(problems(
            "fn double(n: whole number) -> number\n  return n * 1.5\nwhole = 3\nsay double(whole) + 0.5\n"
        )
        .is_empty());
    }

    #[test]
    fn type_names_are_checked() {
        let unknown =
            problem("type Booking\n  venue: text\nfn f(b: Bookng) -> number\n  return 1\n");
        assert_eq!(unknown.suggestion.as_deref(), Some("Booking"));
        let unknown_record = problem("b = Bookng venue = \"x\"\n");
        assert!(unknown_record
            .message
            .starts_with("There's no type called Bookng."));
        let itself = problem("type Node\n  next: maybe Node\n");
        assert!(itself
            .message
            .starts_with("A Node can't hold a Node inside it"));
        let later =
            problems("fn f(b: Booking) -> text\n  return b.venue\ntype Booking\n  venue: text\n");
        assert!(later.is_empty());
    }

    #[test]
    fn money_words_check_their_kinds() {
        assert!(problems("say round 1.5 USD to cents\nsay split 9 USD into 2\nsay 5% of 3\nsay convert 1 USD to EUR at 0.9\n").is_empty());
        let cents = problem("say round 2.5 to cents\n");
        assert_eq!(cents.suggestion.as_deref(), Some("round 2.5 to 2 places"));
        assert!(problem("say split 50 into 2\n")
            .message
            .starts_with("split shares out money"));
        assert!(problem("say split 10 USD into 0\n")
            .message
            .contains("at least 1"));
        assert!(problem("say convert 1 USD to USD at 1\n")
            .message
            .contains("already in USD"));
        assert!(problem("say convert 1 USD to EUR at -1\n")
            .message
            .starts_with("A rate is more than zero"));
        assert!(problem("say 20% of \"x\"\n")
            .message
            .starts_with("% of takes part"));
        assert!(problem("say round 2 to 2.5 places\n")
            .message
            .contains("whole number of places"));
    }

    #[test]
    fn a_named_file_needs_a_permit_before_running() {
        let ok = problems("permit read \"config\"\nx = read_file(\"config/rates.txt\")\n  on FileMissing -> \"none\"\nsay x\n");
        assert!(ok.is_empty(), "{ok:#?}");
        let missing =
            problem("x = read_file(\"secrets/key.txt\")\n  on FileMissing -> \"none\"\nsay x\n");
        assert!(missing
            .message
            .starts_with("read_file can't read secrets/key.txt"));
        assert_eq!(
            missing.suggestion.as_deref(),
            Some("permit read \"secrets\"")
        );
        let unhandled = problem("permit read \"config\"\nsay read_file(\"config/x.txt\")\n");
        assert!(unhandled
            .message
            .starts_with("read_file can fail with FileMissing."));
        // A module's functions exist only where it is brought, so the names stay free.
        assert!(problems("var change = 3\nquery = \"hi\"\nfn fetch(x: number) -> number\n  return x\nsay fetch(change)\nsay query\n").is_empty());
        assert!(problem("x = query(\"a.db\", \"select 1\")\n")
            .message
            .starts_with("query is part of Quill's db module"));
        assert!(problem("bring db\nvar change = 3\n")
            .message
            .starts_with("change is one of Quill's own functions, so a value"));
        assert!(problem("bring db\npermit read \".\"\nx = query(\"a.db\", \"select 1\", 5)\n  on DatabaseFailed -> \"\"\n")
            .message
            .starts_with("query's values are a record"));
        assert!(problem(
            "bring db\nx = query(\"a.db\", \"select 1\")\n  on DatabaseFailed -> \"\"\n"
        )
        .message
        .starts_with("query can't read a.db"));
        let own = problem("fn env(n: text) -> text\n  return n\n");
        assert!(own
            .message
            .starts_with("env is one of Quill's own functions"));
        let host = problem("permit net \"https://api.stripe.com/v1\"\n");
        assert_eq!(
            host.suggestion.as_deref(),
            Some("permit net \"api.stripe.com\"")
        );
        let setting = problem("permit env \"MY KEY\"\n");
        assert!(setting.message.starts_with("permit env names one setting"));
    }

    #[test]
    fn reading_json_must_handle_invalid() {
        let types = "type B\n  a: text\n";
        let ok = problems(&format!(
            "{types}x = \"[]\" as B\n  on Invalid -> B a = \"none\"\nsay x.a\n"
        ));
        assert!(ok.is_empty(), "{ok:#?}");
        let unhandled = problem(&format!("{types}say \"[]\" as B\n"));
        assert!(unhandled
            .message
            .starts_with("Reading text as B fails with Invalid"));
        let kind = problem(&format!(
            "{types}x = 5 as B\n  on Invalid -> B a = \"none\"\nsay x.a\n"
        ));
        assert!(kind
            .message
            .contains("as B needs text for the JSON, but 5 is a Number."));
    }

    #[test]
    fn web_requests_need_the_module_and_a_permit() {
        let ok = problems("bring http\npermit net \"api.example.com\"\na = fetch(\"https://api.example.com/x\")\n  on NetworkDown -> say \"off\"\nsay a.status + 1\n");
        assert!(ok.is_empty(), "{ok:#?}");
        let module = problem("permit net \"api.example.com\"\na = fetch(\"https://api.example.com/x\")\n  on NetworkDown -> say \"off\"\n");
        assert_eq!(module.suggestion.as_deref(), Some("bring http"));
        let host = problem("bring http\na = fetch(\"https://api.example.com/x\")\n  on NetworkDown -> say \"off\"\n");
        assert_eq!(
            host.suggestion.as_deref(),
            Some("permit net \"api.example.com\"")
        );
        let address = problem("bring http\npermit net \"x\"\na = fetch(\"api.example.com\")\n  on NetworkDown -> say \"off\"\n");
        assert!(address
            .message
            .starts_with("api.example.com isn't a web address."));
    }

    #[test]
    fn asking_a_model_needs_the_module_a_key_and_handlers() {
        let ready =
            "bring ai\npermit env \"ANTHROPIC_API_KEY\"\npermit net \"api.anthropic.com\"\n";
        let ok = problems(&format!("{ready}type R\n  stars: number where 1..5\nr = ask \"Rate it\" as R\n  on ModelFailed -> R stars = 1\n  on Invalid -> R stars = 1\nsay r.stars\n"));
        assert!(ok.is_empty(), "{ok:#?}");
        let module = problem(
            "permit env \"ANTHROPIC_API_KEY\"\na = ask \"Hi\"\n  on ModelFailed -> \"no\"\nsay a\n",
        );
        assert_eq!(module.suggestion.as_deref(), Some("bring ai"));
        let key = problem("bring ai\na = ask \"Hi\"\n  on ModelFailed -> \"no\"\nsay a\n");
        assert_eq!(
            key.suggestion.as_deref(),
            Some("permit env \"ANTHROPIC_API_KEY\"")
        );
        let host = problem("bring ai\npermit env \"ANTHROPIC_API_KEY\"\na = ask \"Hi\"\n  on ModelFailed -> \"no\"\nsay a\n");
        assert_eq!(
            host.suggestion.as_deref(),
            Some("permit net \"api.anthropic.com\"")
        );
        let unhandled = problem(&format!("{ready}say ask \"Hi\"\n"));
        assert!(unhandled
            .message
            .starts_with("Asking a model can fail with ModelFailed"));
    }

    #[test]
    fn routes_need_the_module_and_respond_on_every_path() {
        let ok = problems("bring web\nroute GET \"/hi/{name}\"\n  respond 200, \"Hi {name} from {request.path}\"\n");
        assert!(ok.is_empty(), "{ok:#?}");
        let headers = problems(
            "bring web\nallow origin \"https://kopsala.app\"\n\
             route GET \"/me\"\n  respond 200, request.headers.authorization, list \"X-Token: a\"\n",
        );
        assert!(headers.is_empty(), "{headers:#?}");
        let module = problem("route GET \"/hi\"\n  respond 200, \"Hi\"\n");
        assert_eq!(module.suggestion.as_deref(), Some("bring web"));
        let silent = problem("bring web\nroute GET \"/hi\"\n  say \"hi\"\n");
        assert!(silent
            .message
            .starts_with("GET /hi has to respond on every path."));
        let status = problem("bring web\nroute GET \"/hi\"\n  respond 700, \"Hi\"\n");
        assert!(status
            .message
            .starts_with("respond needs a status from 100 through 599"));
        let taken = problem("bring web\ntype Request\n  a: text\n");
        assert!(taken
            .message
            .starts_with("Request is a type Quill's web module gives"));
        let origin = problem("allow origin \"https://kopsala.app\"\n");
        assert_eq!(origin.suggestion.as_deref(), Some("bring web"));
        let site = problem("bring web\nallow origin \"kopsala.app\"\n");
        assert!(site
            .message
            .starts_with("kopsala.app isn't a site address."));
    }

    const CHARGE: &str = "fn charge(amount: USD) -> text
  fails Declined, NetworkDown
  when
    amount <= 0 USD -> fail Declined
    amount > 1000 USD -> fail NetworkDown
  return \"paid\"
";

    #[test]
    fn a_value_after_on_matches_the_call() {
        assert_eq!(
            problems(&format!(
                "{CHARGE}r = charge(1 USD)\n  on Declined -> \"declined\"\n  on NetworkDown -> say \"later\"\n"
            )),
            vec![]
        );
        let found = problem(&format!(
            "{CHARGE}r = charge(1 USD)\n  on Declined -> 0\n  on NetworkDown -> \"later\"\n"
        ));
        assert!(found
            .message
            .starts_with("charge gives back Text, but 0 is a Number."));
    }

    #[test]
    fn a_call_that_gives_nothing_back_cant_take_a_value() {
        let found = problem(
            "fn greet(n: text)\n  fails Oops\n  fail Oops\ngreet(\"a\")\n  on Oops -> \"x\"\n",
        );
        assert!(found.message.contains("greet gives nothing back"));
    }

    #[test]
    fn an_on_with_a_value_needs_no_return_in_a_function() {
        assert_eq!(
            problems(&format!(
                "{CHARGE}fn safe(amount: USD) -> text\n  r = charge(amount)\n    on Declined -> \"no\"\n    on NetworkDown -> \"later\"\n  return r\n"
            )),
            vec![]
        );
    }

    #[test]
    fn every_case_of_a_when_value_gives_the_same_kind() {
        let found = problem("x = when\n  1 > 0 -> \"a\"\n  else -> 2\n");
        assert!(found
            .message
            .contains("\"a\" on line 2 is Text, but 2 is a Number."));
    }

    #[test]
    fn a_when_value_needs_true_or_false_conditions() {
        let found = problem("x = when\n  1 -> \"a\"\n  else -> \"b\"\n");
        assert!(found
            .message
            .contains("needs a condition that is true or false"));
    }

    #[test]
    fn missing_needs_found_in_the_other_cases() {
        let found = problem("x = when\n  1 > 0 -> 1\n  else -> missing\n");
        assert!(found.message.contains("like found 1"));
    }

    #[test]
    fn a_when_value_has_the_kind_of_its_cases() {
        let found = problem("x = when\n  1 > 0 -> \"a\"\n  else -> \"b\"\ny = x + 1\n");
        assert!(found.message.contains("Text"), "{}", found.message);
    }

    #[test]
    fn an_example_far_from_its_function_says_to_move_it() {
        let found = problem(
            "--- example: double(2) == 4\nsay 1\nfn double(n: number) -> number\n  return n * 2\n",
        );
        assert!(found
            .message
            .contains("Move this example directly above fn double"));
    }

    #[test]
    fn postgres_url_needs_net_permit() {
        let found = problem(
            "bring db\nx = query(\"postgres://db.example.com/app\", \"select 1\")\n  on DatabaseFailed -> \"\"\n",
        );
        assert!(
            found.message.contains("can't reach db.example.com"),
            "{}",
            found.message
        );
        assert_eq!(
            found.suggestion.as_deref(),
            Some("permit net \"db.example.com\"")
        );
        assert!(problems(
            "bring db\npermit net \"db.example.com\"\nx = query(\"postgres://db.example.com/app\", \"select 1\")\n  on DatabaseFailed -> \"\"\n"
        )
        .is_empty());
        assert!(problems(
            "bring db\npermit read \"data\"\npermit write \"data\"\nx = query(\"data/shop.db\", \"select 1\")\n  on DatabaseFailed -> \"\"\n"
        )
        .is_empty());
    }

    #[test]
    fn sessions_need_the_module() {
        assert!(problem("token = issue_token()\n")
            .message
            .starts_with("issue_token is part of Quill's sessions module"));
        assert!(problem("key = bearer of \"no\"\n")
            .message
            .starts_with("bearer of is part of Quill's sessions module"));
        assert!(problems("bring sessions\ntoken = issue_token()\n").is_empty());
    }

    #[test]
    fn bearer_needs_the_request() {
        let found = problem("bring sessions\nkey = bearer of \"no\"\n");
        assert!(
            found.message.contains("needs the request a route gets"),
            "{}",
            found.message
        );
        assert!(problems(
            "bring web\nbring sessions\nroute GET \"/me\"\n  when bearer of request\n    found key -> respond 200, key\n    missing -> respond 401, \"no\"\n"
        )
        .is_empty());
    }

    #[test]
    fn values_in_a_case_block_stay_inside_it() {
        assert!(problems("when\n  1 < 2 ->\n    inside = 5\n    say inside\n").is_empty());
        let found = problem("when\n  1 < 2 ->\n    inside = 5\nsay inside\n");
        assert_eq!(found.line, 4);
        assert!(
            found
                .message
                .starts_with("inside was created on line 3 inside the lines under ->"),
            "{}",
            found.message
        );
        assert!(problems(
            "when\n  1 < 2 ->\n    inside = 5\n    say inside\n  else ->\n    inside = 6\n    say inside\n"
        )
        .is_empty());
    }

    #[test]
    fn case_blocks_count_toward_every_path() {
        assert!(problems(
            "fn pick(n: number) -> text\n  when\n    n > 1 ->\n      word = \"big\"\n      return word\n    else -> return \"small\"\n"
        )
        .is_empty());
        let found = problem(
            "fn pick(n: number) -> text\n  when\n    n > 1 ->\n      say n\n    else -> return \"small\"\n",
        );
        assert!(
            found.message.contains("has to give back"),
            "{}",
            found.message
        );
        let found = problems(
            "fn pick(n: number) -> text\n  when\n    n > 1 ->\n      return \"big\"\n      say n\n    else -> return \"small\"\n",
        );
        assert!(found
            .iter()
            .any(|problem| problem.line == 5 && problem.message.contains("can never run")));
    }

    #[test]
    fn transactions_need_their_on_line() {
        let found = problem(
            "bring db\npermit write \"data\"\ntransaction \"data/a.db\"\n  made = change(\"data/a.db\", \"select 1\")\n",
        );
        assert!(
            found
                .message
                .starts_with("A transaction can fail with DatabaseFailed"),
            "{}",
            found.message
        );
        assert!(problems(
            "bring db\npermit write \"data\"\npermit read \"data\"\ntransaction \"data/a.db\"\n  made = change(\"data/a.db\", \"select 1\")\n  say \"made\"\non DatabaseFailed -> say \"x\"\n"
        )
        .is_empty());
    }

    #[test]
    fn a_transaction_cannot_return_early() {
        let found = problems(
            "fn f() -> number\n  transaction \"data/a.db\"\n    return 1\n  on DatabaseFailed -> say \"x\"\n  return 2\n",
        );
        assert!(
            found
                .iter()
                .any(|p| p.message.starts_with("return would leave the transaction")),
            "{found:?}"
        );
    }

    #[test]
    fn a_transaction_names_one_database() {
        let found = problem(
            "bring db\npermit write \"data\"\npermit read \"data\"\ntransaction \"data/a.db\"\n  made = change(\"data/b.db\", \"select 1\")\non DatabaseFailed -> say \"x\"\n",
        );
        assert!(
            found
                .message
                .contains("works on data/b.db, but this transaction is on data/a.db"),
            "{}",
            found.message
        );
    }

    #[test]
    fn a_route_can_handle_a_session_in_a_block() {
        assert!(problems(
            "bring web\nbring sessions\nroute GET \"/me\"\n  when bearer of request\n    found key ->\n      greeting = \"hello {key}\"\n      respond 200, greeting\n    missing ->\n      respond 401, \"Sign in first.\"\n"
        )
        .is_empty());
    }

    #[test]
    fn add_needs_a_list_created_with_var() {
        let found = problem("names = list \"Amina\"\nadd \"Kofi\" to names");
        assert!(found
            .message
            .starts_with("names can't change, because it isn't marked var."));
        let found = problem("add 2 to scores");
        assert!(found
            .message
            .contains("add changes a value that was created with var"));
        assert_eq!(found.suggestion.as_deref(), Some("var scores = list 2"));
        let found = problem("var n = 1\nadd 2 to n");
        assert!(found
            .message
            .starts_with("add puts an item at the end of a list, but n is a Number."));
        assert_eq!(found.suggestion.as_deref(), Some("set n = n + 2"));
    }

    #[test]
    fn add_needs_an_item_of_the_lists_kind() {
        let found = problem("var scores = list 1, 2\nadd \"three\" to scores");
        assert_eq!((found.line, found.column), (2, 5));
        assert_eq!(
            found.message,
            "scores is a list of Number, so \"three\" can't go in it: it is Text.\n\
             Every item of a list has the same kind."
        );
    }

    #[test]
    fn plus_on_lists_needs_two_lists_of_one_kind() {
        let found = problem("var xs = list 1\nset xs = xs + 2");
        assert!(found
            .message
            .starts_with("2 is one item, and + joins two lists."));
        assert_eq!(found.suggestion.as_deref(), Some("set xs = xs + list 2"));
        let found = problem("a = list 1\nb = list \"a\"\nboth = a + b");
        assert!(found.message.starts_with("You're joining a list of Number"));
        let found = problem("xs = list 1\nless = xs - list 1");
        assert!(found
            .message
            .starts_with("xs is a list, and a list can't be subtracted."));
        assert!(
            problems("var xs = list of number\nset xs = xs + list 1, 2\nadd 3 to xs").is_empty()
        );
    }

    const STATUS: &str = "type Status is one of pending, paid, refunded\ns = Status.paid\n";

    #[test]
    fn a_when_on_a_choice_handles_every_choice() {
        let found = problem(&format!(
            "{STATUS}when s\n  pending -> say 1\n  paid -> say 2"
        ));
        assert_eq!(found.line, 3);
        assert!(found
            .message
            .starts_with("This when doesn't handle the choice refunded of Status."));
        assert_eq!(found.suggestion.as_deref(), Some("refunded -> say \"...\""));
        assert!(problems(&format!("{STATUS}when s\n  paid -> say 2\n  else -> say 3")).is_empty());
        let found = problem(&format!(
            "{STATUS}when s\n  pending, paid, refunded -> say 1\n  else -> say 3"
        ));
        assert!(found.message.contains("so else can never run"));
        let found = problem(&format!("{STATUS}when s\n  else -> say 1\n  paid -> say 2"));
        assert!(found.message.contains("comes after else"));
        let found = problem(&format!(
            "{STATUS}when s\n  paid -> say 1\n  paid -> say 2\n  else -> say 3"
        ));
        assert!(found
            .message
            .starts_with("paid is already handled on line 4."));
    }

    #[test]
    fn a_misspelled_choice_names_the_choices() {
        let found = problem(&format!("{STATUS}say Status.payd"));
        assert_eq!(
            found.message,
            "Status has no choice called payd.\nIts choices are pending, paid, refunded."
        );
        assert_eq!(found.suggestion.as_deref(), Some("Status.paid"));
        let found = problem(&format!("{STATUS}when s\n  payd -> say 1\n  else -> say 2"));
        assert_eq!(found.suggestion.as_deref(), Some("paid"));
        let found = problem(&format!("{STATUS}say Status"));
        assert!(found.message.starts_with("Status is a type, not a value."));
        assert_eq!(found.suggestion.as_deref(), Some("say Status.pending"));
    }

    #[test]
    fn a_choice_is_its_own_kind() {
        let found = problem(&format!("{STATUS}say s == \"paid\""));
        assert_eq!(found.suggestion.as_deref(), Some("say s == Status.paid"));
        let found = problem(&format!("{STATUS}say s < Status.pending"));
        assert!(found
            .message
            .contains("compares numbers, but s is a Status"));
        let found = problem(&format!(
            "{STATUS}when s\n  found x -> say 1\n  missing -> say 2"
        ));
        assert!(found
            .message
            .contains("not a maybe, so it is never found or missing"));
        let found = problem("x = 3\nwhen x\n  paid -> say 1\n  else -> say 2");
        assert!(found
            .message
            .starts_with("when x names cases, but x is a Number."));
        let found = problem(&format!(
            "{STATUS}type Order\n  status: Status\no = Order status = \"paid\""
        ));
        assert!(found.message.starts_with("An Order's status is a Status"));
        assert_eq!(found.suggestion.as_deref(), Some("Status.paid"));
        assert!(problems(&format!(
            "{STATUS}type Order\n  status: Status\norders = list (Order status = s)\nsay count of orders where status == Status.paid"
        ))
        .is_empty());
    }

    #[test]
    fn a_failure_reason_is_text_known_only_on_its_on_line() {
        let charge = "fn charge(amount: USD) -> text\n  fails Declined\n  fail Declined \"no\"\n";
        assert!(problems(&format!(
            "{charge}x = charge(1 USD)\n  on Declined why -> why\nsay x"
        ))
        .is_empty());
        let found = problem("fn charge(amount: USD) -> text\n  fails Declined\n  fail Declined 5");
        assert!(found
            .message
            .starts_with("A failure's reason is text, but 5 is a Number."));
        let found = problem(&format!(
            "{charge}x = charge(1 USD)\n  on Declined why -> \"a\"\nsay why"
        ));
        assert!(found.message.contains("There's no value called why"));
        let found = problem(&format!(
            "{charge}x = charge(1 USD)\n  on Declined why -> 5"
        ));
        assert!(found
            .message
            .starts_with("charge gives back Text, but 5 is a Number."));
    }

    #[test]
    fn with_changes_only_fields_the_record_has() {
        let start = "a = record x = 1, y = \"b\"\n";
        let found = problem(&format!("{start}b = a with z = 2"));
        assert!(found.message.starts_with("a has no field called z."));
        let found = problem(&format!("{start}b = a with x = \"no\""));
        assert!(found
            .message
            .starts_with("a.x is a number, but \"no\" is Text."));
        let found = problem("n = 3\nb = n with x = 1");
        assert!(found
            .message
            .starts_with("with changes fields of a record, but n is a Number."));
        assert!(problems(&format!("{start}b = a with x = 2, y = \"c\"\nsay b.x")).is_empty());
    }

    #[test]
    fn a_when_on_a_value_checks_its_cases_and_their_kinds() {
        let start =
            "type Status is one of draft, sent\nfn price() -> maybe number\n  return missing\n";
        let found = problem(&format!("{start}x = when Status.sent\n  draft -> 1\n"));
        assert!(found
            .message
            .starts_with("This when doesn't handle the choice sent of Status."));
        assert_eq!(found.suggestion.as_deref(), Some("sent -> \"...\""));
        let found = problem(&format!(
            "{start}x = when Status.sent\n  draft -> 1\n  sent -> \"a\""
        ));
        assert!(found
            .message
            .starts_with("Every case of this when has to give the same kind of value."));
        let found = problem(&format!("{start}x = when price()\n  found p -> p\n"));
        assert!(found
            .message
            .starts_with("This when doesn't handle missing."));
        assert_eq!(found.suggestion.as_deref(), Some("missing -> \"...\""));
        assert!(problems(&format!(
            "{start}x = when price()\n  found p -> p + 1\n  missing -> 0\nsay x + 1"
        ))
        .is_empty());
    }

    #[test]
    fn a_three_letter_type_is_a_kind_and_a_near_currency_is_a_mistake() {
        assert!(problems(
            "type Age is one of young, old\ntype Person\n  age: Age\n  ages: list of Age\n\
             fn next(a: Age) -> maybe Age\n  return found a\n\
             p = Person age = Age.old, ages = list Age.young\nsay p.age"
        )
        .is_empty());
        let found = problem("fn f(n: Usd) -> number\n  return 1");
        assert!(found
            .message
            .starts_with("A currency is written in capitals, like USD."));
        assert_eq!(found.suggestion.as_deref(), Some("USD"));
    }

    #[test]
    fn first_of_is_a_maybe_of_a_list() {
        let found = problem("n = 3\nsay first of n");
        assert!(found
            .message
            .starts_with("n is a Number, and first of takes the first item of a list."));
        let found = problem("xs = list 1\nsay first of xs");
        assert!(found
            .message
            .starts_with("say would hide that this might be missing."));
        assert!(
            problems("xs = list 1\nwhen first of xs\n  found x -> say x\n  missing -> say 0")
                .is_empty()
        );
    }

    #[test]
    fn by_groups_a_list_of_records_by_one_value() {
        let start = "a = record city = \"Oslo\", fee = 3 USD, tags = list \"x\"\norders = list a\n";
        assert!(problems(&format!(
            "{start}for row in sum fee of orders by city\n  say \"{{row.city}} {{row.fee}}\"\n\
             for row in count of orders by city\n  say row.count"
        ))
        .is_empty());
        let found = problem(&format!("{start}say count of a by city"));
        assert!(found.message.starts_with("a is a record"));
        let found = problem(&format!("{start}say sum fee of orders by tags"));
        assert!(found.message.starts_with("tags is a list"));
        let found = problem(&format!("{start}say sum city of orders by fee"));
        assert!(found
            .message
            .starts_with("sum adds amounts, but city is Text."));
        let found = problem(&format!("{start}say sum fee of orders by fee"));
        assert!(found
            .message
            .starts_with("This groups by fee and also gives the fee"));
        let found = problem(&format!("{start}say average city of orders by fee"));
        assert!(found
            .message
            .starts_with("average works out a typical amount, but city is Text."));
        assert!(problems(&format!(
            "{start}for row in average fee of orders by city\n  say row.fee"
        ))
        .is_empty());
        let found = problem("n = 3\nsay n == missing");
        assert!(found
            .message
            .starts_with("n is a Number, so it is always there and never missing."));
        let found = problem(&format!("{start}say count of orders by citty"));
        assert!(found
            .message
            .starts_with("This record has no field called citty."));
    }
}
