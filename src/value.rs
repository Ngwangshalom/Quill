//! Values that Quill programs work with at runtime.

use std::fmt;

use crate::decimal::{minor_digits, Decimal};

#[derive(Debug, Clone)]
pub enum Value {
    Text(String),
    /// An exact decimal, so money and prices never round by surprise.
    Number(Decimal),
    /// The result of a comparison: `true` or `false`.
    Bool(bool),
    /// Values in order, all of one kind. The first item is at position 1.
    List(Vec<Value>),
    /// Named fields. Order on the page doesn't change which field is which.
    Record(Vec<(String, Value)>),
    /// An amount in one currency, such as `100 USD`.
    Money {
        amount: Decimal,
        currency: String,
    },
    /// A maybe that holds a value.
    Found(Box<Value>),
    /// A maybe that holds nothing.
    Missing,
    /// A failure raised by `fail`, caught by `on` or passed on by `try`. `reason` says
    /// why, for `on Declined why -> ...`.
    Failure {
        name: String,
        reason: String,
    },
    /// A day on the calendar: `2026-12-04`.
    Date(jiff::civil::Date),
    /// A moment, shown in a time zone: `2026-12-04 18:30 Asia/Dubai`.
    Time(Box<jiff::ZonedDateTime>),
    /// `3 days`: a count of a unit, added to a date or a time.
    Duration {
        count: i64,
        unit: crate::clock::Unit,
    },
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Text(left), Value::Text(right)) => left == right,
            (Value::Number(left), Value::Number(right)) => left == right,
            (Value::Bool(left), Value::Bool(right)) => left == right,
            (Value::List(left), Value::List(right)) => left == right,
            (Value::Record(left), Value::Record(right)) => {
                left.len() == right.len()
                    && left.iter().all(|(name, value)| {
                        right.iter().any(|(other_name, other_value)| {
                            other_name == name && other_value == value
                        })
                    })
            }
            (
                Value::Money {
                    amount: left,
                    currency: left_code,
                },
                Value::Money {
                    amount: right,
                    currency: right_code,
                },
            ) => left == right && left_code == right_code,
            (Value::Found(left), Value::Found(right)) => left == right,
            (Value::Missing, Value::Missing) => true,
            (Value::Failure { name: left, .. }, Value::Failure { name: right, .. }) => {
                left == right
            }
            (Value::Date(left), Value::Date(right)) => left == right,
            // The same moment is the same time, in whichever zone it is shown.
            (Value::Time(left), Value::Time(right)) => left.timestamp() == right.timestamp(),
            (
                Value::Duration { count, unit },
                Value::Duration {
                    count: other,
                    unit: other_unit,
                },
            ) => count == other && unit == other_unit,
            _ => false,
        }
    }
}

/// How `say` shows a value.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Text(text) => write!(f, "{text}"),
            Value::Number(number) => write!(f, "{number}"),
            Value::Bool(value) => write!(f, "{value}"),
            Value::List(items) if items.is_empty() => write!(f, "an empty list"),
            // A list of records shows one record on each line, its fields side by side.
            Value::List(items) if matches!(items[0], Value::Record(_)) => {
                let lines: Vec<String> = items.iter().map(Value::one_line).collect();
                write!(f, "{}", lines.join("\n"))
            }
            Value::List(items) => {
                let shown: Vec<String> = items.iter().map(Value::inside).collect();
                write!(f, "{}", shown.join(", "))
            }
            // One record on its own shows one field on each line.
            Value::Record(fields) => {
                for (index, (name, value)) in fields.iter().enumerate() {
                    if index > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{name}: {}", value.inside())?;
                }
                Ok(())
            }
            Value::Money { amount, currency } => {
                write!(f, "{} {currency}", amount.as_money(minor_digits(currency)))
            }
            Value::Found(value) => write!(f, "found {value}"),
            Value::Missing => write!(f, "missing"),
            Value::Failure { name, .. } => write!(f, "{name}"),
            Value::Date(date) => write!(f, "{date}"),
            Value::Time(moment) => write!(f, "{}", crate::clock::show_time(moment)),
            Value::Duration { count, unit } => write!(f, "{count} {}", unit.word(*count)),
        }
    }
}

impl Value {
    /// A record as one line, `name: Amina, fee: 500 USD`. Anything else as usual.
    fn one_line(&self) -> String {
        match self {
            Value::Record(fields) => fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", value.inside()))
                .collect::<Vec<_>>()
                .join(", "),
            other => other.inside(),
        }
    }

    /// A value put inside text, `"Orders: {orders}"`: always one line.
    pub fn in_text(&self) -> String {
        self.one_line()
    }

    /// A value shown inside a line, as a field or a list item: a record is in brackets,
    /// so its fields don't run into the fields around it.
    fn inside(&self) -> String {
        match self {
            Value::Record(_) => format!("({})", self.one_line()),
            Value::List(items) if !items.is_empty() => {
                let shown: Vec<String> = items.iter().map(Value::inside).collect();
                shown.join(", ")
            }
            Value::Found(value) => format!("found {}", value.inside()),
            other => other.to_string(),
        }
    }

    /// A failure called `name`, with the reason the caller reads in `on name why -> ...`.
    pub fn failure(name: &str, reason: impl Into<String>) -> Value {
        Value::Failure {
            name: name.to_string(),
            reason: reason.into(),
        }
    }

    /// The value written the way it would appear in Quill source.
    pub fn written(&self) -> String {
        match self {
            Value::Text(text) => format!("\"{}\"", escape(text)),
            Value::Number(number) => number.to_string(),
            Value::Bool(value) => value.to_string(),
            Value::List(items) if items.is_empty() => "an empty list".to_string(),
            Value::List(items) => {
                let shown: Vec<String> = items.iter().map(Value::written).collect();
                format!("list {}", shown.join(", "))
            }
            Value::Record(fields) => {
                let shown: Vec<String> = fields
                    .iter()
                    .map(|(name, value)| format!("{name} = {}", value.written()))
                    .collect();
                format!("record {}", shown.join(", "))
            }
            Value::Money { amount, currency } => {
                format!("{} {currency}", amount.as_money(minor_digits(currency)))
            }
            Value::Found(value) => format!("found {}", value.written()),
            Value::Missing => "missing".to_string(),
            Value::Failure { name, .. } => name.clone(),
            Value::Date(date) => format!("date \"{date}\""),
            Value::Time(moment) => crate::clock::written_time(moment),
            Value::Duration { count, unit } => format!("{count} {}", unit.word(*count)),
        }
    }

    /// A short name for the kind of value, for use in a sentence.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Value::Text(_) => "text",
            Value::Number(_) => "a number",
            Value::Bool(_) => "true or false",
            Value::List(_) => "a list",
            Value::Record(_) => "a record",
            Value::Money { .. } => "money",
            Value::Found(_) | Value::Missing => "a maybe",
            Value::Failure { .. } => "a failure",
            Value::Date(_) => "a date",
            Value::Time(_) => "a time",
            Value::Duration { .. } => "a duration",
        }
    }
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}
