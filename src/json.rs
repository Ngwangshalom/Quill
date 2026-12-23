//! JSON: reading text as a Quill kind (`body as Booking`), and writing a value out
//! (`json(booking)`).
//!
//! Reading checks everything the kind says: each field is there and of its kind,
//! money is exact, and every `where` range holds. Text that doesn't fit is `Invalid`,
//! a failure the program handles with `on Invalid`. Numbers are read digit for digit,
//! never through floating point, so `0.10` stays `0.10`.

use serde_json::{Map, Number, Value as Json};

use crate::checker::KnownType;
use crate::decimal::Decimal;
use crate::parser::SigKind;
use crate::value::Value;

/// What JSON has to look like to be read as a kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Text,
    Number,
    /// A number with nothing after the point.
    Whole,
    Bool,
    Money(String),
    Date,
    Time,
    Maybe(Box<Shape>),
    List(Box<Shape>),
    Record(Vec<FieldShape>),
    /// A choice: text that is one of these names.
    Choice(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldShape {
    pub name: String,
    pub shape: Shape,
    /// From a `where 1..500` on the field.
    pub range: Option<(Decimal, Decimal)>,
}

/// The shape of `kind`. A type becomes a record of its fields.
pub fn shape_of(kind: &SigKind, types: &[KnownType]) -> Shape {
    shape_inside(kind, types, &mut Vec::new())
}

fn shape_inside(kind: &SigKind, types: &[KnownType], inside: &mut Vec<String>) -> Shape {
    match kind {
        SigKind::Text => Shape::Text,
        SigKind::Number => Shape::Number,
        SigKind::Whole => Shape::Whole,
        SigKind::Bool => Shape::Bool,
        SigKind::Money(code) => Shape::Money(code.clone()),
        SigKind::Date => Shape::Date,
        SigKind::Time => Shape::Time,
        SigKind::Maybe(inner) => Shape::Maybe(Box::new(shape_inside(inner, types, inside))),
        SigKind::List(inner) => Shape::List(Box::new(shape_inside(inner, types, inside))),
        SigKind::Named(name) => {
            // The checker has refused a type that holds itself; stop here all the same.
            if inside.contains(name) {
                return Shape::Record(Vec::new());
            }
            let Some(known) = types.iter().find(|known| &known.name == name) else {
                return Shape::Record(Vec::new());
            };
            if !known.choices.is_empty() {
                return Shape::Choice(known.choices.clone());
            }
            inside.push(name.clone());
            let fields = known
                .fields
                .iter()
                .map(|field| FieldShape {
                    name: field.name.clone(),
                    shape: shape_inside(&field.kind, types, inside),
                    range: field.rule.as_ref().and_then(|rule| {
                        Some((rule.low.written_amount()?, rule.high.written_amount()?))
                    }),
                })
                .collect();
            inside.pop();
            Shape::Record(fields)
        }
    }
}

/// Reads `text` as `shape`. The `Err` says why it doesn't fit.
pub fn read(text: &str, shape: &Shape) -> Result<Value, String> {
    // A date, a time or a choice on its own may come without JSON's quotes, as from a
    // form field or a query parameter.
    if matches!(
        shape,
        Shape::Date | Shape::Time | Shape::Choice(_) | Shape::Maybe(_)
    ) && serde_json::from_str::<Json>(text).is_err()
    {
        let inner = match shape {
            Shape::Maybe(inner) => inner.as_ref(),
            other => other,
        };
        if matches!(inner, Shape::Date | Shape::Time | Shape::Choice(_)) {
            return convert(&Json::String(text.trim().to_string()), shape, "the value");
        }
    }
    let json: Json =
        serde_json::from_str(text).map_err(|err| format!("the text isn't JSON ({err})"))?;
    convert(&json, shape, "the value")
}

fn convert(json: &Json, shape: &Shape, place: &str) -> Result<Value, String> {
    match (shape, json) {
        (Shape::Maybe(_), Json::Null) => Ok(Value::Missing),
        (Shape::Maybe(inner), json) => Ok(Value::Found(Box::new(convert(json, inner, place)?))),
        (Shape::Text, Json::String(text)) => Ok(Value::Text(text.clone())),
        (Shape::Bool, Json::Bool(value)) => Ok(Value::Bool(*value)),
        (Shape::Number, Json::Number(number)) => {
            Ok(Value::Number(exact(&number.to_string(), place)?))
        }
        // A database keeps a number that isn't whole as exact text: "2.5".
        (Shape::Number, Json::String(text)) => Ok(Value::Number(exact(text.trim(), place)?)),
        (Shape::Whole, Json::Number(_) | Json::String(_)) => {
            let number = match json {
                Json::String(text) => exact(text.trim(), place)?,
                json => exact(&json.to_string(), place)?,
            };
            if number.whole().is_none() {
                return Err(format!(
                    "{place} is {number}, but it has to be a whole number"
                ));
            }
            Ok(Value::Number(number))
        }
        (Shape::Money(code), Json::Number(number)) => Ok(Value::Money {
            amount: exact(&number.to_string(), place)?,
            currency: code.clone(),
        }),
        // Money is often sent as text, so no digit is lost on the way: "500.00".
        (Shape::Money(code), Json::String(text)) => Ok(Value::Money {
            amount: exact(text.trim(), place)?,
            currency: code.clone(),
        }),
        (Shape::Date, Json::String(text)) => crate::clock::parse_date(text)
            .map(Value::Date)
            .map_err(|_| format!("{place} is \"{text}\", which isn't a date like \"2026-12-04\"")),
        (Shape::Time, Json::String(text)) => crate::clock::parse_time(text, None)
            .map(|moment| Value::Time(Box::new(moment)))
            .map_err(|_| {
                format!(
                    "{place} is \"{text}\", which isn't a time like \"2026-12-04T18:30:00+04:00\""
                )
            }),
        (Shape::List(item), Json::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, json)| convert(json, item, &format!("item {} of {place}", index + 1)))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::List),
        (Shape::Record(fields), Json::Object(object)) => {
            let mut values = Vec::with_capacity(fields.len());
            for field in fields {
                let value = match (object.get(&field.name), &field.shape) {
                    (None, Shape::Maybe(_)) => Value::Missing,
                    (None, _) => return Err(format!("{} is missing", field.name)),
                    (Some(json), shape) => convert(json, shape, &field.name)?,
                };
                if let Some((low, high)) = field.range {
                    let amount = match &value {
                        Value::Number(number) => Some(*number),
                        Value::Money { amount, .. } => Some(*amount),
                        _ => None,
                    };
                    if amount.is_some_and(|amount| amount < low || amount > high) {
                        return Err(format!(
                            "{} is {}, but it has to be from {low} through {high}",
                            field.name,
                            value.written()
                        ));
                    }
                }
                values.push((field.name.clone(), value));
            }
            Ok(Value::Record(values))
        }
        (Shape::Choice(choices), Json::String(text)) => {
            if choices.iter().any(|choice| choice == text) {
                Ok(Value::Text(text.clone()))
            } else {
                Err(format!(
                    "{place} is \"{text}\", which isn't one of {}",
                    choices.join(", ")
                ))
            }
        }
        (shape, json) => Err(format!(
            "{place} should be {}, but it is {}",
            describe(shape),
            what(json)
        )),
    }
}

/// A JSON number as an exact Quill number: `-12.50` stays `-12.50`.
fn exact(written: &str, place: &str) -> Result<Decimal, String> {
    let (negative, digits) = match written.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, written),
    };
    let number = Decimal::parse(digits).ok_or_else(|| {
        format!("{place} is {written}, which isn't an exact number Quill can hold")
    })?;
    if negative {
        number
            .checked_neg()
            .map_err(|_| format!("{place} is too large"))
    } else {
        Ok(number)
    }
}

fn describe(shape: &Shape) -> String {
    match shape {
        Shape::Text => "text".to_string(),
        Shape::Number => "a number".to_string(),
        Shape::Whole => "a whole number".to_string(),
        Shape::Bool => "true or false".to_string(),
        Shape::Money(code) => format!("an amount in {code}"),
        Shape::Date => "a date like \"2026-12-04\"".to_string(),
        Shape::Time => "a time like \"2026-12-04T18:30:00+04:00\"".to_string(),
        Shape::Maybe(inner) => format!("{} or null", describe(inner)),
        Shape::List(_) => "a list".to_string(),
        Shape::Record(_) => "an object with fields".to_string(),
        Shape::Choice(choices) => format!("one of {}", choices.join(", ")),
    }
}

fn what(json: &Json) -> &'static str {
    match json {
        Json::Null => "null",
        Json::Bool(_) => "true or false",
        Json::Number(_) => "a number",
        Json::String(_) => "text",
        Json::Array(_) => "a list",
        Json::Object(_) => "an object",
    }
}

/// `value` as JSON text. Money is written as an exact number in its currency.
pub fn write(value: &Value) -> String {
    to_json(value).to_string()
}

fn to_json(value: &Value) -> Json {
    match value {
        Value::Text(text) => Json::String(text.clone()),
        Value::Bool(value) => Json::Bool(*value),
        Value::Number(number) => number_json(&number.to_string()),
        Value::Money { amount, .. } => number_json(&amount.to_string()),
        Value::List(items) => Json::Array(items.iter().map(to_json).collect()),
        Value::Record(fields) => {
            let mut object = Map::new();
            for (name, value) in fields {
                object.insert(name.clone(), to_json(value));
            }
            Json::Object(object)
        }
        Value::Found(inner) => to_json(inner),
        Value::Missing => Json::Null,
        Value::Failure { name, .. } => Json::String(name.clone()),
        Value::Date(date) => Json::String(date.to_string()),
        Value::Time(moment) => Json::String(crate::clock::exchanged_time(moment)),
        Value::Duration { .. } => Json::String(value.to_string()),
    }
}

fn number_json(written: &str) -> Json {
    written
        .parse::<Number>()
        .map(Json::Number)
        .unwrap_or_else(|_| Json::String(written.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn booking() -> Shape {
        Shape::Record(vec![
            FieldShape {
                name: "venue".to_string(),
                shape: Shape::Text,
                range: None,
            },
            FieldShape {
                name: "guests".to_string(),
                shape: Shape::Number,
                range: Some((Decimal::from_int(1), Decimal::from_int(500))),
            },
            FieldShape {
                name: "fee".to_string(),
                shape: Shape::Money("USD".to_string()),
                range: None,
            },
            FieldShape {
                name: "note".to_string(),
                shape: Shape::Maybe(Box::new(Shape::Text)),
                range: None,
            },
        ])
    }

    #[test]
    fn json_is_read_exactly_as_the_kind_says() {
        let value = read(
            r#"{"venue": "Hall", "guests": 120, "fee": "500.10", "extra": 1}"#,
            &booking(),
        )
        .unwrap();
        assert_eq!(
            value.written(),
            "record venue = \"Hall\", guests = 120, fee = 500.10 USD, note = missing"
        );
        let numbers = read("[0.10, -2, 3.5]", &Shape::List(Box::new(Shape::Number))).unwrap();
        assert_eq!(numbers.to_string(), "0.10, -2, 3.5");
    }

    #[test]
    fn numbers_read_from_exact_text() {
        let numbers = read(
            r#"["2.5", " 0.10 ", "-3"]"#,
            &Shape::List(Box::new(Shape::Number)),
        )
        .unwrap();
        assert_eq!(numbers.to_string(), "2.5, 0.10, -3");
        assert!(read(r#""lots""#, &Shape::Number).is_err());
        assert!(read(r#""1e3""#, &Shape::Number).is_err());
    }

    #[test]
    fn whole_numbers_have_nothing_after_the_point() {
        assert_eq!(read("3", &Shape::Whole).unwrap().to_string(), "3");
        assert!(read("3.0", &Shape::Whole).is_ok());
        assert!(read(r#""-12""#, &Shape::Whole).is_ok());
        assert_eq!(
            read("2.5", &Shape::Whole).unwrap_err(),
            "the value is 2.5, but it has to be a whole number"
        );
        assert_eq!(
            read("[1, 2.5]", &Shape::List(Box::new(Shape::Whole))).unwrap_err(),
            "item 2 of the value is 2.5, but it has to be a whole number"
        );
        assert_eq!(
            read("true", &Shape::Whole).unwrap_err(),
            "the value should be a whole number, but it is true or false"
        );
    }

    #[test]
    fn json_that_does_not_fit_says_why() {
        let shape = booking();
        assert_eq!(
            read(r#"{"venue": "Hall"}"#, &shape).unwrap_err(),
            "guests is missing"
        );
        assert_eq!(
            read(r#"{"venue": "Hall", "guests": 900, "fee": 1}"#, &shape).unwrap_err(),
            "guests is 900, but it has to be from 1 through 500"
        );
        assert_eq!(
            read(r#"{"venue": 5, "guests": 9, "fee": 1}"#, &shape).unwrap_err(),
            "venue should be text, but it is a number"
        );
        assert!(read("not json", &shape)
            .unwrap_err()
            .starts_with("the text isn't JSON"));
        assert!(read("1e3", &Shape::Number).is_err());
    }

    #[test]
    fn values_are_written_as_json() {
        let value = Value::Record(vec![
            (
                "fee".to_string(),
                Value::Money {
                    amount: Decimal::parse("500.10").unwrap(),
                    currency: "USD".to_string(),
                },
            ),
            ("note".to_string(), Value::Missing),
            (
                "tags".to_string(),
                Value::List(vec![Value::Text("a".to_string())]),
            ),
        ]);
        assert_eq!(write(&value), r#"{"fee":500.10,"note":null,"tags":["a"]}"#);
    }

    #[test]
    fn a_choice_is_read_only_from_one_of_its_names() {
        let shape = Shape::Choice(vec!["pending".to_string(), "paid".to_string()]);
        assert_eq!(
            read("\"paid\"", &shape),
            Ok(Value::Text("paid".to_string()))
        );
        assert_eq!(
            read("\"lost\"", &shape),
            Err("the value is \"lost\", which isn't one of pending, paid".to_string())
        );
        assert!(read("1", &shape)
            .unwrap_err()
            .contains("one of pending, paid"));
        // On its own, a plain name reads too, as from ?status=paid.
        assert_eq!(read(" paid ", &shape), Ok(Value::Text("paid".to_string())));
        assert!(read("lost", &shape).is_err());
    }
}
