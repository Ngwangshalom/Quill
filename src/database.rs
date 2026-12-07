//! `bring db`: SQLite databases, built into Quill.
//!
//! `query(file, sql, values)` reads rows and gives them back as JSON text, which the
//! program reads with `as list of Booking`, so every row is checked against the type.
//! `change(file, sql, values)` runs one statement that changes the database and gives
//! back how many rows it changed.
//!
//! Values are bound by name: the field `guests` of `values` fills `:guests` in the
//! SQL, so a value is never pasted into the SQL text. Each call opens the file and
//! closes it again, so nothing outlives the call or its permit.
//!
//! A mistake in the program's SQL (a typo, a missing table, a value with no field)
//! stops the program and says what SQLite said. Things that can go wrong while a
//! correct program runs (a duplicate key, a locked or unreadable file) are the
//! failure `DatabaseFailed`, which the caller handles with `on` or `try`.

use std::path::Path;

#[cfg(feature = "host")]
use std::time::Duration;

#[cfg(feature = "host")]
use rusqlite::types::Value as Sql;
#[cfg(feature = "host")]
use rusqlite::{Batch, Connection, ErrorCode, OpenFlags, Statement};
#[cfg(feature = "host")]
use serde_json::{Map, Number, Value as Json};

#[cfg(feature = "host")]
use crate::decimal::minor_digits;
use crate::value::Value;

/// The failure for anything a correct program can meet while it runs.
pub const FAILED: &str = "DatabaseFailed";

/// How long a call waits for another one (or another program) to finish writing.
#[cfg(feature = "host")]
const WAIT: Duration = Duration::from_secs(5);

#[cfg(not(feature = "host"))]
const PLAYGROUND: &str = "\
Databases aren't available in the playground.\n\
Run this program with quill on your computer.";

/// What went wrong: a failure the program handles, or a mistake that stops it.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// `DatabaseFailed`.
    Failed,
    /// The program stops with this message.
    Mistake(String),
}

/// Reads rows as JSON text: a list with one object per row, a field per column.
#[cfg(not(feature = "host"))]
pub fn query(file: &Path, sql: &str, values: &Value) -> Result<String, Trouble> {
    let _ = (file, sql, values);
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

/// Reads rows as JSON text: a list with one object per row, a field per column.
#[cfg(feature = "host")]
pub fn query(file: &Path, sql: &str, values: &Value) -> Result<String, Trouble> {
    if !file.is_file() {
        return Err(Trouble::Failed);
    }
    let connection = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| Trouble::Failed)?;
    connection.busy_timeout(WAIT).map_err(|_| Trouble::Failed)?;
    let mut statement = prepare(&connection, sql, "query")?;
    if !statement.readonly() {
        return Err(Trouble::Mistake(format!(
            "query only reads, but this SQL changes the database: {sql}\n\
             Use change(file, sql, values) for insert, update, delete and create."
        )));
    }
    bind(&mut statement, sql, values)?;
    let columns: Vec<(String, bool)> = statement
        .columns()
        .iter()
        .map(|column| {
            let yes_no = column
                .decl_type()
                .is_some_and(|kind| kind.to_ascii_lowercase().contains("bool"));
            (column.name().to_string(), yes_no)
        })
        .collect();
    let mut rows = statement.raw_query();
    let mut result = Vec::new();
    loop {
        let row = match rows.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(error) => return Err(trouble(error, sql)),
        };
        let mut record = Map::new();
        for (index, (name, yes_no)) in columns.iter().enumerate() {
            let value: Sql = row.get(index).map_err(|error| trouble(error, sql))?;
            record.insert(name.clone(), json(value, name, *yes_no)?);
        }
        result.push(Json::Object(record));
    }
    Ok(Json::Array(result).to_string())
}

/// Runs one statement that changes the database, and gives back how many rows changed.
/// The file and its folder are made when they don't exist yet.
#[cfg(not(feature = "host"))]
pub fn change(file: &Path, sql: &str, values: &Value) -> Result<usize, Trouble> {
    let _ = (file, sql, values);
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

#[cfg(feature = "host")]
pub fn change(file: &Path, sql: &str, values: &Value) -> Result<usize, Trouble> {
    if let Some(folder) = file.parent() {
        if !folder.as_os_str().is_empty() && std::fs::create_dir_all(folder).is_err() {
            return Err(Trouble::Failed);
        }
    }
    let connection = Connection::open(file).map_err(|_| Trouble::Failed)?;
    connection.busy_timeout(WAIT).map_err(|_| Trouble::Failed)?;
    let mut statement = prepare(&connection, sql, "change")?;
    bind(&mut statement, sql, values)?;
    statement.raw_execute().map_err(|error| trouble(error, sql))
}

#[cfg(feature = "host")]
fn prepare<'c>(
    connection: &'c Connection,
    sql: &str,
    call: &str,
) -> Result<Statement<'c>, Trouble> {
    let more_than_one = || {
        Trouble::Mistake(format!(
            "{call} runs one SQL statement at a time, but this SQL has more than one: {sql}\n\
             Call {call} once for each statement."
        ))
    };
    let mut batch = Batch::new(connection, sql);
    let statement = match batch.next() {
        Ok(Some(statement)) => statement,
        Ok(None) => {
            return Err(Trouble::Mistake(format!(
                "{call} needs SQL to run, but the SQL is empty.\n\
                 Write a statement, like \"select * from bookings\"."
            )))
        }
        Err(rusqlite::Error::MultipleStatement) => return Err(more_than_one()),
        Err(error) => return Err(trouble(error, sql)),
    };
    // Anything after the first statement would be left out without a word.
    if !matches!(batch.next(), Ok(None)) {
        return Err(more_than_one());
    }
    if statement.parameter_count() > 0 && statement.parameter_name(1).is_none() {
        return Err(Trouble::Mistake(format!(
            "This SQL has a ? in it, but Quill fills values by name: {sql}\n\
             Write :name in the SQL, and give values a field called name: \
             \"select * from bookings where id = :id\" with record id = 7."
        )));
    }
    Ok(statement)
}

/// Fills each `:name` in the SQL with the field `name` of `values`. Fields the SQL
/// doesn't use are left alone, so a whole record can be passed to an insert.
#[cfg(feature = "host")]
fn bind(statement: &mut Statement, sql: &str, values: &Value) -> Result<(), Trouble> {
    let fields: &[(String, Value)] = match values {
        Value::Record(fields) => fields,
        other => {
            return Err(Trouble::Mistake(format!(
                "The values for the SQL are a record, but they are {}.\n\
                 Give each :name in the SQL a field: record id = 7, or record for none.",
                other.kind_name()
            )))
        }
    };
    for index in 1..=statement.parameter_count() {
        let Some(placeholder) = statement.parameter_name(index).map(str::to_string) else {
            continue;
        };
        let Some(name) = placeholder.strip_prefix(':') else {
            return Err(Trouble::Mistake(format!(
                "This SQL names a value {placeholder}, but Quill fills values written :name: {sql}\n\
                 Write :{} instead.",
                &placeholder[1..]
            )));
        };
        let Some((_, value)) = fields.iter().find(|(field, _)| field == name) else {
            let given: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
            let given = if given.is_empty() {
                "no fields".to_string()
            } else {
                format!("only {}", given.join(", "))
            };
            return Err(Trouble::Mistake(format!(
                "The SQL uses :{name}, but the values have {given}.\n\
                 Add a field {name} to the record, like record {name} = ..."
            )));
        };
        statement
            .raw_bind_parameter(index, sql_value(value, name)?)
            .map_err(|error| trouble(error, sql))?;
    }
    Ok(())
}

/// A Quill value as SQLite stores it. Money and numbers with a part after the point
/// are kept as exact text, so `0.10` never becomes `0.1000000000000000055`.
#[cfg(feature = "host")]
fn sql_value(value: &Value, name: &str) -> Result<Sql, Trouble> {
    Ok(match value {
        Value::Text(text) => Sql::Text(text.clone()),
        Value::Bool(yes) => Sql::Integer(i64::from(*yes)),
        Value::Number(number) => match number.whole().and_then(|whole| i64::try_from(whole).ok()) {
            Some(whole) => Sql::Integer(whole),
            None => Sql::Text(number.to_string()),
        },
        Value::Money { amount, currency } => Sql::Text(amount.as_money(minor_digits(currency))),
        Value::Date(date) => Sql::Text(date.to_string()),
        Value::Time(moment) => Sql::Text(crate::clock::exchanged_time(moment)),
        Value::Found(inner) => return sql_value(inner, name),
        Value::Missing => Sql::Null,
        Value::List(_) | Value::Record(_) | Value::Failure(_) | Value::Duration { .. } => {
            return Err(Trouble::Mistake(format!(
                "The value for :{name} is {}, but a database column holds one text, number, \
                 amount, true or false, or missing.\n\
                 Save each part in its own column, or save json({name}) as text.",
                value.kind_name()
            )))
        }
    })
}

/// A stored value as JSON. A column declared `boolean` gives true or false.
#[cfg(feature = "host")]
fn json(value: Sql, column: &str, yes_no: bool) -> Result<Json, Trouble> {
    Ok(match value {
        Sql::Null => Json::Null,
        Sql::Integer(number) if yes_no && (number == 0 || number == 1) => Json::Bool(number == 1),
        Sql::Integer(number) => Json::Number(Number::from(number)),
        Sql::Real(number) => match Number::from_f64(number) {
            Some(number) => Json::Number(number),
            None => Json::Null,
        },
        Sql::Text(text) => Json::String(text),
        Sql::Blob(_) => {
            return Err(Trouble::Mistake(format!(
                "The column {column} holds binary data, which Quill can't read yet.\n\
                 Store text, numbers, or true and false in the columns Quill reads."
            )))
        }
    })
}

/// SQLite's error as a failure, when a correct program can meet it, or as a mistake.
#[cfg(feature = "host")]
fn trouble(error: rusqlite::Error, sql: &str) -> Trouble {
    if let rusqlite::Error::SqliteFailure(failure, _) = &error {
        if matches!(
            failure.code,
            ErrorCode::ConstraintViolation
                | ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::ReadOnly
                | ErrorCode::CannotOpen
                | ErrorCode::DiskFull
                | ErrorCode::DatabaseCorrupt
                | ErrorCode::NotADatabase
                | ErrorCode::SystemIoFailure
                | ErrorCode::PermissionDenied
        ) {
            return Trouble::Failed;
        }
    }
    let said = match &error {
        rusqlite::Error::SqliteFailure(_, Some(message)) => message.clone(),
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        other => other.to_string(),
    };
    Trouble::Mistake(format!(
        "SQLite couldn't run this SQL: {said}.\nThe SQL was: {sql}\n\
         Check the spelling of the table and its columns, and that the table was \
         made with create table first."
    ))
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;
    use crate::decimal::Decimal;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("quill-db-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn record(fields: &[(&str, Value)]) -> Value {
        Value::Record(
            fields
                .iter()
                .map(|(name, value)| (name.to_string(), value.clone()))
                .collect(),
        )
    }

    fn none() -> Value {
        Value::Record(Vec::new())
    }

    #[test]
    fn saves_and_reads_rows_exactly() {
        let folder = folder("rows");
        let file = folder.join("data").join("shop.db");
        change(
            &file,
            "create table bookings (id integer primary key, name text, fee text, paid boolean, note text)",
            &none(),
        )
        .unwrap();
        let booking = record(&[
            ("name", Value::Text("Amina".into())),
            (
                "fee",
                Value::Money {
                    amount: Decimal::parse("12.5").unwrap(),
                    currency: "USD".into(),
                },
            ),
            ("paid", Value::Bool(false)),
            ("note", Value::Missing),
            ("unused", Value::Number(Decimal::from_int(3))),
        ]);
        let added = change(
            &file,
            "insert into bookings (name, fee, paid, note) values (:name, :fee, :paid, :note)",
            &booking,
        )
        .unwrap();
        assert_eq!(added, 1);
        assert_eq!(
            query(
                &file,
                "select name, fee, paid, note from bookings where paid = :paid",
                &record(&[("paid", Value::Bool(false))]),
            )
            .unwrap(),
            r#"[{"name":"Amina","fee":"12.50","paid":false,"note":null}]"#
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn mistakes_stop_and_runtime_trouble_fails() {
        let folder = folder("trouble");
        let file = folder.join("shop.db");
        assert_eq!(query(&file, "select 1", &none()), Err(Trouble::Failed));
        change(&file, "create table t (id integer primary key)", &none()).unwrap();
        let one = record(&[("id", Value::Number(Decimal::from_int(1)))]);
        change(&file, "insert into t values (:id)", &one).unwrap();
        assert_eq!(
            change(&file, "insert into t values (:id)", &one),
            Err(Trouble::Failed)
        );
        let mistake = |result: Result<String, Trouble>| match result {
            Err(Trouble::Mistake(message)) => message,
            other => panic!("expected a mistake, got {other:?}"),
        };
        assert!(
            mistake(query(&file, "select * from nope", &none())).contains("no such table: nope")
        );
        assert!(
            mistake(query(&file, "select * from t where id = :id", &none()))
                .starts_with("The SQL uses :id, but the values have no fields.")
        );
        assert!(mistake(query(&file, "select * from t where id = ?", &one)).contains("by name"));
        assert!(mistake(query(&file, "delete from t", &none())).starts_with("query only reads"));
        assert!(mistake(query(&file, "select 1", &Value::Text("x".into())))
            .starts_with("The values for the SQL are a record"));
        let two = change(&file, "delete from t; delete from t", &none());
        assert!(
            matches!(two, Err(Trouble::Mistake(message)) if message.contains("one SQL statement"))
        );
        assert_eq!(change(&file, "delete from t;  ", &none()), Ok(1));
        assert!(
            matches!(change(&file, " ", &none()), Err(Trouble::Mistake(message)) if message.contains("empty"))
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
