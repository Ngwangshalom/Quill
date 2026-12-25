//! The parser: turns the lexer's tokens into a tree of statements.
//!
//! Statements, one per line:
//!   say VALUE
//!   NAME = VALUE                 a value that can't change
//!   var NAME = VALUE             a value that can change
//!   set NAME = VALUE             change a var
//!   check VALUE == VALUE         a test (also !=, <, <=, >, >=)
//!   --- example: VALUE == VALUE  a doc example, run as a test
//!   when                         run the first case whose condition is true
//!     CONDITION -> STATEMENT
//!     else -> STATEMENT
//!
//! Values, from loosest to tightest binding:
//!   a or b
//!   a and b
//!   not a
//!   a == b   a != b   a < b   a <= b   a > b   a >= b
//!   a + b    a - b
//!   a * b    a / b    a % b
//!   -a
//!   text, "text with {values}", numbers, true, false, names, (VALUE)

use std::fmt;

use crate::clock::{Part as ClockPart, Unit};
use crate::decimal::{Decimal, Rounding};
use crate::diagnostic::{closest_match, Diagnostic, Span};
use crate::habits;
use crate::lexer::{Piece, Token, TokenKind};

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub statements: Vec<Statement>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// `say value`. `span` covers the `say` keyword.
    Say { value: Expr, span: Span },
    /// The value a case gives in a `when VALUE` that gives a value: `paid -> "done"`.
    /// Only the parser makes it, as the body of such a case.
    Give { value: Expr, span: Span },
    /// `name = value`, or `var name = value` when `mutable`.
    Let {
        name: String,
        name_span: Span,
        value: Expr,
        mutable: bool,
        /// `on Declined -> ...` when `value` is a call that can fail.
        handlers: Vec<Handler>,
    },
    /// `set name = value`, or `set name.field = value`, or `set name at 1 = value`.
    /// `span` covers the `set` keyword.
    Set {
        name: String,
        name_span: Span,
        /// Steps after the name: a field, or an item at a position.
        steps: Vec<Access>,
        value: Expr,
        span: Span,
        /// `on Declined -> ...` when `value` is a call that can fail.
        handlers: Vec<Handler>,
    },
    /// `check left == right`, or a doc example that means the same thing.
    Check {
        left: Expr,
        op: Comparison,
        right: Expr,
        /// Covers the whole statement, so a failure can underline it.
        span: Span,
        /// `true` when this came from `--- example:`.
        example: bool,
    },
    /// `check charge(0 USD) fails Declined`: the call has to fail with that name, and
    /// with that reason when one is written after it.
    CheckFails {
        call: Expr,
        name: String,
        name_span: Span,
        reason: Option<Expr>,
        /// Covers the whole statement, so a failure can underline it.
        span: Span,
        /// `true` when this came from `--- example:`.
        example: bool,
    },
    /// `when` with its cases. `span` covers the `when` keyword.
    When { arms: Vec<Arm>, span: Span },
    /// `for name in start..end`, or `for name in list`.
    /// `end` is absent when `start` is the list to walk.
    /// `span` covers the `for` keyword.
    For {
        name: String,
        name_span: Span,
        start: Expr,
        end: Option<Expr>,
        body: Vec<Statement>,
        span: Span,
    },
    /// `fn name(n: number) -> number`, then the indented lines.
    /// `result` is absent when the function gives nothing back.
    Function {
        name: String,
        name_span: Span,
        params: Vec<Param>,
        result: Option<SigKind>,
        /// Failures this function can leave with, written `fails Declined, NetworkDown`.
        fails: Vec<(String, Span)>,
        /// `require` and `ensure` lines, in the order they were written.
        contracts: Vec<Contract>,
        body: Vec<Statement>,
        span: Span,
    },
    /// `return value`, or `return` when the function gives nothing back.
    Return { value: Option<Expr>, span: Span },
    /// `greet("Amina")` on its own line, for a function that gives nothing back.
    Call {
        name: String,
        name_span: Span,
        args: Vec<Expr>,
        span: Span,
        /// `on Declined -> ...` under a call that can fail.
        handlers: Vec<Handler>,
    },
    /// `when value`, then `found name` and `missing`.
    Match {
        subject: Expr,
        arms: Vec<Catch>,
        span: Span,
    },
    /// `fail Declined`, leaving the function with a declared failure, or
    /// `fail Declined "the card has expired"`, with a reason the caller can read.
    Fail {
        name: String,
        reason: Option<Expr>,
        span: Span,
    },
    /// `bring billing` (billing.quill beside this file), `bring "shared/money.quill"`, or a
    /// Quill module such as `bring web`.
    Bring {
        /// The name, or the path when it was written in quotes.
        target: String,
        /// `true` for `bring "shared/money.quill"`.
        quoted: bool,
        target_span: Span,
        span: Span,
    },
    /// `permit read "config"`: something outside the program it may touch.
    Permit {
        access: Permission,
        target: String,
        target_span: Span,
        span: Span,
    },
    /// `allow origin "https://kopsala.app"`: which sites may call this service.
    Allow {
        target: String,
        target_span: Span,
        span: Span,
    },
    /// `seed 42`: make later `random` and `pick` draws follow from this number.
    Seed { value: Expr, span: Span },
    /// `add item to orders`, or `add 5 to order.scores`: put one item at the end of a
    /// list created with `var`. `span` covers the `add` word.
    Add {
        item: Expr,
        name: String,
        name_span: Span,
        steps: Vec<Access>,
        span: Span,
    },
    /// The indented lines under a case that ends with `->`. Values created here
    /// exist only inside it. `span` covers the `->`.
    Block { body: Vec<Statement>, span: Span },
    /// `transaction "data/shop.db"`, then the indented lines. Their database changes
    /// are kept together or undone together. `handler` is the `on DatabaseFailed` line
    /// written at the same column as the transaction, after the lines. `span` covers
    /// the keyword.
    Transaction {
        target: Expr,
        body: Vec<Statement>,
        handler: Option<Handler>,
        span: Span,
    },
    /// `type Booking`, then indented fields like `guests: number where 1..500`, or
    /// `type Status is one of pending, paid`, a choice, which has `choices` and no fields.
    /// `span` covers the `type` keyword.
    Type {
        name: String,
        name_span: Span,
        fields: Vec<Param>,
        choices: Vec<(String, Span)>,
        span: Span,
    },
}

/// `require amount > 0 USD` or `ensure result >= 0 USD`, under a `fn`.
#[derive(Debug, Clone, PartialEq)]
pub struct Contract {
    /// `true` for `ensure`, checked when the function gives back.
    /// `false` for `require`, checked when the function is called.
    pub ensure: bool,
    pub condition: Expr,
    /// Covers the whole line, so a broken contract can underline it.
    pub span: Span,
}

impl Contract {
    pub fn keyword(&self) -> &'static str {
        if self.ensure {
            "ensure"
        } else {
            "require"
        }
    }
}

/// A function parameter: `n: number`.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub name_span: Span,
    pub kind: SigKind,
    pub kind_span: Span,
    /// `where 1..500`, the smallest and largest value the parameter takes.
    pub rule: Option<Rule>,
}

/// `where 1..500` after a parameter's kind. Both ends are written values, and both
/// are included.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub low: Expr,
    pub high: Expr,
    /// Covers `where` through the last value.
    pub span: Span,
}

impl Rule {
    /// `from 1 through 500`, as a broken rule says it.
    pub fn range(&self) -> String {
        format!("from {} through {}", self.low, self.high)
    }

    /// The rule as a condition on the parameter: `guests >= 1 and guests <= 500`.
    pub fn condition(&self, name: &str) -> Expr {
        let span = self.span;
        let param = || {
            Box::new(Expr {
                kind: ExprKind::Name(name.to_string()),
                span,
            })
        };
        let compare = |op, bound: &Expr| Expr {
            kind: ExprKind::Compare {
                op,
                left: param(),
                right: Box::new(bound.clone()),
                op_span: span,
            },
            span,
        };
        Expr {
            kind: ExprKind::Logic {
                op: Logic::And,
                left: Box::new(compare(Comparison::GreaterEqual, &self.low)),
                right: Box::new(compare(Comparison::LessEqual, &self.high)),
                op_span: span,
            },
            span,
        }
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "where {}..{}", self.low, self.high)
    }
}

/// The kind written in a function: `text`, `number`, `true/false`, or `list of` one of those.
#[derive(Debug, Clone, PartialEq)]
pub enum SigKind {
    Text,
    Number,
    /// A number with nothing after the point, written `whole number`. It is a number
    /// everywhere; the program stops when a value that isn't whole arrives.
    Whole,
    Bool,
    List(Box<SigKind>),
    /// Money in one currency, written `USD`.
    Money(String),
    /// A value that might be missing, written `maybe number`.
    Maybe(Box<SigKind>),
    /// A record with the fields of a `type`, written by its name: `Booking`.
    Named(String),
    /// A day on the calendar, written `date`.
    Date,
    /// A moment in a time zone, written `time`.
    Time,
}

impl SigKind {
    /// The kind as it is written in a function.
    pub fn written(&self) -> String {
        match self {
            SigKind::Text => "text".to_string(),
            SigKind::Number => "number".to_string(),
            SigKind::Whole => "whole number".to_string(),
            SigKind::Bool => "true/false".to_string(),
            SigKind::List(item) => format!("list of {}", item.written()),
            SigKind::Money(code) => code.clone(),
            SigKind::Maybe(inner) => format!("maybe {}", inner.written()),
            SigKind::Named(name) => name.clone(),
            SigKind::Date => "date".to_string(),
            SigKind::Time => "time".to_string(),
        }
    }

    /// Whether a value of this kind has numbers that must be whole: `whole number`,
    /// `maybe whole number`, or `list of whole number`.
    pub fn is_whole(&self) -> bool {
        match self {
            SigKind::Whole => true,
            SigKind::List(inner) | SigKind::Maybe(inner) => inner.is_whole(),
            _ => false,
        }
    }

    /// The kind as a broken rule says it: `a whole number`, `a list of whole number`.
    pub fn whole_kind(&self) -> String {
        match self {
            SigKind::Maybe(_) => self.written(),
            _ => format!("a {}", self.written()),
        }
    }
}

/// One case under `when value`: `found name` or `missing` for a maybe, or the names of
/// choices, or `else`.
#[derive(Debug, Clone, PartialEq)]
pub struct Catch {
    pub case: Case,
    pub body: Box<Statement>,
    pub span: Span,
}

/// What a case under `when value` matches.
#[derive(Debug, Clone, PartialEq)]
pub enum Case {
    /// `found price`: the maybe holds a value, now called `price`.
    Found(String, Span),
    /// `missing`: the maybe holds nothing.
    Missing,
    /// `paid, refunded`: the value is one of these choices.
    Choices(Vec<(String, Span)>),
    /// `else`: any choice not named above.
    Else,
}

/// `on Declined -> say "Card declined"`, or `on Declined -> "declined"`.
#[derive(Debug, Clone, PartialEq)]
pub struct Handler {
    pub name: String,
    pub name_span: Span,
    /// `why` in `on Declined why -> ...`: the failure's reason, as text.
    pub reason: Option<(String, Span)>,
    pub body: Recovery,
    pub span: Span,
}

/// What an `on` line does when its failure happens.
#[derive(Debug, Clone, PartialEq)]
pub enum Recovery {
    /// `on Declined -> say "Card declined"`: run the line, then stop the program
    /// (or leave the function).
    Stop(Box<Statement>),
    /// `on Declined -> "declined"`: use this value in place of the call's answer,
    /// and carry on.
    Value(Expr),
}

/// A currency code is three capital letters, as in `USD`.
/// A route is a function the program can't call by name: `route GET /bookings/{id}`.
pub const ROUTE: &str = "route ";

/// The methods a route can answer.
pub const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// `body as Booking` is a call to the function named `as Booking`.
pub const AS: &str = "as ";

/// `ask "..."` is a call to the function named `ask`; `ask "..." as Review` to `ask as Review`.
pub const ASK: &str = "ask";

/// The kind a typed `ask` gives back: `ask as Review` is `Review`.
pub fn kind_asked(name: &str) -> Option<SigKind> {
    written_kind(
        name.strip_prefix(ASK)?
            .strip_prefix(' ')?
            .strip_prefix(AS)?,
    )
}

/// The kind in a function name made by `as`: `as list of Booking` is `list of Booking`.
pub fn kind_read_as(name: &str) -> Option<SigKind> {
    written_kind(name.strip_prefix(AS)?)
}

/// A kind as `SigKind::written` writes it.
fn written_kind(written: &str) -> Option<SigKind> {
    if let Some(inner) = written.strip_prefix("list of ") {
        return Some(SigKind::List(Box::new(written_kind(inner)?)));
    }
    if let Some(inner) = written.strip_prefix("maybe ") {
        return Some(SigKind::Maybe(Box::new(written_kind(inner)?)));
    }
    Some(match written {
        "text" => SigKind::Text,
        "number" => SigKind::Number,
        "whole number" => SigKind::Whole,
        "true/false" => SigKind::Bool,
        code if is_currency(code) => SigKind::Money(code.to_string()),
        name if is_type_name(name) => SigKind::Named(name.to_string()),
        _ => return None,
    })
}

/// A type's name starts with a capital letter, as in `Booking`. Three capitals are a currency.
pub fn is_type_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase()) && !is_currency(name)
}

pub fn is_currency(name: &str) -> bool {
    name.len() == 3 && name.chars().all(|c| c.is_ascii_uppercase())
}

/// Three letters that would be a currency if they were capitals.
fn currency_letters(name: &str) -> bool {
    name.len() == 3 && name.chars().all(|c| c.is_ascii_alphabetic()) && !is_currency(name)
}

fn capitalize(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => name.to_string(),
    }
}

fn attach_handlers(statement: Statement, handlers: Vec<Handler>) -> Statement {
    match statement {
        Statement::Let {
            name,
            name_span,
            value,
            mutable,
            ..
        } => Statement::Let {
            name,
            name_span,
            value,
            mutable,
            handlers,
        },
        Statement::Set {
            name,
            name_span,
            steps,
            value,
            span,
            ..
        } => Statement::Set {
            name,
            name_span,
            steps,
            value,
            span,
            handlers,
        },
        Statement::Call {
            name,
            name_span,
            args,
            span,
            ..
        } => Statement::Call {
            name,
            name_span,
            args,
            span,
            // A call on its own line gives nothing back, so `on ... -> greet("x")`
            // runs that call.
            handlers: handlers.into_iter().map(call_as_statement).collect(),
        },
        other => other,
    }
}

fn call_as_statement(handler: Handler) -> Handler {
    let Recovery::Value(Expr {
        kind: ExprKind::Call {
            name,
            name_span,
            args,
        },
        span,
    }) = handler.body
    else {
        return handler;
    };
    Handler {
        body: Recovery::Stop(Box::new(Statement::Call {
            name,
            name_span,
            args,
            span,
            handlers: Vec::new(),
        })),
        ..handler
    }
}

/// One step into a list or a record: `name.field` or `name at 1`.
#[derive(Debug, Clone, PartialEq)]
pub enum Access {
    Field { name: String, span: Span },
    At { index: Expr, span: Span },
}

/// One case of a `when`: `condition -> body`, or `else -> body`.
#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    /// `None` for `else`.
    pub condition: Option<Expr>,
    pub body: Box<Statement>,
    /// Covers the condition, or the `else` keyword.
    pub span: Span,
}

impl Statement {
    /// The line this statement starts on.
    pub fn line(&self) -> usize {
        self.start().line
    }

    /// The file this statement is in: 0 for the program, or a brought file's number.
    pub fn file(&self) -> usize {
        self.start().file
    }

    fn start(&self) -> Span {
        match self {
            Statement::Let { name_span, .. } => *name_span,
            Statement::Say { span, .. }
            | Statement::Give { span, .. }
            | Statement::Set { span, .. }
            | Statement::Check { span, .. }
            | Statement::CheckFails { span, .. }
            | Statement::When { span, .. }
            | Statement::For { span, .. }
            | Statement::Function { span, .. }
            | Statement::Return { span, .. }
            | Statement::Call { span, .. }
            | Statement::Match { span, .. }
            | Statement::Fail { span, .. }
            | Statement::Type { span, .. }
            | Statement::Permit { span, .. }
            | Statement::Allow { span, .. }
            | Statement::Seed { span, .. }
            | Statement::Add { span, .. }
            | Statement::Block { span, .. }
            | Statement::Transaction { span, .. }
            | Statement::Bring { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Comparison {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Comparison {
    pub fn symbol(self) -> &'static str {
        match self {
            Comparison::Equal => "==",
            Comparison::NotEqual => "!=",
            Comparison::Less => "<",
            Comparison::LessEqual => "<=",
            Comparison::Greater => ">",
            Comparison::GreaterEqual => ">=",
        }
    }

    /// Whether the comparison only makes sense for numbers.
    pub fn orders(self) -> bool {
        !matches!(self, Comparison::Equal | Comparison::NotEqual)
    }

    fn from_token(kind: &TokenKind) -> Option<Comparison> {
        Some(match kind {
            TokenKind::EqualEqual => Comparison::Equal,
            TokenKind::NotEqual => Comparison::NotEqual,
            TokenKind::Less => Comparison::Less,
            TokenKind::LessEqual => Comparison::LessEqual,
            TokenKind::Greater => Comparison::Greater,
            TokenKind::GreaterEqual => Comparison::GreaterEqual,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arithmetic {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

impl Arithmetic {
    pub fn symbol(self) -> &'static str {
        match self {
            Arithmetic::Add => "+",
            Arithmetic::Subtract => "-",
            Arithmetic::Multiply => "*",
            Arithmetic::Divide => "/",
            Arithmetic::Remainder => "%",
        }
    }

    /// The verb for an error message: "You're adding ...".
    pub fn verb(self) -> &'static str {
        match self {
            Arithmetic::Add => "adding",
            Arithmetic::Subtract => "subtracting",
            Arithmetic::Multiply => "multiplying",
            Arithmetic::Divide => "dividing",
            Arithmetic::Remainder => "taking the remainder of",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Logic {
    And,
    Or,
}

impl Logic {
    pub fn word(self) -> &'static str {
        match self {
            Logic::And => "and",
            Logic::Or => "or",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Text(String),
    /// Text with values inside: `"Hello, {name}"`.
    Template(Vec<Part>),
    Number(String),
    /// `100 USD`.
    Money {
        amount: String,
        currency: String,
    },
    Bool(bool),
    Name(String),
    /// `-value`
    Negate(Box<Expr>),
    /// `not value`
    Not(Box<Expr>),
    Arithmetic {
        op: Arithmetic,
        left: Box<Expr>,
        right: Box<Expr>,
        /// The operator itself, for errors like dividing by zero.
        op_span: Span,
    },
    Compare {
        op: Comparison,
        left: Box<Expr>,
        right: Box<Expr>,
        op_span: Span,
    },
    Logic {
        op: Logic,
        left: Box<Expr>,
        right: Box<Expr>,
        op_span: Span,
    },
    /// `(value)`, kept so values are written back the way they were typed.
    Group(Box<Expr>),
    /// `list "coding", "reading"`, or `list of text` when `empty` is set.
    List {
        items: Vec<Expr>,
        empty: Option<SigKind>,
    },
    /// `record` with `name = value` fields.
    Record {
        fields: Vec<Field>,
    },
    /// `booking with paid = true, fee = 0 USD`: a copy of a record with some fields
    /// changed. The record itself stays as it was.
    With {
        record: Box<Expr>,
        fields: Vec<Field>,
        with_span: Span,
    },
    /// `found 2.50`, a maybe that holds a value.
    Found(Box<Expr>),
    /// `missing`, a maybe that holds nothing.
    Missing,
    /// `try charge(amount)`, passing failures upward.
    Try(Box<Expr>),
    /// `double(4)`.
    Call {
        name: String,
        name_span: Span,
        args: Vec<Expr>,
    },
    /// `hobbies at 1`. Position 1 is the first item.
    At {
        list: Box<Expr>,
        index: Box<Expr>,
        at_span: Span,
    },
    /// `address.city`.
    Field {
        record: Box<Expr>,
        name: String,
        name_span: Span,
    },
    /// `sum fee of roster`. Adds that field of each record. A missing amount is left out.
    Sum {
        field: String,
        field_span: Span,
        of_span: Span,
        list: Box<Expr>,
    },
    /// `sum of prices`, or `average of prices`. Reads the items of a list. A missing item is
    /// left out.
    Total {
        average: bool,
        of_span: Span,
        list: Box<Expr>,
    },
    /// `get fee of roster`, or `get name, age, fee of roster`.
    /// One field is a list of those values. Several fields are a list of records
    /// that keep only those fields. A missing amount is left out of a single field.
    Get {
        fields: Vec<Asked>,
        of_span: Span,
        list: Box<Expr>,
    },
    /// `when` with indented cases that each give a value. The last case is `else`.
    When(Vec<ValueArm>),
    /// `when status` or `when lookup(x)`, with indented cases `paid -> "done"`,
    /// `found price -> price`, `missing -> 0`. Each body is a `Statement::Give`.
    WhenOf {
        subject: Box<Expr>,
        arms: Vec<Catch>,
    },
    /// `round total to cents`, `round up price to 2 places`, or `round x` to a whole number.
    Round {
        value: Box<Expr>,
        rule: Rounding,
        to: RoundTo,
    },
    /// `split 100 USD into 3`, or `split fee by list 70, 30`. Money in whole cents, with
    /// none lost: the parts add up to the amount.
    Split {
        amount: Box<Expr>,
        parts: Box<Expr>,
        /// `true` for `by`, a list of shares. `false` for `into`, a count.
        by_shares: bool,
    },
    /// `20% of fee`.
    Percent {
        percent: Box<Expr>,
        of: Box<Expr>,
        percent_span: Span,
    },
    /// `convert 100 USD to EUR at 0.92`. The rate is how much of the new currency one
    /// unit of the old one is worth.
    Convert {
        amount: Box<Expr>,
        currency: String,
        currency_span: Span,
        rate: Box<Expr>,
    },
    /// `Booking venue = "Town Hall", guests = 120`: a record made as a `type`.
    /// `record` is always an `ExprKind::Record`.
    Typed {
        name: String,
        name_span: Span,
        record: Box<Expr>,
    },
    /// `students where score >= 50`. The records whose condition is true, in order.
    /// Inside the condition, a field of the records is read by its name.
    Where {
        list: Box<Expr>,
        condition: Box<Expr>,
        where_span: Span,
    },
    /// `get bookings with acts in roster`. The bookings, each with its acts, from one place.
    GetWith {
        field: String,
        field_span: Span,
        nested: String,
        nested_span: Span,
        source: Box<Expr>,
    },
    /// `count of roster`: how many items the list has. `count` is a word only before `of`,
    /// so it stays free as a name.
    Count {
        of_span: Span,
        list: Box<Expr>,
    },
    /// `sum fee of orders by status`, or `count of orders by status`: one record for each
    /// value of `by`, in the order they first appear, with that value and the group's sum
    /// (named like the amount) or count (named `count`). `by` is a word only here.
    Grouped {
        /// The amount added up or averaged, or `None` for a count.
        amount: Option<(String, Span)>,
        /// `true` for `average AMOUNT of LIST by NAME`.
        average: bool,
        by: String,
        by_span: Span,
        list: Box<Expr>,
    },
    /// `first of orders where id == 7`: a maybe, the first item, or missing when the list
    /// is empty. `first` is a word only before `of`.
    First {
        of_span: Span,
        list: Box<Expr>,
    },
    /// `bearer of request`: the token after `Authorization: Bearer …`, or `missing`.
    /// `bearer` is a word only before `of`, so it stays free as a name. Needs `bring sessions`.
    Bearer {
        of_span: Span,
        request: Box<Expr>,
        word_span: Span,
    },
    /// `average fee of roster`. A missing amount is left out. `average` is a word only
    /// before a field and `of`, so it stays free as a name.
    Average {
        field: String,
        field_span: Span,
        of_span: Span,
        list: Box<Expr>,
    },
    /// `roster sorted by fee` puts the lowest first. `sorted by highest fee` puts the
    /// highest first. Records with the same value keep their order. With no field, as in
    /// `prices sorted`, the items themselves are put in order. `prices sorted by highest`
    /// has the field `highest` here: only the kind of the list tells it from a field.
    Sorted {
        list: Box<Expr>,
        field: Option<String>,
        field_span: Span,
        highest: bool,
        sorted_span: Span,
    },
    /// `trim name`, `name contains "Dr"`, `join names with ", "`, and the other text tools.
    /// `value` is the text, or the list for `join` and `contains`. `args` follow it in the
    /// order they are written. The tool's words are names everywhere else.
    Tool {
        tool: TextTool,
        value: Box<Expr>,
        args: Vec<Expr>,
        word_span: Span,
    },
    /// `random 1..100`: a whole number from low through high. `random` is a word only
    /// before a range, so it stays free as a name.
    Random {
        low: Box<Expr>,
        high: Box<Expr>,
        word_span: Span,
    },
    /// `pick from names`: one item from a list. `pick` is a word only before `from`.
    PickFrom {
        list: Box<Expr>,
        word_span: Span,
    },
    /// `hash secret`: SHA-256 of the text as hex. `hash` is a word only before a value.
    Hash {
        value: Box<Expr>,
        word_span: Span,
    },
    /// Dates and times: `today`, `now in "Asia/Dubai"`, `date "2026-12-04"`,
    /// `time "2026-12-04 18:30" in "Asia/Dubai"`, `3 days`, `days between a and b`,
    /// and `moment in "Europe/London"`. `args` are the values, in the order written.
    Clock {
        part: ClockPart,
        args: Vec<Expr>,
        word_span: Span,
    },
}

/// What a text tool does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTool {
    /// `length of name`: how many letters.
    Length,
    /// `trim name`: without spaces at either end.
    Trim,
    Uppercase,
    Lowercase,
    /// `name contains "Dr"`, or `hobbies contains "coding"` for a list.
    Contains,
    /// `code starts with "INV"`.
    StartsWith,
    /// `file ends with ".csv"`.
    EndsWith,
    /// `join names with ", "`.
    Join,
    /// `replace "-" with " " in code`. `args` are the old text, then the new.
    Replace,
}

impl TextTool {
    /// The tool as it starts a sentence, for errors.
    pub fn word(self) -> &'static str {
        match self {
            TextTool::Length => "length of",
            TextTool::Trim => "trim",
            TextTool::Uppercase => "uppercase",
            TextTool::Lowercase => "lowercase",
            TextTool::Contains => "contains",
            TextTool::StartsWith => "starts with",
            TextTool::EndsWith => "ends with",
            TextTool::Join => "join",
            TextTool::Replace => "replace",
        }
    }

    /// How many values follow the first one.
    pub fn arg_count(self) -> usize {
        match self {
            TextTool::Length | TextTool::Trim | TextTool::Uppercase | TextTool::Lowercase => 0,
            TextTool::Contains | TextTool::StartsWith | TextTool::EndsWith | TextTool::Join => 1,
            TextTool::Replace => 2,
        }
    }
}

/// What a `permit` allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// `permit read "config"`: read files in that folder, or that file.
    Read,
    /// `permit write "reports"`: write files there.
    Write,
    /// `permit net "api.stripe.com"`: talk to that host.
    Net,
    /// `permit env "STRIPE_KEY"`: read that environment variable.
    Env,
}

impl Permission {
    pub fn word(self) -> &'static str {
        match self {
            Permission::Read => "read",
            Permission::Write => "write",
            Permission::Net => "net",
            Permission::Env => "env",
        }
    }

    fn from_word(word: &str) -> Option<Permission> {
        match word {
            "read" => Some(Permission::Read),
            "write" => Some(Permission::Write),
            "net" => Some(Permission::Net),
            "env" => Some(Permission::Env),
            _ => None,
        }
    }
}

/// Where `round` stops.
#[derive(Debug, Clone, PartialEq)]
pub enum RoundTo {
    /// `round x`: a whole number, or whole units of money.
    Whole,
    /// `to cents`: the currency's smallest unit.
    Cents,
    /// `to 2 places`.
    Places(Box<Expr>),
}

/// One case of a `when` that gives a value: `score >= 70 -> "A"`, or `else -> "Fail"`.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueArm {
    /// `None` for `else`.
    pub condition: Option<Expr>,
    pub value: Expr,
    /// Covers the condition, or the `else` keyword.
    pub span: Span,
}

/// A field named by `get`: `name` in `get name, fee of roster`.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub name: String,
    pub span: Span,
}

/// One field of a record: `city = "Anytown"`.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub name_span: Span,
    pub value: Expr,
}

/// One part of a text with values inside.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Value(Expr),
}

impl Expr {
    /// The names this expression reads, each once, in the order they are written.
    /// Field names and called functions are not included.
    pub fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        self.collect_names(&mut names);
        names
    }

    fn collect_names(&self, names: &mut Vec<String>) {
        match &self.kind {
            ExprKind::Name(name) => {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    if let Part::Value(value) = part {
                        value.collect_names(names);
                    }
                }
            }
            ExprKind::Negate(inner)
            | ExprKind::Not(inner)
            | ExprKind::Group(inner)
            | ExprKind::Found(inner)
            | ExprKind::Try(inner) => inner.collect_names(names),
            ExprKind::Arithmetic { left, right, .. }
            | ExprKind::Compare { left, right, .. }
            | ExprKind::Logic { left, right, .. } => {
                left.collect_names(names);
                right.collect_names(names);
            }
            ExprKind::At { list, index, .. } => {
                list.collect_names(names);
                index.collect_names(names);
            }
            ExprKind::List { items, .. } => {
                for item in items {
                    item.collect_names(names);
                }
            }
            ExprKind::Record { fields } => {
                for field in fields {
                    field.value.collect_names(names);
                }
            }
            ExprKind::With { record, fields, .. } => {
                record.collect_names(names);
                for field in fields {
                    field.value.collect_names(names);
                }
            }
            ExprKind::Call { args, .. } => {
                for arg in args {
                    arg.collect_names(names);
                }
            }
            ExprKind::Field { record, .. } | ExprKind::Typed { record, .. } => {
                record.collect_names(names)
            }
            ExprKind::Round { value, to, .. } => {
                value.collect_names(names);
                if let RoundTo::Places(places) = to {
                    places.collect_names(names);
                }
            }
            ExprKind::Split { amount, parts, .. } => {
                amount.collect_names(names);
                parts.collect_names(names);
            }
            ExprKind::Percent { percent, of, .. } => {
                percent.collect_names(names);
                of.collect_names(names);
            }
            ExprKind::Convert { amount, rate, .. } => {
                amount.collect_names(names);
                rate.collect_names(names);
            }
            ExprKind::Sum { list, .. }
            | ExprKind::Total { list, .. }
            | ExprKind::Get { list, .. }
            | ExprKind::Count { list, .. }
            | ExprKind::First { list, .. }
            | ExprKind::Grouped { list, .. }
            | ExprKind::Average { list, .. }
            | ExprKind::Sorted { list, .. } => list.collect_names(names),
            ExprKind::Bearer { request, .. } => request.collect_names(names),
            ExprKind::Tool { value, args, .. } => {
                if let ExprKind::Tool {
                    tool: TextTool::Replace,
                    ..
                } = &self.kind
                {
                    for arg in args {
                        arg.collect_names(names);
                    }
                    value.collect_names(names);
                } else {
                    value.collect_names(names);
                    for arg in args {
                        arg.collect_names(names);
                    }
                }
            }
            ExprKind::Random { low, high, .. } => {
                low.collect_names(names);
                high.collect_names(names);
            }
            ExprKind::PickFrom { list, .. } => list.collect_names(names),
            ExprKind::Hash { value, .. } => value.collect_names(names),
            ExprKind::Clock { args, .. } => {
                for arg in args {
                    arg.collect_names(names);
                }
            }
            ExprKind::GetWith { source, .. } => source.collect_names(names),
            ExprKind::Where {
                list, condition, ..
            } => {
                list.collect_names(names);
                // `it` is each item of this list, not a name from outside.
                for name in condition.names() {
                    if name != IT && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            ExprKind::When(arms) => {
                for arm in arms {
                    if let Some(condition) = &arm.condition {
                        condition.collect_names(names);
                    }
                    arm.value.collect_names(names);
                }
            }
            ExprKind::WhenOf { subject, arms } => {
                subject.collect_names(names);
                for arm in arms {
                    if let Statement::Give { value, .. } = arm.body.as_ref() {
                        // `found price -> price` names its own value, not one from outside.
                        let mut inside = value.names();
                        if let Case::Found(bound, _) = &arm.case {
                            inside.retain(|name| name != bound);
                        }
                        for name in inside {
                            if !names.contains(&name) {
                                names.push(name);
                            }
                        }
                    }
                }
            }
            ExprKind::Text(_)
            | ExprKind::Number(_)
            | ExprKind::Money { .. }
            | ExprKind::Bool(_)
            | ExprKind::Missing => {}
        }
    }

    /// The amount of a written number or money, like `500`, `-5` or `0 USD`.
    /// `None` for anything that has to be worked out.
    pub fn written_amount(&self) -> Option<Decimal> {
        match &self.kind {
            ExprKind::Number(number) => Decimal::parse(number),
            ExprKind::Money { amount, .. } => Decimal::parse(amount),
            ExprKind::Negate(inner) => inner.written_amount()?.checked_neg().ok(),
            ExprKind::Group(inner) => inner.written_amount(),
            _ => None,
        }
    }

    /// The expression inside any parentheses.
    pub fn ungrouped(&self) -> &Expr {
        match &self.kind {
            ExprKind::Group(inner) => inner.ungrouped(),
            _ => self,
        }
    }
}

/// Writes an expression back out as Quill source, for suggestions.
impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.kind {
            ExprKind::Text(text) => write!(f, "\"{}\"", escape(text)),
            ExprKind::Template(parts) => {
                write!(f, "\"")?;
                for part in parts {
                    match part {
                        Part::Text(text) => write!(f, "{}", escape(text))?,
                        Part::Value(value) => write!(f, "{{{value}}}")?,
                    }
                }
                write!(f, "\"")
            }
            ExprKind::Number(number) => write!(f, "{number}"),
            ExprKind::Money { amount, currency } => write!(f, "{amount} {currency}"),
            ExprKind::Bool(value) => write!(f, "{value}"),
            ExprKind::Name(name) => write!(f, "{name}"),
            ExprKind::Negate(inner) => write!(f, "-{inner}"),
            ExprKind::Not(inner) => write!(f, "not {inner}"),
            ExprKind::Arithmetic {
                op, left, right, ..
            } => write!(f, "{left} {} {right}", op.symbol()),
            ExprKind::Compare {
                op, left, right, ..
            } => write!(f, "{left} {} {right}", op.symbol()),
            ExprKind::Logic {
                op, left, right, ..
            } => write!(f, "{left} {} {right}", op.word()),
            ExprKind::Group(inner) => write!(f, "({inner})"),
            ExprKind::List { items, empty } => {
                write!(f, "list")?;
                if let Some(kind) = empty {
                    write!(f, " of {}", kind.written())?;
                }
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        write!(f, ",")?;
                    }
                    write!(f, " {item}")?;
                }
                Ok(())
            }
            ExprKind::With { record, fields, .. } => {
                write!(f, "{record} with")?;
                for (index, field) in fields.iter().enumerate() {
                    if index > 0 {
                        write!(f, ",")?;
                    }
                    write!(f, " {} = {}", field.name, field.value)?;
                }
                Ok(())
            }
            ExprKind::Record { fields } => {
                write!(f, "record")?;
                for (index, field) in fields.iter().enumerate() {
                    if index > 0 {
                        write!(f, ",")?;
                    }
                    write!(f, " {} = {}", field.name, field.value)?;
                }
                Ok(())
            }
            ExprKind::Round { value, rule, to } => {
                write!(f, "round ")?;
                match rule {
                    Rounding::Nearest => {}
                    Rounding::Up => write!(f, "up ")?,
                    Rounding::Down => write!(f, "down ")?,
                    Rounding::HalfUp => write!(f, "half up ")?,
                }
                write!(f, "{value}")?;
                match to {
                    RoundTo::Whole => Ok(()),
                    RoundTo::Cents => write!(f, " to cents"),
                    RoundTo::Places(places) => write!(f, " to {places} places"),
                }
            }
            ExprKind::Split {
                amount,
                parts,
                by_shares,
            } => {
                let word = if *by_shares { "by" } else { "into" };
                write!(f, "split {amount} {word} {parts}")
            }
            ExprKind::Percent { percent, of, .. } => write!(f, "{percent}% of {of}"),
            ExprKind::Convert {
                amount,
                currency,
                rate,
                ..
            } => write!(f, "convert {amount} to {currency} at {rate}"),
            ExprKind::Typed { name, record, .. } => {
                let written = record.to_string();
                write!(
                    f,
                    "{name}{}",
                    written.strip_prefix("record").unwrap_or(&written)
                )
            }
            ExprKind::Found(value) => write!(f, "found {value}"),
            ExprKind::Missing => write!(f, "missing"),
            ExprKind::Try(inner) => write!(f, "try {inner}"),
            ExprKind::Call { name, args, .. } if name.starts_with(AS) && args.len() == 1 => {
                write!(f, "{} {name}", args[0])
            }
            ExprKind::Call { name, args, .. }
                if (name == ASK || name.starts_with("ask as ")) && args.len() == 1 =>
            {
                match name.strip_prefix(ASK).filter(|rest| !rest.is_empty()) {
                    Some(typed) => write!(f, "ask {}{typed}", args[0]),
                    None => write!(f, "ask {}", args[0]),
                }
            }
            ExprKind::Call { name, args, .. } => {
                write!(f, "{name}(")?;
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{arg}")?;
                }
                write!(f, ")")
            }
            ExprKind::At { list, index, .. } => write!(f, "{list} at {index}"),
            ExprKind::Field { record, name, .. } => write!(f, "{record}.{name}"),
            ExprKind::Total { average, list, .. } => {
                write!(f, "{} of {list}", total_word(*average))
            }
            ExprKind::Sum { field, list, .. } => write!(f, "sum {field} of {list}"),
            ExprKind::Get { fields, list, .. } => {
                write!(f, "get ")?;
                for (index, field) in fields.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", field.name)?;
                }
                write!(f, " of {list}")
            }
            ExprKind::GetWith {
                field,
                nested,
                source,
                ..
            } => write!(f, "get {field} with {nested} in {source}"),
            ExprKind::When(_) => write!(f, "when"),
            ExprKind::WhenOf { subject, .. } => write!(f, "when {subject}"),
            ExprKind::Where {
                list, condition, ..
            } => write!(f, "{list} where {condition}"),
            ExprKind::Count { list, .. } => write!(f, "count of {list}"),
            ExprKind::First { list, .. } => write!(f, "first of {list}"),
            ExprKind::Grouped {
                amount: Some((amount, _)),
                average,
                by,
                list,
                ..
            } => {
                let word = if *average { "average" } else { "sum" };
                write!(f, "{word} {amount} of {list} by {by}")
            }
            ExprKind::Grouped { by, list, .. } => write!(f, "count of {list} by {by}"),
            ExprKind::Bearer { request, .. } => write!(f, "bearer of {request}"),
            ExprKind::Average { field, list, .. } => write!(f, "average {field} of {list}"),
            ExprKind::Sorted {
                list,
                field,
                highest,
                ..
            } => {
                let order = if *highest { "highest " } else { "" };
                match field {
                    Some(field) => write!(f, "{list} sorted by {order}{field}"),
                    None => write!(f, "{list} sorted"),
                }
            }
            ExprKind::Tool {
                tool, value, args, ..
            } => match (tool, args.as_slice()) {
                (TextTool::Join, [with]) => write!(f, "join {value} with {with}"),
                (TextTool::Replace, [old, new]) => {
                    write!(f, "replace {old} with {new} in {value}")
                }
                (TextTool::Contains | TextTool::StartsWith | TextTool::EndsWith, [right]) => {
                    write!(f, "{value} {} {right}", tool.word())
                }
                _ => write!(f, "{} {value}", tool.word()),
            },
            ExprKind::Random { low, high, .. } => write!(f, "random {low}..{high}"),
            ExprKind::PickFrom { list, .. } => write!(f, "pick from {list}"),
            ExprKind::Hash { value, .. } => write!(f, "hash {value}"),
            ExprKind::Clock { part, args, .. } => {
                let arg = |at: usize| args.get(at).map(ToString::to_string).unwrap_or_default();
                match part {
                    ClockPart::Today | ClockPart::Now => {
                        let word = if *part == ClockPart::Today {
                            "today"
                        } else {
                            "now"
                        };
                        match args.first() {
                            Some(zone) => write!(f, "{word} in {zone}"),
                            None => write!(f, "{word}"),
                        }
                    }
                    ClockPart::Date => write!(f, "date {}", arg(0)),
                    ClockPart::Time => match args.get(1) {
                        Some(zone) => write!(f, "time {} in {zone}", arg(0)),
                        None => write!(f, "time {}", arg(0)),
                    },
                    ClockPart::Duration(unit) => write!(f, "{} {}", arg(0), unit.word(2)),
                    ClockPart::Between(unit) => {
                        write!(f, "{} between {} and {}", unit.word(2), arg(0), arg(1))
                    }
                    ClockPart::InZone => write!(f, "{} in {}", arg(0), arg(1)),
                }
            }
        }
    }
}

/// Text written back inside quotes, with escapes for characters that need them.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            c => out.push(c),
        }
    }
    out
}

impl fmt::Display for Statement {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Statement::Say { value, .. } => write!(f, "say {value}"),
            Statement::Give { value, .. } => write!(f, "{value}"),
            Statement::Let {
                name,
                value,
                mutable,
                ..
            } => {
                if *mutable {
                    write!(f, "var {name} = {value}")
                } else {
                    write!(f, "{name} = {value}")
                }
            }
            Statement::Set {
                name, steps, value, ..
            } => {
                write!(f, "set {name}")?;
                write_steps(f, steps)?;
                write!(f, " = {value}")
            }
            Statement::Check {
                left,
                op,
                right,
                example,
                ..
            } => {
                let keyword = if *example { "--- example:" } else { "check" };
                write!(f, "{keyword} {left} {} {right}", op.symbol())
            }
            Statement::CheckFails {
                call,
                name,
                reason,
                example,
                ..
            } => {
                let keyword = if *example { "--- example:" } else { "check" };
                write!(f, "{keyword} {call} fails {name}")?;
                match reason {
                    Some(reason) => write!(f, " {reason}"),
                    None => Ok(()),
                }
            }
            Statement::When { .. } => write!(f, "when"),
            Statement::For {
                name, start, end, ..
            } => match end {
                Some(end) => write!(f, "for {name} in {start}..{end}"),
                None => write!(f, "for {name} in {start}"),
            },
            Statement::Function {
                name,
                params,
                result,
                ..
            } => {
                write!(f, "fn {name}(")?;
                for (index, param) in params.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}: {}", param.name, param.kind.written())?;
                }
                write!(f, ")")?;
                if let Some(result) = result {
                    write!(f, " -> {}", result.written())?;
                }
                Ok(())
            }
            Statement::Return { value, .. } => match value {
                Some(value) => write!(f, "return {value}"),
                None => write!(f, "return"),
            },
            Statement::Call { name, args, .. } => {
                write!(f, "{name}(")?;
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{arg}")?;
                }
                write!(f, ")")
            }
            Statement::Match { .. } => write!(f, "when"),
            Statement::Fail {
                name,
                reason: Some(reason),
                ..
            } => write!(f, "fail {name} {reason}"),
            Statement::Fail { name, .. } => write!(f, "fail {name}"),
            Statement::Type { name, choices, .. } if !choices.is_empty() => {
                let names: Vec<&str> = choices.iter().map(|(name, _)| name.as_str()).collect();
                write!(f, "type {name} is one of {}", names.join(", "))
            }
            Statement::Type { name, .. } => write!(f, "type {name}"),
            Statement::Permit { access, target, .. } => {
                write!(f, "permit {} {target:?}", access.word())
            }
            Statement::Allow { target, .. } => write!(f, "allow origin {target:?}"),
            Statement::Seed { value, .. } => write!(f, "seed {value}"),
            Statement::Add {
                item, name, steps, ..
            } => {
                write!(f, "add {item} to {name}")?;
                write_steps(f, steps)
            }
            Statement::Block { body, .. } => {
                let lines = if body.len() == 1 { "line" } else { "lines" };
                write!(f, "the {} {lines} below", body.len())
            }
            Statement::Transaction { target, .. } => write!(f, "transaction {target}"),
            Statement::Bring { target, quoted, .. } => {
                if *quoted {
                    write!(f, "bring {target:?}")
                } else {
                    write!(f, "bring {target}")
                }
            }
        }
    }
}

pub fn parse(tokens: &[Token]) -> Result<Program, Diagnostic> {
    let mut statements = Vec::new();
    if tokens.is_empty() {
        return Ok(Program { statements });
    }

    let mut parser = Parser {
        tokens,
        pos: 0,
        in_function: false,
        in_where: false,
        asking: false,
        in_route: false,
        no_zone: false,
        splitting: false,
        nested: 0,
        height: 0,
    };
    loop {
        match parser.peek().kind {
            TokenKind::EndOfFile => break,
            TokenKind::Newline | TokenKind::Dedent => {
                parser.advance();
            }
            _ => statements.push(parser.full_statement()?),
        }
    }
    Ok(Program {
        statements: examples_after_their_function(statements),
    })
}

/// Doc examples written directly above a `fn` document that function, so they run
/// just after it is written, once it can be called. Their spans don't change, so a
/// failure still points at the line where the example was written.
fn examples_after_their_function(statements: Vec<Statement>) -> Vec<Statement> {
    let mut ordered = Vec::with_capacity(statements.len());
    let mut examples = Vec::new();
    for statement in statements {
        match statement {
            Statement::Check { example: true, .. }
            | Statement::CheckFails { example: true, .. } => examples.push(statement),
            Statement::Function { .. } => {
                ordered.push(statement);
                ordered.append(&mut examples);
            }
            other => {
                ordered.append(&mut examples);
                ordered.push(other);
            }
        }
    }
    ordered.append(&mut examples);
    ordered
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    /// `true` while reading the lines under a `fn`.
    in_function: bool,
    /// Whether a condition after `where` is being read, where bare names are fields.
    in_where: bool,
    /// `true` while reading the question after `ask`, so its `as` belongs to the `ask`.
    asking: bool,
    /// `true` while reading the lines under a `route`.
    in_route: bool,
    /// `true` while reading the new text of `replace ... with NEW in TEXT`, so its
    /// `in` belongs to the `replace`, not to a time zone.
    no_zone: bool,
    /// `true` while reading the amount of `split`, so its `by` belongs to the `split`.
    splitting: bool,
    /// How many values and blocks the one being read is inside.
    nested: usize,
    /// How many steps deep the tallest value read so far is, in the value being read.
    /// `1 + 2 + 3` is a step deeper than `1 + 2`.
    height: usize,
}

/// How many values or blocks may be inside each other. Every later stage follows the
/// program down as deep as it goes, so without an end, thousands of brackets would use
/// up the computer's stack and stop Quill itself.
const MOST_NESTED: usize = 64;

/// How many steps one value may have on top of each other, like `1 + 1 + 1 + ...`.
const MOST_STEPS: usize = 500;

impl<'a> Parser<'a> {
    /// Reads something that can hold more of itself, one level further in.
    fn deeper<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        if self.nested == MOST_NESTED {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "Values or blocks are more than {MOST_NESTED} deep inside each other here, which is deeper than Quill reads.\n\
                     Give an inner part a name on its own line, or move it into a function."
                ),
            ));
        }
        self.nested += 1;
        let outer = std::mem::take(&mut self.height);
        let read = read(self);
        self.nested -= 1;
        self.height = outer.max(self.height + 1);
        read
    }

    /// Reads a value next to others, like an item of a list, so their steps don't add up.
    fn beside<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        let others = std::mem::take(&mut self.height);
        let read = read(self);
        self.height = others.max(self.height);
        read
    }

    /// Counts one more step on a value that grows to the right, like `a + b + c`.
    fn step(&mut self, at: Span) -> Result<(), Diagnostic> {
        self.height += 1;
        if self.height > MOST_STEPS {
            return Err(Diagnostic::new(
                at,
                format!(
                    "This value has more than {MOST_STEPS} steps, which is longer than Quill reads.\n\
                     Give a part of it a name on its own line, or put the values in a list."
                ),
            ));
        }
        Ok(())
    }

    /// The current token. Past the end, keeps returning the last token (EndOfFile).
    fn peek(&self) -> &'a Token {
        self.peek_at(0)
    }

    fn peek_at(&self, offset: usize) -> &'a Token {
        let last = self.tokens.len() - 1;
        &self.tokens[(self.pos + offset).min(last)]
    }

    fn advance(&mut self) -> &'a Token {
        let token = self.peek();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    /// A statement and the end of its line.
    fn full_statement(&mut self) -> Result<Statement, Diagnostic> {
        let mut statement = self.statement()?;
        // A `when` ends with its indented block, so its line has already ended.
        if !matches!(
            statement,
            Statement::When { .. }
                | Statement::Match { .. }
                | Statement::For { .. }
                | Statement::Function { .. }
                | Statement::Type { .. }
                | Statement::Transaction { .. }
        ) && !contains_record(&statement)
        {
            self.end_of_line(&statement)?;
            statement = self.maybe_handlers(statement)?;
        }
        Ok(statement)
    }

    fn statement(&mut self) -> Result<Statement, Diagnostic> {
        self.deeper(Self::statement_inside)
    }

    fn statement_inside(&mut self) -> Result<Statement, Diagnostic> {
        let token = self.peek();
        if self.peek_at(1).kind == TokenKind::Equals {
            if let Some(word) = reserved_word(&token.kind) {
                return Err(reserved_name(token.span(), &word));
            }
        }
        match &token.kind {
            TokenKind::Say => self.say(),
            TokenKind::Check => self.check_statement(false),
            TokenKind::Example => self.check_statement(true),
            TokenKind::Var => self.var_statement(),
            TokenKind::Set => self.set_statement(),
            TokenKind::When => self.when_statement(),
            TokenKind::Transaction => self.transaction_statement(),
            TokenKind::For => self.for_statement(),
            TokenKind::Fn => self.function_statement(),
            TokenKind::Type => self.type_statement(),
            TokenKind::Bring => self.bring_statement(),
            TokenKind::Route => self.route_statement(),
            TokenKind::Respond => self.respond_statement(),
            TokenKind::Permit => self.permit_statement(),
            TokenKind::Allow => self.allow_statement(),
            TokenKind::Identifier(name)
                if name == "seed" && starts_value(&self.peek_at(1).kind) =>
            {
                self.seed_statement()
            }
            TokenKind::Identifier(name) if name == "add" && self.add_at() => self.add_statement(),
            TokenKind::Return => self.return_statement(),
            TokenKind::Fail => self.fail_statement(),
            TokenKind::Fails => Err(Diagnostic::new(
                token.span(),
                "fails names how a function can fail, at the top of the function, under fn.\n\
                 fn charge(amount: USD) -> text, then fails Declined.",
            )
            .suggest("fails Declined")),
            TokenKind::Require | TokenKind::Ensure => {
                let word = describe(&token.kind);
                let why = "require says what has to be true when the function is called, \
                           and ensure says what is true when it gives back.";
                if self.in_function {
                    return Err(Diagnostic::new(
                        token.span(),
                        format!(
                            "{word} goes at the top of a function, right under the fn line.\n\
                             {why} Move this line up, above the function's other lines."
                        ),
                    ));
                }
                Err(Diagnostic::new(
                    token.span(),
                    format!("{word} goes inside a function, at the top.\n{why}"),
                )
                .suggest("fn withdraw(amount: USD) -> USD\n  require amount > 0 USD"))
            }
            TokenKind::On => Err(Diagnostic::new(
                token.span(),
                "on handles one failure of the call above it.\n\
                 Indent it under the call: on Declined -> say \"Card declined\".",
            )),
            TokenKind::Found | TokenKind::Missing => Err(Diagnostic::new(
                token.span(),
                "found and missing go under when, to open a maybe.\n\
                 when find_price(\"bread\"), then found price -> say price, and missing -> say \"none\".",
            )),
            TokenKind::Maybe => Err(Diagnostic::new(
                token.span(),
                "maybe names a kind that might be missing.\n\
                 It goes after ->, as in -> maybe number.",
            )
            .suggest("-> maybe number")),
            TokenKind::Identifier(name) if self.console_log(name) => Err(self.stray_print(token)),
            // `if (x > 3)` with more after it or under it. On its own it may call a function named `if`.
            TokenKind::Identifier(name)
                if self.peek_at(1).kind == TokenKind::LeftParen
                    && habits::statement_word(name).is_some()
                    && (self.starts_block() || self.brackets_then_more()) =>
            {
                Err(self.stray_name(name, token))
            }
            TokenKind::Identifier(name) if self.peek_at(1).kind == TokenKind::LeftParen => {
                let name = name.clone();
                self.call_statement(name)
            }
            TokenKind::Identifier(name) if self.peek_at(1).kind == TokenKind::Equals => {
                self.let_statement(name, false)
            }
            TokenKind::Identifier(name) => Err(self.stray_name(name, token)),
            TokenKind::Else => Err(Diagnostic::new(
                token.span(),
                "else only goes inside a when, as its last case.\n\
                 It runs when none of the cases above it are true.",
            )),
            TokenKind::Indent => {
                let first = self.peek_at(1);
                Err(Diagnostic::new(
                    first.span(),
                    "This line is indented, but nothing above it starts a block.\n\
                     Only the cases under a when, the lines under a for, the lines under a function, \
                     and the fields of a record are indented, by exactly 2 spaces. \
                     Move this line back to the left.",
                ))
            }
            TokenKind::EqualEqual => Err(Diagnostic::new(
                token.span(),
                "This line starts with ==, but == needs a value on its left.\n\
                 To test that two values are the same, use check.",
            )
            .suggest("check name == \"Hello\"")),
            TokenKind::Equals => Err(Diagnostic::new(
                token.span(),
                "This line starts with =, but = needs a name on its left.\n\
                 To create a value, write its name, then =, then the value.",
            )
            .suggest("name = \"Amina\"")),
            kind if starts_value(kind) => {
                let value = self.expression()?;
                Err(self.bare_expression(&value))
            }
            other => Err(Diagnostic::new(
                token.span(),
                format!(
                    "A line can't start with {}.\n\
                     A line can start with say, check, var, set, when, for, fn, return, \
                     a call, or a name and =.",
                    describe(other)
                ),
            )),
        }
    }

    fn check_statement(&mut self, example: bool) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        let word = if example { "example" } else { "check" };
        let a = if example { "An" } else { "A" };
        let written = if example { "--- example:" } else { "check" };
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                format!(
                    "{word} needs two values with == between them.\n\
                     {a} {word} passes when both sides are the same value."
                ),
            )
            .suggest(format!("{written} name == \"Hello\"")));
        }
        let left = self.sum()?;
        if self.peek().kind == TokenKind::Fails {
            return self.check_fails(keyword.span(), written, left, example);
        }
        let Some(op) = Comparison::from_token(&self.peek().kind) else {
            let found = self.peek();
            return Err(Diagnostic::new(
                found.span(),
                format!(
                    "{word} compares with ==, but found {}.\n\
                     Write the value you have, then ==, then the value you expect. \
                     (!=, <, <=, > and >= work too, and fails tests that a call fails.)",
                    describe(&found.kind)
                ),
            )
            .suggest(format!("{written} {left} == \"expected\"")));
        };
        let op_token = self.advance();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                op_token.span(),
                format!(
                    "{} needs a value on its right.\n\
                     A check compares two values, so write the one you expect.",
                    op.symbol()
                ),
            )
            .suggest(format!("{written} {left} {} \"expected\"", op.symbol())));
        }
        let right = self.sum()?;
        Ok(Statement::Check {
            span: cover(keyword.span(), right.span),
            left,
            op,
            right,
            example,
        })
    }

    /// The rest of `check charge(0 USD) fails Declined`, from `fails`.
    fn check_fails(
        &mut self,
        keyword: Span,
        written: &str,
        call: Expr,
        example: bool,
    ) -> Result<Statement, Diagnostic> {
        let fails = self.advance().clone();
        let call = match call.kind {
            ExprKind::Try(inner) => {
                let failure = match &self.peek().kind {
                    TokenKind::Identifier(name) => name.clone(),
                    _ => "Declined".to_string(),
                };
                return Err(Diagnostic::new(
                    call.span,
                    "This line tests the failure itself, so the call doesn't need try.\n\
                     try passes a failure upward, to the function's caller.",
                )
                .suggest(format!("{written} {inner} fails {failure}")));
            }
            ExprKind::Group(inner) => *inner,
            _ => call,
        };
        if !matches!(call.kind, ExprKind::Call { .. }) {
            return Err(Diagnostic::new(
                call.span,
                format!(
                    "fails tests how a call fails, and {call} isn't a call.\n\
                     Write the call on its left, like charge(0 USD), and the failure's name \
                     on its right."
                ),
            )
            .suggest(format!("{written} charge(0 USD) fails Declined")));
        }
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                fails.span(),
                format!(
                    "fails needs the failure's name after it.\n\
                     {written} {call} fails Declined passes when the call fails with Declined."
                ),
            )
            .suggest(format!("{written} {call} fails Declined")));
        }
        let (name, name_span) = self.failure_name()?;
        let reason = if !self.at_end_of_line() && starts_value(&self.peek().kind) {
            Some(self.sum()?)
        } else {
            None
        };
        let end = reason.as_ref().map_or(name_span, |reason| reason.span);
        Ok(Statement::CheckFails {
            span: cover(keyword, end),
            call,
            name,
            name_span,
            reason,
            example,
        })
    }

    fn say(&mut self) -> Result<Statement, Diagnostic> {
        let say = self.advance();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                say.span(),
                "say needs something to say.\n\
                 Put text, a number or the name of a value after it.",
            )
            .suggest("say \"Hello, World!\""));
        }
        if self.peek().kind == TokenKind::Arrow {
            let arrow = self.advance().clone();
            let suggestion = if starts_value(&self.peek().kind) {
                match self.expression() {
                    Ok(value) => format!("say {value}"),
                    Err(_) => "say \"Hello, World!\"".to_string(),
                }
            } else {
                "say \"Hello, World!\"".to_string()
            };
            return Err(Diagnostic::new(
                arrow.span(),
                "-> belongs inside a when, between a condition and what to do.\n\
                 say shows a value, so write that value right after say.",
            )
            .suggest(suggestion));
        }
        let value = self.expression()?;
        Ok(Statement::Say {
            value,
            span: say.span(),
        })
    }

    fn let_statement(&mut self, name: &str, mutable: bool) -> Result<Statement, Diagnostic> {
        let name_token = self.advance();
        let equals = self.advance();
        let written = if mutable {
            format!("var {name}")
        } else {
            name.to_string()
        };
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                equals.span(),
                format!(
                    "{written} = needs a value after the =.\n\
                     A value can be text, a number, a calculation or the name of another value."
                ),
            )
            .suggest(format!("{written} = \"some text\"")));
        }
        let value = self.expression()?;
        Ok(Statement::Let {
            name: name.to_string(),
            name_span: name_token.span(),
            value,
            mutable,
            handlers: Vec::new(),
        })
    }

    fn var_statement(&mut self) -> Result<Statement, Diagnostic> {
        let var = self.advance();
        let (name, _) = self.assignment_target(var, "var", "count", "0")?;
        self.let_statement(&name, true)
    }

    fn set_statement(&mut self) -> Result<Statement, Diagnostic> {
        let set = self.advance();
        let name_token = self.peek().clone();
        let TokenKind::Identifier(name) = name_token.kind.clone() else {
            return Err(self
                .assignment_target(set, "set", "count", "count + 1")
                .unwrap_err());
        };
        let name_span = name_token.span();
        self.advance();
        let steps = self.access_steps()?;
        if self.peek().kind != TokenKind::Equals {
            let place = write_steps_string(&steps);
            if let Some(problem) = self.shortcut_change(&format!("{name}{place}")) {
                return Err(problem);
            }
            return Err(Diagnostic::new(
                name_span,
                format!(
                    "set {name}{place} needs = and a value after it.\n\
                     set changes a value that was created with var."
                ),
            )
            .suggest(if steps.is_empty() {
                format!("set {name} = {name} + 1")
            } else {
                format!("set {name}{place} = {name}{place}")
            }));
        }
        let equals = self.advance();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                equals.span(),
                format!(
                    "set {name} = needs the new value after the =.\n\
                     set changes a value that was created with var."
                ),
            )
            .suggest(format!("set {name} = {name} + 1")));
        }
        let value = self.expression()?;
        Ok(Statement::Set {
            name,
            name_span,
            steps,
            value,
            span: set.span(),
            handlers: Vec::new(),
        })
    }

    /// `.field` and `at index` steps, stopping before `=`.
    fn access_steps(&mut self) -> Result<Vec<Access>, Diagnostic> {
        let mut steps = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Dot => {
                    let dot = self.advance().clone();
                    let field = self.peek().clone();
                    let Some(name) = field_name(&field.kind) else {
                        return Err(Diagnostic::new(
                            dot.span(),
                            format!(
                                "A dot needs the field's name after it, but found {}.\n\
                                 A record's fields have names: address.city.",
                                describe(&field.kind)
                            ),
                        )
                        .suggest("address.city"));
                    };
                    self.advance();
                    steps.push(Access::Field {
                        name,
                        span: field.span(),
                    });
                }
                TokenKind::At => {
                    let at = self.advance().clone();
                    if !starts_value(&self.peek().kind) {
                        return Err(Diagnostic::new(
                            at.span(),
                            format!(
                                "at needs a position after it, but found {}.\n\
                                 Lists count from 1: hobbies at 1 is the first hobby.",
                                describe(&self.peek().kind)
                            ),
                        )
                        .suggest("hobbies at 1"));
                    }
                    let index = self.sum()?;
                    steps.push(Access::At {
                        index,
                        span: at.span(),
                    });
                }
                _ => return Ok(steps),
            }
        }
    }

    /// Checks that `NAME =` follows `var` or `set`, without consuming it.
    fn assignment_target(
        &self,
        keyword: &Token,
        word: &str,
        example_name: &str,
        example_value: &str,
    ) -> Result<(String, Span), Diagnostic> {
        let purpose = if word == "var" {
            "var creates a value that can change later"
        } else {
            "set changes a value that was created with var"
        };
        let TokenKind::Identifier(name) = &self.peek().kind else {
            let found = self.peek();
            if let Some(reserved) = reserved_word(&found.kind) {
                return Err(reserved_name(found.span(), &reserved));
            }
            let span = if self.at_end_of_line() {
                keyword.span()
            } else {
                found.span()
            };
            return Err(Diagnostic::new(
                span,
                format!(
                    "{word} needs a name, then =, then a value, but found {}.\n\
                     {purpose}.",
                    describe(&found.kind)
                ),
            )
            .suggest(format!("{word} {example_name} = {example_value}")));
        };
        let after = self.peek_at(1);
        if after.kind != TokenKind::Equals {
            let value = if word == "set" {
                format!("{name} + 1")
            } else {
                example_value.to_string()
            };
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "{word} {name} needs = and a value after it.\n\
                     {purpose}."
                ),
            )
            .suggest(format!("{word} {name} = {value}")));
        }
        Ok((name.clone(), self.peek().span()))
    }

    fn when_statement(&mut self) -> Result<Statement, Diagnostic> {
        let when = self.advance().clone();
        // Lined up under "Did you mean:  when", with the cases indented.
        let example = "when\n                 count > 10 -> say \"big\"\n                 else -> say \"small\"";
        if !self.at_end_of_line() {
            return self.match_maybe(when.span());
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                when.span(),
                "This when has no cases.\n\
                 Its cases go on the lines below it, indented further than the when.",
            )
            .suggest(example));
        }
        self.advance(); // Indent

        let mut arms: Vec<Arm> = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                    continue;
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => {}
            }
            let arm = self.arm()?;
            if let Some(last) = arms.last() {
                if last.condition.is_none() {
                    return Err(Diagnostic::new(
                        arm.span,
                        "This case comes after else, so it can never run.\n\
                         else catches everything the cases above it didn't, so it must be last.",
                    ));
                }
            }
            arms.push(arm);
        }
        Ok(Statement::When {
            arms,
            span: when.span(),
        })
    }

    /// `for name in start..end`, then the indented lines to repeat.
    fn for_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        let suggest = "for i in 1..3\n  say i";
        let name_token = self.peek().clone();
        let name = match &name_token.kind {
            TokenKind::Identifier(name) => name.clone(),
            _ => {
                return Err(Diagnostic::new(
                    name_token.span(),
                    "for needs a name after it, then in, then a range.\n\
                     The name holds the number for this pass: for i in 1..3.",
                )
                .suggest(suggest));
            }
        };
        self.advance();
        if self.peek().kind == TokenKind::Comma {
            let comma = self.advance().clone();
            let problem = Diagnostic::new(
                comma.span(),
                "for takes one name, which holds the item for this pass.\n\
                 To number the items as well, create var place = 0 before the for, \
                 and start its lines with set place = place + 1.",
            );
            if let TokenKind::Identifier(item) = self.advance().kind.clone() {
                if self.advance().kind == TokenKind::In {
                    if let Ok(list) = self.expression() {
                        return Err(problem.suggest(format!("for {item} in {list}")));
                    }
                }
            }
            return Err(problem);
        }
        if self.peek().kind != TokenKind::In {
            let found = self.peek();
            return Err(Diagnostic::new(
                found.span(),
                format!(
                    "for needs in after {name}, but found {}.\n\
                     Write the name, then in, then the first number, .., and the last.",
                    describe(&found.kind)
                ),
            )
            .suggest(format!("for {name} in 1..3")));
        }
        self.advance();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                "for needs a range after in: the first number, .., then the last.\n\
                 for i in 1..3 counts 1, then 2, then 3.",
            )
            .suggest(suggest));
        }
        let start = self.expression()?;
        let end = if self.peek().kind == TokenKind::DotDot {
            let dots = self.advance();
            if self.at_end_of_line() {
                return Err(Diagnostic::new(
                    dots.span(),
                    "This range is missing the last number, after ..\n\
                     for i in 1..3 counts from 1 through 3, including both ends.",
                )
                .suggest(format!("for {name} in {start}..{start}")));
            }
            Some(self.expression()?)
        } else if self.at_end_of_line() || self.colon_at_end() {
            None
        } else {
            let found = self.peek();
            return Err(Diagnostic::new(
                found.span(),
                format!(
                    "A for range needs .. between the first number and the last, but found {}.\n\
                     for i in 1..3 counts from 1 through 3. for hobby in hobbies walks a list.",
                    describe(&found.kind)
                ),
            )
            .suggest(format!("for {name} in {start}..{start}")));
        };
        let end_shown = match &end {
            Some(end) => format!("{start}..{end}"),
            None => start.to_string(),
        };
        if self.colon_at_end() {
            return Err(no_colon(self.peek().span()).suggest(format!("for {name} in {end_shown}")));
        }
        if !self.at_end_of_line() {
            let found = self.peek();
            return Err(Diagnostic::new(
                found.span(),
                "The lines a for repeats go below it, indented, one statement per line.\n\
                 Finish the range, then put the work on the next lines.",
            )
            .suggest(format!("for {name} in {end_shown}\n  say {name}")));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                keyword.span(),
                "This for has nothing to repeat.\n\
                 The lines it repeats go below it, indented further than the for.",
            )
            .suggest(format!("for {name} in {end_shown}\n  say {name}")));
        }
        self.advance();

        let mut body = Vec::new();
        loop {
            match &self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                    continue;
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => body.push(self.full_statement()?),
            }
        }
        if body.is_empty() {
            return Err(Diagnostic::new(
                keyword.span(),
                "This for has nothing to repeat.\n\
                 The lines it repeats go below it, indented further than the for.",
            )
            .suggest(format!("for {name} in {end_shown}\n  say {name}")));
        }
        Ok(Statement::For {
            name,
            name_span: name_token.span(),
            start,
            end,
            body,
            span: keyword.span(),
        })
    }

    /// `fn name(n: number) -> number`, then the indented lines.
    fn function_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "A function can't contain another function.\n\
                 Write each function on its own, at the left edge.",
            ));
        }
        let name_token = self.peek().clone();
        let TokenKind::Identifier(name) = name_token.kind.clone() else {
            let word = name_token.kind.to_string();
            if word.chars().all(|c| c.is_ascii_lowercase()) && !word.is_empty() {
                return Err(Diagnostic::new(
                    name_token.span(),
                    format!(
                        "{word} is one of Quill's own words, so it can't name a function.\n\
                         Give the function a name that says what it does."
                    ),
                )
                .suggest(format!("fn {word}_bill(")));
            }
            return Err(Diagnostic::new(
                name_token.span(),
                "fn needs a name after it, then the parameters in parentheses.\n\
                 fn double(n: number) -> number doubles a number.",
            )
            .suggest("fn double(n: number) -> number\n  return n * 2"));
        };
        self.advance();
        if self.peek().kind != TokenKind::LeftParen {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "fn {name} needs parentheses after the name, even when it takes nothing.\n\
                     The parameters go inside: fn {name}(n: number)."
                ),
            )
            .suggest(format!("fn {name}(n: number) -> number")));
        }
        self.advance();
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RightParen {
            loop {
                params.push(self.parameter()?);
                if self.peek().kind == TokenKind::Comma {
                    let comma = self.advance().clone();
                    if self.peek().kind == TokenKind::RightParen {
                        return Err(Diagnostic::new(
                            comma.span(),
                            "This comma has no parameter after it.\n\
                             Write the next parameter, or remove the comma.",
                        ));
                    }
                    continue;
                }
                break;
            }
        }
        if self.peek().kind != TokenKind::RightParen {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "fn {name} needs ) after its parameters, but found {}.",
                    describe(&self.peek().kind)
                ),
            ));
        }
        self.advance();
        let mut names = Vec::new();
        for param in &params {
            if param.name == name {
                return Err(Diagnostic::new(
                    param.name_span,
                    format!(
                        "The parameter {name} has the same name as the function.\n\
                         Give the parameter its own name."
                    ),
                ));
            }
            if names.contains(&param.name) {
                return Err(Diagnostic::new(
                    param.name_span,
                    format!(
                        "{name} takes {} twice.\n\
                         Each parameter needs its own name.",
                        param.name
                    ),
                ));
            }
            names.push(param.name.clone());
        }
        let result = if self.peek().kind == TokenKind::Arrow {
            self.advance();
            if self.at_end_of_line() {
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "fn {name} needs the kind it gives back, after ->.\n\
                         A kind is text, number, true/false, or list of one of those."
                    ),
                )
                .suggest(format!("fn {name}() -> number")));
            }
            let kind = self.signature_kind()?;
            if self.peek().kind == TokenKind::Where {
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "where goes on a parameter, not on the kind {name} gives back.\n\
                         To promise something about the value it gives back, write ensure \
                         under the fn line."
                    ),
                )
                .suggest("ensure result >= 0"));
            }
            Some(kind)
        } else {
            None
        };
        if !self.at_end_of_line() {
            return Err(self.after_signature(&name, &params, result.as_ref()));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                keyword.span(),
                format!(
                    "fn {name} has nothing to do.\n\
                     The lines it runs go below it, indented further than the fn."
                ),
            )
            .suggest(format!("fn {name}() -> number\n  return 1")));
        }
        self.advance();
        // `fails`, `require` and `ensure` lines come first, in any order.
        let mut fails = Vec::new();
        let mut contracts = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Fails if fails.is_empty() => fails = self.failure_list()?,
                TokenKind::Fails => {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        format!(
                            "fn {name} already has a fails line.\n\
                             Name every failure on one line, separated by commas."
                        ),
                    )
                    .suggest("fails Declined, NetworkDown"));
                }
                TokenKind::Require | TokenKind::Ensure => contracts.push(self.contract()?),
                TokenKind::Newline => {
                    self.advance();
                }
                _ => break,
            }
        }
        self.in_function = true;
        let mut body = Vec::new();
        let body_result = self.function_body(&mut body);
        self.in_function = false;
        body_result?;
        if body.is_empty() {
            return Err(Diagnostic::new(
                keyword.span(),
                format!(
                    "fn {name} has nothing to do.\n\
                     The lines it runs go below it, indented further than the fn."
                ),
            )
            .suggest(format!("fn {name}() -> number\n  return 1")));
        }
        Ok(Statement::Function {
            name,
            name_span: name_token.span(),
            params,
            result,
            fails,
            contracts,
            body,
            span: keyword.span(),
        })
    }

    /// Something on the `fn` line after the function's kinds, where the line should end.
    fn after_signature(
        &mut self,
        name: &str,
        params: &[Param],
        result: Option<&SigKind>,
    ) -> Diagnostic {
        let extra = self.peek().clone();
        let written: Vec<String> = params
            .iter()
            .map(|param| {
                let kind = param.kind.written();
                match &param.rule {
                    Some(rule) => format!("{}: {kind} {rule}", param.name),
                    None => format!("{}: {kind}", param.name),
                }
            })
            .collect();
        let mut line = format!("fn {name}({})", written.join(", "));
        if let Some(result) = result {
            line = format!("{line} -> {}", result.written());
        }
        match extra.kind {
            TokenKind::Fails => {
                let problem = Diagnostic::new(
                    extra.span(),
                    "fails goes on its own line under the fn line, indented.\n\
                     The first line holds what the function takes and gives back. \
                     The failures come next, then the work.",
                );
                match self.failure_list() {
                    Ok(names) => {
                        let names: Vec<String> = names.into_iter().map(|(name, _)| name).collect();
                        problem.suggest(format!("{line}\n  fails {}", names.join(", ")))
                    }
                    Err(_) => problem,
                }
            }
            TokenKind::Colon => {
                self.advance();
                if self.at_end_of_line() {
                    return no_colon(extra.span()).suggest(line);
                }
                let problem = Diagnostic::new(
                    extra.span(),
                    format!(
                        "The kind {name} gives back goes after ->, not after a colon.\n\
                         A colon is for the kind of a parameter, as in n: number."
                    ),
                );
                match self.signature_kind() {
                    Ok(kind) if result.is_none() => {
                        problem.suggest(format!("{line} -> {}", kind.written()))
                    }
                    _ => problem,
                }
            }
            _ => Diagnostic::new(
                extra.span(),
                "The lines of a function go below it, indented, one statement per line.\n\
                 Finish the first line, then put the work underneath.",
            )
            .suggest(line),
        }
    }

    /// `route GET "/bookings/{id}"`, then the indented lines that answer it. It becomes a
    /// function named `route GET /bookings/{id}` that takes `request` and a text for each
    /// `{name}` in the path, and gives back a `Response`.
    fn route_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        let example = "route GET \"/hello/{name}\"\n  respond 200, \"Hello, {name}!\"";
        if self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "A route is written at the top level of the file, not inside a function or another route.",
            ));
        }
        let method_token = self.peek().clone();
        let method = match &method_token.kind {
            TokenKind::Identifier(word) if METHODS.contains(&word.as_str()) => word.clone(),
            TokenKind::Get => {
                return Err(Diagnostic::new(
                    method_token.span(),
                    "A route's method is written in capitals, like GET.",
                )
                .suggest("GET"));
            }
            TokenKind::Identifier(word) if METHODS.contains(&word.to_uppercase().as_str()) => {
                let fixed = word.to_uppercase();
                return Err(Diagnostic::new(
                    method_token.span(),
                    format!("A route's method is written in capitals, like {fixed}."),
                )
                .suggest(fixed));
            }
            other => {
                return Err(Diagnostic::new(
                    keyword.span(),
                    format!(
                        "route needs a method, then the path, but found {}.\n\
                         The methods are GET, POST, PUT, PATCH and DELETE.",
                        describe(other)
                    ),
                )
                .suggest(example));
            }
        };
        self.advance();
        let path_token = self.peek().clone();
        let mut path = String::new();
        let mut names: Vec<String> = Vec::new();
        match &path_token.kind {
            TokenKind::Text(text) => path.push_str(text),
            TokenKind::Template(pieces) => {
                for piece in pieces {
                    match piece {
                        Piece::Text(text) => path.push_str(text),
                        Piece::Code { source, .. } => {
                            let name = source.trim();
                            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                                && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_');
                            if !plain {
                                return Err(Diagnostic::new(
                                    path_token.span(),
                                    format!(
                                        "{{{name}}} in a route's path needs to be a plain name, \
                                         like {{id}}.\n\
                                         That part of the path becomes a text value with that name."
                                    ),
                                ));
                            }
                            if names.iter().any(|known| known == name) {
                                return Err(Diagnostic::new(
                                    path_token.span(),
                                    format!("This path names {{{name}}} twice. Each part needs its own name."),
                                ));
                            }
                            names.push(name.to_string());
                            path.push_str(&format!("{{{name}}}"));
                        }
                    }
                }
            }
            _ => {
                return Err(Diagnostic::new(
                    method_token.span(),
                    format!("route {method} needs the path, in quotes, like \"/bookings\"."),
                )
                .suggest(example));
            }
        }
        if !path.starts_with('/') {
            return Err(Diagnostic::new(
                path_token.span(),
                format!("A route's path starts with /, like \"/{path}\"."),
            )
            .suggest(format!("route {method} \"/{path}\"")));
        }
        self.advance();
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                "The lines of a route go below it, indented.",
            )
            .suggest(example));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                keyword.span(),
                format!(
                    "route {method} \"{path}\" has nothing to do.\n\
                     The lines that answer it go below it, indented, and end with respond."
                ),
            )
            .suggest(example));
        }
        self.advance();
        self.in_function = true;
        self.in_route = true;
        let mut body = Vec::new();
        let body_result = self.function_body(&mut body);
        self.in_function = false;
        self.in_route = false;
        body_result?;
        let mut params = vec![Param {
            name: "request".to_string(),
            name_span: keyword.span(),
            kind: SigKind::Named("Request".to_string()),
            kind_span: keyword.span(),
            rule: None,
        }];
        for name in names {
            params.push(Param {
                name,
                name_span: path_token.span(),
                kind: SigKind::Text,
                kind_span: path_token.span(),
                rule: None,
            });
        }
        Ok(Statement::Function {
            name: format!("{ROUTE}{method} {path}"),
            name_span: cover(method_token.span(), path_token.span()),
            params,
            result: Some(SigKind::Named("Response".to_string())),
            fails: Vec::new(),
            contracts: Vec::new(),
            body,
            span: keyword.span(),
        })
    }

    /// `respond 200, booking` inside a route: it gives back the route's answer.
    fn respond_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if !self.in_route {
            return Err(Diagnostic::new(
                keyword.span(),
                "respond goes inside a route, to answer a request.\n\
                 route GET \"/hello\", then respond 200, \"Hello\" on the line below.",
            ));
        }
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                "respond needs a status, then a comma, then what to send.\n\
                 200 means it worked, 201 that something was made, 404 that it wasn't found.",
            )
            .suggest("respond 200, \"OK\""));
        }
        let status = self.sum()?;
        if self.peek().kind != TokenKind::Comma {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "respond {status} needs a comma, then what to send.\n\
                     Text is sent as it is; any other value is sent as JSON."
                ),
            )
            .suggest(format!("respond {status}, \"OK\"")));
        }
        self.advance();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "respond needs what to send after the comma.",
            )
            .suggest(format!("respond {status}, \"OK\"")));
        }
        let value = self.expression()?;
        let headers = if self.peek().kind == TokenKind::Comma {
            self.advance();
            if !starts_value(&self.peek().kind) {
                return Err(Diagnostic::new(
                    keyword.span(),
                    "respond's headers go after the second comma, as a list of text.\n\
                     Each header looks like \"Authorization: Bearer KEY\".",
                )
                .suggest("respond 200, \"OK\", list \"X-Token: secret\""));
            }
            self.expression()?
        } else {
            Expr {
                span: value.span,
                kind: ExprKind::List {
                    items: Vec::new(),
                    empty: Some(SigKind::Text),
                },
            }
        };
        let args = vec![status, value, headers];
        let span = cover(keyword.span(), args[1].span);
        Ok(Statement::Return {
            value: Some(Expr {
                span,
                kind: ExprKind::Call {
                    name: "respond".to_string(),
                    name_span: keyword.span(),
                    args,
                },
            }),
            span: keyword.span(),
        })
    }

    /// Whether `add` here starts `add item to list`. Right against `(`, as in `add(1, 2)`,
    /// it calls a function called `add`.
    fn add_at(&self) -> bool {
        let word = self.peek();
        let next = self.peek_at(1);
        let call = next.kind == TokenKind::LeftParen
            && next.line == word.line
            && next.column == word.column + word.length;
        starts_value(&next.kind) && !call && next.kind != TokenKind::Minus
    }

    /// `add item to orders`: put one item at the end of a list created with `var`.
    fn add_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        let item = self.expression()?;
        if !is_word(self.peek(), "to") {
            let at = if self.at_end_of_line() {
                item.span
            } else {
                self.peek().span()
            };
            let list = match &self.peek().kind {
                TokenKind::Identifier(name) => name.clone(),
                _ => "items".to_string(),
            };
            return Err(Diagnostic::new(
                at,
                format!(
                    "add {item} needs to and the list to put it in.\n\
                     add puts one item at the end of a list created with var."
                ),
            )
            .suggest(format!("add {item} to {list}")));
        }
        let to = self.advance().clone();
        let name_token = self.peek().clone();
        let TokenKind::Identifier(name) = name_token.kind.clone() else {
            return Err(Diagnostic::new(
                to.span(),
                format!(
                    "add {item} to needs the name of a list after to.\n\
                     The list has to be created with var, like var items = list of text."
                ),
            )
            .suggest(format!("add {item} to items")));
        };
        self.advance();
        let steps = self.access_steps()?;
        Ok(Statement::Add {
            item,
            name,
            name_span: name_token.span(),
            steps,
            span: keyword.span(),
        })
    }

    /// `seed 42`: later `random` and `pick` draws follow from this number.
    fn seed_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "seed needs a whole number after it.\n\
                 seed 42 makes random and pick give the same answers each run, so checks can use them.",
            )
            .suggest("seed 42"));
        }
        let value = self.expression()?;
        Ok(Statement::Seed {
            value,
            span: keyword.span(),
        })
    }

    /// `allow origin "https://kopsala.app"`, at the top level of a program that brings web.
    fn allow_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "allow goes at the top of the program, not inside a function.\n\
                 Every allow sits with the permits, so a reader sees who may call this service.",
            ));
        }
        let word = self.peek().clone();
        let TokenKind::Identifier(name) = &word.kind else {
            return Err(Diagnostic::new(
                keyword.span(),
                "allow needs origin, then the site in quotes.\n\
                 allow origin \"https://kopsala.app\" lets that site call every route.",
            )
            .suggest("allow origin \"https://kopsala.app\""));
        };
        if name != "origin" {
            let problem = Diagnostic::new(
                word.span(),
                format!(
                    "allow doesn't know {name}.\n\
                     Quill knows allow origin, for a site that may call this service."
                ),
            );
            return Err(match closest_match(name, ["origin"]) {
                Some(fixed) => problem.suggest(format!("allow {fixed}")),
                None => problem,
            });
        }
        self.advance();
        let target_token = self.peek().clone();
        let TokenKind::Text(target) = &target_token.kind else {
            return Err(Diagnostic::new(
                word.span(),
                "allow origin needs the site in quotes, like \"https://kopsala.app\".\n\
                 That site may then call every route of this service.",
            )
            .suggest("allow origin \"https://kopsala.app\""));
        };
        if target.trim().is_empty() {
            return Err(Diagnostic::new(
                target_token.span(),
                "allow origin names a site. An empty one would allow nothing, or everything.",
            ));
        }
        let target = target.clone();
        self.advance();
        Ok(Statement::Allow {
            target,
            target_span: target_token.span(),
            span: keyword.span(),
        })
    }

    /// `permit read "config"`, `permit write "reports"`, `permit net "api.stripe.com"`, or
    /// `permit env "STRIPE_KEY"`, at the top level of the program.
    fn permit_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        let kinds = "permit read \"config\" reads files in config. Quill also knows \
                     permit write, permit net for a host, and permit env for a setting.";
        if self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "permit goes at the top of the program, not inside a function.\n\
                 Every permit sits together, so a reader sees all the program may touch.",
            ));
        }
        let word_token = self.peek().clone();
        let access = match &word_token.kind {
            TokenKind::Identifier(word) => match Permission::from_word(word) {
                Some(access) => access,
                None => {
                    let problem = Diagnostic::new(
                        word_token.span(),
                        format!("permit doesn't know {word}.\n{kinds}"),
                    );
                    let fixed = closest_match(word, ["read", "write", "net", "env"]);
                    return Err(match fixed {
                        Some(fixed) => problem.suggest(format!("permit {fixed}")),
                        None => problem,
                    });
                }
            },
            _ => {
                return Err(Diagnostic::new(
                    keyword.span(),
                    format!("permit needs what it allows: read, write, net, or env.\n{kinds}"),
                )
                .suggest("permit read \"config\""));
            }
        };
        self.advance();
        let target_token = self.peek().clone();
        let TokenKind::Text(target) = &target_token.kind else {
            let example = match access {
                Permission::Read => "permit read \"config\"",
                Permission::Write => "permit write \"reports\"",
                Permission::Net => "permit net \"api.stripe.com\"",
                Permission::Env => "permit env \"STRIPE_KEY\"",
            };
            let what = match access {
                Permission::Read | Permission::Write => "a folder or a file",
                Permission::Net => "a host",
                Permission::Env => "the name of a setting",
            };
            return Err(Diagnostic::new(
                word_token.span(),
                format!("permit {} needs {what}, written in quotes.", access.word()),
            )
            .suggest(example));
        };
        if target.trim().is_empty() {
            return Err(Diagnostic::new(
                target_token.span(),
                "A permit names something. An empty one would allow nothing, or everything.",
            ));
        }
        let target = target.clone();
        self.advance();
        Ok(Statement::Permit {
            access,
            target,
            target_span: target_token.span(),
            span: keyword.span(),
        })
    }

    /// `bring billing` or `bring "shared/money.quill"`, at the top level of a file.
    fn bring_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "bring goes at the top level of the file, not inside a function.\n\
                 Move it to the top of the file, so everything below can use what it brings.",
            ));
        }
        let target_token = self.peek().clone();
        let (target, quoted) = match &target_token.kind {
            TokenKind::Identifier(name) => (name.clone(), false),
            TokenKind::Text(path) => (path.clone(), true),
            other => {
                return Err(Diagnostic::new(
                    keyword.span(),
                    format!(
                        "bring needs the name of a file, or of a Quill module, but found {}.\n\
                         bring billing uses the functions and types in billing.quill, \
                         next to this file.",
                        describe(other)
                    ),
                )
                .suggest("bring billing"));
            }
        };
        self.advance();
        if self.peek().kind == TokenKind::Dot {
            let stem = target.clone();
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "bring names the file without .quill.\n\
                     bring {stem} brings {stem}.quill. For a file in another folder, \
                     write its path in quotes: bring \"shared/{stem}.quill\"."
                ),
            )
            .suggest(format!("bring {stem}")));
        }
        Ok(Statement::Bring {
            target,
            quoted,
            target_span: target_token.span(),
            span: keyword.span(),
        })
    }

    /// `type Booking`, then one field per indented line: `guests: number where 1..500`.
    fn type_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        let example = "type Booking\n  venue: text\n  guests: number where 1..500";
        if self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "A type is written at the top level of the file, not inside a function.\n\
                 Move it above the function, so every part of the program can use it.",
            ));
        }
        let name_token = self.peek().clone();
        let TokenKind::Identifier(name) = name_token.kind.clone() else {
            return Err(Diagnostic::new(
                keyword.span(),
                "type needs a name, starting with a capital letter.\n\
                 The fields go on the lines below, indented.",
            )
            .suggest(example));
        };
        if !is_type_name(&name) {
            let fixed = capitalize(&name);
            let why = if is_currency(&name) {
                format!("{name} is a currency, so it can't name a type.")
            } else {
                "A type's name starts with a capital letter, so it stands apart from values."
                    .to_string()
            };
            return Err(
                Diagnostic::new(name_token.span(), format!("{why}\nWrite it as {fixed}."))
                    .suggest(format!("type {fixed}")),
            );
        }
        self.advance();
        if is_word(self.peek(), "is") {
            return self.choice_type(keyword.span(), name, name_token.span());
        }
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "The fields of {name} go on the lines below it, one per line, indented.\n\
                     Each field is a name, then :, then its kind."
                ),
            )
            .suggest(format!("type {name}\n  venue: text")));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                name_token.span(),
                format!(
                    "type {name} has no fields.\n\
                     Put each field on the lines below, indented: a name, then :, then its kind."
                ),
            )
            .suggest(format!("type {name}\n  venue: text")));
        }
        self.advance();
        let mut fields: Vec<Param> = Vec::new();
        loop {
            match &self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => {
                    let field = self.type_field()?;
                    if let Some(first) = fields.iter().find(|known| known.name == field.name) {
                        return Err(Diagnostic::new(
                            field.name_span,
                            format!(
                                "{name} already has a field called {}, on line {}.\n\
                                 Each field needs its own name.",
                                field.name, first.name_span.line
                            ),
                        ));
                    }
                    if !self.at_end_of_line() {
                        return Err(Diagnostic::new(
                            self.peek().span(),
                            format!(
                                "Quill expected the line to end after the field {}, but found {}.\n\
                                 Each field of a type goes on its own line.",
                                field.name,
                                describe(&self.peek().kind)
                            ),
                        ));
                    }
                    fields.push(field);
                }
            }
        }
        Ok(Statement::Type {
            name,
            name_span: name_token.span(),
            fields,
            choices: Vec::new(),
            span: keyword.span(),
        })
    }

    /// `type Status is one of pending, paid, refunded`, after the name.
    fn choice_type(
        &mut self,
        span: Span,
        name: String,
        name_span: Span,
    ) -> Result<Statement, Diagnostic> {
        let is = self.advance().clone();
        // The names already written after `is`, so the suggestion keeps them.
        let mut written = Vec::new();
        let mut ahead = 0;
        loop {
            match &self.peek_at(ahead).kind {
                TokenKind::Identifier(word) if word != "one" => written.push(word.clone()),
                TokenKind::Identifier(_) | TokenKind::Of | TokenKind::Comma => {}
                _ => break,
            }
            ahead += 1;
        }
        let example = if written.is_empty() {
            format!("type {name} is one of pending, paid, refunded")
        } else {
            format!("type {name} is one of {}", written.join(", "))
        };
        let one = self.peek().clone();
        if !is_word(&one, "one") || self.peek_at(1).kind != TokenKind::Of {
            return Err(Diagnostic::new(
                is.span(),
                format!(
                    "type {name} is needs one of, then the choices.\n\
                     A choice type lists every value it can be, separated by commas."
                ),
            )
            .suggest(example));
        }
        self.advance();
        let of = self.advance().clone();
        let mut choices: Vec<(String, Span)> = Vec::new();
        loop {
            let token = self.peek().clone();
            let choice = match &token.kind {
                TokenKind::Identifier(choice) => choice.clone(),
                kind => {
                    let at = if choices.is_empty() {
                        of.span()
                    } else {
                        token.span()
                    };
                    let found = if let Some(word) = reserved_word(kind) {
                        format!("{word} is one of Quill's own words, so it can't name a choice.")
                    } else {
                        format!(
                            "Quill expected the name of a choice, but found {}.",
                            describe(kind)
                        )
                    };
                    return Err(Diagnostic::new(
                        at,
                        format!(
                            "{found}\n\
                             The choices of {name} are names, separated by commas: \
                             pending, paid, refunded."
                        ),
                    )
                    .suggest(example));
                }
            };
            if is_type_name(&choice) {
                let lower = choice.to_lowercase();
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "A choice is written in small letters, like {lower}, \
                         so it stands apart from types.\n\
                         Write it as {lower}, and use it as {name}.{lower}."
                    ),
                )
                .suggest(lower));
            }
            if let Some((_, first)) = choices.iter().find(|(known, _)| *known == choice) {
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "{choice} is already a choice of {name}, on line {}.\n\
                         Each choice is written once.",
                        first.line
                    ),
                ));
            }
            self.advance();
            choices.push((choice, token.span()));
            if self.peek().kind == TokenKind::Comma {
                self.advance();
                continue;
            }
            break;
        }
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "The choices of {name} are separated by commas, and the line ends after \
                     the last one, but found {}.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest(example));
        }
        Ok(Statement::Type {
            name,
            name_span,
            fields: Vec::new(),
            choices,
            span,
        })
    }

    /// `require CONDITION` or `ensure CONDITION`, at the top of a function.
    fn contract(&mut self) -> Result<Contract, Diagnostic> {
        let keyword = self.advance().clone();
        let ensure = keyword.kind == TokenKind::Ensure;
        let word = if ensure { "ensure" } else { "require" };
        if self.at_end_of_line() {
            let (what, example) = if ensure {
                (
                    "what is true when the function gives back",
                    "ensure result >= 0",
                )
            } else {
                (
                    "what has to be true when the function is called",
                    "require amount > 0",
                )
            };
            return Err(Diagnostic::new(
                keyword.span(),
                format!("{word} needs a condition: {what}."),
            )
            .suggest(example));
        }
        let condition = self.expression()?;
        let span = cover(
            keyword.span(),
            self.tokens[self.pos.saturating_sub(1)].span(),
        );
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "Quill expected the line to end after `{word} {condition}`, but found {}.\n\
                     Each {word} line holds one condition. Join two with and.",
                    describe(&self.peek().kind)
                ),
            ));
        }
        Ok(Contract {
            ensure,
            condition,
            span,
        })
    }

    fn function_body(&mut self, body: &mut Vec<Statement>) -> Result<(), Diagnostic> {
        loop {
            match &self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => body.push(self.full_statement()?),
            }
        }
        Ok(())
    }

    /// `venue: text` inside a type. A field is always written after a dot or before = or :,
    /// so it may have the name of one of Quill's own words, like `type: text`.
    fn type_field(&mut self) -> Result<Param, Diagnostic> {
        let name_token = self.peek().clone();
        let Some(name) = field_name(&name_token.kind) else {
            return Err(Diagnostic::new(
                name_token.span(),
                format!(
                    "A type's field starts with its name, but found {}.\n\
                     Each field is a name, then :, then its kind.",
                    describe(&name_token.kind)
                ),
            )
            .suggest("venue: text"));
        };
        self.named_kind(name, name_token)
    }

    /// `n: number` inside a function's parentheses.
    fn parameter(&mut self) -> Result<Param, Diagnostic> {
        let name_token = self.peek().clone();
        let TokenKind::Identifier(name) = name_token.kind.clone() else {
            if let Some(word) = reserved_word(&name_token.kind) {
                return Err(Diagnostic::new(
                    name_token.span(),
                    format!(
                        "{word} is one of Quill's own words, so it can't name a parameter.\n\
                         Give the parameter a name that says what it holds, like {word}_given."
                    ),
                ));
            }
            return Err(Diagnostic::new(
                name_token.span(),
                "A parameter is a name, then :, then its kind.\n\
                 fn double(n: number) -> number takes one number.",
            )
            .suggest("n: number"));
        };
        self.named_kind(name, name_token)
    }

    /// The kind after a parameter's or a field's name, and its range.
    fn named_kind(&mut self, name: String, name_token: Token) -> Result<Param, Diagnostic> {
        self.advance();
        if self.peek().kind != TokenKind::Colon {
            return Err(Diagnostic::new(
                name_token.span(),
                format!(
                    "The parameter {name} needs a kind after it.\n\
                     Write {name}: text, {name}: number, {name}: true/false, \
                     or {name}: list of one of those."
                ),
            )
            .suggest(format!("{name}: number")));
        }
        self.advance();
        let kind_span_start = self.peek().span();
        let kind = self.signature_kind()?;
        let kind_span = cover(
            kind_span_start,
            self.tokens[self.pos.saturating_sub(1)].span(),
        );
        let rule = if self.peek().kind == TokenKind::Where {
            Some(self.rule(&name)?)
        } else {
            None
        };
        Ok(Param {
            name,
            name_span: name_token.span(),
            kind,
            kind_span,
            rule,
        })
    }

    /// `where 1..500` after a parameter's kind.
    fn rule(&mut self, name: &str) -> Result<Rule, Diagnostic> {
        let keyword = self.advance().clone();
        let example = format!("{name}: number where 1..500");
        let why = "where gives the smallest and the largest value, with .. between them.";
        if matches!(
            self.peek().kind,
            TokenKind::Comma | TokenKind::RightParen | TokenKind::Newline
        ) {
            return Err(Diagnostic::new(
                keyword.span(),
                format!("where needs a range after it.\n{why}"),
            )
            .suggest(example));
        }
        let low = self.rule_value()?;
        if self.peek().kind != TokenKind::DotDot {
            let found = self.peek();
            return Err(Diagnostic::new(
                found.span(),
                format!(
                    "This range needs .. after {low}, but found {}.\n{why}",
                    describe(&found.kind)
                ),
            )
            .suggest(example));
        }
        let dots = self.advance().clone();
        if matches!(
            self.peek().kind,
            TokenKind::Comma | TokenKind::RightParen | TokenKind::Newline
        ) {
            return Err(Diagnostic::new(
                dots.span(),
                format!(
                    "This range is missing the largest value, after ..\n\
                     where {low}..500 takes {low} through 500, including both ends."
                ),
            )
            .suggest(example));
        }
        let high = self.rule_value()?;
        let span = cover(
            keyword.span(),
            self.tokens[self.pos.saturating_sub(1)].span(),
        );
        Ok(Rule { low, high, span })
    }

    /// One end of a `where` range: a written number or amount of money.
    fn rule_value(&mut self) -> Result<Expr, Diagnostic> {
        let value = self.unary()?;
        if value.written_amount().is_none() {
            return Err(Diagnostic::new(
                value.span,
                format!(
                    "Each end of a where range is a written value, like 1 or 0 USD, \
                     but {value} has to be worked out.\n\
                     For a rule that reads other values, write require under the fn line."
                ),
            ));
        }
        Ok(value)
    }

    /// `text`, `number`, `true/false`, or `list of` one of those.
    fn signature_kind(&mut self) -> Result<SigKind, Diagnostic> {
        self.deeper(Self::signature_kind_inside)
    }

    fn signature_kind_inside(&mut self) -> Result<SigKind, Diagnostic> {
        let token = self.peek().clone();
        let kind = match &token.kind {
            TokenKind::Identifier(name) if name == "text" => {
                self.advance();
                SigKind::Text
            }
            TokenKind::Identifier(name) if name == "number" => {
                self.advance();
                SigKind::Number
            }
            // `whole` is a word only here, so it stays free as a name.
            TokenKind::Identifier(name) if name == "whole" => {
                self.advance();
                if !is_word(self.peek(), "number") {
                    return Err(Diagnostic::new(
                        token.span(),
                        "whole needs number after it.\n\
                         A whole number has nothing after the point, like 3 but not 3.5.",
                    )
                    .suggest("whole number"));
                }
                self.advance();
                SigKind::Whole
            }
            TokenKind::Identifier(name) if name == "int" || name == "integer" => {
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "Quill has no kind called {name}.\n\
                         A number with nothing after the point is a whole number."
                    ),
                )
                .suggest("whole number"));
            }
            TokenKind::Identifier(name) if name == "date" => {
                self.advance();
                SigKind::Date
            }
            TokenKind::Identifier(name) if name == "time" => {
                self.advance();
                SigKind::Time
            }
            TokenKind::True
                if self.peek_at(1).kind == TokenKind::Slash
                    && matches!(self.peek_at(2).kind, TokenKind::False) =>
            {
                self.advance();
                self.advance();
                self.advance();
                SigKind::Bool
            }
            TokenKind::List => {
                self.advance();
                if self.peek().kind != TokenKind::Of {
                    return Err(Diagnostic::new(
                        token.span(),
                        "A list parameter names the kind of its items.\n\
                         Write list of text, list of number, list of true/false, or list of USD.",
                    )
                    .suggest("list of number"));
                }
                self.advance();
                SigKind::List(Box::new(self.signature_kind()?))
            }
            TokenKind::Maybe => {
                self.advance();
                if self.at_end_of_line() {
                    return Err(Diagnostic::new(
                        token.span(),
                        "maybe needs the kind that might be missing.\n\
                         Write maybe number, maybe text, maybe true/false, or maybe USD.",
                    )
                    .suggest("maybe number"));
                }
                SigKind::Maybe(Box::new(self.signature_kind()?))
            }
            TokenKind::Identifier(name) if is_currency(name) => {
                let code = name.clone();
                self.advance();
                SigKind::Money(code)
            }
            // `Age` is a type here. The checker knows every type, so it says when a
            // name like `Usd` that no type writes was meant as a currency.
            TokenKind::Identifier(name) if is_type_name(name) => {
                let name = name.clone();
                self.advance();
                SigKind::Named(name)
            }
            TokenKind::Identifier(name) if currency_letters(name) => {
                let code = name.to_uppercase();
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "A currency is written in capitals, like {code}.\n\
                         {name} is the same three letters, in capitals."
                    ),
                )
                .suggest(code));
            }
            _ => {
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "A kind is text, number, whole number, true/false, a currency like USD, a type like \
                         Booking, maybe one of those, or a list of those, but found {}.\n\
                         A type's name starts with a capital letter.",
                        describe(&token.kind)
                    ),
                )
                .suggest("number"));
            }
        };
        Ok(kind)
    }

    /// `return value`, or `return` on its own.
    fn return_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if self.in_route {
            return Err(Diagnostic::new(
                keyword.span(),
                "A route answers with respond, not return.\n\
                 respond gives the status and what to send, like respond 200, booking.",
            )
            .suggest("respond 200, \"OK\""));
        }
        if !self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "return only goes inside a function, to give a value back.\n\
                 On its own line, use say to show a value.",
            )
            .suggest("say \"Hello\""));
        }
        let value = if self.at_end_of_line() {
            None
        } else {
            Some(self.expression()?)
        };
        Ok(Statement::Return {
            value,
            span: keyword.span(),
        })
    }

    /// `greet("Amina")` as a whole line.
    fn call_statement(&mut self, name: String) -> Result<Statement, Diagnostic> {
        let name_token = self.advance().clone();
        let (args, end) = self.arguments()?;
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "This line calls {name} and then keeps going.\n\
                     A call that gives a value back belongs inside say, check, or =. \
                     A call that does work stands on its own line."
                ),
            )
            .suggest(format!("say {name}()")));
        }
        Ok(Statement::Call {
            name,
            name_span: name_token.span(),
            args,
            span: cover(name_token.span(), end),
            handlers: Vec::new(),
        })
    }

    /// The values inside `(` and `)`, and the span of the closing parenthesis.
    /// The current token is `(`.
    fn arguments(&mut self) -> Result<(Vec<Expr>, Span), Diagnostic> {
        let open = self.peek().clone();
        if open.kind != TokenKind::LeftParen {
            return Err(Diagnostic::new(
                open.span(),
                "A call needs ( after the function's name.\n\
                 double(4) calls double with 4.",
            )
            .suggest("double(4)"));
        }
        self.advance();
        if self.peek().kind == TokenKind::RightParen {
            let close = self.advance().clone();
            return Ok((Vec::new(), close.span()));
        }
        let mut args = Vec::new();
        loop {
            if !starts_value(&self.peek().kind) {
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "A call needs a value here, but found {}.\n\
                         double(4) calls double with 4.",
                        describe(&self.peek().kind)
                    ),
                )
                .suggest("double(4)"));
            }
            args.push(self.expression()?);
            if self.peek().kind == TokenKind::Comma {
                let comma = self.advance().clone();
                if self.peek().kind == TokenKind::RightParen {
                    return Err(Diagnostic::new(
                        comma.span(),
                        "This comma has no value after it.\n\
                         Write the next value, or remove the comma.",
                    ));
                }
                continue;
            }
            if self.peek().kind == TokenKind::RightParen {
                let close = self.advance().clone();
                return Ok((args, close.span()));
            }
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "A call needs ) after its values, but found {}.\n\
                     double(4) calls double with 4.",
                    describe(&self.peek().kind)
                ),
            ));
        }
    }

    fn arm(&mut self) -> Result<Arm, Diagnostic> {
        let (condition, span, written) = if self.peek().kind == TokenKind::Else {
            let token = self.advance();
            (None, token.span(), "else".to_string())
        } else {
            let condition = self.expression()?;
            let span = condition.span;
            let written = condition.to_string();
            (Some(condition), span, written)
        };

        if self.peek().kind != TokenKind::Arrow {
            let found = self.peek();
            let message = if self.at_end_of_line() {
                format!(
                    "This case of the when needs -> after {written}, then what to do.\n\
                     Each case is a condition, then ->, then a statement on the same line."
                )
            } else {
                format!(
                    "This case of the when needs -> after {written}, but found {}.\n\
                     Each case is a condition, then ->, then a statement on the same line.",
                    describe(&found.kind)
                )
            };
            let at = if self.at_end_of_line() {
                span
            } else {
                found.span()
            };
            return Err(Diagnostic::new(at, message).suggest(format!("{written} -> say \"...\"")));
        }
        let arrow = self.advance();
        if self.at_end_of_line() {
            if self.block_follows() {
                let body = self.case_block(arrow.span())?;
                return Ok(Arm {
                    condition,
                    body: Box::new(body),
                    span,
                });
            }
            return Err(Diagnostic::new(
                arrow.span(),
                "-> needs something to do after it.\n\
                 Write the statement on the same line, or indent the lines below it.",
            )
            .suggest(format!("{written} -> say \"...\"")));
        }

        let body = match &self.peek().kind {
            TokenKind::Var => {
                let var = self.advance().clone();
                return Err(self.value_created_in_case(&var));
            }
            TokenKind::Identifier(_) if self.peek_at(1).kind == TokenKind::Equals => {
                let name = self.peek().clone();
                return Err(self.value_created_in_case(&name));
            }
            _ => self.full_statement()?,
        };
        Ok(Arm {
            condition,
            body: Box::new(body),
            span,
        })
    }

    /// Whether indented lines come next, after the end of this line.
    fn block_follows(&self) -> bool {
        let mut offset = 0;
        while self.peek_at(offset).kind == TokenKind::Newline {
            offset += 1;
        }
        self.peek_at(offset).kind == TokenKind::Indent
    }

    /// The indented lines under a case that ends with `->`.
    fn case_block(&mut self, arrow: Span) -> Result<Statement, Diagnostic> {
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        self.advance(); // Indent
        let mut body = Vec::new();
        loop {
            let token = self.peek();
            match &token.kind {
                TokenKind::Newline => {
                    self.advance();
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                TokenKind::Fn
                | TokenKind::Route
                | TokenKind::Type
                | TokenKind::Bring
                | TokenKind::Permit
                | TokenKind::Allow => {
                    let word = token.kind.to_string();
                    return Err(Diagnostic::new(
                        token.span(),
                        format!(
                            "{word} can't go inside a case.\n\
                             The lines under -> are steps to run. Write {word} at the left \
                             edge, outside the when."
                        ),
                    ));
                }
                _ => body.push(self.full_statement()?),
            }
        }
        Ok(Statement::Block { body, span: arrow })
    }

    /// `transaction "data/shop.db"`, then the indented lines, then an optional
    /// `on DatabaseFailed` written at the same column as `transaction`.
    fn transaction_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        let example = "transaction \"data/shop.db\"\n  change(\"data/shop.db\", \"...\")\non DatabaseFailed -> say \"Nothing was saved.\"";
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                "transaction needs the database it changes, in quotes, after the word.\n\
                 Its lines go below it, indented.",
            )
            .suggest("transaction \"data/shop.db\""));
        }
        let target = self.expression()?;
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "transaction {target} is followed by {}, but the lines of the transaction go below it.\n\
                     Write the database alone on the line, then indent the changes.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest(format!("transaction {target}")));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                keyword.span(),
                "This transaction has no lines.\n\
                 The changes go on the lines below it, indented.",
            )
            .suggest(example));
        }
        self.advance(); // Indent
        let mut body = Vec::new();
        loop {
            let token = self.peek();
            match &token.kind {
                TokenKind::Newline => {
                    self.advance();
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                TokenKind::Fn
                | TokenKind::Route
                | TokenKind::Type
                | TokenKind::Bring
                | TokenKind::Permit
                | TokenKind::Allow
                | TokenKind::Transaction => {
                    let word = token.kind.to_string();
                    return Err(Diagnostic::new(
                        token.span(),
                        format!(
                            "{word} can't go inside a transaction.\n\
                             The lines under a transaction are its changes. Write {word} at the \
                             left edge, outside the transaction."
                        ),
                    ));
                }
                _ => body.push(self.full_statement()?),
            }
        }
        if body.is_empty() {
            return Err(Diagnostic::new(
                keyword.span(),
                "This transaction has no lines.\n\
                 The changes go on the lines below it, indented.",
            )
            .suggest(example));
        }
        // The `on` line sits at the transaction's own column, so it follows the block
        // directly. Without one, the lines after the block are left for the caller.
        let saved = self.pos;
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        let handler = if self.peek().kind == TokenKind::On {
            Some(self.handler()?)
        } else {
            self.pos = saved;
            None
        };
        Ok(Statement::Transaction {
            target,
            body,
            handler,
            span: keyword.span(),
        })
    }

    /// `when` in the place of a value, with indented cases that each give one.
    fn when_value(&mut self) -> Result<Expr, Diagnostic> {
        let when = self.advance().clone();
        let example = "label = when\n                 score >= 50 -> \"Pass\"\n                 else -> \"Fail\"";
        if !self.at_end_of_line() {
            return self.when_of_value(when);
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                when.span(),
                "This when has no cases.\n\
                 Its cases go on the lines below it, indented further than the line with when.",
            )
            .suggest(example));
        }
        self.advance();
        let mut arms: Vec<ValueArm> = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                    continue;
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => {}
            }
            let arm = self.value_arm()?;
            if arms.last().is_some_and(|last| last.condition.is_none()) {
                return Err(Diagnostic::new(
                    arm.span,
                    "This case comes after else, so it can never be chosen.\n\
                     else catches everything the cases above it didn't, so it must be last.",
                ));
            }
            arms.push(arm);
        }
        if arms.last().is_some_and(|last| last.condition.is_some()) {
            return Err(Diagnostic::new(
                when.span(),
                "A when that gives a value needs else as its last case.\n\
                 Without else, no case might be true, and there would be no value.",
            )
            .suggest("else -> \"...\""));
        }
        let span = when.span();
        Ok(Expr {
            kind: ExprKind::When(arms),
            span,
        })
    }

    /// `when status` in the place of a value, with cases `paid -> "done"`, or
    /// `found price -> price` and `missing -> 0` for a maybe.
    fn when_of_value(&mut self, when: Token) -> Result<Expr, Diagnostic> {
        let subject = self.expression()?;
        let example = format!("when {subject}\n  paid -> \"done\"\n  else -> \"waiting\"");
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "when {subject} gives a value, and its cases go on the lines below it.\n\
                     Each case is a choice, or found and missing for a maybe, then ->, then the value."
                ),
            )
            .suggest(example));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                when.span(),
                "This when has no cases.\n\
                 Its cases go on the lines below it, indented further than the line with when.",
            )
            .suggest(example));
        }
        self.advance();
        let mut arms = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                    continue;
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => {}
            }
            let (case, span, written) = self.catch_case()?;
            if self.peek().kind != TokenKind::Arrow {
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "{written} needs ->, then the value it gives.\n\
                         {written} -> \"...\"."
                    ),
                )
                .suggest(format!("{written} -> \"...\"")));
            }
            let arrow = self.advance().clone();
            if self.at_end_of_line() {
                return Err(Diagnostic::new(
                    arrow.span(),
                    "-> needs the value this case gives, on the same line.",
                )
                .suggest(format!("{written} -> \"...\"")));
            }
            if starts_statement(&self.peek().kind) {
                let word = describe(&self.peek().kind);
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "This when gives a value, so each case gives a value after ->, not {word}.\n\
                         To run a statement in each case instead, put when on its own line."
                    ),
                )
                .suggest(format!("{written} -> \"...\"")));
            }
            let value = self.expression()?;
            if !self.at_end_of_line() {
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "Quill expected the case to end after {value}, but found {}.\n\
                         Each case gives one value.",
                        describe(&self.peek().kind)
                    ),
                ));
            }
            arms.push(Catch {
                case,
                body: Box::new(Statement::Give {
                    value,
                    span: arrow.span(),
                }),
                span,
            });
        }
        if arms.is_empty() {
            return Err(Diagnostic::new(when.span(), "This when has no cases.").suggest(example));
        }
        Ok(Expr {
            span: when.span(),
            kind: ExprKind::WhenOf {
                subject: Box::new(subject),
                arms,
            },
        })
    }

    /// `condition -> value` or `else -> value`, in a when that gives a value.
    fn value_arm(&mut self) -> Result<ValueArm, Diagnostic> {
        let (condition, span, written) = if self.peek().kind == TokenKind::Else {
            let token = self.advance();
            (None, token.span(), "else".to_string())
        } else {
            let condition = self.expression()?;
            let span = condition.span;
            let written = condition.to_string();
            (Some(condition), span, written)
        };
        if self.peek().kind != TokenKind::Arrow {
            let at = if self.at_end_of_line() {
                span
            } else {
                self.peek().span()
            };
            return Err(Diagnostic::new(
                at,
                format!(
                    "This case needs -> after {written}, then the value it gives.\n\
                     Each case is a condition, then ->, then a value on the same line."
                ),
            )
            .suggest(format!("{written} -> \"...\"")));
        }
        let arrow = self.advance();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                arrow.span(),
                "-> needs the value this case gives, on the same line.",
            )
            .suggest(format!("{written} -> \"...\"")));
        }
        if starts_statement(&self.peek().kind) {
            let word = describe(&self.peek().kind);
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "This when gives a value, so each case gives a value after ->, not {word}.\n\
                     To run a statement in each case instead, put when on its own line."
                ),
            )
            .suggest(format!("{written} -> \"...\"")));
        }
        let value = self.expression()?;
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "Quill expected the case to end after `{written} -> {value}`, but found {}.\n\
                     Each case gives one value.",
                    describe(&self.peek().kind)
                ),
            ));
        }
        Ok(ValueArm {
            condition,
            value,
            span,
        })
    }

    /// `name = value` or `var name = value` after `->`, which isn't allowed.
    fn value_created_in_case(&mut self, start: &Token) -> Diagnostic {
        let name = match &self.peek().kind {
            TokenKind::Identifier(name) => name.clone(),
            _ => "name".to_string(),
        };
        // Skip `name =` to read the value for the suggestion.
        self.advance();
        self.advance();
        let value = match self.expression() {
            Ok(value) => value.to_string(),
            Err(_) => "...".to_string(),
        };
        Diagnostic::new(
            start.span(),
            format!(
                "A case of a when can't create a new value.\n\
                 {name} would only exist when this case runs. Create it before the when \
                 with var {name} = ..., then change it here with set."
            ),
        )
        .suggest(format!("set {name} = {value}"))
    }

    fn expression(&mut self) -> Result<Expr, Diagnostic> {
        self.beside(Self::expression_inside)
    }

    fn expression_inside(&mut self) -> Result<Expr, Diagnostic> {
        let value = self.or()?;
        let value = self.changed_copy(value)?;
        self.filters(value)
    }

    /// `booking with paid = true, fee = 0 USD`, after the record. Anything else is left
    /// as it is.
    fn changed_copy(&mut self, record: Expr) -> Result<Expr, Diagnostic> {
        let changes = self.peek().kind == TokenKind::With && self.field_after_comma();
        if !changes {
            return Ok(record);
        }
        let with = self.advance().clone();
        let mut fields = vec![self.record_field()?];
        while self.peek().kind == TokenKind::Comma {
            let comma = self.advance().clone();
            if !self.field_ahead(0) {
                return Err(Diagnostic::new(
                    comma.span(),
                    "This comma has no field after it.\n\
                     After with, each change is a field's name, then =, then its new value.",
                ));
            }
            fields.push(self.record_field()?);
        }
        self.reject_duplicate_fields(&fields)?;
        Ok(Expr {
            span: cover(record.span, fields.last().unwrap().value.span),
            kind: ExprKind::With {
                record: Box::new(record),
                fields,
                with_span: with.span(),
            },
        })
    }

    /// `students where score >= 50`, and any further `where` or `sorted by` after it.
    fn filters(&mut self, mut list: Expr) -> Result<Expr, Diagnostic> {
        loop {
            self.step(list.span)?;
            if is_word(self.peek(), "sorted") {
                list = self.sorted(list)?;
                continue;
            }
            if self.peek().kind != TokenKind::Where {
                return Ok(list);
            }
            let keyword = self.advance().clone();
            let outside = std::mem::replace(&mut self.in_where, true);
            if !self.operand_ahead() {
                let problem = Diagnostic::new(
                    keyword.span(),
                    format!(
                        "where needs a condition after it.\n\
                         roster where score >= 50 keeps the records whose score is 50 or more. \
                         In a list with no records, {IT} is each item: prices where {IT} > 100."
                    ),
                );
                // `prices where > 100`, with it left out.
                let compares = Comparison::from_token(&self.peek().kind);
                let fixed = compares.and_then(|op| {
                    self.advance();
                    let right = self.sum().ok()?;
                    Some(format!("{list} where {IT} {} {right}", op.symbol()))
                });
                return Err(
                    problem.suggest(fixed.unwrap_or_else(|| format!("{list} where score >= 50")))
                );
            }
            let condition = self.or();
            self.in_where = outside;
            let condition = condition?;
            list = Expr {
                span: cover(list.span, condition.span),
                kind: ExprKind::Where {
                    list: Box::new(list),
                    condition: Box::new(condition),
                    where_span: keyword.span(),
                },
            };
        }
    }

    /// `roster sorted by fee`, `roster sorted by highest fee`, or `sorted by lowest fee`;
    /// for a list with no records, `prices sorted` or `prices sorted by highest`.
    fn sorted(&mut self, list: Expr) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if !is_word(self.peek(), "by") {
            // `roster sorted fee`, with by left out.
            if let TokenKind::Identifier(next) = &self.peek().kind {
                if next != "to" {
                    return Err(Diagnostic::new(
                        keyword.span(),
                        format!(
                            "sorted needs by before what to put in order.\n\
                             {list} sorted by {next} says what the order follows."
                        ),
                    )
                    .suggest(format!("{list} sorted by {next}")));
                }
            }
            return Ok(Expr {
                span: cover(list.span, keyword.span()),
                kind: ExprKind::Sorted {
                    list: Box::new(list),
                    field: None,
                    field_span: keyword.span(),
                    highest: false,
                    sorted_span: keyword.span(),
                },
            });
        }
        self.advance();
        // In `sorted by highest where ...` highest is the field, and where goes on.
        let order_word = match &self.peek_at(1).kind {
            TokenKind::Where
            | TokenKind::With
            | TokenKind::At
            | TokenKind::And
            | TokenKind::Or
            | TokenKind::In
            | TokenKind::As => false,
            kind => field_name(kind).is_some(),
        };
        let highest = if order_word && is_word(self.peek(), "highest") {
            self.advance();
            true
        } else {
            if order_word && is_word(self.peek(), "lowest") {
                self.advance();
            }
            false
        };
        let field_token = self.peek().clone();
        let Some(field) = field_name(&field_token.kind) else {
            return Err(Diagnostic::new(
                field_token.span(),
                format!(
                    "sorted by needs the name of a field, but found {}.\n\
                     {list} sorted by fee puts the lowest fee first. \
                     A list of numbers or text needs no field: prices sorted.",
                    describe(&field_token.kind)
                ),
            )
            .suggest(format!("{list} sorted by fee")));
        };
        self.advance();
        Ok(Expr {
            span: cover(list.span, field_token.span()),
            kind: ExprKind::Sorted {
                list: Box::new(list),
                field: Some(field),
                field_span: field_token.span(),
                highest,
                sorted_span: keyword.span(),
            },
        })
    }

    /// `contains`, `starts with`, or `ends with` after a value.
    fn text_test(&self) -> Option<TextTool> {
        if is_word(self.peek(), "contains") && starts_value(&self.peek_at(1).kind) {
            return Some(TextTool::Contains);
        }
        if self.peek_at(1).kind == TokenKind::With {
            if is_word(self.peek(), "starts") {
                return Some(TextTool::StartsWith);
            }
            if is_word(self.peek(), "ends") {
                return Some(TextTool::EndsWith);
            }
        }
        None
    }

    /// `name contains "Dr"`, `code starts with "INV"`, `file ends with ".csv"`.
    fn text_test_expr(&mut self, left: Expr, tool: TextTool) -> Result<Expr, Diagnostic> {
        let word = self.advance().clone();
        if tool != TextTool::Contains {
            self.advance();
        }
        if !starts_value(&self.peek().kind) {
            let meaning = match tool {
                TextTool::StartsWith => format!("{left} begins with that text"),
                TextTool::EndsWith => format!("{left} finishes with that text"),
                _ => format!("that text is somewhere in {left}"),
            };
            return Err(Diagnostic::new(
                word.span(),
                format!(
                    "{} needs the text to look for after it.\n\
                     {left} {} \"Dr\" is true when {meaning}.",
                    tool.word(),
                    tool.word()
                ),
            )
            .suggest(format!("{left} {} \"Dr\"", tool.word())));
        }
        let right = self.sum()?;
        Ok(Expr {
            span: cover(left.span, right.span),
            kind: ExprKind::Tool {
                tool,
                value: Box::new(left),
                args: vec![right],
                word_span: word.span(),
            },
        })
    }

    /// A text tool that starts a value: `trim name`, `length of name`, `join names with ", "`,
    /// or `replace "-" with " " in code`. Right against `(`, as in `trim(x)`, the word calls a
    /// function of that name; `trim (x)`, with a space, is the tool. Followed by anything
    /// else that is not a value, the word is a name.
    fn text_tool_at(&self) -> Option<TextTool> {
        let word_token = self.peek();
        let TokenKind::Identifier(word) = &word_token.kind else {
            return None;
        };
        let next_token = self.peek_at(1);
        let next = &next_token.kind;
        if word == "length" {
            return (*next == TokenKind::Of).then_some(TextTool::Length);
        }
        let call = *next == TokenKind::LeftParen
            && next_token.line == word_token.line
            && next_token.column == word_token.column + word_token.length;
        if !starts_value(next) || call || *next == TokenKind::Minus {
            return None;
        }
        match word.as_str() {
            "trim" => Some(TextTool::Trim),
            "uppercase" => Some(TextTool::Uppercase),
            "lowercase" => Some(TextTool::Lowercase),
            "join" => Some(TextTool::Join),
            "replace" => Some(TextTool::Replace),
            _ => None,
        }
    }

    fn text_tool_expr(&mut self, tool: TextTool) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if tool == TextTool::Length {
            self.advance();
        }
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                format!(
                    "{} needs the text after it.\n\
                     {} name works on the text in name.",
                    tool.word(),
                    tool.word()
                ),
            )
            .suggest(format!("{} name", tool.word())));
        }
        let first = self.unary()?;
        let (value, args) = match tool {
            TextTool::Join => {
                let with = self.expect_text_word(
                    TokenKind::With,
                    "with",
                    format!("join {first} needs with and the text to put between the items.\njoin names with \", \" puts a comma and a space between them."),
                    format!("join {first} with \", \""),
                )?;
                (first, vec![with])
            }
            TextTool::Replace => {
                let saved = self.no_zone;
                self.no_zone = true;
                let new = self.expect_text_word(
                    TokenKind::With,
                    "with",
                    format!("replace {first} needs with and the new text, then in and the text to change.\nreplace \"-\" with \" \" in code changes every - in code to a space."),
                    format!("replace {first} with \" \" in code"),
                );
                self.no_zone = saved;
                let new = new?;
                let text = self.expect_text_word(
                    TokenKind::In,
                    "in",
                    format!("replace {first} with {new} needs in and the text to change.\nreplace \"-\" with \" \" in code changes every - in code to a space."),
                    format!("replace {first} with {new} in code"),
                )?;
                (text, vec![first, new])
            }
            _ => (first, Vec::new()),
        };
        let end = self.tokens[self.pos.saturating_sub(1)].span();
        Ok(Expr {
            span: cover(keyword.span(), end),
            kind: ExprKind::Tool {
                tool,
                value: Box::new(value),
                args,
                word_span: keyword.span(),
            },
        })
    }

    /// `with` or `in` inside a text tool, then the value after it.
    fn expect_text_word(
        &mut self,
        kind: TokenKind,
        word: &str,
        message: String,
        suggestion: String,
    ) -> Result<Expr, Diagnostic> {
        if self.peek().kind != kind {
            return Err(Diagnostic::new(self.peek().span(), message).suggest(suggestion));
        }
        let token = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                token.span(),
                format!("{word} needs a value after it.\n{message}"),
            )
            .suggest(suggestion));
        }
        self.unary()
    }

    /// `count of roster`: how many items the list has.
    fn count_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let of_token = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                of_token.span(),
                format!(
                    "count of needs the list after it, but found {}.\n\
                     count of roster is how many records roster has.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest("count of roster"));
        }
        let list = self.unary()?;
        let list = self.filters(list)?;
        if let Some((by, by_span)) = self.group_by("count of orders by status")? {
            return Ok(Expr {
                span: cover(keyword.span(), by_span),
                kind: ExprKind::Grouped {
                    amount: None,
                    average: false,
                    by,
                    by_span,
                    list: Box::new(list),
                },
            });
        }
        Ok(Expr {
            span: cover(keyword.span(), list.span),
            kind: ExprKind::Count {
                of_span: of_token.span(),
                list: Box::new(list),
            },
        })
    }

    /// `by status` after `sum fee of orders` or `count of orders`: the field to group by.
    /// Inside the amount of `split`, `by` belongs to the `split`.
    fn group_by(&mut self, example: &str) -> Result<Option<(String, Span)>, Diagnostic> {
        if self.splitting || !is_word(self.peek(), "by") {
            return Ok(None);
        }
        let by = self.advance().clone();
        let field_token = self.peek().clone();
        let Some(field) = field_name(&field_token.kind) else {
            return Err(Diagnostic::new(
                by.span(),
                format!(
                    "by needs the field to group by, but found {}.\n\
                     {example} gives one row for each status.",
                    describe(&field_token.kind)
                ),
            )
            .suggest(example));
        };
        self.advance();
        Ok(Some((field, field_token.span())))
    }

    /// `first of orders where id == 7`: the first item, or missing.
    fn first_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let of_token = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                of_token.span(),
                format!(
                    "first of needs the list after it, but found {}.\n\
                     first of orders where id == 7 is the first order whose id is 7.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest("first of orders where id == 7"));
        }
        let list = self.unary()?;
        let list = self.filters(list)?;
        Ok(Expr {
            span: cover(keyword.span(), list.span),
            kind: ExprKind::First {
                of_span: of_token.span(),
                list: Box::new(list),
            },
        })
    }

    /// `bearer of request`: the token after Authorization: Bearer, or missing.
    fn bearer_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let of_token = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                of_token.span(),
                format!(
                    "bearer of needs the request after it, but found {}.\n\
                     bearer of request is the token after Authorization: Bearer.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest("bearer of request"));
        }
        let request = self.unary()?;
        Ok(Expr {
            span: cover(keyword.span(), request.span),
            kind: ExprKind::Bearer {
                of_span: of_token.span(),
                request: Box::new(request),
                word_span: keyword.span(),
            },
        })
    }

    /// `random 1..100`: a whole number from low through high.
    fn random_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "random needs a range after it: the smallest, .., then the largest.\n\
                 random 1..100 draws a whole number from 1 through 100.",
            )
            .suggest("random 1..100"));
        }
        let low = self.sum()?;
        if self.peek().kind != TokenKind::DotDot {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "random needs .. between the smallest and the largest, but found {}.\n\
                     random 1..100 draws a whole number from 1 through 100.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest(format!("random {low}..{low}")));
        }
        let dots = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                dots.span(),
                "This random range is missing the largest number, after ..\n\
                 random 1..100 draws a whole number from 1 through 100.",
            )
            .suggest(format!("random {low}..{low}")));
        }
        let high = self.sum()?;
        Ok(Expr {
            span: cover(keyword.span(), high.span),
            kind: ExprKind::Random {
                low: Box::new(low),
                high: Box::new(high),
                word_span: keyword.span(),
            },
        })
    }

    /// `pick from names`: one item from a list.
    fn pick_from_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        self.advance(); // from
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "pick from needs a list after it.\n\
                 pick from names chooses one name from the list.",
            )
            .suggest("pick from names"));
        }
        let list = self.unary()?;
        Ok(Expr {
            span: cover(keyword.span(), list.span),
            kind: ExprKind::PickFrom {
                list: Box::new(list),
                word_span: keyword.span(),
            },
        })
    }

    /// `hash secret`: SHA-256 of the text as hex.
    /// `today` or `now`, with `in ZONE` for the date or time in that zone.
    fn today_or_now(&mut self, part: ClockPart) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let keyword_word = if part == ClockPart::Today {
            "today"
        } else {
            "now"
        };
        let mut args = Vec::new();
        let mut span = keyword.span();
        if self.peek().kind == TokenKind::In {
            let word = self.advance().clone();
            if !starts_value(&self.peek().kind) {
                return Err(Diagnostic::new(
                    word.span(),
                    format!(
                        "in needs the name of a time zone after it.\n\
                         {keyword_word} in \"Asia/Dubai\" is the {} in Dubai.",
                        if part == ClockPart::Today {
                            "date"
                        } else {
                            "time"
                        }
                    ),
                )
                .suggest(format!("{keyword_word} in \"Asia/Dubai\"")));
            }
            let zone = self.unary_value()?;
            span = cover(span, zone.span);
            args.push(zone);
        }
        Ok(Expr {
            span,
            kind: ExprKind::Clock {
                part,
                args,
                word_span: keyword.span(),
            },
        })
    }

    /// `date "2026-12-04"`, `time "2026-12-04 18:30"`, or `time "..." in "Asia/Dubai"`.
    fn clock_literal(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let is_time = is_word(&keyword, "time");
        let saved = self.no_zone;
        self.no_zone = true;
        let text = self.unary_value();
        self.no_zone = saved;
        let text = text?;
        let mut span = cover(keyword.span(), text.span);
        let mut args = vec![text];
        if is_time && self.peek().kind == TokenKind::In && starts_value(&self.peek_at(1).kind) {
            self.advance();
            let zone = self.unary_value()?;
            span = cover(span, zone.span);
            args.push(zone);
        }
        Ok(Expr {
            span,
            kind: ExprKind::Clock {
                part: if is_time {
                    ClockPart::Time
                } else {
                    ClockPart::Date
                },
                args,
                word_span: keyword.span(),
            },
        })
    }

    /// `days between start and end`: how many whole days from one to the other.
    fn between_expr(&mut self) -> Result<Expr, Diagnostic> {
        let unit_token = self.advance().clone();
        let TokenKind::Identifier(word) = unit_token.kind.clone() else {
            unreachable!("between_expr starts at a unit word");
        };
        let unit = Unit::from_word(&word).unwrap_or(Unit::Day);
        self.advance(); // between
        let from = self.sum()?;
        if self.peek().kind != TokenKind::And {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "{word} between needs and between the two values.\n\
                     {word} between start and end counts from start to end."
                ),
            )
            .suggest(format!("{word} between {from} and end")));
        }
        self.advance();
        let to = self.sum()?;
        if !unit.counts_between() {
            return Err(Diagnostic::new(
                unit_token.span(),
                format!(
                    "Quill counts days, hours, minutes or seconds between two values, not {word}.\n\
                     A month or a year has no fixed length. Count the days instead."
                ),
            )
            .suggest(format!("days between {from} and {to}")));
        }
        Ok(Expr {
            span: cover(unit_token.span(), to.span),
            kind: ExprKind::Clock {
                part: ClockPart::Between(unit),
                args: vec![from, to],
                word_span: unit_token.span(),
            },
        })
    }

    fn hash_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "hash needs the text after it.\n\
                 hash secret turns that text into 64 hex letters.",
            )
            .suggest("hash secret"));
        }
        let value = self.unary()?;
        Ok(Expr {
            span: cover(keyword.span(), value.span),
            kind: ExprKind::Hash {
                value: Box::new(value),
                word_span: keyword.span(),
            },
        })
    }

    /// `average fee of roster`: the sum of that field, divided by how many there are.
    fn average_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        // `average of of events` reads a field named `of`.
        if self.peek().kind == TokenKind::Of && self.peek_at(1).kind != TokenKind::Of {
            return self.total_expr(&keyword, true);
        }
        let field_token = self.advance().clone();
        let Some(field) = field_name(&field_token.kind) else {
            return Err(Diagnostic::new(
                field_token.span(),
                "average needs the name of the amount.\n\
                 average fee of roster is the fee of a typical record.",
            )
            .suggest("average fee of roster"));
        };
        if self.peek().kind != TokenKind::Of {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "average {field} needs of before the list.\n\
                     average of prices is the average of the numbers in prices. \
                     average fee of roster is the fee of a typical record."
                ),
            )
            .suggest(format!("average of {field}")));
        }
        let of_token = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                of_token.span(),
                format!(
                    "of needs the list after it, but found {}.\n\
                     average {field} of roster reads that field of each record.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest(format!("average {field} of roster")));
        }
        let list = self.unary()?;
        let list = self.filters(list)?;
        let example = format!("average {field} of orders by status");
        if let Some((by, by_span)) = self.group_by(&example)? {
            return Ok(Expr {
                span: cover(keyword.span(), by_span),
                kind: ExprKind::Grouped {
                    amount: Some((field, field_token.span())),
                    average: true,
                    by,
                    by_span,
                    list: Box::new(list),
                },
            });
        }
        Ok(Expr {
            span: cover(keyword.span(), list.span),
            kind: ExprKind::Average {
                field,
                field_span: field_token.span(),
                of_span: of_token.span(),
                list: Box::new(list),
            },
        })
    }

    fn or(&mut self) -> Result<Expr, Diagnostic> {
        self.beside(Self::or_inside)
    }

    fn or_inside(&mut self) -> Result<Expr, Diagnostic> {
        let mut left = self.and()?;
        while self.peek().kind == TokenKind::Or {
            let op = self.advance();
            self.expect_operand(op)?;
            let right = self.and()?;
            self.step(op.span())?;
            left = logic(Logic::Or, left, right, op.span());
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, Diagnostic> {
        self.beside(Self::and_inside)
    }

    fn and_inside(&mut self) -> Result<Expr, Diagnostic> {
        let mut left = self.not()?;
        while self.peek().kind == TokenKind::And {
            let op = self.advance();
            self.expect_operand(op)?;
            let right = self.not()?;
            self.step(op.span())?;
            left = logic(Logic::And, left, right, op.span());
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Expr, Diagnostic> {
        if self.peek().kind != TokenKind::Not {
            return self.comparison();
        }
        let not = self.advance();
        self.expect_operand(not)?;
        let inner = self.deeper(Self::not)?;
        Ok(Expr {
            span: cover(not.span(), inner.span),
            kind: ExprKind::Not(Box::new(inner)),
        })
    }

    fn comparison(&mut self) -> Result<Expr, Diagnostic> {
        let left = self.sum()?;
        if let Some(tool) = self.text_test() {
            return self.text_test_expr(left, tool);
        }
        let Some(op) = Comparison::from_token(&self.peek().kind) else {
            return Ok(left);
        };
        let op_token = self.advance();
        self.expect_operand(op_token)?;
        let right = self.sum()?;

        if let Some(second) = Comparison::from_token(&self.peek().kind) {
            let second_token = self.advance();
            let suggestion = match self.sum() {
                Ok(third) => Some(format!(
                    "{left} {} {right} and {right} {} {third}",
                    op.symbol(),
                    second.symbol()
                )),
                Err(_) => None,
            };
            let problem = Diagnostic::new(
                second_token.span(),
                "Quill compares two values at a time.\n\
                 To check more than one thing, join the comparisons with and.",
            );
            return Err(match suggestion {
                Some(suggestion) => problem.suggest(suggestion),
                None => problem,
            });
        }

        Ok(Expr {
            span: cover(left.span, right.span),
            kind: ExprKind::Compare {
                op,
                left: Box::new(left),
                right: Box::new(right),
                op_span: op_token.span(),
            },
        })
    }

    fn sum(&mut self) -> Result<Expr, Diagnostic> {
        self.beside(Self::sum_inside)
    }

    fn sum_inside(&mut self) -> Result<Expr, Diagnostic> {
        let mut left = self.product()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => Arithmetic::Add,
                TokenKind::Minus => Arithmetic::Subtract,
                _ => return Ok(left),
            };
            let op_token = self.advance();
            self.expect_operand(op_token)?;
            let right = self.product()?;
            self.step(op_token.span())?;
            left = arithmetic(op, left, right, op_token.span());
        }
    }

    fn product(&mut self) -> Result<Expr, Diagnostic> {
        self.beside(Self::product_inside)
    }

    fn product_inside(&mut self) -> Result<Expr, Diagnostic> {
        let mut left = self.unary()?;
        loop {
            if self.peek().kind == TokenKind::Percent && self.peek_at(1).kind == TokenKind::Of {
                let percent_token = self.advance().clone();
                self.advance();
                if !starts_value(&self.peek().kind) {
                    return Err(Diagnostic::new(
                        percent_token.span(),
                        format!(
                            "{left}% of needs the value it is a part of.\n\
                             20% of fee is a fifth of the fee."
                        ),
                    )
                    .suggest(format!("{left}% of fee")));
                }
                let of = self.unary()?;
                self.step(percent_token.span())?;
                left = Expr {
                    span: cover(left.span, of.span),
                    kind: ExprKind::Percent {
                        percent: Box::new(left),
                        of: Box::new(of),
                        percent_span: percent_token.span(),
                    },
                };
                continue;
            }
            let op = match self.peek().kind {
                TokenKind::Star => Arithmetic::Multiply,
                TokenKind::Slash => Arithmetic::Divide,
                TokenKind::Percent => Arithmetic::Remainder,
                _ => return Ok(left),
            };
            let op_token = self.advance();
            self.expect_operand(op_token)?;
            let right = self.unary()?;
            self.step(op_token.span())?;
            left = arithmetic(op, left, right, op_token.span());
        }
    }

    fn unary(&mut self) -> Result<Expr, Diagnostic> {
        if self.peek().kind != TokenKind::Minus {
            return self.unary_value();
        }
        let minus = self.advance();
        self.expect_operand(minus)?;
        let inner = self.deeper(Self::unary)?;
        Ok(Expr {
            span: cover(minus.span(), inner.span),
            kind: ExprKind::Negate(Box::new(inner)),
        })
    }

    /// A value, including `.field` and `at`, but not a leading minus.
    fn unary_value(&mut self) -> Result<Expr, Diagnostic> {
        self.deeper(Self::unary_value_inside)
    }

    fn unary_value_inside(&mut self) -> Result<Expr, Diagnostic> {
        let expr = self.primary()?;
        self.postfix(expr)
    }

    /// `.field` and `at position` after a value.
    fn postfix(&mut self, mut expr: Expr) -> Result<Expr, Diagnostic> {
        loop {
            self.step(expr.span)?;
            match self.peek().kind {
                // `body as Booking` reads JSON text as a kind. It is a call that can fail
                // with Invalid, so `on` and `try` work on it like on any call.
                TokenKind::As if !self.asking => {
                    let keyword = self.advance().clone();
                    if self.at_end_of_line() {
                        return Err(Diagnostic::new(
                            keyword.span(),
                            format!(
                                "as needs the kind to read {expr} as.\n\
                                 body as Booking reads JSON text as a Booking."
                            ),
                        )
                        .suggest(format!("{expr} as Booking")));
                    }
                    let kind = self.signature_kind()?;
                    let end = self.tokens[self.pos.saturating_sub(1)].span();
                    expr = Expr {
                        span: cover(expr.span, end),
                        kind: ExprKind::Call {
                            name: format!("{AS}{}", kind.written()),
                            name_span: cover(keyword.span(), end),
                            args: vec![expr],
                        },
                    };
                }
                // `3 days`: a count and its unit.
                TokenKind::Identifier(ref word) if Unit::from_word(word).is_some() => {
                    let unit = Unit::from_word(word).unwrap_or(Unit::Day);
                    let word_token = self.advance().clone();
                    expr = Expr {
                        span: cover(expr.span, word_token.span()),
                        kind: ExprKind::Clock {
                            part: ClockPart::Duration(unit),
                            args: vec![expr],
                            word_span: word_token.span(),
                        },
                    };
                }
                // `moment in "Europe/London"`: the same moment, shown in another zone.
                TokenKind::In if !self.no_zone && starts_value(&self.peek_at(1).kind) => {
                    let word = self.advance().clone();
                    let zone = self.unary_value()?;
                    expr = Expr {
                        span: cover(expr.span, zone.span),
                        kind: ExprKind::Clock {
                            part: ClockPart::InZone,
                            args: vec![expr, zone],
                            word_span: word.span(),
                        },
                    };
                }
                TokenKind::LeftParen => {
                    let ExprKind::Name(name) = expr.kind.clone() else {
                        return Err(Diagnostic::new(
                            self.peek().span(),
                            "A call starts with the function's name, then (.\n\
                             double(4) calls double with 4.",
                        )
                        .suggest("double(4)"));
                    };
                    let name_span = expr.span;
                    let (args, end) = self.arguments()?;
                    expr = Expr {
                        span: cover(name_span, end),
                        kind: ExprKind::Call {
                            name,
                            name_span,
                            args,
                        },
                    };
                }
                TokenKind::Dot => {
                    let dot = self.advance().clone();
                    let field = self.peek().clone();
                    let Some(name) = field_name(&field.kind) else {
                        return Err(Diagnostic::new(
                            dot.span(),
                            format!(
                                "A dot needs the field's name after it, but found {}.\n\
                                 A record's fields have names: address.city.",
                                describe(&field.kind)
                            ),
                        )
                        .suggest("address.city"));
                    };
                    self.advance();
                    expr = Expr {
                        span: cover(expr.span, field.span()),
                        kind: ExprKind::Field {
                            record: Box::new(expr),
                            name,
                            name_span: field.span(),
                        },
                    };
                }
                TokenKind::At => {
                    let at = self.advance().clone();
                    if !starts_value(&self.peek().kind) {
                        return Err(Diagnostic::new(
                            at.span(),
                            format!(
                                "at needs a position after it, but found {}.\n\
                                 Lists count from 1: hobbies at 1 is the first hobby.",
                                describe(&self.peek().kind)
                            ),
                        )
                        .suggest("hobbies at 1"));
                    }
                    let index = self.sum()?;
                    expr = Expr {
                        span: cover(expr.span, index.span),
                        kind: ExprKind::At {
                            list: Box::new(expr),
                            index: Box::new(index),
                            at_span: at.span(),
                        },
                    };
                }
                _ => return Ok(expr),
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, Diagnostic> {
        if let Some(tool) = self.text_tool_at() {
            return self.text_tool_expr(tool);
        }
        if let Some(name) = self.bare_field() {
            let span = self.advance().span();
            return Ok(Expr {
                kind: ExprKind::Name(name),
                span,
            });
        }
        let token = self.peek();
        let kind = match &token.kind {
            TokenKind::Text(text) => ExprKind::Text(text.clone()),
            TokenKind::Template(pieces) => ExprKind::Template(template(pieces, self.nested)?),
            TokenKind::Number(_) => return self.number_or_money(),
            TokenKind::Found => return self.found_expr(),
            TokenKind::Missing => {
                let span = token.span();
                self.advance();
                return Ok(Expr {
                    kind: ExprKind::Missing,
                    span,
                });
            }
            TokenKind::Try => return self.try_expr(),
            TokenKind::True => ExprKind::Bool(true),
            TokenKind::False => ExprKind::Bool(false),
            TokenKind::Identifier(name) if is_type_name(name) && self.starts_typed_record() => {
                return self.typed_record(name.clone());
            }
            TokenKind::Identifier(name)
                if name == "count" && self.peek_at(1).kind == TokenKind::Of =>
            {
                return self.count_expr();
            }
            TokenKind::Identifier(name)
                if name == "first" && self.peek_at(1).kind == TokenKind::Of =>
            {
                return self.first_expr();
            }
            TokenKind::Identifier(name)
                if name == "bearer" && self.peek_at(1).kind == TokenKind::Of =>
            {
                return self.bearer_expr();
            }
            TokenKind::Identifier(name)
                if name == "average"
                    && match &self.peek_at(1).kind {
                        TokenKind::Identifier(next) => next != "sorted",
                        kind => {
                            *kind == TokenKind::Of
                                || (field_name(kind).is_some()
                                    && self.peek_at(2).kind == TokenKind::Of)
                        }
                    } =>
            {
                return self.average_expr();
            }
            TokenKind::Identifier(name)
                if name == "random" && starts_value(&self.peek_at(1).kind) =>
            {
                return self.random_expr();
            }
            TokenKind::Identifier(name)
                if name == "pick" && is_word(self.peek_at(1), "from") =>
            {
                return self.pick_from_expr();
            }
            TokenKind::Identifier(name)
                if name == "hash"
                    && starts_value(&self.peek_at(1).kind)
                    && !is_call_after_word(self.peek(), self.peek_at(1), "hash") =>
            {
                return self.hash_expr();
            }
            TokenKind::Today => return self.today_or_now(ClockPart::Today),
            TokenKind::Now => return self.today_or_now(ClockPart::Now),
            TokenKind::Identifier(name)
                if (name == "date" || name == "time")
                    && matches!(
                        self.peek_at(1).kind,
                        TokenKind::Text(_) | TokenKind::Template(_)
                    ) =>
            {
                return self.clock_literal();
            }
            TokenKind::Identifier(name)
                if Unit::from_word(name).is_some() && is_word(self.peek_at(1), "between") =>
            {
                return self.between_expr();
            }
            TokenKind::Identifier(name) => ExprKind::Name(name.clone()),
            TokenKind::List => return self.list_expr(),
            TokenKind::Record => return self.record_expr(),
            TokenKind::When => return self.when_value(),
            TokenKind::Get | TokenKind::Sum => return self.ask_expr(),
            TokenKind::Round => return self.round_expr(),
            TokenKind::Ask => return self.ask_model(),
            TokenKind::Split => return self.split_expr(),
            TokenKind::Convert => return self.convert_expr(),
            TokenKind::LeftParen => return self.group(),
            TokenKind::Of => {
                return Err(Diagnostic::new(
                    token.span(),
                    "of names the kind of an empty list.\n\
                     It follows list: list of text, list of number, or list of true/false.",
                )
                .suggest("list of text"))
            }
            TokenKind::At => {
                return Err(Diagnostic::new(
                    token.span(),
                    "at picks an item out of a list, so the list comes first.\n\
                     Lists count from 1: hobbies at 1 is the first hobby.",
                )
                .suggest("hobbies at 1"))
            }
            TokenKind::Say => {
                return Err(Diagnostic::new(
                    token.span(),
                    "say can't be used as a value.\n\
                     It shows a value, so it has to start its own line.",
                ))
            }
            TokenKind::Check => {
                return Err(Diagnostic::new(
                    token.span(),
                    "check can't be used as a value.\n\
                     It compares two values, so it has to start its own line.",
                )
                .suggest("check name == \"Hello\""))
            }
            TokenKind::Example => {
                return Err(Diagnostic::new(
                    token.span(),
                    "An example can't be used as a value.\n\
                     It compares two values, so it stays on its own line.",
                ))
            }
            other => {
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "Quill expected a value here, but found {}.\n\
                         A value can be text, a number, true, false, a name, a list, a record or a calculation.",
                        describe(other)
                    ),
                ))
            }
        };
        self.advance();
        Ok(Expr {
            kind,
            span: token.span(),
        })
    }

    /// `sum of prices` or `average of prices`, after the first word.
    fn total_expr(&mut self, keyword: &Token, average: bool) -> Result<Expr, Diagnostic> {
        let word = total_word(average);
        let of_token = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                of_token.span(),
                format!(
                    "of needs the list after it, but found {}.\n\
                     {word} of prices reads the numbers in prices. \
                     {word} fee of roster reads the fee of each record.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest(format!("{word} of prices")));
        }
        let list = self.unary()?;
        let list = self.filters(list)?;
        if !self.splitting && is_word(self.peek(), "by") {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "by groups records, so {word} needs a field before of.\n\
                     {word} fee of orders by status gives one row for each status."
                ),
            )
            .suggest(format!("{word} fee of {list} by status")));
        }
        Ok(Expr {
            span: cover(keyword.span(), list.span),
            kind: ExprKind::Total {
                average,
                of_span: of_token.span(),
                list: Box::new(list),
            },
        })
    }

    /// `sum fee of roster`, `get fee of roster`, or `get bookings with acts in roster`.
    fn ask_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let summing = keyword.kind == TokenKind::Sum;
        let field_token = self.peek().clone();
        // `sum of of events` adds a field named `of`.
        if summing && field_token.kind == TokenKind::Of && self.peek_at(1).kind != TokenKind::Of {
            return self.total_expr(&keyword, false);
        }
        let Some(field) = field_name(&field_token.kind) else {
            let message = if summing {
                "sum needs the name of the amount.\n\
                 sum fee of roster adds the fee of each record."
            } else {
                "get needs the name of the data.\n\
                 get fee of roster takes the fee of each record. \
                 get bookings with acts in roster brings the bookings and their acts."
            };
            let suggestion = if summing {
                "sum fee of roster"
            } else {
                "get fee of roster"
            };
            return Err(Diagnostic::new(field_token.span(), message).suggest(suggestion));
        };
        self.advance();
        let mut fields = vec![Asked {
            name: field.clone(),
            span: field_token.span(),
        }];
        while self.peek().kind == TokenKind::Comma {
            let comma = self.advance().clone();
            if summing {
                return Err(Diagnostic::new(
                    comma.span(),
                    "sum adds one amount.\n\
                     sum fee of roster adds the fee of each record.",
                )
                .suggest(format!("sum {field} of roster")));
            }
            let next = self.peek().clone();
            let Some(name) = field_name(&next.kind) else {
                return Err(Diagnostic::new(
                    comma.span(),
                    format!(
                        "This comma needs the next field, but found {}.\n\
                         get name, fee of roster takes those fields of each record.",
                        describe(&next.kind)
                    ),
                )
                .suggest("get name, fee of roster"));
            };
            self.advance();
            fields.push(Asked {
                name,
                span: next.span(),
            });
        }
        let written_fields = fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        match self.peek().kind {
            TokenKind::Of => {
                let of_token = self.advance().clone();
                if !starts_value(&self.peek().kind) {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        format!(
                            "of needs the list after it, but found {}.\n\
                             {} {written_fields} of roster reads that field of each record.",
                            describe(&self.peek().kind),
                            if summing { "sum" } else { "get" }
                        ),
                    )
                    .suggest(format!(
                        "{} {written_fields} of roster",
                        if summing { "sum" } else { "get" }
                    )));
                }
                let list = self.unary()?;
                let list = self.filters(list)?;
                if summing {
                    let example = format!("sum {field} of orders by status");
                    if let Some((by, by_span)) = self.group_by(&example)? {
                        return Ok(Expr {
                            span: cover(keyword.span(), by_span),
                            kind: ExprKind::Grouped {
                                amount: Some((field, field_token.span())),
                                average: false,
                                by,
                                by_span,
                                list: Box::new(list),
                            },
                        });
                    }
                }
                let kind = if summing {
                    ExprKind::Sum {
                        field,
                        field_span: field_token.span(),
                        of_span: of_token.span(),
                        list: Box::new(list.clone()),
                    }
                } else {
                    ExprKind::Get {
                        fields,
                        of_span: of_token.span(),
                        list: Box::new(list.clone()),
                    }
                };
                Ok(Expr {
                    span: cover(keyword.span(), list.span),
                    kind,
                })
            }
            TokenKind::With => {
                if fields.len() > 1 {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        "with brings one list and the data embedded in it.\n\
                         get bookings with acts in roster. Several fields use of: \
                         get name, fee of roster.",
                    )
                    .suggest("get name, fee of roster"));
                }
                if summing {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        "sum adds one field of a list.\n\
                         sum fee of roster adds the fee of each record.",
                    )
                    .suggest(format!("sum {field} of roster")));
                }
                self.advance();
                let nested_token = self.peek().clone();
                let Some(nested) = field_name(&nested_token.kind) else {
                    return Err(Diagnostic::new(
                        nested_token.span(),
                        "with needs the name of the embedded data.\n\
                         get bookings with acts in roster brings each booking and its acts.",
                    )
                    .suggest("get bookings with acts in roster"));
                };
                self.advance();
                if self.peek().kind != TokenKind::In {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        format!(
                            "in names where the data is, but found {}.\n\
                             get bookings with acts in roster.",
                            describe(&self.peek().kind)
                        ),
                    )
                    .suggest(format!("get {field} with {nested} in roster")));
                }
                self.advance();
                if !starts_value(&self.peek().kind) {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        format!(
                            "in needs the data after it, but found {}.\n\
                             get bookings with acts in roster.",
                            describe(&self.peek().kind)
                        ),
                    )
                    .suggest(format!("get {field} with {nested} in roster")));
                }
                let source = self.unary()?;
                Ok(Expr {
                    span: cover(keyword.span(), source.span),
                    kind: ExprKind::GetWith {
                        field,
                        field_span: field_token.span(),
                        nested,
                        nested_span: nested_token.span(),
                        source: Box::new(source),
                    },
                })
            }
            _ => {
                let found = self.peek().clone();
                if field_token.kind == TokenKind::Of {
                    return Err(Diagnostic::new(
                        field_token.span(),
                        "get needs the name of a field before of.\n\
                         get fee of roster reads the fee of each record in roster. \
                         A list on its own needs no get: use its name.",
                    ));
                }
                if summing {
                    return Err(Diagnostic::new(
                        found.span(),
                        format!(
                            "sum {field} needs of before the list.\n\
                             sum of prices adds the numbers in prices. \
                             sum fee of roster adds the fee of each record."
                        ),
                    )
                    .suggest(format!("sum of {field}")));
                }
                let message = format!(
                    "get {written_fields} needs of, or with.\n\
                     get fee of roster takes one field. get name, fee of roster takes several. \
                     get bookings with acts in roster brings the acts with the bookings."
                );
                let suggestion = format!("get {field} of roster");
                Err(Diagnostic::new(found.span(), message).suggest(suggestion))
            }
        }
    }

    /// `ask "Summarize: {text}"`, or `ask "..." as Review` for an answer of that kind.
    /// It is a call, so its failures are handled with `on` and `try`.
    fn ask_model(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "ask needs the question for the model, as text.\n\
                 ask \"Summarize this: {text}\" gives back the model's answer.",
            )
            .suggest("ask \"Summarize this: {text}\""));
        }
        let was_asking = std::mem::replace(&mut self.asking, true);
        let question = self.sum();
        self.asking = was_asking;
        let question = question?;
        let mut name = ASK.to_string();
        let mut end = question.span;
        if self.peek().kind == TokenKind::As {
            let as_token = self.advance().clone();
            if self.at_end_of_line() {
                return Err(Diagnostic::new(
                    as_token.span(),
                    "as needs the kind the answer should have.\n\
                     ask \"...\" as Review gives back a Review.",
                ));
            }
            let kind = self.signature_kind()?;
            name = format!("{ASK} {AS}{}", kind.written());
            end = self.tokens[self.pos.saturating_sub(1)].span();
        }
        Ok(Expr {
            span: cover(keyword.span(), end),
            kind: ExprKind::Call {
                name,
                name_span: keyword.span(),
                args: vec![question],
            },
        })
    }

    /// `round total to cents`, `round up x to 2 places`, `round down x`,
    /// `round half up fee to cents`, or `round x`.
    fn round_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let rule = if is_word(self.peek(), "half") && is_word(self.peek_at(1), "up") {
            self.advance();
            self.advance();
            Rounding::HalfUp
        } else if is_word(self.peek(), "up") {
            self.advance();
            Rounding::Up
        } else if is_word(self.peek(), "down") {
            self.advance();
            Rounding::Down
        } else {
            Rounding::Nearest
        };
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "round needs the value to round.\n\
                 round total to cents keeps whole cents. round x to 2 places keeps 2 digits.",
            )
            .suggest("round total to cents"));
        }
        let value = self.sum()?;
        let to = if is_word(self.peek(), "to") {
            let to_token = self.advance().clone();
            if is_word(self.peek(), "cents") {
                self.advance();
                RoundTo::Cents
            } else if starts_value(&self.peek().kind) {
                let places = self.unary()?;
                if !(is_word(self.peek(), "places") || is_word(self.peek(), "place")) {
                    return Err(Diagnostic::new(
                        places.span,
                        format!(
                            "round needs places after {places}.\n\
                             round x to 2 places keeps 2 digits after the point."
                        ),
                    )
                    .suggest(format!("round {value} to {places} places")));
                }
                self.advance();
                RoundTo::Places(Box::new(places))
            } else {
                return Err(Diagnostic::new(
                    to_token.span(),
                    "to needs cents, or a number of places.\n\
                     round total to cents keeps whole cents. round x to 2 places keeps 2 digits.",
                )
                .suggest(format!("round {value} to cents")));
            }
        } else {
            RoundTo::Whole
        };
        Ok(Expr {
            span: cover(
                keyword.span(),
                self.tokens[self.pos.saturating_sub(1)].span(),
            ),
            kind: ExprKind::Round {
                value: Box::new(value),
                rule,
                to,
            },
        })
    }

    /// `split 100 USD into 3`, or `split fee by list 70, 30`.
    fn split_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let example = "split 100 USD into 3";
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "split needs the amount to share out.\n\
                 split 100 USD into 3 gives three parts that add up to 100 USD.",
            )
            .suggest(example));
        }
        let saved = self.splitting;
        self.splitting = true;
        let amount = self.sum();
        self.splitting = saved;
        let amount = amount?;
        let by_shares = if is_word(self.peek(), "into") {
            false
        } else if is_word(self.peek(), "by") {
            true
        } else {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "split {amount} needs into and a count, or by and a list of shares.\n\
                     split {amount} into 3 makes three parts. \
                     split {amount} by list 70, 30 shares it 70 to 30."
                ),
            )
            .suggest(format!("split {amount} into 3")));
        };
        let word = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            let (what, fixed) = if by_shares {
                ("a list of shares", format!("split {amount} by list 70, 30"))
            } else {
                ("how many parts", format!("split {amount} into 3"))
            };
            return Err(
                Diagnostic::new(word.span(), format!("split needs {what} here.")).suggest(fixed),
            );
        }
        let parts = self.sum()?;
        Ok(Expr {
            span: cover(keyword.span(), parts.span),
            kind: ExprKind::Split {
                amount: Box::new(amount),
                parts: Box::new(parts),
                by_shares,
            },
        })
    }

    /// `convert 100 USD to EUR at 0.92`.
    fn convert_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        let example = "convert 100 USD to EUR at 0.92";
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "convert needs the amount, the currency to change it to, and the rate.\n\
                 Quill never guesses a rate, so you always write it.",
            )
            .suggest(example));
        }
        let amount = self.sum()?;
        if !is_word(self.peek(), "to") {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "convert {amount} needs to and the new currency, then at and the rate.\n\
                     convert 100 USD to EUR at 0.92 gives 92 EUR."
                ),
            )
            .suggest(format!("convert {amount} to EUR at 0.92")));
        }
        self.advance();
        let currency_token = self.peek().clone();
        let currency = match &currency_token.kind {
            TokenKind::Identifier(code) if is_currency(code) => code.clone(),
            TokenKind::Identifier(code) if currency_letters(code) => {
                let fixed = code.to_uppercase();
                return Err(Diagnostic::new(
                    currency_token.span(),
                    format!("A currency is written in capitals, like {fixed}."),
                )
                .suggest(format!("convert {amount} to {fixed} at 0.92")));
            }
            other => {
                return Err(Diagnostic::new(
                    currency_token.span(),
                    format!(
                        "convert needs a currency after to, like EUR, but found {}.",
                        describe(other)
                    ),
                )
                .suggest(format!("convert {amount} to EUR at 0.92")));
            }
        };
        self.advance();
        if self.peek().kind != TokenKind::At {
            return Err(Diagnostic::new(
                currency_token.span(),
                format!(
                    "convert needs the rate, after at.\n\
                     Quill never guesses a rate: at 0.92 means one unit is worth 0.92 {currency}."
                ),
            )
            .suggest(format!("convert {amount} to {currency} at 0.92")));
        }
        let at = self.advance().clone();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(at.span(), "at needs the rate after it.")
                .suggest(format!("convert {amount} to {currency} at 0.92")));
        }
        let rate = self.unary()?;
        Ok(Expr {
            span: cover(keyword.span(), rate.span),
            kind: ExprKind::Convert {
                amount: Box::new(amount),
                currency,
                currency_span: currency_token.span(),
                rate: Box::new(rate),
            },
        })
    }

    /// `list "coding", "reading"` or `list of text`.
    fn list_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if self.peek().kind == TokenKind::Of {
            self.advance();
            let kind_start = self.peek().span();
            let kind = self.signature_kind()?;
            if kind.is_whole() {
                let of = kind.written().replace("whole number", "number");
                return Err(Diagnostic::new(
                    cover(kind_start, self.tokens[self.pos.saturating_sub(1)].span()),
                    format!(
                        "An empty list holds numbers of every sort, so it is list of {of}.\n\
                         whole number is for a parameter, a result, a type's field, or after as. \
                         Quill checks each number as it arrives there."
                    ),
                )
                .suggest(format!("list of {of}")));
            }
            let empty = Some(kind);
            return Ok(Expr {
                span: cover(
                    keyword.span(),
                    self.tokens[self.pos.saturating_sub(1)].span(),
                ),
                kind: ExprKind::List {
                    items: Vec::new(),
                    empty,
                },
            });
        }
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "list needs its items after it, separated by commas.\n\
                 An empty list names its kind: list of text, list of number, or list of true/false.",
            )
            .suggest("list \"coding\", \"reading\""));
        }
        let mut items = vec![self.sum()?];
        // `record tags = list 1, 2, note = "x"`: a comma before `NAME =` starts the next
        // field, so the list ends there.
        while self.peek().kind == TokenKind::Comma && !self.field_after_comma() {
            let comma = self.advance().clone();
            if !starts_value(&self.peek().kind) {
                return Err(Diagnostic::new(
                    comma.span(),
                    "This comma has no item after it.\n\
                     Write the next item, or remove the comma.",
                ));
            }
            items.push(self.sum()?);
        }
        if let Some(problem) = joined_inside(&keyword, &items) {
            return Err(problem);
        }
        let span = cover(keyword.span(), items.last().unwrap().span);
        Ok(Expr {
            span,
            kind: ExprKind::List { items, empty: None },
        })
    }

    /// Whether the comma ahead is followed by `NAME =`, the start of another field.
    fn field_after_comma(&self) -> bool {
        field_name(&self.peek_at(1).kind).is_some() && self.peek_at(2).kind == TokenKind::Equals
    }

    /// Whether a record's field starts `ahead` tokens from here: a name, or one of Quill's
    /// own words with = after it.
    fn field_ahead(&self, ahead: usize) -> bool {
        match &self.peek_at(ahead).kind {
            TokenKind::Identifier(_) => true,
            kind => field_name(kind).is_some() && self.peek_at(ahead + 1).kind == TokenKind::Equals,
        }
    }

    /// An indented record, or `record city = "Anytown", street = "123 Main St"`.
    fn record_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        self.record_body(keyword)
    }

    /// After a type's name: `Booking venue = "Town Hall"`, or `Booking` with the fields
    /// indented below.
    fn starts_typed_record(&self) -> bool {
        let field_follows = self.field_after_comma();
        let block_follows =
            self.peek_at(1).kind == TokenKind::Newline && self.peek_at(2).kind == TokenKind::Indent;
        field_follows || block_follows
    }

    fn typed_record(&mut self, name: String) -> Result<Expr, Diagnostic> {
        let name_token = self.advance().clone();
        let record = self.record_body(name_token.clone())?;
        Ok(Expr {
            span: cover(name_token.span(), record.span),
            kind: ExprKind::Typed {
                name,
                name_span: name_token.span(),
                record: Box::new(record),
            },
        })
    }

    /// The fields after `record` or a type's name, on the same line or indented below.
    fn record_body(&mut self, keyword: Token) -> Result<Expr, Diagnostic> {
        if self.at_end_of_line() {
            return self.indented_record(keyword);
        }
        let mut fields = vec![self.record_field()?];
        while self.peek().kind == TokenKind::Comma {
            let comma = self.advance().clone();
            if !self.field_ahead(0) {
                return Err(Diagnostic::new(
                    comma.span(),
                    "This comma has no field after it.\n\
                     A field is a name, then =, then a value.",
                ));
            }
            fields.push(self.record_field()?);
        }
        self.reject_duplicate_fields(&fields)?;
        Ok(Expr {
            span: cover(keyword.span(), fields.last().unwrap().value.span),
            kind: ExprKind::Record { fields },
        })
    }

    fn indented_record(&mut self, keyword: Token) -> Result<Expr, Diagnostic> {
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                keyword.span(),
                "This record has no fields.\n\
                 Put each field on the next lines, indented by 2 spaces: a name, then =, then a value.",
            )
            .suggest("record\n  city = \"Anytown\""));
        }
        self.advance();
        let mut fields = Vec::new();
        loop {
            match &self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ if self.field_ahead(0) => fields.push(self.record_field()?),
                _ => {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        format!(
                            "A record's field starts with its name, but found {}.\n\
                             Each field is a name, then =, then a value.",
                            describe(&self.peek().kind)
                        ),
                    )
                    .suggest("city = \"Anytown\""));
                }
            }
        }
        if fields.is_empty() {
            return Err(Diagnostic::new(
                keyword.span(),
                "This record has no fields.\n\
                 Put each field on the next lines, indented by 2 spaces: a name, then =, then a value.",
            )
            .suggest("record\n  city = \"Anytown\""));
        }
        self.reject_duplicate_fields(&fields)?;
        Ok(Expr {
            span: keyword.span(),
            kind: ExprKind::Record { fields },
        })
    }

    fn record_field(&mut self) -> Result<Field, Diagnostic> {
        let name_token = self.peek().clone();
        let Some(name) = field_name(&name_token.kind) else {
            return Err(Diagnostic::new(
                name_token.span(),
                "A field starts with its name, then =, then a value.",
            )
            .suggest("city = \"Anytown\""));
        };
        self.advance();
        if self.peek().kind != TokenKind::Equals {
            return Err(Diagnostic::new(
                name_token.span(),
                format!(
                    "The field {name} needs = and a value after it.\n\
                     A field keeps one value under that name."
                ),
            )
            .suggest(format!("{name} = \"Anytown\"")));
        }
        self.advance();
        if !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                name_token.span(),
                format!(
                    "{name} = needs a value after the =.\n\
                     A field keeps one value under that name."
                ),
            )
            .suggest(format!("{name} = \"Anytown\"")));
        }
        let value = self.expression()?;
        Ok(Field {
            name,
            name_span: name_token.span(),
            value,
        })
    }

    fn reject_duplicate_fields(&self, fields: &[Field]) -> Result<(), Diagnostic> {
        for (index, field) in fields.iter().enumerate() {
            if let Some(first) = fields
                .iter()
                .take(index)
                .find(|earlier| earlier.name == field.name)
            {
                return Err(Diagnostic::new(
                    field.name_span,
                    format!(
                        "This record already has a field called {}.\n\
                         A record keeps one value under each name. The first {} is on line {}.",
                        field.name, field.name, first.name_span.line
                    ),
                ));
            }
        }
        Ok(())
    }

    /// `( value )`
    fn group(&mut self) -> Result<Expr, Diagnostic> {
        let open = self.advance();
        if self.peek().kind == TokenKind::RightParen {
            let close = self.peek();
            return Err(Diagnostic::new(
                cover(open.span(), close.span()),
                "These brackets are empty.\nPut a value or a calculation between them.",
            ));
        }
        self.expect_operand(open)?;
        let inner = self.expression()?;
        if self.peek().kind != TokenKind::RightParen {
            return Err(Diagnostic::new(
                open.span(),
                format!(
                    "This ( is never closed.\n\
                     Every ( needs a ) after the value inside it, on the same line. Quill found {} instead.",
                    describe(&self.peek().kind)
                ),
            )
            .suggest(format!("({inner})")));
        }
        let close = self.advance();
        Ok(Expr {
            span: cover(open.span(), close.span()),
            kind: ExprKind::Group(Box::new(inner)),
        })
    }

    /// Whether a value starts here.
    fn operand_ahead(&self) -> bool {
        starts_value(&self.peek().kind) || self.bare_field().is_some()
    }

    /// In `events where type == "paid"`, the field `type` of each event. A word that starts
    /// a value, like `list`, is a field only when it is compared at once: `list == 3`.
    fn bare_field(&self) -> Option<String> {
        let kind = &self.peek().kind;
        if !self.in_where {
            return None;
        }
        let word = reserved_word(kind).filter(|_| *kind != TokenKind::Example)?;
        let compared = matches!(
            self.peek_at(1).kind,
            TokenKind::EqualEqual
                | TokenKind::NotEqual
                | TokenKind::Less
                | TokenKind::LessEqual
                | TokenKind::Greater
                | TokenKind::GreaterEqual
        );
        let own_value = matches!(
            kind,
            TokenKind::Today
                | TokenKind::Now
                | TokenKind::True
                | TokenKind::False
                | TokenKind::Missing
                | TokenKind::Not
        );
        (!starts_value(kind) || (compared && !own_value)).then_some(word)
    }

    /// After an operator, makes sure a value follows it.
    fn expect_operand(&self, op: &Token) -> Result<(), Diagnostic> {
        let next = self.peek();
        if self.operand_ahead() {
            return Ok(());
        }
        let what = match op.kind {
            TokenKind::LeftParen => "( needs a value after it".to_string(),
            _ => format!("{} needs a value on its right", op.kind),
        };
        Err(Diagnostic::new(
            op.span(),
            format!(
                "{what}, but found {}.\n\
                 Write a value after it: text, a number, true, false, a name, a list, a record or a calculation.",
                describe(&next.kind)
            ),
        ))
    }

    /// A line that starts with a name but isn't `name = value`.
    fn stray_name(&mut self, name: &str, token: &Token) -> Diagnostic {
        let start = self.pos;
        self.advance();
        if self.at_end_of_line() {
            return Diagnostic::new(
                token.span(),
                format!(
                    "{name} is on a line by itself, so nothing happens to it.\n\
                     Use say to show it."
                ),
            )
            .suggest(format!("say {name}"));
        }

        if let Some(why) = habits::statement_word(name) {
            let next = &self.peek().kind;
            if starts_value(next) && *next != TokenKind::Minus {
                let problem = Diagnostic::new(token.span(), why);
                return match self.quill_way(name) {
                    Some(fixed) => problem.suggest(fixed),
                    None => problem,
                };
            }
        }
        if let Some(problem) = self.shortcut_change(name) {
            return problem;
        }

        // A name followed directly by a value: a misspelled keyword or a missing =.
        if matches!(
            self.peek().kind,
            TokenKind::Text(_)
                | TokenKind::Template(_)
                | TokenKind::Number(_)
                | TokenKind::Identifier(_)
                | TokenKind::True
                | TokenKind::False
        ) {
            let diagnostic = Diagnostic::new(
                token.span(),
                format!(
                    "Quill doesn't know what to do with {name} here.\n\
                     A line can start with say, check, var, set, when, for, or a name and = to create a value."
                ),
            );
            let keyword = closest_match(name, ["say", "set", "var", "check", "when", "for"]);
            let value = self.expression();
            return match (value, keyword) {
                (Ok(value), Some("say")) => diagnostic.suggest(format!("say {value}")),
                (_, Some(keyword)) => diagnostic.suggest(keyword),
                // Words left over mean that a missing = isn't the mistake.
                (Ok(value), None) if self.at_end_of_line() => {
                    diagnostic.suggest(format!("{name} = {value}"))
                }
                _ => diagnostic,
            };
        }

        // Otherwise the whole line is a calculation or a comparison.
        self.pos = start;
        match self.expression() {
            Ok(value) => self.bare_expression(&value),
            Err(problem) => problem,
        }
    }

    /// The line that starts with `word`, from another language, written the Quill way.
    /// Only when the whole line is understood, so that the suggestion works as it is.
    fn quill_way(&mut self, word: &str) -> Option<String> {
        match word {
            "if" => {
                let mut condition = self.expression().ok()?;
                // `if x = 3` compares in the reader's mind.
                let mut shown = condition.to_string();
                if self.peek().kind == TokenKind::Equals {
                    self.advance();
                    condition = self.expression().ok()?;
                    shown = format!("{shown} == {condition}");
                }
                while let ExprKind::Group(inner) = condition.kind {
                    condition = *inner;
                    shown = condition.to_string();
                }
                Some(format!("when\n  {shown} -> say \"yes\""))
            }
            "let" | "const" | "val" => {
                let TokenKind::Identifier(name) = self.advance().kind.clone() else {
                    return None;
                };
                if self.advance().kind != TokenKind::Equals {
                    return None;
                }
                let value = self.expression().ok()?;
                self.at_end_of_line().then(|| format!("{name} = {value}"))
            }
            "import" | "use" | "using" | "include" => {
                let target = match self.advance().kind.clone() {
                    TokenKind::Identifier(name) => name,
                    _ => return None,
                };
                self.at_end_of_line().then(|| format!("bring {target}"))
            }
            "foreach" => {
                let TokenKind::Identifier(name) = self.advance().kind.clone() else {
                    return None;
                };
                if self.advance().kind != TokenKind::In {
                    return None;
                }
                let list = self.expression().ok()?;
                Some(format!("for {name} in {list}"))
            }
            _ if habits::shows(word) => {
                let value = self.expression().ok()?;
                self.at_end_of_line().then(|| format!("say {value}"))
            }
            _ => None,
        }
    }

    /// `total += 5` or `total++`, after the name.
    fn shortcut_change(&mut self, name: &str) -> Option<Diagnostic> {
        let op = self.peek().clone();
        let next = self.peek_at(1).clone();
        let changes = matches!(
            op.kind,
            TokenKind::Plus | TokenKind::Minus | TokenKind::Star | TokenKind::Slash
        );
        let counts = op.kind == TokenKind::Plus && next.kind == TokenKind::Plus;
        if !changes || !(next.kind == TokenKind::Equals || counts) {
            return None;
        }
        self.advance();
        self.advance();
        let sign = &op.kind;
        let problem = Diagnostic::new(
            cover(op.span(), next.span()),
            format!(
                "Quill has no {sign}{}. It changes a value with set.\n\
                 set {name} = {name} {sign} 1 works out the new value on the right, then keeps it. \
                 {name} has to be created with var.",
                next.kind
            ),
        );
        let step = if counts {
            self.at_end_of_line().then(|| "1".to_string())
        } else {
            match self.expression() {
                Ok(value) if !self.at_end_of_line() => {
                    let _ = value;
                    None
                }
                // `x *= 2 + 3` multiplies by all of it.
                Ok(value) if matches!(value.kind, ExprKind::Arithmetic { .. }) => {
                    Some(format!("({value})"))
                }
                Ok(value) => Some(value.to_string()),
                Err(_) => None,
            }
        };
        Some(match step {
            Some(step) => problem.suggest(format!("set {name} = {name} {sign} {step}")),
            None => problem,
        })
    }

    /// Whether this line starts with `console.log(`.
    fn console_log(&self, name: &str) -> bool {
        name == "console"
            && self.peek_at(1).kind == TokenKind::Dot
            && self.peek_at(3).kind == TokenKind::LeftParen
    }

    /// `console.log("hi")`.
    fn stray_print(&mut self, token: &Token) -> Diagnostic {
        for _ in 0..4 {
            self.advance();
        }
        let why = habits::statement_word("print").unwrap_or_default();
        let problem = Diagnostic::new(token.span(), why);
        match self.expression() {
            Ok(value) if self.peek().kind == TokenKind::RightParen => {
                problem.suggest(format!("say {value}"))
            }
            _ => problem,
        }
    }

    /// Whether the line goes on after the brackets that follow this name: `if (x > 3) say x`.
    fn brackets_then_more(&self) -> bool {
        let mut open = 0usize;
        for token in self.tokens.iter().skip(self.pos + 1) {
            match token.kind {
                TokenKind::Newline | TokenKind::EndOfFile => return false,
                _ if open == 0 && token.span() != self.peek_at(1).span() => return true,
                TokenKind::LeftParen => open += 1,
                TokenKind::RightParen => open = open.saturating_sub(1),
                _ => {}
            }
        }
        false
    }

    /// Whether indented lines follow this line, and they aren't the `on` lines of a call.
    fn starts_block(&self) -> bool {
        let rest = self.tokens.get(self.pos..).unwrap_or_default();
        let mut after = rest
            .iter()
            .skip_while(|token| token.kind != TokenKind::Newline)
            .skip_while(|token| token.kind == TokenKind::Newline);
        after
            .next()
            .is_some_and(|token| token.kind == TokenKind::Indent)
            && after
                .next()
                .is_some_and(|token| token.kind != TokenKind::On)
    }

    /// A value on a line by itself.
    fn bare_expression(&self, value: &Expr) -> Diagnostic {
        if matches!(value.ungrouped().kind, ExprKind::Compare { .. }) {
            return Diagnostic::new(
                value.span,
                "This comparison is on a line by itself, so nothing happens to it.\n\
                 To test it, use check. To do something only when it's true, use when.",
            )
            .suggest(format!("check {value}"));
        }
        if let ExprKind::Try(call) = &value.ungrouped().kind {
            return Diagnostic::new(
                value.span,
                "try can't stand on a line by itself.\n\
                 try passes a call's failures upward where its answer is used, as in x = try f(...).\n\
                 For a call on its own line, write the call, then pass each failure upward with on under it,\n\
                 like on CantWrite -> fail CantWrite.",
            )
            .suggest(format!("{call}"));
        }
        Diagnostic::new(
            value.span,
            "This value is on a line by itself, so nothing happens to it.\n\
             Use say to show it, or give it a name to keep it.",
        )
        .suggest(format!("say {value}"))
    }

    /// `100 USD`, or a plain number when no currency follows.
    fn number_or_money(&mut self) -> Result<Expr, Diagnostic> {
        let token = self.advance().clone();
        let TokenKind::Number(amount) = token.kind.clone() else {
            return Err(Diagnostic::new(
                token.span(),
                "Quill expected a number here.",
            ));
        };
        let next = self.peek().clone();
        if next.line == token.line {
            if let TokenKind::Identifier(name) = &next.kind {
                if is_currency(name) {
                    let currency = name.clone();
                    self.advance();
                    return Ok(Expr {
                        span: cover(token.span(), next.span()),
                        kind: ExprKind::Money { amount, currency },
                    });
                }
                // `1 day` is a duration, read after the number; not a currency.
                if currency_letters(name) && Unit::from_word(name).is_none() {
                    let code = name.to_uppercase();
                    return Err(Diagnostic::new(
                        next.span(),
                        format!(
                            "A currency is written in capitals, like {code}.\n\
                             {amount} {name} writes the amount, then the currency."
                        ),
                    )
                    .suggest(format!("{amount} {code}")));
                }
            }
        }
        Ok(Expr {
            kind: ExprKind::Number(amount),
            span: token.span(),
        })
    }

    /// `found 2.50`.
    fn found_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                "found needs the value that was found.\n\
                 found 2.50 holds a number. missing holds nothing.",
            )
            .suggest("found 2.50"));
        }
        let value = self.sum()?;
        Ok(Expr {
            span: cover(keyword.span(), value.span),
            kind: ExprKind::Found(Box::new(value)),
        })
    }

    /// `try charge(amount)`.
    fn try_expr(&mut self) -> Result<Expr, Diagnostic> {
        let keyword = self.advance().clone();
        if self.at_end_of_line() || !starts_value(&self.peek().kind) {
            return Err(Diagnostic::new(
                keyword.span(),
                "try needs a call after it.\n\
                 try charge(amount) runs charge and passes its failures upward.",
            )
            .suggest("try charge(amount)"));
        }
        let inner = self.unary()?;
        Ok(Expr {
            span: cover(keyword.span(), inner.span),
            kind: ExprKind::Try(Box::new(inner)),
        })
    }

    /// `when find_price("bread")`, then `found` and `missing`; or `when order.status`, then
    /// a case for each choice.
    fn match_maybe(&mut self, span: Span) -> Result<Statement, Diagnostic> {
        let subject = self.expression()?;
        if self.peek().kind == TokenKind::Arrow {
            return Err(Diagnostic::new(
                subject.span,
                "The cases of a when go on the lines below it, one per line, indented.\n\
                 Each case is a condition, then ->, then what to do.",
            )
            .suggest("when\n  x > 1 -> say 1"));
        }
        if !self.at_end_of_line() {
            return Err(Diagnostic::new(
                self.peek().span(),
                "The cases go on the lines below when, one per line, indented.\n\
                 For a maybe, each case is found name -> ..., or missing -> ....",
            ));
        }
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent {
            return Err(Diagnostic::new(
                span,
                "This when opens a maybe, but it has no cases.\n\
                 Under it, handle found and missing.",
            )
            .suggest(
                "when find_price(\"bread\")\n  found price -> say price\n  missing -> say \"none\"",
            ));
        }
        self.advance();
        let mut arms = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                    continue;
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                _ => arms.push(self.catch_arm()?),
            }
        }
        if arms.is_empty() {
            return Err(Diagnostic::new(
                span,
                "This when opens a maybe, but it has no cases.\n\
                 Under it, handle found and missing.",
            ));
        }
        Ok(Statement::Match {
            subject,
            arms,
            span,
        })
    }

    /// The case before `->` under `when VALUE`: `found price`, `missing`, `paid, refunded`
    /// or `else`, with its span and how it is written.
    fn catch_case(&mut self) -> Result<(Case, Span, String), Diagnostic> {
        let token = self.peek().clone();
        let case = match token.kind.clone() {
            TokenKind::Found => {
                self.advance();
                let name_token = self.peek().clone();
                let TokenKind::Identifier(name) = name_token.kind.clone() else {
                    return Err(Diagnostic::new(
                        name_token.span(),
                        "found needs the name that holds the value.\n\
                         found price -> say price.",
                    )
                    .suggest("found price -> say price"));
                };
                self.advance();
                Case::Found(name, name_token.span())
            }
            TokenKind::Missing => {
                self.advance();
                Case::Missing
            }
            TokenKind::Else => {
                self.advance();
                Case::Else
            }
            TokenKind::Identifier(first)
                if matches!(self.peek_at(1).kind, TokenKind::Arrow | TokenKind::Comma) =>
            {
                self.advance();
                let mut names = vec![(first, token.span())];
                while self.peek().kind == TokenKind::Comma {
                    self.advance();
                    let next = self.peek().clone();
                    let Some(name) = field_name(&next.kind) else {
                        return Err(Diagnostic::new(
                            next.span(),
                            "A comma here needs the name of another choice after it.\n\
                             paid, refunded -> ... handles both choices the same way.",
                        ));
                    };
                    self.advance();
                    names.push((name, next.span()));
                }
                Case::Choices(names)
            }
            TokenKind::Identifier(first) if self.peek_at(1).kind == TokenKind::Dot => {
                let choice = match &self.peek_at(2).kind {
                    TokenKind::Identifier(choice) => choice.clone(),
                    _ => "paid".to_string(),
                };
                return Err(Diagnostic::new(
                    token.span(),
                    format!(
                        "Under when, a choice is written by its name alone.\n\
                         when already knows the value is a {first}, so write {choice} -> ..."
                    ),
                )
                .suggest(format!("{choice} -> say \"...\"")));
            }
            _ => {
                return Err(Diagnostic::new(
                    token.span(),
                    "A case under when VALUE is found or missing for a maybe, or the name of \
                     a choice.\n\
                     found price -> say price handles the value. missing -> say \"none\" handles the gap.",
                )
                .suggest("missing -> say \"none\""));
            }
        };
        let written = match &case {
            Case::Found(name, _) => format!("found {name}"),
            Case::Missing => "missing".to_string(),
            Case::Else => "else".to_string(),
            Case::Choices(names) => names
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        };
        Ok((case, token.span(), written))
    }

    /// `found price -> say price`, or `missing -> say "none"`, or a choice's case:
    /// `paid, refunded -> say "done"`, or `else -> ...`.
    fn catch_arm(&mut self) -> Result<Catch, Diagnostic> {
        let (case, span, written) = self.catch_case()?;
        if self.peek().kind != TokenKind::Arrow {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "{written} needs ->, then what to do.\n\
                     {written} -> say \"...\"."
                ),
            )
            .suggest(format!("{written} -> say \"...\"")));
        }
        let arrow = self.advance();
        if self.at_end_of_line() {
            if self.block_follows() {
                let body = self.case_block(arrow.span())?;
                return Ok(Catch {
                    case,
                    body: Box::new(body),
                    span,
                });
            }
            return Err(Diagnostic::new(
                span,
                format!(
                    "{written} needs what to do after ->.\n\
                     Write the statement on the same line, or indent the lines below it."
                ),
            )
            .suggest(format!("{written} -> say \"...\"")));
        }
        let body = self.full_statement()?;
        Ok(Catch {
            case,
            body: Box::new(body),
            span,
        })
    }

    /// `fails Declined, NetworkDown` on the first line of a function.
    fn failure_list(&mut self) -> Result<Vec<(String, Span)>, Diagnostic> {
        let keyword = self.advance().clone();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                "fails needs the names of the failures, like Declined.\n\
                 A failure's name starts with a capital letter.",
            )
            .suggest("fails Declined"));
        }
        let mut names = Vec::new();
        loop {
            let (name, span) = self.failure_name()?;
            if names.iter().any(|(found, _)| found == &name) {
                return Err(Diagnostic::new(
                    span,
                    format!(
                        "{name} is already in this fails list.\n\
                         Each failure is named once."
                    ),
                ));
            }
            names.push((name, span));
            if self.peek().kind == TokenKind::Comma {
                let comma = self.advance().clone();
                if self.at_end_of_line() {
                    return Err(Diagnostic::new(
                        comma.span(),
                        "This comma has no failure after it.\n\
                         Write the next name, or remove the comma.",
                    ));
                }
                continue;
            }
            break;
        }
        self.end_of_line(&Statement::Fail {
            name: names[0].0.clone(),
            reason: None,
            span: keyword.span(),
        })?;
        Ok(names)
    }

    /// `fail Declined`.
    fn fail_statement(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance().clone();
        if !self.in_function {
            return Err(Diagnostic::new(
                keyword.span(),
                "fail only goes inside a function that declares fails.\n\
                 The function names the failure, and the caller handles it with on.",
            ));
        }
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                "fail needs the failure's name after it.\n\
                 fail Declined leaves the function with that failure.",
            )
            .suggest("fail Declined"));
        }
        let (name, span) = self.failure_name()?;
        let reason = if !self.at_end_of_line() && starts_value(&self.peek().kind) {
            Some(self.expression()?)
        } else {
            None
        };
        Ok(Statement::Fail { name, reason, span })
    }

    fn failure_name(&mut self) -> Result<(String, Span), Diagnostic> {
        let token = self.peek().clone();
        let TokenKind::Identifier(name) = token.kind.clone() else {
            return Err(Diagnostic::new(
                token.span(),
                format!(
                    "A failure's name starts with a capital letter, but found {}.\n\
                     Declined and NetworkDown are failure names.",
                    describe(&token.kind)
                ),
            )
            .suggest("Declined"));
        };
        self.advance();
        let mut chars = name.chars();
        if !chars.next().is_some_and(|c| c.is_ascii_uppercase()) {
            return Err(Diagnostic::new(
                token.span(),
                format!(
                    "A failure's name starts with a capital letter.\n\
                     Write {} instead of {name}.",
                    capitalize(&name)
                ),
            )
            .suggest(capitalize(&name)));
        }
        Ok((name, token.span()))
    }

    /// An indented `on` block under a call, when one follows this statement.
    fn maybe_handlers(&mut self, statement: Statement) -> Result<Statement, Diagnostic> {
        let saved = self.pos;
        while self.peek().kind == TokenKind::Newline {
            self.advance();
        }
        if self.peek().kind != TokenKind::Indent || self.peek_at(1).kind != TokenKind::On {
            self.pos = saved;
            return Ok(statement);
        }
        self.advance();
        let mut handlers = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::Newline => {
                    self.advance();
                    continue;
                }
                TokenKind::Dedent => {
                    self.advance();
                    break;
                }
                TokenKind::EndOfFile => break,
                TokenKind::On => handlers.push(self.handler()?),
                _ => {
                    return Err(Diagnostic::new(
                        self.peek().span(),
                        "Under a call, an indented line handles a failure with on.\n\
                         on Declined -> say \"Card declined\".",
                    ));
                }
            }
        }
        Ok(attach_handlers(statement, handlers))
    }

    fn handler(&mut self) -> Result<Handler, Diagnostic> {
        let keyword = self.advance().clone();
        let (name, name_span) = self.failure_name()?;
        let reason = match self.peek().kind.clone() {
            TokenKind::Identifier(reason) if self.peek_at(1).kind == TokenKind::Arrow => {
                let at = self.advance().span();
                Some((reason, at))
            }
            ref kind
                if self.peek_at(1).kind == TokenKind::Arrow && reserved_word(kind).is_some() =>
            {
                let word = reserved_word(kind).unwrap_or_default();
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "{word} is one of Quill's own words, so it can't name the reason.\n\
                         on {name} why -> say why gives the reason the name why."
                    ),
                )
                .suggest(format!("on {name} why -> say why")));
            }
            _ => None,
        };
        if self.peek().kind != TokenKind::Arrow {
            return Err(Diagnostic::new(
                self.peek().span(),
                format!(
                    "on {name} needs ->, then what to do.\n\
                     on {name} -> say \"{name}\"."
                ),
            )
            .suggest(format!("on {name} -> say \"{name}\"")));
        }
        self.advance();
        if self.at_end_of_line() {
            return Err(Diagnostic::new(
                keyword.span(),
                format!("on {name} needs what to do after ->, on the same line."),
            )
            .suggest(format!("on {name} -> say \"{name}\"")));
        }
        let gives_value = !starts_statement(&self.peek().kind)
            && !(matches!(self.peek().kind, TokenKind::Identifier(_))
                && self.peek_at(1).kind == TokenKind::Equals);
        let body = if gives_value {
            let value = self.expression()?;
            if !self.at_end_of_line() {
                return Err(Diagnostic::new(
                    self.peek().span(),
                    format!(
                        "Quill expected the line to end after `on {name} -> {value}`, but found {}.\n\
                         The value after -> takes the place of the call's answer.",
                        describe(&self.peek().kind)
                    ),
                ));
            }
            Recovery::Value(value)
        } else {
            Recovery::Stop(Box::new(self.full_statement()?))
        };
        Ok(Handler {
            name,
            name_span,
            reason,
            body,
            span: keyword.span(),
        })
    }

    /// Whether a colon is the last thing on this line, as in Python.
    fn colon_at_end(&self) -> bool {
        self.peek().kind == TokenKind::Colon
            && matches!(
                self.peek_at(1).kind,
                TokenKind::Newline | TokenKind::EndOfFile
            )
    }

    fn at_end_of_line(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Newline | TokenKind::EndOfFile | TokenKind::Dedent
        )
    }

    fn end_of_line(&mut self, statement: &Statement) -> Result<(), Diagnostic> {
        if self.at_end_of_line() {
            return Ok(());
        }
        let extra = self.peek();
        let hint = match extra.kind {
            TokenKind::Arrow => "\n-> only goes inside a when, between a condition and what to do.",
            _ => "",
        };
        Err(Diagnostic::new(
            extra.span(),
            format!(
                "Quill expected the line to end after `{statement}`, but found {}.\n\
                 Each line holds one statement.{hint}",
                describe(&extra.kind)
            ),
        ))
    }
}

/// `list 1, 2 + list 3` reads as a list whose last item is `2 + list 3`, which is never
/// what was meant. Says to put each list in brackets.
fn joined_inside(keyword: &Token, items: &[Expr]) -> Option<Diagnostic> {
    let last = items.last()?;
    let ExprKind::Arithmetic {
        op: Arithmetic::Add,
        left,
        right,
        op_span,
    } = &last.kind
    else {
        return None;
    };
    if !matches!(right.kind, ExprKind::List { .. }) {
        return None;
    }
    let mut first_items = items[..items.len() - 1].to_vec();
    first_items.push((**left).clone());
    let first = Expr {
        span: keyword.span(),
        kind: ExprKind::List {
            items: first_items,
            empty: None,
        },
    };
    let written = Expr {
        span: keyword.span(),
        kind: ExprKind::List {
            items: items.to_vec(),
            empty: None,
        },
    };
    Some(
        Diagnostic::new(
            *op_span,
            format!(
                "{written} reads as one list, whose last item is {last}.\n\
                 To join two lists, put each one in brackets, or give each a name first."
            ),
        )
        .suggest(format!("({first}) + ({right})")),
    )
}

/// The parts of a text with values inside.
fn template(pieces: &[Piece], nested: usize) -> Result<Vec<Part>, Diagnostic> {
    let mut parts = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text(text) => parts.push(Part::Text(text.clone())),
            Piece::Code { tokens, .. } => {
                if tokens.is_empty() {
                    continue;
                }
                let mut parser = Parser {
                    tokens,
                    pos: 0,
                    in_function: false,
                    in_where: false,
                    asking: false,
                    in_route: false,
                    no_zone: false,
                    splitting: false,
                    nested,
                    height: 0,
                };
                let value = parser.expression()?;
                let next = parser.peek();
                if next.kind != TokenKind::EndOfFile {
                    return Err(Diagnostic::new(
                        next.span(),
                        format!(
                            "Only one value can go inside {{}}, but found {} after {value}.\n\
                             To show more than one value, give each its own {{}}.",
                            describe(&next.kind)
                        ),
                    ));
                }
                parts.push(Part::Value(value));
            }
        }
    }
    Ok(parts)
}

fn arithmetic(op: Arithmetic, left: Expr, right: Expr, op_span: Span) -> Expr {
    Expr {
        span: cover(left.span, right.span),
        kind: ExprKind::Arithmetic {
            op,
            left: Box::new(left),
            right: Box::new(right),
            op_span,
        },
    }
}

fn logic(op: Logic, left: Expr, right: Expr, op_span: Span) -> Expr {
    Expr {
        span: cover(left.span, right.span),
        kind: ExprKind::Logic {
            op,
            left: Box::new(left),
            right: Box::new(right),
            op_span,
        },
    }
}

/// Whether a token can be the first token of a value.
/// The word, when `kind` is one of Quill's own words like `today` or `round`.
fn reserved_word(kind: &TokenKind) -> Option<String> {
    if matches!(
        kind,
        TokenKind::Identifier(_)
            | TokenKind::Text(_)
            | TokenKind::Template(_)
            | TokenKind::Number(_)
    ) {
        return None;
    }
    let word = kind.to_string();
    (!word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase())).then_some(word)
}

/// The name of a field: any name, and also one of Quill's own words, like `type`. Where a
/// field stands no other word can, so `event.type` has only one meaning. The names in
/// JSON and databases are often chosen by someone else.
fn field_name(kind: &TokenKind) -> Option<String> {
    match kind {
        TokenKind::Identifier(name) => Some(name.clone()),
        // The mark `--- example:`, not a word.
        TokenKind::Example => None,
        kind => reserved_word(kind),
    }
}

/// `today = 3`: one of Quill's own words used as a name.
fn reserved_name(span: Span, word: &str) -> Diagnostic {
    let example = match word {
        "today" => "start_date",
        "now" => "started",
        _ => "my_value",
    };
    Diagnostic::new(
        span,
        format!(
            "{word} is one of Quill's own words, so it can't name a value.\n\
             Give the value a name that says what it holds, like {example}."
        ),
    )
}

fn starts_value(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Text(_)
            | TokenKind::Template(_)
            | TokenKind::Number(_)
            | TokenKind::Identifier(_)
            | TokenKind::True
            | TokenKind::False
            | TokenKind::LeftParen
            | TokenKind::Minus
            | TokenKind::Not
            | TokenKind::List
            | TokenKind::Record
            | TokenKind::Get
            | TokenKind::Sum
            | TokenKind::Found
            | TokenKind::Missing
            | TokenKind::Try
            | TokenKind::Round
            | TokenKind::Split
            | TokenKind::Convert
            | TokenKind::Ask
            | TokenKind::Today
            | TokenKind::Now
    )
}

/// Each item of a plain list inside its `where`: `prices where it > 100`. A name anywhere else.
pub const IT: &str = "it";

/// The word that starts `sum of prices` or `average of prices`.
pub fn total_word(average: bool) -> &'static str {
    if average {
        "average"
    } else {
        "sum"
    }
}

/// `for i in 1..3:`, with Python's colon.
fn no_colon(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "Quill doesn't put a colon at the end of a line.\n\
         The lines that belong to this one go below it, indented by 2 spaces.",
    )
}

/// Whether `token` is the plain word `word`, such as `to` or `cents`.
fn is_word(token: &Token, word: &str) -> bool {
    matches!(&token.kind, TokenKind::Identifier(name) if name == word)
}

/// `hash(x)` with no space is a call; `hash x` or `hash (x)` is the tool.
fn is_call_after_word(word: &Token, next: &Token, name: &str) -> bool {
    let TokenKind::Identifier(written) = &word.kind else {
        return false;
    };
    if written != name {
        return false;
    }
    next.kind == TokenKind::LeftParen
        && next.line == word.line
        && next.column == word.column + word.length
}

fn write_steps(f: &mut fmt::Formatter, steps: &[Access]) -> fmt::Result {
    for step in steps {
        match step {
            Access::Field { name, .. } => write!(f, ".{name}")?,
            Access::At { index, .. } => write!(f, " at {index}")?,
        }
    }
    Ok(())
}

fn write_steps_string(steps: &[Access]) -> String {
    let mut out = String::new();
    for step in steps {
        match step {
            Access::Field { name, .. } => out.push_str(&format!(".{name}")),
            Access::At { index, .. } => out.push_str(&format!(" at {index}")),
        }
    }
    out
}

/// Whether this statement's value includes a record or a `when` block, which already
/// ended its line.
fn contains_record(statement: &Statement) -> bool {
    match statement {
        Statement::Say { value, .. }
        | Statement::Give { value, .. }
        | Statement::Let { value, .. }
        | Statement::Set { value, .. } => contains_record_expr(value),
        Statement::Check { left, right, .. } => {
            contains_record_expr(left) || contains_record_expr(right)
        }
        Statement::CheckFails { call, reason, .. } => {
            contains_record_expr(call) || reason.as_ref().is_some_and(contains_record_expr)
        }
        Statement::When { .. }
        | Statement::Match { .. }
        | Statement::For { .. }
        | Statement::Function { .. }
        | Statement::Type { .. }
        | Statement::Block { .. }
        | Statement::Transaction { .. }
        | Statement::Bring { .. }
        | Statement::Permit { .. }
        | Statement::Allow { .. }
        | Statement::Fail { .. } => false,
        Statement::Seed { value, .. } => contains_record_expr(value),
        Statement::Add { item, .. } => contains_record_expr(item),
        Statement::Return { value, .. } => value.as_ref().is_some_and(contains_record_expr),
        // Brackets close a call, so a record inside them can't end with an indented block.
        Statement::Call { .. } => false,
    }
}

fn contains_record_expr(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Record { .. }
        | ExprKind::When(_)
        | ExprKind::WhenOf { .. }
        | ExprKind::Typed { .. } => true,
        ExprKind::List { items, .. } => items.iter().any(contains_record_expr),
        ExprKind::At { list, index, .. } => {
            contains_record_expr(list) || contains_record_expr(index)
        }
        ExprKind::Field { record, .. } => contains_record_expr(record),
        ExprKind::Clock { args, .. } => args.iter().any(contains_record_expr),
        ExprKind::Sum { list, .. }
        | ExprKind::Total { list, .. }
        | ExprKind::Get { list, .. }
        | ExprKind::Count { list, .. }
        | ExprKind::First { list, .. }
        | ExprKind::Grouped { list, .. }
        | ExprKind::Average { list, .. }
        | ExprKind::Sorted { list, .. } => contains_record_expr(list),
        ExprKind::Bearer { request, .. } => contains_record_expr(request),
        ExprKind::Tool { value, args, .. } => {
            contains_record_expr(value) || args.iter().any(contains_record_expr)
        }
        ExprKind::Random { low, high, .. } => {
            contains_record_expr(low) || contains_record_expr(high)
        }
        ExprKind::PickFrom { list, .. } => contains_record_expr(list),
        ExprKind::Hash { value, .. } => contains_record_expr(value),
        ExprKind::GetWith { source, .. } => contains_record_expr(source),
        ExprKind::Round { value, to, .. } => {
            contains_record_expr(value)
                || matches!(to, RoundTo::Places(places) if contains_record_expr(places))
        }
        ExprKind::Split { amount, parts, .. } => {
            contains_record_expr(amount) || contains_record_expr(parts)
        }
        ExprKind::Percent { percent, of, .. } => {
            contains_record_expr(percent) || contains_record_expr(of)
        }
        ExprKind::Convert { amount, rate, .. } => {
            contains_record_expr(amount) || contains_record_expr(rate)
        }
        ExprKind::Where {
            list, condition, ..
        } => contains_record_expr(list) || contains_record_expr(condition),
        ExprKind::With { record, fields, .. } => {
            contains_record_expr(record)
                || fields
                    .iter()
                    .any(|field| contains_record_expr(&field.value))
        }
        // `body as Booking` and `ask "..."` have no brackets. A call with brackets is
        // closed by them, so a record inside can't end with an indented block.
        ExprKind::Call { name, args, .. } if name.starts_with(AS) || name.starts_with(ASK) => {
            args.iter().any(contains_record_expr)
        }
        ExprKind::Call { .. } => false,
        ExprKind::Negate(inner) | ExprKind::Not(inner) | ExprKind::Group(inner) => {
            contains_record_expr(inner)
        }
        ExprKind::Arithmetic { left, right, .. }
        | ExprKind::Compare { left, right, .. }
        | ExprKind::Logic { left, right, .. } => {
            contains_record_expr(left) || contains_record_expr(right)
        }
        ExprKind::Template(parts) => parts.iter().any(|part| match part {
            Part::Value(value) => contains_record_expr(value),
            Part::Text(_) => false,
        }),
        ExprKind::Found(inner) | ExprKind::Try(inner) => contains_record_expr(inner),
        ExprKind::Text(_)
        | ExprKind::Number(_)
        | ExprKind::Money { .. }
        | ExprKind::Bool(_)
        | ExprKind::Name(_)
        | ExprKind::Missing => false,
    }
}

/// Words that start a statement, not a value.
fn starts_statement(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Say
            | TokenKind::Check
            | TokenKind::Example
            | TokenKind::Var
            | TokenKind::Set
            | TokenKind::When
            | TokenKind::For
            | TokenKind::Fn
            | TokenKind::Return
            | TokenKind::Fail
            | TokenKind::Fails
            | TokenKind::Require
            | TokenKind::Ensure
            | TokenKind::On
            | TokenKind::Respond
    )
}

fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Text(text) => format!("the text {text:?}"),
        TokenKind::Template(_) => "a text".to_string(),
        TokenKind::Number(number) => format!("the number {number}"),
        TokenKind::Identifier(name) => format!("the name {name}"),
        TokenKind::Example => "a doc example".to_string(),
        TokenKind::Indent => "an indented line".to_string(),
        TokenKind::Dedent => "the end of an indented block".to_string(),
        TokenKind::Newline => "the end of the line".to_string(),
        TokenKind::EndOfFile => "the end of the file".to_string(),
        other => other.to_string(),
    }
}

/// A span from the start of `start` through the end of `end`, on the same line.
fn cover(start: Span, end: Span) -> Span {
    if end.line != start.line {
        return start;
    }
    Span {
        file: start.file,
        line: start.line,
        column: start.column,
        length: (end.column + end.length).saturating_sub(start.column),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn parse_source(source: &str) -> Result<Program, Diagnostic> {
        parse(&lex(source).expect("source should lex"))
    }

    /// Parses `source` and writes each statement back out as Quill code.
    fn statements(source: &str) -> Vec<String> {
        parse_source(source)
            .expect("source should parse")
            .statements
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn error(source: &str) -> Diagnostic {
        parse_source(source).expect_err("source should not parse")
    }

    fn span(line: usize, column: usize, length: usize) -> Span {
        Span {
            file: 0,
            line,
            column,
            length,
        }
    }

    #[test]
    fn empty_program() {
        assert_eq!(statements(""), Vec::<String>::new());
        assert_eq!(parse(&[]).unwrap().statements, vec![]);
    }

    #[test]
    fn say_and_values() {
        assert_eq!(
            statements("greeting = \"Hello\"\nyear = 2026\nsay greeting\nsay 1.5\n"),
            vec![
                "greeting = \"Hello\"",
                "year = 2026",
                "say greeting",
                "say 1.5"
            ]
        );
    }

    #[test]
    fn blank_lines_are_skipped() {
        assert_eq!(
            statements("\n\nsay 1\n\n\nsay 2\n\n"),
            vec!["say 1", "say 2"]
        );
    }

    #[test]
    fn statements_keep_positions() {
        let program = parse_source("x = \"hi\"\nsay   x").unwrap();
        assert_eq!(
            program.statements,
            vec![
                Statement::Let {
                    name: "x".to_string(),
                    name_span: span(1, 1, 1),
                    value: Expr {
                        kind: ExprKind::Text("hi".to_string()),
                        span: span(1, 5, 4),
                    },
                    mutable: false,
                    handlers: Vec::new(),
                },
                Statement::Say {
                    value: Expr {
                        kind: ExprKind::Name("x".to_string()),
                        span: span(2, 7, 1),
                    },
                    span: span(2, 1, 3),
                },
            ]
        );
    }

    #[test]
    fn say_needs_a_value() {
        let err = error("say\n");
        assert_eq!((err.line, err.column, err.length), (1, 1, 3));
        assert!(err.message.contains("say needs something to say"));
    }

    #[test]
    fn let_needs_a_value() {
        let err = error("total =");
        assert_eq!((err.line, err.column), (1, 7));
        assert_eq!(err.suggestion.as_deref(), Some("total = \"some text\""));
    }

    #[test]
    fn one_statement_per_line() {
        let err = error("say \"a\" \"b\"");
        assert_eq!((err.line, err.column, err.length), (1, 9, 3));
        assert!(err
            .message
            .contains("expected the line to end after `say \"a\"`"));
    }

    #[test]
    fn equals_needs_a_name() {
        let err = error("= 5");
        assert_eq!((err.line, err.column), (1, 1));
    }

    #[test]
    fn value_on_its_own_suggests_say() {
        let err = error("\"hello\"");
        assert_eq!(err.suggestion.as_deref(), Some("say \"hello\""));
        assert_eq!(error("42").suggestion.as_deref(), Some("say 42"));
    }

    #[test]
    fn name_on_its_own_suggests_say() {
        let err = error("x = 1\nx");
        assert_eq!((err.line, err.column), (2, 1));
        assert_eq!(err.suggestion.as_deref(), Some("say x"));
    }

    #[test]
    fn misspelled_say_is_caught() {
        let err = error("sya \"hi\"");
        assert_eq!((err.line, err.column, err.length), (1, 1, 3));
        assert_eq!(err.suggestion.as_deref(), Some("say \"hi\""));
    }

    #[test]
    fn missing_equals_is_caught() {
        let err = error("total 5");
        assert_eq!(err.suggestion.as_deref(), Some("total = 5"));
    }

    #[test]
    fn say_cannot_be_a_value() {
        let err = error("x = say");
        assert_eq!((err.line, err.column), (1, 5));
    }

    #[test]
    fn double_equals_is_not_a_value() {
        let err = error("x = = 1");
        assert_eq!((err.line, err.column), (1, 5));
        assert!(err.message.contains("found ="));
    }

    #[test]
    fn checks_and_examples() {
        assert_eq!(
            statements(
                "greeting = \"Hello\"\n\
                 check greeting == \"Hello\"\n\
                 --- a note\n\
                 --- example: greeting == \"Hello\"\n"
            ),
            vec![
                "greeting = \"Hello\"",
                "check greeting == \"Hello\"",
                "--- example: greeting == \"Hello\""
            ]
        );
    }

    #[test]
    fn comments_do_not_become_statements() {
        assert_eq!(statements("say \"hi\" -- note\n"), vec!["say \"hi\""]);
    }

    #[test]
    fn check_needs_a_comparison() {
        let err = error("check\n");
        assert!(err.message.contains("needs two values"));
        assert_eq!(err.suggestion.as_deref(), Some("check name == \"Hello\""));

        let err = error("check greeting \"Hello\"");
        assert!(err.message.contains("compares with =="));

        let err = error("check greeting ==");
        assert!(err.message.contains("needs a value on its right"));
    }

    #[test]
    fn where_with_only_a_comparison_suggests_it() {
        let err = error("say prices where > 100\n");
        assert_eq!(err.suggestion.as_deref(), Some("prices where it > 100"));
    }

    #[test]
    fn a_plain_sort_is_written_back() {
        for line in [
            "say prices sorted",
            "say prices sorted by highest",
            "say first of prices sorted",
            "say join (names sorted) with \", \"",
        ] {
            assert_eq!(statements(&format!("{line}\n")), vec![line]);
        }
        assert_eq!(statements("sorted = 3\nsay sorted\n").len(), 2);
        let err = error("say roster sorted fee\n");
        assert_eq!(err.suggestion.as_deref(), Some("roster sorted by fee"));
        let err = error("say prices sorted highest\n");
        assert_eq!(err.suggestion.as_deref(), Some("prices sorted by highest"));
    }

    #[test]
    fn sum_of_a_list_is_written_back() {
        assert_eq!(statements("say sum of prices\n"), vec!["say sum of prices"]);
        assert_eq!(
            statements("say sum of of events\n"),
            vec!["say sum of of events"]
        );

        let err = error("say sum prices\n");
        assert_eq!(err.suggestion.as_deref(), Some("sum of prices"));
        assert_eq!(
            statements("say average of prices / 2\n"),
            vec!["say average of prices / 2"]
        );
        assert_eq!(statements("average = 3\nsay average\n").len(), 2);
        let err = error("say average prices\n");
        assert_eq!(err.suggestion.as_deref(), Some("average of prices"));
        let err = error("say average of\n");
        assert_eq!(err.suggestion.as_deref(), Some("average of prices"));
        let err = error("say sum of\n");
        assert_eq!(err.suggestion.as_deref(), Some("sum of prices"));
        let err = error("say sum of orders by city\n");
        assert_eq!(
            err.suggestion.as_deref(),
            Some("sum fee of orders by status")
        );
    }

    #[test]
    fn a_bare_comparison_suggests_check() {
        let err = error("greeting == \"Hello\"");
        assert_eq!(
            err.suggestion.as_deref(),
            Some("check greeting == \"Hello\"")
        );
    }

    #[test]
    fn suggestions_write_text_back_as_quill() {
        let err = error("\"a\\\"b\\n\"");
        assert_eq!(err.suggestion.as_deref(), Some("say \"a\\\"b\\n\""));
    }

    /// Parses one value (the right side of `x = ...`) and writes it back with
    /// brackets around every operation, to show how it was grouped.
    fn grouping(value: &str) -> String {
        fn show(expr: &Expr) -> String {
            match &expr.kind {
                ExprKind::Arithmetic {
                    op, left, right, ..
                } => format!("({} {} {})", show(left), op.symbol(), show(right)),
                ExprKind::Compare {
                    op, left, right, ..
                } => format!("({} {} {})", show(left), op.symbol(), show(right)),
                ExprKind::Logic {
                    op, left, right, ..
                } => format!("({} {} {})", show(left), op.word(), show(right)),
                ExprKind::Negate(inner) => format!("(-{})", show(inner)),
                ExprKind::Not(inner) => format!("(not {})", show(inner)),
                ExprKind::Group(inner) => show(inner),
                _ => expr.to_string(),
            }
        }
        let program = parse_source(&format!("x = {value}")).unwrap();
        match &program.statements[0] {
            Statement::Let { value, .. } => show(value),
            other => panic!("expected a value, got {other:?}"),
        }
    }

    #[test]
    fn arithmetic_follows_the_usual_order() {
        assert_eq!(grouping("1 + 2 * 3"), "(1 + (2 * 3))");
        assert_eq!(grouping("(1 + 2) * 3"), "((1 + 2) * 3)");
        assert_eq!(grouping("10 - 4 - 3"), "((10 - 4) - 3)");
        assert_eq!(grouping("8 / 2 % 3"), "((8 / 2) % 3)");
        assert_eq!(grouping("-a * b"), "((-a) * b)");
        assert_eq!(grouping("- -5"), "(-(-5))");
    }

    #[test]
    fn comparisons_and_logic_bind_looser_than_arithmetic() {
        assert_eq!(grouping("n % 15 == 0"), "((n % 15) == 0)");
        assert_eq!(grouping("a + 1 >= b * 2"), "((a + 1) >= (b * 2))");
        assert_eq!(
            grouping("a < b and b < c or d"),
            "(((a < b) and (b < c)) or d)"
        );
        assert_eq!(grouping("not a == b"), "(not (a == b))");
        assert_eq!(grouping("not a and b"), "((not a) and b)");
    }

    #[test]
    fn values_are_written_back_as_typed() {
        assert_eq!(
            statements("x = (price + 5) * -2 >= 10 and not done"),
            vec!["x = (price + 5) * -2 >= 10 and not done"]
        );
        assert_eq!(
            statements("say \"Hi {name}, total {a + b}\""),
            vec!["say \"Hi {name}, total {a + b}\""]
        );
    }

    #[test]
    fn calculations_have_spans_covering_them() {
        let program = parse_source("x = 10 / count").unwrap();
        let Statement::Let { value, .. } = &program.statements[0] else {
            panic!()
        };
        assert_eq!(value.span, span(1, 5, 10));
        let ExprKind::Arithmetic { op_span, .. } = &value.kind else {
            panic!()
        };
        assert_eq!(*op_span, span(1, 8, 1));
    }

    #[test]
    fn values_inside_text() {
        let program = parse_source("say \"Hi {name}!\"").unwrap();
        let Statement::Say { value, .. } = &program.statements[0] else {
            panic!()
        };
        let ExprKind::Template(parts) = &value.kind else {
            panic!()
        };
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], Part::Text("Hi ".to_string()));
        let Part::Value(name) = &parts[1] else {
            panic!()
        };
        assert_eq!(name.kind, ExprKind::Name("name".to_string()));
        assert_eq!(name.span, span(1, 10, 4));
    }

    #[test]
    fn only_one_value_fits_in_braces() {
        let err = error("say \"{a b}\"");
        assert_eq!((err.line, err.column), (1, 9));
        assert!(err.message.contains("Only one value can go inside {}"));
    }

    #[test]
    fn mistakes_inside_braces_are_reported() {
        let err = error("say \"{a +}\"");
        assert_eq!((err.line, err.column), (1, 9));
        assert!(err.message.contains("+ needs a value on its right"));
    }

    #[test]
    fn operators_need_values_on_both_sides() {
        let err = error("x = 5 +");
        assert_eq!((err.line, err.column), (1, 7));
        assert!(err.message.contains("+ needs a value on its right"));

        let err = error("x = 5 * * 2");
        assert_eq!((err.line, err.column), (1, 7));
        assert!(err.message.contains("found *"));

        let err = error("x = a and");
        assert!(err.message.contains("and needs a value on its right"));
    }

    #[test]
    fn brackets_must_close() {
        let err = error("x = (1 + 2");
        assert_eq!((err.line, err.column), (1, 5));
        assert!(err.message.contains("never closed"));
        assert_eq!(err.suggestion.as_deref(), Some("(1 + 2)"));

        let err = error("x = ()");
        assert_eq!((err.column, err.length), (5, 2));
        assert!(err.message.contains("empty"));
    }

    #[test]
    fn comparisons_cannot_be_chained() {
        let err = error("x = 1 < y < 10");
        assert_eq!((err.line, err.column), (1, 11));
        assert_eq!(err.suggestion.as_deref(), Some("1 < y and y < 10"));
    }

    #[test]
    fn a_bare_calculation_suggests_say() {
        let err = error("price * 2");
        assert_eq!(err.suggestion.as_deref(), Some("say price * 2"));
        let err = error("(1 + 2)");
        assert_eq!(err.suggestion.as_deref(), Some("say (1 + 2)"));
    }

    #[test]
    fn checks_can_compare_calculations_with_any_comparison() {
        assert_eq!(
            statements("check 1 + 2 == 3\ncheck total >= 10\ncheck a != b"),
            vec!["check 1 + 2 == 3", "check total >= 10", "check a != b"]
        );
    }

    #[test]
    fn var_and_set() {
        assert_eq!(
            statements("var visits = 0\nset visits = visits + 1"),
            vec!["var visits = 0", "set visits = visits + 1"]
        );
        let program = parse_source("var n = 1").unwrap();
        assert!(matches!(
            program.statements[0],
            Statement::Let { mutable: true, .. }
        ));
    }

    #[test]
    fn var_and_set_need_a_name_and_a_value() {
        let err = error("var");
        assert_eq!((err.line, err.column), (1, 1));
        assert_eq!(err.suggestion.as_deref(), Some("var count = 0"));

        let err = error("var count");
        assert_eq!(err.suggestion.as_deref(), Some("var count = 0"));

        let err = error("set visits");
        assert_eq!(err.suggestion.as_deref(), Some("set visits = visits + 1"));

        let err = error("set visits =");
        assert_eq!(err.suggestion.as_deref(), Some("set visits = visits + 1"));

        let err = error("var 5 = 1");
        assert_eq!((err.line, err.column), (1, 5));
    }

    #[test]
    fn misspelled_keywords_are_suggested() {
        assert_eq!(error("vr count = 1").suggestion.as_deref(), Some("var"));
        assert_eq!(error("sett count = 1").suggestion.as_deref(), Some("set"));
    }

    #[test]
    fn when_with_cases() {
        let program = parse_source(
            "when\n  n > 10 -> say \"big\"\n  n > 5 -> set x = 1\n  else -> say n\nsay 1",
        )
        .unwrap();
        assert_eq!(program.statements.len(), 2);
        let Statement::When { arms, span: when } = &program.statements[0] else {
            panic!()
        };
        assert_eq!(*when, span(1, 1, 4));
        assert_eq!(arms.len(), 3);
        assert_eq!(arms[0].condition.as_ref().unwrap().to_string(), "n > 10");
        assert_eq!(arms[0].body.to_string(), "say \"big\"");
        assert_eq!(arms[0].span, span(2, 3, 6));
        assert_eq!(arms[1].body.to_string(), "set x = 1");
        assert_eq!(arms[2].condition, None);
        assert_eq!(arms[2].span, span(4, 3, 4));
        assert_eq!(program.statements[1].to_string(), "say 1");
    }

    #[test]
    fn when_cases_can_hold_another_when() {
        let program = parse_source(
            "when\n  a -> when\n    b -> say 1\n    else -> say 2\n  else -> say 3\nsay 4",
        )
        .unwrap();
        assert_eq!(program.statements.len(), 2);
        let Statement::When { arms, .. } = &program.statements[0] else {
            panic!()
        };
        assert_eq!(arms.len(), 2);
        assert!(matches!(*arms[0].body, Statement::When { .. }));
    }

    #[test]
    fn when_cases_can_hold_indented_lines() {
        let program =
            parse_source("when\n  a ->\n    total = 5\n    say total\n  else -> say 3\nsay 4")
                .unwrap();
        assert_eq!(program.statements.len(), 2);
        let Statement::When { arms, .. } = &program.statements[0] else {
            panic!()
        };
        let Statement::Block { body, span: arrow } = &*arms[0].body else {
            panic!()
        };
        assert_eq!(*arrow, span(2, 5, 2));
        assert_eq!(body.len(), 2);
        assert_eq!(body[0].to_string(), "total = 5");
        assert_eq!(arms[1].body.to_string(), "say 3");
    }

    #[test]
    fn found_and_missing_can_hold_indented_lines() {
        let program = parse_source(
            "when price(\"x\")\n  found p ->\n    doubled = p * 2\n    say doubled\n  missing ->\n    say \"none\"\nsay 4",
        )
        .unwrap();
        assert_eq!(program.statements.len(), 2);
        let Statement::Match { arms, .. } = &program.statements[0] else {
            panic!()
        };
        assert!(matches!(&*arms[0].body, Statement::Block { body, .. } if body.len() == 2));
        assert!(matches!(&*arms[1].body, Statement::Block { body, .. } if body.len() == 1));
    }

    #[test]
    fn transactions_take_their_on_line_after_the_block() {
        let program = parse_source(
            "transaction \"data/a.db\"\n  x = 1\n  say x\non DatabaseFailed -> say \"no\"\nsay 2",
        )
        .unwrap();
        assert_eq!(program.statements.len(), 2);
        let Statement::Transaction { body, handler, .. } = &program.statements[0] else {
            panic!()
        };
        assert_eq!(body.len(), 2);
        assert_eq!(handler.as_ref().unwrap().name, "DatabaseFailed");
        assert_eq!(program.statements[1].to_string(), "say 2");
    }

    #[test]
    fn transactions_need_a_database_lines_and_no_nesting() {
        let err = error("transaction\n  x = 1");
        assert!(err.message.contains("needs the database it changes"));
        let err = error("transaction \"a.db\"\nsay 1");
        assert!(err.message.contains("has no lines"));
        let err = error("transaction \"a.db\"\n  transaction \"b.db\"\n    x = 1");
        assert!(
            err.message
                .starts_with("transaction can't go inside a transaction."),
            "{}",
            err.message
        );
    }

    #[test]
    fn a_case_block_cannot_hold_definitions() {
        let err = error("when\n  a ->\n    fn f() -> number\n      return 1");
        assert_eq!((err.line, err.column), (3, 5));
        assert!(err.message.starts_with("fn can't go inside a case."));
    }

    #[test]
    fn when_at_the_end_of_the_file() {
        let program = parse_source("when\n  a -> say 1").unwrap();
        assert_eq!(program.statements.len(), 1);
    }

    #[test]
    fn a_check_can_expect_a_failure() {
        let program = parse_source(
            "check half(3) fails Odd\n--- example: half(3) fails Odd \"3 is odd\"\nfn f()\n  say 1\n",
        )
        .unwrap();
        assert_eq!(program.statements[0].to_string(), "check half(3) fails Odd");
        // An example right above a function runs after it.
        assert_eq!(
            program.statements[2].to_string(),
            "--- example: half(3) fails Odd \"3 is odd\""
        );

        let err = error("check half(3) fails");
        assert_eq!((err.line, err.column), (1, 15));
        assert!(err.message.starts_with("fails needs the failure's name"));
        let err = error("check half(3) fails odd");
        assert_eq!(err.suggestion.as_deref(), Some("Odd"));
        let err = error("check 3 fails Odd");
        assert!(err.message.contains("3 isn't a call"));
        let err = error("check try half(3) fails Odd");
        assert!(err.message.contains("doesn't need try"));
        assert!(error("check half(3) fails Odd and true")
            .message
            .contains("found and"));
    }

    #[test]
    fn whole_is_a_word_only_before_number() {
        let program = parse_source(
            "whole = 3\nfn f(whole: whole number where 1..3, all: list of whole number) -> maybe whole number\n  return missing\n",
        )
        .unwrap();
        let Statement::Function { params, result, .. } = &program.statements[1] else {
            panic!("not a function");
        };
        assert_eq!(params[0].name, "whole");
        assert_eq!(params[0].kind, SigKind::Whole);
        assert!(params[0].rule.is_some());
        assert_eq!(params[1].kind, SigKind::List(Box::new(SigKind::Whole)));
        assert_eq!(result.as_ref().unwrap().written(), "maybe whole number");
        assert_eq!(
            kind_read_as("as list of whole number"),
            Some(params[1].kind.clone())
        );

        for wrong in ["whole", "int", "integer"] {
            let err = error(&format!("fn f(n: {wrong})\n  say n\n"));
            assert_eq!(err.suggestion.as_deref(), Some("whole number"));
        }
        let err = error("var all = list of whole number\n");
        assert_eq!(err.suggestion.as_deref(), Some("list of number"));
    }

    #[test]
    fn when_needs_cases_below_it() {
        let err = error("when\nsay 1");
        assert_eq!((err.line, err.column), (1, 1));
        assert!(err.message.contains("has no cases"));

        let err = error("when x > 1 -> say 1");
        assert!(err.message.contains("go on the lines below it"));
    }

    #[test]
    fn when_cases_need_an_arrow_and_a_statement() {
        let err = error("when\n  n > 1 say 1");
        assert_eq!((err.line, err.column), (2, 9));
        assert!(err.message.contains("needs -> after n > 1"));
        assert_eq!(err.suggestion.as_deref(), Some("n > 1 -> say \"...\""));

        let err = error("when\n  n > 1");
        assert_eq!((err.line, err.column), (2, 3));

        let err = error("when\n  n > 1 ->");
        assert_eq!((err.line, err.column), (2, 9));
        assert!(err.message.contains("needs something to do"));
    }

    #[test]
    fn else_must_be_the_last_case() {
        let err = error("when\n  else -> say 1\n  a -> say 2");
        assert_eq!((err.line, err.column), (3, 3));
        assert!(err.message.contains("can never run"));
    }

    #[test]
    fn else_only_goes_inside_when() {
        let err = error("else -> say 1");
        assert!(err.message.contains("only goes inside a when"));
    }

    #[test]
    fn a_when_case_cannot_create_a_value() {
        let err = error("when\n  a -> total = 5");
        assert_eq!((err.line, err.column), (2, 8));
        assert_eq!(err.suggestion.as_deref(), Some("set total = 5"));

        let err = error("when\n  a -> var total = 5");
        assert_eq!(err.suggestion.as_deref(), Some("set total = 5"));
    }

    #[test]
    fn unexpected_indentation_is_explained() {
        let err = error("say 1\n  say 2");
        assert_eq!((err.line, err.column), (2, 3));
        assert!(err.message.contains("nothing above it starts a block"));
    }

    #[test]
    fn an_arrow_outside_when_is_explained() {
        let err = error("say 1 -> say 2");
        assert!(err.message.contains("-> only goes inside a when"));
    }

    #[test]
    fn a_for_loop_counts_through_a_range() {
        let program = parse_source("for i in 1..3\n  say i\n").unwrap();
        let Statement::For { name, body, .. } = &program.statements[0] else {
            panic!("expected a for");
        };
        assert_eq!(name, "i");
        assert_eq!(body.len(), 1);
        assert_eq!(program.statements[0].to_string(), "for i in 1..3");
    }

    #[test]
    fn a_for_needs_in_a_range_and_a_body() {
        let err = error("for i 1..3\n  say i");
        assert!(err.message.contains("for needs in after i"));
        let err = error("for i in 1 3\n  say i");
        assert!(err.message.contains("needs .."));
        let err = error("for i in 1..3");
        assert!(err.message.contains("nothing to repeat"));
        assert!(parse_source("for i in 1..3\n  total = i\n  var left = i\n").is_ok());
    }

    #[test]
    fn an_arrow_after_say_is_not_part_of_say() {
        let err = error("say -> \"Hello\"");
        assert!(err.message.contains("belongs inside a when"));
        assert_eq!(err.suggestion.as_deref(), Some("say \"Hello\""));
    }

    #[test]
    fn contracts_and_fails_come_first_in_any_order() {
        let program = parse_source(
            "fn withdraw(amount: USD) -> USD\n  require amount > 0 USD\n  fails Declined\n  ensure result >= 0 USD\n  return amount\n",
        )
        .unwrap();
        let Statement::Function {
            fails,
            contracts,
            body,
            ..
        } = &program.statements[0]
        else {
            panic!("expected a function");
        };
        assert_eq!(fails.len(), 1);
        assert_eq!(contracts.len(), 2);
        assert!(!contracts[0].ensure);
        assert!(contracts[1].ensure);
        assert_eq!(contracts[1].condition.to_string(), "result >= 0 USD");
        assert_eq!(body.len(), 1);
    }

    #[test]
    fn a_contract_after_the_first_line_of_work_is_a_mistake() {
        let err = error("fn f(n: number) -> number\n  say n\n  require n > 0\n  return n\n");
        assert!(err
            .message
            .contains("require goes at the top of a function"));
        let outside = error("require 1 > 0\n");
        assert!(outside.message.contains("require goes inside a function"));
    }

    #[test]
    fn a_contract_needs_one_condition() {
        let empty = error("fn f(n: number) -> number\n  ensure\n  return n\n");
        assert!(empty.message.starts_with("ensure needs a condition"));
        let extra = error("fn f(n: number) -> number\n  require n > 0 n\n  return n\n");
        assert!(extra.message.contains("Join two with and."));
        let twice = error("fn f(n: number) -> number\n  fails A\n  fails B\n  return n\n");
        assert!(twice.message.contains("already has a fails line"));
    }

    #[test]
    fn a_parameter_can_have_a_range() {
        let program =
            parse_source("fn book(guests: number where 1..500) -> text\n  return \"ok\"\n")
                .unwrap();
        let Statement::Function { params, .. } = &program.statements[0] else {
            panic!("expected a function");
        };
        let rule = params[0].rule.as_ref().unwrap();
        assert_eq!(rule.to_string(), "where 1..500");
        assert_eq!(rule.range(), "from 1 through 500");
        let money = parse_source("fn f(a: USD where -5 USD..0 USD) -> USD\n  return a\n").unwrap();
        let Statement::Function { params, .. } = &money.statements[0] else {
            panic!("expected a function");
        };
        assert_eq!(
            params[0].rule.as_ref().unwrap().to_string(),
            "where -5 USD..0 USD"
        );
    }

    #[test]
    fn a_range_is_two_written_values() {
        let empty = error("fn f(n: number where) -> number\n  return n\n");
        assert!(empty.message.starts_with("where needs a range after it."));
        let one = error("fn f(n: number where 5) -> number\n  return n\n");
        assert!(one.message.starts_with("This range needs .. after 5"));
        let open = error("fn f(n: number where 5..) -> number\n  return n\n");
        assert!(open
            .message
            .starts_with("This range is missing the largest value"));
        let worked = error("fn f(n: number, m: number where 0..n) -> number\n  return n\n");
        assert!(worked.message.contains("but n has to be worked out"));
        let result = error("fn f(n: number) -> number where 0..5\n  return n\n");
        assert!(result.message.starts_with("where goes on a parameter"));
    }

    #[test]
    fn where_filters_a_list_and_can_follow_get_and_sum() {
        let program = parse_source("say students where score >= 50 and paid\n").unwrap();
        let Statement::Say { value, .. } = &program.statements[0] else {
            panic!("expected say");
        };
        assert!(matches!(value.kind, ExprKind::Where { .. }));
        assert_eq!(value.to_string(), "students where score >= 50 and paid");
        let program = parse_source("say sum fee of roster where paid == false\n").unwrap();
        let Statement::Say { value, .. } = &program.statements[0] else {
            panic!("expected say");
        };
        let ExprKind::Sum { list, .. } = &value.kind else {
            panic!("expected sum");
        };
        assert!(matches!(list.kind, ExprKind::Where { .. }));
        let chained = parse_source("say s where a > 1 where b < 2\n").unwrap();
        let Statement::Say { value, .. } = &chained.statements[0] else {
            panic!("expected say");
        };
        let ExprKind::Where { list, .. } = &value.kind else {
            panic!("expected where");
        };
        assert!(matches!(list.kind, ExprKind::Where { .. }));
        let empty = error("say students where\n");
        assert!(empty
            .message
            .starts_with("where needs a condition after it."));
    }

    #[test]
    fn a_type_names_its_fields_and_makes_records() {
        let program = parse_source("type Booking\n  venue: text\n  guests: number where 1..500\n  note: maybe text\nb = Booking venue = \"Hall\", guests = 9, note = missing\nc = Booking\n  venue = \"Garden\"\n  guests = 4\n  note = missing\n").unwrap();
        let Statement::Type { name, fields, .. } = &program.statements[0] else {
            panic!("expected a type");
        };
        assert_eq!(name, "Booking");
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[1].rule.as_ref().unwrap().to_string(), "where 1..500");
        let Statement::Let { value, .. } = &program.statements[1] else {
            panic!("expected a value");
        };
        assert_eq!(
            value.to_string(),
            "Booking venue = \"Hall\", guests = 9, note = missing"
        );
        assert!(matches!(program.statements[2], Statement::Let { .. }));
        let fn_kind =
            parse_source("fn f(b: Booking) -> list of Booking\n  return list b\n").unwrap();
        let Statement::Function { params, .. } = &fn_kind.statements[0] else {
            panic!("expected a function");
        };
        assert_eq!(params[0].kind, SigKind::Named("Booking".to_string()));
    }

    #[test]
    fn a_type_needs_a_capital_name_and_fields() {
        let lower = error("type booking\n  venue: text\n");
        assert_eq!(lower.suggestion.as_deref(), Some("type Booking"));
        let empty = error("type Booking\nsay 1\n");
        assert!(empty.message.starts_with("type Booking has no fields."));
        let twice = error("type Booking\n  venue: text\n  venue: text\n");
        assert!(twice.message.contains("already has a field called venue"));
        let inside =
            error("fn f(n: number) -> number\n  type Booking\n    venue: text\n  return n\n");
        assert!(inside
            .message
            .starts_with("A type is written at the top level"));
    }

    #[test]
    fn money_words_are_read_in_full() {
        let shown = |source: &str| {
            let program = parse_source(source).unwrap();
            let Statement::Say { value, .. } = &program.statements[0] else {
                panic!("expected say");
            };
            value.to_string()
        };
        assert_eq!(
            shown("say round up total * 2 to cents\n"),
            "round up total * 2 to cents"
        );
        assert_eq!(shown("say round x to 2 places\n"), "round x to 2 places");
        assert_eq!(
            shown("say round half up fee to cents\n"),
            "round half up fee to cents"
        );
        assert_eq!(shown("say round half\n"), "round half");
        assert_eq!(
            shown("say today in \"Asia/Dubai\"\n"),
            "today in \"Asia/Dubai\""
        );
        assert_eq!(
            shown("say time \"2026-12-04 18:30\" in z\n"),
            "time \"2026-12-04 18:30\" in z"
        );
        assert_eq!(shown("say start + n days\n"), "start + n days");
        assert_eq!(
            shown("say days between a and b + 1 day\n"),
            "days between a and b + 1 days"
        );
        assert_eq!(shown("say now in zone\n"), "now in zone");
        let reserved = parse_source("var now = 3\n").unwrap_err();
        assert!(reserved
            .message
            .starts_with("now is one of Quill's own words"));
        assert_eq!(shown("say split 100 USD into 3\n"), "split 100 USD into 3");
        assert_eq!(
            shown("say split fee by list 70, 30\n"),
            "split fee by list 70, 30"
        );
        assert_eq!(shown("say 20% of fee + 1 USD\n"), "20% of fee + 1 USD");
        assert_eq!(
            shown("say convert 100 USD to EUR at 0.92\n"),
            "convert 100 USD to EUR at 0.92"
        );
        assert_eq!(shown("say 7 % 3\n"), "7 % 3");
        assert!(error("say convert 100 USD to EUR\n")
            .message
            .starts_with("convert needs the rate"));
        assert!(error("say split 10 USD\n")
            .message
            .contains("needs into and a count"));
        assert!(error("say round x to 2\n")
            .message
            .starts_with("round needs places after 2"));
    }

    #[test]
    fn bring_names_a_file_or_a_path() {
        let program = parse_source("bring billing\nbring \"shared/money.quill\"\n").unwrap();
        assert_eq!(program.statements[0].to_string(), "bring billing");
        assert_eq!(
            program.statements[1].to_string(),
            "bring \"shared/money.quill\""
        );
        let dotted = error("bring billing.quill\n");
        assert_eq!(dotted.suggestion.as_deref(), Some("bring billing"));
        let inside = error("fn f() -> number\n  bring billing\n  return 1\n");
        assert!(inside.message.starts_with("bring goes at the top level"));
        let keyword = error("fn split(n: number) -> number\n  return n\n");
        assert!(keyword
            .message
            .starts_with("split is one of Quill's own words"));
    }

    #[test]
    fn permit_names_what_the_program_may_touch() {
        let program =
            parse_source("permit read \"config\"\npermit net \"api.stripe.com\"\n").unwrap();
        assert_eq!(program.statements[0].to_string(), "permit read \"config\"");
        assert_eq!(
            program.statements[1].to_string(),
            "permit net \"api.stripe.com\""
        );
        let unknown = error("permit raed \"x\"\n");
        assert_eq!(unknown.suggestion.as_deref(), Some("permit read"));
        let bare = error("permit env STRIPE_KEY\n");
        assert!(bare
            .message
            .starts_with("permit env needs the name of a setting, written in quotes."));
    }

    #[test]
    fn ask_reads_a_question_and_the_kind_of_its_answer() {
        let shown = |source: &str| {
            let program = parse_source(source).unwrap();
            let Statement::Say { value, .. } = &program.statements[0] else {
                panic!("expected say");
            };
            value.to_string()
        };
        assert_eq!(
            shown("say ask \"Summarize: {text}\"\n"),
            "ask \"Summarize: {text}\""
        );
        assert_eq!(
            shown("say ask \"Rate it\" as Review\n"),
            "ask \"Rate it\" as Review"
        );
        assert_eq!(
            shown("say ask \"Name three\" as list of text\n"),
            "ask \"Name three\" as list of text"
        );
        assert!(error("say ask\n")
            .message
            .starts_with("ask needs the question"));
    }

    #[test]
    fn a_route_becomes_a_function_that_responds() {
        let program = parse_source("route GET \"/bookings/{id}\"\n  respond 200, id\n").unwrap();
        let Statement::Function {
            name, params, body, ..
        } = &program.statements[0]
        else {
            panic!("expected a route");
        };
        assert_eq!(name, "route GET /bookings/{id}");
        let names: Vec<&str> = params.iter().map(|param| param.name.as_str()).collect();
        assert_eq!(names, ["request", "id"]);
        assert!(matches!(body[0], Statement::Return { .. }));
        assert_eq!(
            error("route get \"/x\"\n  respond 200, 1\n")
                .suggestion
                .as_deref(),
            Some("GET")
        );
        assert!(error("route GET \"x\"\n  respond 200, 1\n")
            .message
            .starts_with("A route's path starts with /"));
        assert!(error("route GET \"/x\"\n  return 1\n")
            .message
            .starts_with("A route answers with respond"));
        assert!(error("respond 200, 1\n")
            .message
            .starts_with("respond goes inside a route"));
    }

    #[test]
    fn when_gives_a_value() {
        let program =
            parse_source("label = when\n  1 > 0 -> \"a\"\n  else -> \"b\"\nsay label\n").unwrap();
        let Statement::Let { value, .. } = &program.statements[0] else {
            panic!("expected a value");
        };
        let ExprKind::When(arms) = &value.kind else {
            panic!("expected a when");
        };
        assert_eq!(arms.len(), 2);
        assert!(arms[1].condition.is_none());
        assert_eq!(program.statements.len(), 2);
    }

    #[test]
    fn a_when_value_needs_else_last() {
        let err = error("x = when\n  1 > 0 -> \"a\"\n");
        assert!(err
            .message
            .starts_with("A when that gives a value needs else"));
        let after = error("x = when\n  else -> \"b\"\n  1 > 0 -> \"a\"\n");
        assert!(after.message.contains("comes after else"));
    }

    #[test]
    fn a_when_value_gives_values_not_statements() {
        let err = error("x = when\n  1 > 0 -> say \"a\"\n  else -> \"b\"\n");
        assert!(err
            .message
            .contains("each case gives a value after ->, not say"));
        let no_cases = error("x = when 5\n");
        assert!(no_cases.message.contains("This when has no cases."));
        let value_case = error("x = when s\n  paid -> say 1\n");
        assert!(value_case
            .message
            .contains("each case gives a value after ->, not say"));
    }

    #[test]
    fn on_takes_a_statement_or_a_value() {
        let program = parse_source(
            "fn f() -> text\n  fails A, B\n  fail A\nx = f()\n  on A -> \"a\"\n  on B -> say \"b\"\n",
        )
        .unwrap();
        let Statement::Let { handlers, .. } = &program.statements[1] else {
            panic!("expected a value");
        };
        assert!(matches!(handlers[0].body, Recovery::Value(_)));
        assert!(matches!(handlers[1].body, Recovery::Stop(_)));
    }

    #[test]
    fn a_call_after_on_under_a_call_statement_runs_it() {
        let program =
            parse_source("fn f()\n  fails A\n  fail A\nfn log()\n  say 1\nf()\n  on A -> log()\n")
                .unwrap();
        let Statement::Call { handlers, .. } = &program.statements[2] else {
            panic!("expected a call");
        };
        assert!(matches!(handlers[0].body, Recovery::Stop(_)));
    }

    #[test]
    fn examples_above_a_function_run_after_it() {
        let program = parse_source(
            "--- Doubles n.\n--- example: double(2) == 4\n--- example: double(0) == 0\nfn double(n: number) -> number\n  return n * 2\nsay double(1)\n",
        )
        .unwrap();
        let lines: Vec<usize> = program.statements.iter().map(Statement::line).collect();
        assert_eq!(lines, vec![4, 2, 3, 6]);
    }

    #[test]
    fn examples_not_directly_above_a_function_stay_where_they_are() {
        let program = parse_source(
            "--- example: 1 + 1 == 2\nsay 1\nfn double(n: number) -> number\n  return n * 2\n",
        )
        .unwrap();
        let lines: Vec<usize> = program.statements.iter().map(Statement::line).collect();
        assert_eq!(lines, vec![1, 2, 3]);
    }

    #[test]
    fn a_choice_type_lists_its_choices() {
        let program = parse_source("type Status is one of pending, paid\n").unwrap();
        let Statement::Type {
            choices, fields, ..
        } = &program.statements[0]
        else {
            panic!()
        };
        assert!(fields.is_empty());
        let names: Vec<&str> = choices.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["pending", "paid"]);
        let wrong = parse_source("type Status is pending, paid\n").unwrap_err();
        assert_eq!(
            wrong.suggestion.as_deref(),
            Some("type Status is one of pending, paid")
        );
        let wrong = parse_source("type Status is one of Pending\n").unwrap_err();
        assert!(wrong
            .message
            .starts_with("A choice is written in small letters"));
        let wrong = parse_source("type Status is one of paid, paid\n").unwrap_err();
        assert!(wrong
            .message
            .starts_with("paid is already a choice of Status"));
        let wrong = parse_source("when s\n  Status.paid -> say 1\n").unwrap_err();
        assert!(wrong
            .message
            .starts_with("Under when, a choice is written by its name alone."));
    }

    #[test]
    fn a_failure_can_carry_a_reason() {
        let program = parse_source(
            "fn charge(a: USD) -> text\n  fails Declined\n  fail Declined \"expired\"\nx = charge(1 USD)\n  on Declined why -> why\n",
        )
        .unwrap();
        let Statement::Function { body, .. } = &program.statements[0] else {
            panic!()
        };
        assert!(matches!(
            &body[0],
            Statement::Fail {
                reason: Some(_),
                ..
            }
        ));
        let Statement::Let { handlers, .. } = &program.statements[1] else {
            panic!()
        };
        assert_eq!(
            handlers[0].reason.as_ref().map(|(name, _)| name.as_str()),
            Some("why")
        );
        let wrong = parse_source("x = charge(1 USD)\n  on Declined true -> 1\n").unwrap_err();
        assert!(wrong.message.contains("can't name the reason"));
    }

    #[test]
    fn joining_written_lists_needs_brackets() {
        let wrong = parse_source("xs = list 1, 2 + list 3\n").unwrap_err();
        assert!(wrong
            .message
            .starts_with("list 1, 2 + list 3 reads as one list, whose last item is 2 + list 3."));
        assert_eq!(wrong.suggestion.as_deref(), Some("(list 1, 2) + (list 3)"));
        assert!(parse_source("xs = (list 1, 2) + (list 3)\nys = list 1 + 2, 3\n").is_ok());
    }

    #[test]
    fn a_list_ends_where_the_next_field_begins() {
        let program = parse_source(
            "p = record tags = list 1, 2, note = \"x\"\nq = p with tags = list 3, note = \"y\"\n",
        )
        .unwrap();
        assert_eq!(program.statements.len(), 2);
        assert!(parse_source("p = record tags = (list 1, 2), note = \"x\"\n").is_ok());
    }

    #[test]
    fn a_field_can_have_the_name_of_any_word_of_quill() {
        let words = "say check var set when else for in list record of at get sum with fn return maybe found missing fails fail on try require ensure where type round split convert today now bring permit allow as ask route respond transaction true false and or not";
        for word in words.split(' ') {
            for source in [
                format!("type Event\n  {word}: text\n  id: text\n"),
                format!("x = record {word} = 1, id = 2\n"),
                format!("x = record id = 2, {word} = 1\n"),
                format!("x = record\n  {word} = 1\n  id = 2\n"),
                format!("x = Event {word} = 1\n"),
                format!("x = event with {word} = 1\n"),
                format!("x = event.{word}\n"),
                format!("say \"{{event.{word}}}\"\n"),
                format!("set event.{word} = 1\n"),
                format!("x = get {word} of events\n"),
                format!("x = get id, {word} of events\n"),
                format!("x = sum {word} of events by {word}\n"),
                format!("x = average {word} of events\n"),
                format!("x = events sorted by {word}\n"),
            ] {
                let parsed = parse_source(&source);
                assert!(parsed.is_ok(), "{source}{parsed:?}");
            }
            // A value still can't.
            assert!(parse_source(&format!("{word} = 1\n")).is_err(), "{word}");
            assert!(
                parse_source(&format!("var {word} = 1\n")).is_err(),
                "{word}"
            );
            let parameter = parse_source(&format!("fn f({word}: text)\n  say 1\n")).unwrap_err();
            assert!(
                parameter.message.contains("so it can't name a parameter"),
                "{parameter:?}"
            );
        }
    }

    #[test]
    fn a_word_after_highest_that_goes_on_is_not_the_field() {
        for (source, field) in [
            ("x = events sorted by highest where fee > 1\n", "highest"),
            ("x = events sorted by highest type where fee > 1\n", "type"),
        ] {
            let program = parse_source(source).unwrap();
            assert!(
                format!("{program:?}").contains(&format!("field: Some(\"{field}\")")),
                "{program:?}"
            );
        }
    }

    #[test]
    fn with_after_a_record_is_a_changed_copy() {
        let program =
            parse_source("b = a with x = 1, y = 2\nsay join names with \", \"\n").unwrap();
        let Statement::Let { value, .. } = &program.statements[0] else {
            panic!()
        };
        assert!(matches!(&value.kind, ExprKind::With { fields, .. } if fields.len() == 2));
        assert_eq!(value.to_string(), "a with x = 1, y = 2");
    }

    /// Every way to put a value or a block inside another one, `deep` times.
    fn nested_programs(deep: usize) -> Vec<String> {
        let mut blocks = String::new();
        for level in 0..deep {
            blocks.push_str(&format!("{}for i{level} in 1..1\n", "  ".repeat(level)));
        }
        blocks.push_str(&format!("{}say 1\n", "  ".repeat(deep)));
        vec![
            format!("x = {}1{}\nsay x\n", "(".repeat(deep), ")".repeat(deep)),
            format!("x = {}true\nsay x\n", "not ".repeat(deep)),
            format!("x = {}1\nsay x\n", "- ".repeat(deep)),
            format!("x = {}\"a\"\nsay x\n", "trim ".repeat(deep)),
            format!("fn f(a: {}text)\n  say 1\n", "list of ".repeat(deep)),
            format!(
                "fn f(n: number) -> number\n  return n\nx = {}1{}\n",
                "f(".repeat(deep),
                ")".repeat(deep)
            ),
            blocks,
        ]
    }

    /// Long and deep at once: `(((1 + 1 + ...) + 1 + ...)`, which grows with every bracket.
    fn long_and_deep(deep: usize, steps: usize) -> String {
        format!(
            "x = {}1{}\nsay x\n",
            "(".repeat(deep),
            format!("{})", " + 1".repeat(steps)).repeat(deep)
        )
    }

    /// Runs `test` on a stack of `megabytes` for a release build. Without optimizing,
    /// each level takes many times more.
    fn on_a_stack_of(megabytes: usize, test: fn()) {
        let size = megabytes * if cfg!(debug_assertions) { 32 } else { 1 };
        let thread = std::thread::Builder::new().stack_size(size << 20);
        thread.spawn(test).unwrap().join().unwrap();
    }

    #[test]
    fn deeply_nested_programs_are_refused_not_a_crash() {
        on_a_stack_of(1, || {
            for source in nested_programs(5_000) {
                let problem = crate::compile_source(&source).unwrap_err().remove(0);
                let message = &problem.message;
                assert!(message.contains("deep inside each other"), "{message}");
            }
        });
    }

    #[test]
    fn a_value_with_too_many_steps_is_refused_not_a_crash() {
        let long = [
            format!("x = 1{}\n", " + 1".repeat(50_000)),
            format!("x = 1{}\n", " * 1".repeat(50_000)),
            format!("x = true{}\n", " and true".repeat(50_000)),
            format!("x = true{}\n", " or true".repeat(50_000)),
            format!("r = record a = 1\nx = r{}\n", ".a".repeat(50_000)),
            format!("r = list 1\nx = r{}\n", " where true".repeat(5_000)),
            long_and_deep(20, 100),
        ];
        for source in long {
            let problem = crate::compile_source(&source).unwrap_err().remove(0);
            assert!(
                problem.message.contains("more than 500 steps"),
                "{}",
                problem.message
            );
        }
    }

    #[test]
    fn ordinary_depth_and_length_are_accepted() {
        // 1 MB is the smallest stack Quill runs on: the playground's.
        on_a_stack_of(1, || {
            let mut out = Vec::new();
            for source in nested_programs(28) {
                let ran = crate::run_source(&source, &mut out);
                assert!(ran.is_ok(), "{:.40}: {ran:?}", source);
            }
            let ran = crate::run_source(&long_and_deep(20, 15), &mut out);
            assert!(ran.is_ok(), "{ran:?}");
            // Many items side by side aren't deep, however many steps they have together.
            let items = vec!["1 + 2 + 3"; 2_000].join(", ");
            let source = format!("x = list {items}\nsay count of x\n");
            assert!(crate::run_source(&source, &mut out).is_ok());
        });
    }
}
