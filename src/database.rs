//! `bring db`: SQLite and PostgreSQL, behind the same `query` / `change` words.
//!
//! `query(target, sql, values)` reads rows and gives them back as JSON text, which the
//! program reads with `as list of Booking`, so every row is checked against the type.
//! `change(target, sql, values)` runs one statement that changes the database and gives
//! back how many rows it changed.
//!
//! The first argument is where the data lives: a file path for SQLite, or a
//! `postgres://` / `postgresql://` URL for PostgreSQL. Values are bound by name: the
//! field `guests` of `values` fills `:guests` in the SQL. Each call opens the target
//! and closes it again, so nothing outlives the call or its permit.
//!
//! A mistake in the program's SQL stops the program and says what the database said.
//! Things that can go wrong while a correct program runs are the failure
//! `DatabaseFailed`, which the caller handles with `on` or `try`.

#[cfg(feature = "host")]
use std::path::Path;

#[cfg(feature = "host")]
use std::time::Duration;

#[cfg(feature = "host")]
use serde_json::{Map, Number, Value as Json};

#[cfg(feature = "host")]
use crate::decimal::minor_digits;
use crate::value::Value;

/// The failure for anything a correct program can meet while it runs.
pub const FAILED: &str = "DatabaseFailed";

/// The reason a `DatabaseFailed` gives in `on DatabaseFailed why -> ...`.
pub const FAILED_REASON: &str =
    "the database is busy or can't be opened, or it refused the change, like a duplicate key";

/// How long a SQLite call waits for another one (or another program) to finish writing.
#[cfg(feature = "host")]
const WAIT: Duration = Duration::from_secs(5);

#[cfg(not(feature = "host"))]
const PLAYGROUND: &str = "\
Databases aren't available in the playground.\n\
Run this program with quill on your computer.";

/// What went wrong: a failure the program handles, or a mistake that stops it.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// `DatabaseFailed`, with the reason `on DatabaseFailed why -> ...` reads.
    Failed(String),
    /// The program stops with this message.
    Mistake(String),
}

/// Whether `target` is a PostgreSQL URL (`postgres://` or `postgresql://`).
pub fn is_postgres(target: &str) -> bool {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    lower.starts_with("postgres://") || lower.starts_with("postgresql://")
}

/// Every host a PostgreSQL URL may connect to, with its port. An address can name more
/// than one, also after `?`: `postgres://one/shop?host=two`.
#[cfg(feature = "host")]
pub fn hosts(target: &str) -> Vec<String> {
    use ::postgres::config::Host;
    let Ok(config) = target.trim().parse::<::postgres::Config>() else {
        return vec![crate::native::host_of(target.trim()).to_string()];
    };
    let ports = config.get_ports();
    let port = |index: usize| ports.get(index).or(ports.first()).copied().unwrap_or(5432);
    let named = config.get_hosts().iter().map(|host| match host {
        Host::Tcp(name) => name.clone(),
        #[cfg(unix)]
        Host::Unix(folder) => folder.display().to_string(),
    });
    let mut hosts: Vec<String> = named
        .enumerate()
        .map(|(index, host)| format!("{host}:{}", port(index)))
        .collect();
    let addresses = config.get_hostaddrs().iter().enumerate();
    hosts.extend(addresses.map(|(index, address)| format!("{address}:{}", port(index))));
    hosts
}

/// Reads rows as JSON text: a list with one object per row, a field per column.
#[cfg(not(feature = "host"))]
pub fn query(target: &str, sql: &str, values: &Value) -> Result<String, Trouble> {
    let _ = (target, sql, values);
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

/// Reads rows as JSON text: a list with one object per row, a field per column.
#[cfg(feature = "host")]
pub fn query(target: &str, sql: &str, values: &Value) -> Result<String, Trouble> {
    if is_postgres(target) {
        pg::query(target.trim(), sql, values)
    } else {
        sqlite::query(Path::new(target), sql, values)
    }
}

/// Runs one statement that changes the database, and gives back how many rows changed.
#[cfg(not(feature = "host"))]
pub fn change(target: &str, sql: &str, values: &Value) -> Result<usize, Trouble> {
    let _ = (target, sql, values);
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

/// Runs one statement that changes the database, and gives back how many rows changed.
/// For SQLite, the file and its folder are made when they don't exist yet.
#[cfg(feature = "host")]
pub fn change(target: &str, sql: &str, values: &Value) -> Result<usize, Trouble> {
    if is_postgres(target) {
        pg::change(target.trim(), sql, values)
    } else {
        sqlite::change(Path::new(target), sql, values)
    }
}

/// An open transaction: one connection, held from `begin` until `commit` or `rollback`.
/// `target` is the path or URL it was begun on, and each call inside must name it.
#[cfg(feature = "host")]
pub struct Transaction {
    pub target: String,
    link: Link,
}

#[cfg(feature = "host")]
enum Link {
    Sqlite(rusqlite::Connection),
    Postgres(Box<pg::Held>),
}

/// Opens `target` and begins a transaction on it.
#[cfg(feature = "host")]
pub fn begin(target: &str) -> Result<Transaction, Trouble> {
    if is_postgres(target) {
        let target = target.trim().to_string();
        let mut client = pg::take(&target)?;
        client
            .client()
            .batch_execute("BEGIN")
            .map_err(|err| Trouble::Failed(err.to_string()))?;
        Ok(Transaction {
            target,
            link: Link::Postgres(Box::new(client)),
        })
    } else {
        let connection = sqlite::open_for_writing(Path::new(target))?;
        connection
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|err| Trouble::Failed(err.to_string()))?;
        Ok(Transaction {
            target: target.to_string(),
            link: Link::Sqlite(connection),
        })
    }
}

/// Closes the connections kept for the next call, as a program ends.
#[cfg(feature = "host")]
pub fn close() {
    pg::close();
}

/// Keeps the changes made inside the transaction.
#[cfg(feature = "host")]
pub fn commit(transaction: Transaction) -> Result<(), Trouble> {
    match transaction.link {
        Link::Sqlite(connection) => connection
            .execute_batch("COMMIT")
            .map_err(|err| Trouble::Failed(err.to_string())),
        Link::Postgres(mut client) => {
            client
                .client()
                .batch_execute("COMMIT")
                .map_err(|err| Trouble::Failed(err.to_string()))?;
            client.give_back();
            Ok(())
        }
    }
}

/// Undoes the changes made inside the transaction. Nothing is reported: a rollback
/// that can't be sent is undone when the connection closes.
#[cfg(feature = "host")]
pub fn rollback(transaction: Transaction) {
    match transaction.link {
        Link::Sqlite(connection) => {
            let _ = connection.execute_batch("ROLLBACK");
        }
        Link::Postgres(mut client) => {
            if client.client().batch_execute("ROLLBACK").is_ok() {
                client.give_back();
            }
        }
    }
}

/// `query` on the open transaction, rather than on a new connection.
#[cfg(feature = "host")]
pub fn query_in(
    transaction: &mut Transaction,
    sql: &str,
    values: &Value,
) -> Result<String, Trouble> {
    match &mut transaction.link {
        Link::Sqlite(connection) => sqlite::query_on(connection, sql, values),
        Link::Postgres(client) => {
            let prepared = pg::prepare_query(sql, values)?;
            client.used_for(sql);
            pg::query_on(client.client(), sql, prepared)
        }
    }
}

/// `change` on the open transaction, rather than on a new connection.
#[cfg(feature = "host")]
pub fn change_in(
    transaction: &mut Transaction,
    sql: &str,
    values: &Value,
) -> Result<usize, Trouble> {
    match &mut transaction.link {
        Link::Sqlite(connection) => sqlite::change_on(connection, sql, values),
        Link::Postgres(client) => {
            let prepared = pg::prepare_change(sql, values)?;
            client.used_for(sql);
            pg::change_on(client.client(), sql, prepared)
        }
    }
}

/// Without a database, a transaction can't be begun: the playground has none.
#[cfg(not(feature = "host"))]
pub struct Transaction {
    pub target: String,
}

#[cfg(not(feature = "host"))]
pub fn begin(target: &str) -> Result<Transaction, Trouble> {
    let _ = target;
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

#[cfg(not(feature = "host"))]
pub fn commit(transaction: Transaction) -> Result<(), Trouble> {
    let _ = transaction;
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

#[cfg(not(feature = "host"))]
pub fn rollback(transaction: Transaction) {
    let _ = transaction;
}

#[cfg(not(feature = "host"))]
pub fn query_in(
    transaction: &mut Transaction,
    sql: &str,
    values: &Value,
) -> Result<String, Trouble> {
    let _ = (transaction, sql, values);
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

#[cfg(not(feature = "host"))]
pub fn change_in(
    transaction: &mut Transaction,
    sql: &str,
    values: &Value,
) -> Result<usize, Trouble> {
    let _ = (transaction, sql, values);
    Err(Trouble::Mistake(PLAYGROUND.to_string()))
}

/// Shared bind values and JSON helpers for both backends.
#[cfg(feature = "host")]
mod shared {
    use super::*;
    use crate::decimal::Decimal;

    /// A value ready to bind, shared by SQLite and PostgreSQL.
    pub enum Bound {
        Null,
        Bool(bool),
        Integer(i64),
        Text(String),
    }

    /// Fills each `:name` in order with the field of `values`. Returns the bound values
    /// and, when `to_dollar` is set, SQL with `$1`, `$2`, … in place of `:name`.
    pub fn rewrite(
        sql: &str,
        values: &Value,
        to_dollar: bool,
    ) -> Result<(String, Vec<(String, Bound)>), Trouble> {
        let fields: &[(String, Value)] = match values {
            Value::Record(fields) => fields,
            Value::Missing => &[],
            other => {
                return Err(Trouble::Mistake(format!(
                    "The values for the SQL are a record, but they are {}.\n\
                     Give each :name in the SQL a field: record id = 7, or record for none.",
                    other.kind_name()
                )))
            }
        };

        let mut out = String::with_capacity(sql.len());
        let mut names: Vec<(String, Bound)> = Vec::new();
        let mut chars = sql.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\'' => {
                    out.push(ch);
                    while let Some(next) = chars.next() {
                        out.push(next);
                        if next == '\'' {
                            if chars.peek() == Some(&'\'') {
                                out.push(chars.next().unwrap());
                            } else {
                                break;
                            }
                        }
                    }
                }
                '"' => {
                    out.push(ch);
                    for next in chars.by_ref() {
                        out.push(next);
                        if next == '"' {
                            break;
                        }
                    }
                }
                '-' if chars.peek() == Some(&'-') => {
                    out.push(ch);
                    out.push(chars.next().unwrap());
                    for next in chars.by_ref() {
                        out.push(next);
                        if next == '\n' {
                            break;
                        }
                    }
                }
                '?' => {
                    return Err(Trouble::Mistake(format!(
                        "This SQL has a ? in it, but Quill fills values by name: {sql}\n\
                         Write :name in the SQL, and give values a field called name: \
                         \"select * from bookings where id = :id\" with record id = 7."
                    )));
                }
                '@' | '$' => {
                    let rest: String = chars
                        .clone()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !rest.is_empty() {
                        return Err(Trouble::Mistake(format!(
                            "This SQL names a value {ch}{rest}, but Quill fills values written :name: {sql}\n\
                             Write :{rest} instead."
                        )));
                    }
                    out.push(ch);
                }
                // PostgreSQL's `fee::text` turns one kind into another. It isn't a value.
                ':' if chars.peek() == Some(&':') => {
                    chars.next();
                    out.push_str("::");
                }
                ':' => {
                    let mut name = String::new();
                    while let Some(c) = chars.peek() {
                        if c.is_ascii_alphanumeric() || *c == '_' {
                            name.push(chars.next().unwrap());
                        } else {
                            break;
                        }
                    }
                    if name.is_empty() {
                        out.push(':');
                        continue;
                    }
                    let Some((_, value)) = fields.iter().find(|(field, _)| field == &name) else {
                        let given: Vec<&str> =
                            fields.iter().map(|(field, _)| field.as_str()).collect();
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
                    names.push((name.clone(), bind_value(value, &name)?));
                    if to_dollar {
                        out.push('$');
                        out.push_str(&names.len().to_string());
                    } else {
                        out.push(':');
                        out.push_str(&name);
                    }
                }
                other => out.push(other),
            }
        }

        Ok((out, names))
    }

    /// True when the SQL looks like more than one statement (a `;` outside a string).
    pub fn has_second_statement(sql: &str) -> bool {
        let mut chars = sql.chars().peekable();
        let mut saw_semi = false;
        while let Some(ch) = chars.next() {
            match ch {
                '\'' => {
                    while let Some(next) = chars.next() {
                        if next == '\'' {
                            if chars.peek() == Some(&'\'') {
                                chars.next();
                            } else {
                                break;
                            }
                        }
                    }
                }
                '"' => {
                    for next in chars.by_ref() {
                        if next == '"' {
                            break;
                        }
                    }
                }
                '-' if chars.peek() == Some(&'-') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\n' {
                            break;
                        }
                    }
                }
                ';' => {
                    saw_semi = true;
                }
                c if saw_semi && !c.is_whitespace() => return true,
                _ => {}
            }
        }
        false
    }

    /// The first SQL word, lowercased, skipping spaces and `--` comments.
    pub fn first_word(sql: &str) -> String {
        let mut chars = sql.chars().peekable();
        loop {
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            if chars.peek() == Some(&'-') {
                let mut clone = chars.clone();
                clone.next();
                if clone.peek() == Some(&'-') {
                    chars.next();
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\n' {
                            break;
                        }
                    }
                    continue;
                }
            }
            break;
        }
        let mut word = String::new();
        for c in chars {
            if c.is_ascii_alphabetic() {
                word.push(c.to_ascii_lowercase());
            } else {
                break;
            }
        }
        word
    }

    pub fn reads_only(sql: &str) -> bool {
        matches!(
            first_word(sql).as_str(),
            "select" | "with" | "values" | "table" | "show" | "explain"
        )
    }

    pub fn bind_value(value: &Value, name: &str) -> Result<Bound, Trouble> {
        Ok(match value {
            Value::Text(text) => Bound::Text(text.clone()),
            Value::Bool(yes) => Bound::Bool(*yes),
            Value::Number(number) => {
                match number.whole().and_then(|whole| i64::try_from(whole).ok()) {
                    Some(whole) if *number == Decimal::from_int(i128::from(whole)) => {
                        Bound::Integer(whole)
                    }
                    _ => Bound::Text(number.to_string()),
                }
            }
            Value::Money { amount, currency } => {
                Bound::Text(amount.as_money(minor_digits(currency)))
            }
            Value::Date(date) => Bound::Text(date.to_string()),
            Value::Time(moment) => Bound::Text(crate::clock::exchanged_time(moment)),
            Value::Found(inner) => return bind_value(inner, name),
            Value::Missing => Bound::Null,
            Value::List(_) | Value::Record(_) | Value::Failure { .. } | Value::Duration { .. } => {
                return Err(Trouble::Mistake(format!(
                    "The value for :{name} is {}, but a database column holds one text, number, \
                     amount, true or false, or missing.\n\
                     Save each part in its own column, or save json({name}) as text.",
                    value.kind_name()
                )))
            }
        })
    }

    pub fn json_null() -> Json {
        Json::Null
    }

    pub fn json_bool(yes: bool) -> Json {
        Json::Bool(yes)
    }

    pub fn json_integer(number: i64) -> Json {
        Json::Number(Number::from(number))
    }

    pub fn json_text(text: String) -> Json {
        Json::String(text)
    }

    pub fn json_float(number: f64) -> Json {
        match Number::from_f64(number) {
            Some(number) => Json::Number(number),
            None => Json::Null,
        }
    }
}

#[cfg(feature = "host")]
mod sqlite {
    use super::shared::{self, Bound};
    use super::*;
    use rusqlite::fallible_iterator::FallibleIterator;
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use rusqlite::types::Value as Sql;
    use rusqlite::{ffi, Batch, Connection, ErrorCode, OpenFlags, Statement};

    pub fn query(file: &Path, sql: &str, values: &Value) -> Result<String, Trouble> {
        if !file.is_file() {
            return Err(Trouble::Failed(format!(
                "there's no database file at {}",
                file.display()
            )));
        }
        let mut connection = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|err| Trouble::Failed(err.to_string()))?;
        connection
            .busy_timeout(WAIT)
            .map_err(|err| Trouble::Failed(err.to_string()))?;
        only_this_file(&mut connection)?;
        query_on(&connection, sql, values)
    }

    /// Keeps SQL inside the file the permit is for. `attach` opens another file, and
    /// `vacuum into` writes one. A plain `vacuum` attaches a temporary file, named "".
    fn only_this_file(connection: &mut Connection) -> Result<(), Trouble> {
        connection
            .authorizer(Some(|asked: AuthContext<'_>| match asked.action {
                AuthAction::Attach { filename: "" } => Authorization::Allow,
                AuthAction::Attach { .. } => Authorization::Deny,
                // A name that is worked out later, like `attach :file`.
                AuthAction::Unknown {
                    code: ffi::SQLITE_ATTACH,
                    ..
                } => Authorization::Deny,
                _ => Authorization::Allow,
            }))
            .map_err(|err| Trouble::Failed(err.to_string()))
    }

    /// Runs a read-only statement on a connection that is already open.
    pub fn query_on(connection: &Connection, sql: &str, values: &Value) -> Result<String, Trouble> {
        let mut statement = prepare(connection, sql, "query")?;
        if !statement.readonly() {
            return Err(Trouble::Mistake(format!(
                "query only reads, but this SQL changes the database: {sql}\n\
                 Use change(file, sql, values) for insert, update, delete and create."
            )));
        }
        bind(&mut statement, sql, values)?;
        let columns: Vec<(String, bool)> = statement
            .columns()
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

    pub fn change(file: &Path, sql: &str, values: &Value) -> Result<usize, Trouble> {
        let connection = open_for_writing(file)?;
        change_on(&connection, sql, values)
    }

    /// Opens a file for reading and writing, making it and its folders when they are
    /// missing, and waits for other writers as long as `WAIT`.
    pub fn open_for_writing(file: &Path) -> Result<Connection, Trouble> {
        if let Some(folder) = file.parent() {
            if !folder.as_os_str().is_empty() {
                if let Err(err) = std::fs::create_dir_all(folder) {
                    return Err(Trouble::Failed(format!(
                        "the folder for {} can't be made: {err}",
                        file.display()
                    )));
                }
            }
        }
        let mut connection =
            Connection::open(file).map_err(|err| Trouble::Failed(err.to_string()))?;
        connection
            .busy_timeout(WAIT)
            .map_err(|err| Trouble::Failed(err.to_string()))?;
        only_this_file(&mut connection)?;
        Ok(connection)
    }

    /// Runs one changing statement on a connection that is already open.
    pub fn change_on(connection: &Connection, sql: &str, values: &Value) -> Result<usize, Trouble> {
        let mut statement = prepare(connection, sql, "change")?;
        bind(&mut statement, sql, values)?;
        statement.raw_execute().map_err(|error| trouble(error, sql))
    }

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

    fn bind(statement: &mut Statement, sql: &str, values: &Value) -> Result<(), Trouble> {
        let (_, bound) = shared::rewrite(sql, values, false)?;
        // Prefer SQLite's own parameter names so unused fields stay unused.
        let fields: &[(String, Value)] = match values {
            Value::Record(fields) => fields,
            Value::Missing => &[],
            _ => &[],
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
            let bound_value = shared::bind_value(value, name)?;
            let sql_value = match bound_value {
                Bound::Null => Sql::Null,
                Bound::Bool(yes) => Sql::Integer(i64::from(yes)),
                Bound::Integer(number) => Sql::Integer(number),
                Bound::Text(text) => Sql::Text(text),
            };
            statement
                .raw_bind_parameter(index, sql_value)
                .map_err(|error| trouble(error, sql))?;
        }
        let _ = bound;
        Ok(())
    }

    fn json(value: Sql, column: &str, yes_no: bool) -> Result<Json, Trouble> {
        Ok(match value {
            Sql::Null => shared::json_null(),
            Sql::Integer(number) if yes_no && (number == 0 || number == 1) => {
                shared::json_bool(number == 1)
            }
            Sql::Integer(number) => shared::json_integer(number),
            Sql::Real(number) => shared::json_float(number),
            Sql::Text(text) => shared::json_text(text),
            Sql::Blob(_) => {
                return Err(Trouble::Mistake(format!(
                    "The column {column} holds binary data, which Quill can't read yet.\n\
                     Store text, numbers, or true and false in the columns Quill reads."
                )))
            }
        })
    }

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
                return Trouble::Failed(error.to_string());
            }
        }
        if error.sqlite_error_code() == Some(ErrorCode::AuthorizationForStatementDenied) {
            return Trouble::Mistake(format!(
                "This SQL opens another database file: {sql}\n\
                 A call works on the one file it names, because that is the file the program \
                 has a permit for. Call query or change with the other file instead."
            ));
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
}

#[cfg(feature = "host")]
mod pg {
    use super::shared::{self, Bound};
    use super::*;
    use ::postgres::config::SslMode;
    use ::postgres::types::{IsNull, ToSql, Type};
    use ::postgres::{Client, Config, NoTls, Row};
    use bytes::BytesMut;
    use rust_decimal::Decimal as PgDecimal;
    use std::collections::BTreeMap;
    use std::sync::{Condvar, Mutex, MutexGuard};
    use std::time::Instant;

    /// SQL checked and ready to send: the SQL with `$1`, `$2`, … and the values to bind.
    pub type Prepared = (String, Vec<(String, Bound)>);

    pub fn query(url: &str, sql: &str, values: &Value) -> Result<String, Trouble> {
        let prepared = prepare_query(sql, values)?;
        let mut held = take(url)?;
        held.used_for(sql);
        let done = query_on(held.client(), sql, prepared);
        // After a mistake in the SQL the connection still works. After a lost one it doesn't.
        if done.is_ok() || held.client().is_valid(CHECK_WAIT).is_ok() {
            held.give_back();
        }
        done
    }

    /// Checks a read before connecting, so a mistake stops the program without a server.
    pub fn prepare_query(sql: &str, values: &Value) -> Result<Prepared, Trouble> {
        if shared::has_second_statement(sql) {
            return Err(Trouble::Mistake(format!(
                "query runs one SQL statement at a time, but this SQL has more than one: {sql}\n\
                 Call query once for each statement."
            )));
        }
        if !shared::reads_only(sql) {
            return Err(Trouble::Mistake(format!(
                "query only reads, but this SQL changes the database: {sql}\n\
                 Use change(file, sql, values) for insert, update, delete and create."
            )));
        }
        let (rewritten, bound) = shared::rewrite(sql, values, true)?;
        if rewritten.chars().all(|c| c.is_whitespace()) {
            return Err(Trouble::Mistake(
                "query needs SQL to run, but the SQL is empty.\n\
                 Write a statement, like \"select * from bookings\"."
                    .to_string(),
            ));
        }
        Ok((rewritten, bound))
    }

    /// Runs a checked read on a client that is already connected.
    pub fn query_on(client: &mut Client, sql: &str, prepared: Prepared) -> Result<String, Trouble> {
        let (rewritten, bound) = prepared;
        let params = to_params(&bound);
        let refs = param_refs(&params);
        let rows = client
            .query(&rewritten, &refs[..])
            .map_err(|error| pg_trouble(error, sql))?;
        let mut result = Vec::new();
        for row in rows {
            let mut record = Map::new();
            for (index, column) in row.columns().iter().enumerate() {
                record.insert(column.name().to_string(), cell(&row, index, column.name())?);
            }
            result.push(Json::Object(record));
        }
        Ok(Json::Array(result).to_string())
    }

    pub fn change(url: &str, sql: &str, values: &Value) -> Result<usize, Trouble> {
        let prepared = prepare_change(sql, values)?;
        let mut held = take(url)?;
        held.used_for(sql);
        let done = change_on(held.client(), sql, prepared);
        // After a mistake in the SQL the connection still works. After a lost one it doesn't.
        if done.is_ok() || held.client().is_valid(CHECK_WAIT).is_ok() {
            held.give_back();
        }
        done
    }

    /// Checks a change before connecting, so a mistake stops the program without a server.
    pub fn prepare_change(sql: &str, values: &Value) -> Result<Prepared, Trouble> {
        if shared::has_second_statement(sql) {
            return Err(Trouble::Mistake(format!(
                "change runs one SQL statement at a time, but this SQL has more than one: {sql}\n\
                 Call change once for each statement."
            )));
        }
        let (rewritten, bound) = shared::rewrite(sql, values, true)?;
        if rewritten.chars().all(|c| c.is_whitespace()) {
            return Err(Trouble::Mistake(
                "change needs SQL to run, but the SQL is empty.\n\
                 Write a statement, like \"create table bookings (name text)\"."
                    .to_string(),
            ));
        }
        Ok((rewritten, bound))
    }

    /// Runs a checked change on a client that is already connected.
    pub fn change_on(client: &mut Client, sql: &str, prepared: Prepared) -> Result<usize, Trouble> {
        let (rewritten, bound) = prepared;
        let params = to_params(&bound);
        let refs = param_refs(&params);
        let changed = client
            .execute(&rewritten, &refs[..])
            .map_err(|error| pg_trouble(error, sql))?;
        Ok(changed as usize)
    }

    /// The most connections to one database. More calls wait for one to come free.
    const MOST: usize = 20;
    /// A connection nobody used for this long is closed.
    const KEPT: Duration = Duration::from_secs(300);
    /// A connection used more recently than this is taken to work still.
    const FRESH: Duration = Duration::from_secs(1);
    /// How long an old connection may take to say that it still works.
    const CHECK_WAIT: Duration = Duration::from_secs(2);
    /// How long the server may take to accept a new connection.
    const CONNECT_WAIT: Duration = Duration::from_secs(10);

    /// The connections to one database.
    #[derive(Default)]
    struct Line {
        /// Open and not in use, the last one used at the end.
        idle: Vec<(Client, Instant)>,
        /// How many are in use, or being opened.
        used: usize,
    }

    /// Connecting takes many times longer than a small query, so connections are kept
    /// for the next call.
    static LINES: Mutex<BTreeMap<String, Line>> = Mutex::new(BTreeMap::new());
    static FREED: Condvar = Condvar::new();

    fn lines() -> MutexGuard<'static, BTreeMap<String, Line>> {
        LINES.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    /// A connection in use. It is closed when dropped, unless it was given back first, so
    /// a call that stops half-way never leaves its state to the next one.
    pub struct Held {
        client: Option<Client>,
        url: String,
        /// Whether nothing done on it can be noticed by the next call.
        clean: bool,
    }

    impl Held {
        pub fn client(&mut self) -> &mut Client {
            self.client
                .as_mut()
                .expect("a held connection is there until it is dropped")
        }

        /// Notes what the connection is used for. A setting, a lock or a temporary table
        /// lasts as long as its connection, and must not reach another request.
        pub fn used_for(&mut self, sql: &str) {
            let plain = matches!(
                shared::first_word(sql).to_ascii_lowercase().as_str(),
                "select" | "with" | "insert" | "update" | "delete" | "values"
            );
            let sql = sql.to_ascii_lowercase();
            let lasting = ["set_config", "advisory", "temp", "dblink"];
            if !plain || lasting.iter().any(|word| sql.contains(word)) {
                self.clean = false;
            }
        }

        /// Keeps the connection for the next call.
        pub fn give_back(mut self) {
            if !self.clean {
                return;
            }
            if let Some(client) = self.client.take() {
                if let Some(line) = lines().get_mut(&self.url) {
                    line.idle.push((client, Instant::now()));
                }
            }
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            // Closed before its place is free, so there are never more than MOST.
            drop(self.client.take());
            if let Some(line) = lines().get_mut(&self.url) {
                line.used -= 1;
            }
            FREED.notify_all();
        }
    }

    /// A connection to `url`: one that was kept, or a new one.
    pub fn take(url: &str) -> Result<Held, Trouble> {
        let started = Instant::now();
        let mut old = Vec::new();
        let mut all = lines();
        let kept = loop {
            let line = all.entry(url.to_string()).or_default();
            while line
                .idle
                .first()
                .is_some_and(|(_, used)| used.elapsed() > KEPT)
            {
                old.push(line.idle.remove(0));
            }
            if line.used < MOST {
                line.used += 1;
                break line.idle.pop();
            }
            let left = WAIT.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(Trouble::Failed(format!(
                    "all {MOST} connections to the database were busy for {} seconds",
                    WAIT.as_secs()
                )));
            }
            all = FREED
                .wait_timeout(all, left)
                .map_or_else(|broken| broken.into_inner().0, |(all, _)| all);
        };
        drop(all);
        drop(old);
        // From here on, dropping `held` frees its place.
        let mut held = Held {
            client: None,
            url: url.to_string(),
            clean: true,
        };
        if let Some((mut client, used)) = kept {
            // The server may have closed it while nobody used it.
            if used.elapsed() < FRESH || client.is_valid(CHECK_WAIT).is_ok() {
                held.client = Some(client);
                return Ok(held);
            }
        }
        held.client = Some(connect(url)?);
        Ok(held)
    }

    /// Closes the connections nobody is using, as a program ends.
    pub fn close() {
        let kept: Vec<_> = lines()
            .values_mut()
            .flat_map(|line| std::mem::take(&mut line.idle))
            .collect();
        drop(kept);
    }

    fn connect(url: &str) -> Result<Client, Trouble> {
        let mut config: Config = url.parse().map_err(|error| {
            Trouble::Mistake(format!(
                "That PostgreSQL address isn't valid: {error}.\n\
                 Use a URL like postgres://user:password@host:5432/dbname, or set sslmode=disable for a local server without TLS."
            ))
        })?;
        if config.get_connect_timeout().is_none() {
            config.connect_timeout(CONNECT_WAIT);
        }
        match config.get_ssl_mode() {
            SslMode::Disable => config
                .connect(NoTls)
                .map_err(|err| Trouble::Failed(err.to_string())),
            mode => {
                let connector = native_tls::TlsConnector::new()
                    .map_err(|err| Trouble::Failed(err.to_string()))?;
                let connector = postgres_native_tls::MakeTlsConnector::new(connector);
                match config.connect(connector) {
                    Ok(client) => Ok(client),
                    Err(_) if matches!(mode, SslMode::Prefer) => {
                        let mut fallback = config.clone();
                        fallback.ssl_mode(SslMode::Disable);
                        fallback
                            .connect(NoTls)
                            .map_err(|err| Trouble::Failed(err.to_string()))
                    }
                    Err(err) => Err(Trouble::Failed(err.to_string())),
                }
            }
        }
    }

    #[derive(Debug)]
    enum Param {
        Null,
        Bool(bool),
        Integer(i64),
        Text(String),
    }

    impl ToSql for Param {
        fn to_sql(
            &self,
            ty: &Type,
            out: &mut BytesMut,
        ) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
            match self {
                Param::Null => Ok(IsNull::Yes),
                Param::Bool(yes) => yes.to_sql(ty, out),
                Param::Integer(number) => number.to_sql(ty, out),
                Param::Text(text) => text.to_sql(ty, out),
            }
        }

        fn accepts(ty: &Type) -> bool {
            <bool as ToSql>::accepts(ty)
                || <i64 as ToSql>::accepts(ty)
                || <String as ToSql>::accepts(ty)
                || matches!(*ty, Type::UNKNOWN)
        }

        ::postgres::types::to_sql_checked!();
    }

    fn to_params(bound: &[(String, Bound)]) -> Vec<Param> {
        bound
            .iter()
            .map(|(_, value)| match value {
                Bound::Null => Param::Null,
                Bound::Bool(yes) => Param::Bool(*yes),
                Bound::Integer(number) => Param::Integer(*number),
                Bound::Text(text) => Param::Text(text.clone()),
            })
            .collect()
    }

    fn param_refs(params: &[Param]) -> Vec<&(dyn ToSql + Sync)> {
        params
            .iter()
            .map(|value| value as &(dyn ToSql + Sync))
            .collect()
    }

    fn cell(row: &Row, index: usize, column: &str) -> Result<Json, Trouble> {
        let ty = row.columns()[index].type_();
        Ok(match *ty {
            Type::BOOL => match row.try_get::<_, Option<bool>>(index).map_err(cell_err)? {
                None => shared::json_null(),
                Some(yes) => shared::json_bool(yes),
            },
            Type::INT2 => match row.try_get::<_, Option<i16>>(index).map_err(cell_err)? {
                None => shared::json_null(),
                Some(number) => shared::json_integer(i64::from(number)),
            },
            Type::INT4 => match row.try_get::<_, Option<i32>>(index).map_err(cell_err)? {
                None => shared::json_null(),
                Some(number) => shared::json_integer(i64::from(number)),
            },
            Type::INT8 => match row.try_get::<_, Option<i64>>(index).map_err(cell_err)? {
                None => shared::json_null(),
                Some(number) => shared::json_integer(number),
            },
            Type::FLOAT4 => match row.try_get::<_, Option<f32>>(index).map_err(cell_err)? {
                None => shared::json_null(),
                Some(number) => shared::json_float(f64::from(number)),
            },
            Type::FLOAT8 => match row.try_get::<_, Option<f64>>(index).map_err(cell_err)? {
                None => shared::json_null(),
                Some(number) => shared::json_float(number),
            },
            Type::NUMERIC => match row
                .try_get::<_, Option<PgDecimal>>(index)
                .map_err(cell_err)?
            {
                None => shared::json_null(),
                Some(number) => shared::json_text(number.normalize().to_string()),
            },
            Type::TEXT | Type::VARCHAR | Type::NAME | Type::BPCHAR | Type::UNKNOWN => {
                match row.try_get::<_, Option<String>>(index).map_err(cell_err)? {
                    None => shared::json_null(),
                    Some(text) => shared::json_text(text),
                }
            }
            Type::JSON | Type::JSONB | Type::UUID => {
                match row.try_get::<_, Option<String>>(index) {
                    Ok(None) => shared::json_null(),
                    Ok(Some(text)) => shared::json_text(text),
                    Err(_) => {
                        return Err(unreadable(column));
                    }
                }
            }
            Type::DATE | Type::TIMESTAMP | Type::TIMESTAMPTZ | Type::TIME | Type::TIMETZ => {
                // Read through text: cast isn't automatic, so ask Postgres via its text output
                // by getting the raw Display when String works; otherwise stop with a clear word.
                match row.try_get::<_, Option<String>>(index) {
                    Ok(None) => shared::json_null(),
                    Ok(Some(text)) => shared::json_text(text),
                    Err(_) => return Err(unreadable(column)),
                }
            }
            Type::BYTEA => return Err(unreadable(column)),
            _ => match row.try_get::<_, Option<String>>(index) {
                Ok(None) => shared::json_null(),
                Ok(Some(text)) => shared::json_text(text),
                Err(_) => return Err(unreadable(column)),
            },
        })
    }

    fn unreadable(column: &str) -> Trouble {
        Trouble::Mistake(format!(
            "The column {column} holds a value Quill can't read yet.\n\
             Store text, numbers, or true and false in the columns Quill reads."
        ))
    }

    fn cell_err(error: postgres::Error) -> Trouble {
        Trouble::Failed(error.to_string())
    }

    fn pg_trouble(error: postgres::Error, sql: &str) -> Trouble {
        let db = error.as_db_error();
        if let Some(db) = db {
            let code = db.code().code();
            // Class 23 = integrity constraint; 08 = connection; 53 = insufficient resources.
            if code.starts_with("23")
                || code.starts_with("08")
                || code.starts_with("53")
                || code == "40001"
                || code == "40P01"
            {
                return Trouble::Failed(db.message().to_string());
            }
            return Trouble::Mistake(format!(
                "PostgreSQL couldn't run this SQL: {}.\nThe SQL was: {sql}\n\
                 Check the spelling of the table and its columns, and that the table was \
                 made with create table first.",
                db.message()
            ));
        }
        if error.is_closed() {
            return Trouble::Failed("the connection to PostgreSQL was closed".to_string());
        }
        Trouble::Mistake(format!(
            "PostgreSQL couldn't run this SQL: {error}.\nThe SQL was: {sql}\n\
             Check the spelling of the table and its columns, and that the table was \
             made with create table first."
        ))
    }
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
    fn detects_postgres_urls() {
        assert!(is_postgres("postgres://localhost/db"));
        assert!(is_postgres(
            "postgresql://user:pass@db.example.com:5432/app"
        ));
        assert!(is_postgres("  Postgres://localhost/db  "));
        assert!(!is_postgres("data/shop.db"));
        assert!(!is_postgres("postgres:local"));
    }

    #[test]
    fn saves_and_reads_rows_exactly() {
        let folder = folder("rows");
        let file = folder.join("data").join("shop.db");
        let path = file.to_string_lossy().into_owned();
        change(
            &path,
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
            &path,
            "insert into bookings (name, fee, paid, note) values (:name, :fee, :paid, :note)",
            &booking,
        )
        .unwrap();
        assert_eq!(added, 1);
        assert_eq!(
            query(
                &path,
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
        let path = file.to_string_lossy().into_owned();
        assert!(matches!(
            query(&path, "select 1", &none()),
            Err(Trouble::Failed(_))
        ));
        change(&path, "create table t (id integer primary key)", &none()).unwrap();
        let one = record(&[("id", Value::Number(Decimal::from_int(1)))]);
        change(&path, "insert into t values (:id)", &one).unwrap();
        assert_eq!(
            change(&path, "insert into t values (:id)", &one),
            Err(Trouble::Failed(
                "UNIQUE constraint failed: t.id".to_string()
            ))
        );
        let mistake = |result: Result<String, Trouble>| match result {
            Err(Trouble::Mistake(message)) => message,
            other => panic!("expected a mistake, got {other:?}"),
        };
        assert!(
            mistake(query(&path, "select * from nope", &none())).contains("no such table: nope")
        );
        assert!(
            mistake(query(&path, "select * from t where id = :id", &none()))
                .starts_with("The SQL uses :id, but the values have no fields.")
        );
        assert!(mistake(query(&path, "select * from t where id = ?", &one)).contains("by name"));
        assert!(mistake(query(&path, "delete from t", &none())).starts_with("query only reads"));
        assert!(mistake(query(&path, "select 1", &Value::Text("x".into())))
            .starts_with("The values for the SQL are a record"));
        let two = change(&path, "delete from t; delete from t", &none());
        assert!(
            matches!(two, Err(Trouble::Mistake(message)) if message.contains("one SQL statement"))
        );
        assert_eq!(change(&path, "delete from t;  ", &none()), Ok(1));
        assert!(
            matches!(change(&path, " ", &none()), Err(Trouble::Mistake(message)) if message.contains("empty"))
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Set `QUILL_TEST_DATABASE_URL` (for example
    /// `postgres://quill:quill@127.0.0.1:5432/quill?sslmode=disable`) to exercise
    /// PostgreSQL. Without it, this test returns at once so `cargo test` stays green.
    #[test]
    fn postgres_saves_and_reads_when_url_is_set() {
        let Ok(url) = std::env::var("QUILL_TEST_DATABASE_URL") else {
            return;
        };
        if !is_postgres(&url) {
            panic!("QUILL_TEST_DATABASE_URL must be a postgres:// or postgresql:// URL");
        }
        let table = format!("quill_test_{}", std::process::id());
        change(
            &url,
            &format!(
                "create table {table} (id integer primary key, name text, fee text, paid boolean, note text)"
            ),
            &none(),
        )
        .unwrap();
        let booking = record(&[
            ("name", Value::Text("Amina".into())),
            ("fee", Value::Text("12.50".into())),
            ("paid", Value::Bool(false)),
            ("note", Value::Missing),
        ]);
        assert_eq!(
            change(
                &url,
                &format!(
                    "insert into {table} (id, name, fee, paid, note) values (1, :name, :fee, :paid, :note)"
                ),
                &booking,
            )
            .unwrap(),
            1
        );
        assert_eq!(
            query(
                &url,
                &format!("select name, fee, paid, note from {table} where paid = :paid"),
                &record(&[("paid", Value::Bool(false))]),
            )
            .unwrap(),
            r#"[{"name":"Amina","fee":"12.50","paid":false,"note":null}]"#
        );
        let _ = change(&url, &format!("drop table {table}"), &none());
    }

    #[test]
    fn sql_stays_inside_the_file_the_permit_is_for() {
        let folder = folder("fence");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.db").to_string_lossy().into_owned();
        let other = folder.join("b.db");
        change(&path, "create table t (n integer)", &none()).unwrap();
        let named = record(&[("other", Value::Text(other.display().to_string()))]);
        let tries = [
            (
                format!("attach database '{}' as b", other.display()),
                none(),
            ),
            ("attach database :other as b".to_string(), named.clone()),
            (format!("vacuum into '{}'", other.display()), none()),
            ("vacuum into :other".to_string(), named),
        ];
        for (sql, values) in &tries {
            for done in [
                change(&path, sql, values).map(|_| ()),
                query(&path, sql, values).map(|_| ()),
            ] {
                assert!(matches!(done, Err(Trouble::Mistake(_))), "{sql}: {done:?}");
            }
            assert!(!other.exists(), "{sql} made a file");
        }
        change(&path, "vacuum", &none()).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The server that `QUILL_TEST_DATABASE_URL` names, told apart by `name`, so that
    /// each test has connections of its own.
    fn postgres_for(name: &str) -> Option<String> {
        let url = std::env::var("QUILL_TEST_DATABASE_URL").ok()?;
        let more = if url.contains('?') { '&' } else { '?' };
        Some(format!("{url}{more}application_name={name}"))
    }

    fn connection_id(url: &str) -> String {
        query(url, "select pg_backend_pid() as id", &none()).unwrap()
    }

    #[test]
    fn postgres_connections_are_used_again() {
        let Some(url) = postgres_for("quill_again") else {
            return;
        };
        let first = connection_id(&url);
        assert_eq!(connection_id(&url), first);
        // A mistake in the SQL and a finished transaction leave it as good as new.
        assert!(query(&url, "select nothing_like_it", &none()).is_err());
        assert_eq!(connection_id(&url), first);
        let mut open = begin(&url).unwrap();
        query_in(&mut open, "select 1 as one", &none()).unwrap();
        commit(open).unwrap();
        assert_eq!(connection_id(&url), first);
    }

    #[test]
    fn postgres_settings_locks_and_open_work_never_reach_the_next_call() {
        let Some(url) = postgres_for("quill_clean") else {
            return;
        };
        let path = || query(&url, "select current_setting('search_path') as p", &none()).unwrap();
        let usual = path();
        change(&url, "set search_path to nowhere", &none()).unwrap();
        assert_eq!(path(), usual);
        query(
            &url,
            "select set_config('search_path', 'nowhere', false) as p",
            &none(),
        )
        .unwrap();
        assert_eq!(path(), usual);
        // `begin` as SQL of its own isn't a transaction block, so it ends with its call.
        change(&url, "begin", &none()).unwrap();
        change(&url, "create temp table quill_gone (n integer)", &none()).unwrap();
        assert!(query(&url, "select n from quill_gone", &none()).is_err());
        // A transaction that is dropped, as when the program stops inside it.
        let table = format!("quill_dropped_{}", std::process::id());
        change(&url, &format!("create table {table} (n integer)"), &none()).unwrap();
        let mut open = begin(&url).unwrap();
        change_in(
            &mut open,
            &format!("insert into {table} values (1)"),
            &none(),
        )
        .unwrap();
        drop(open);
        let left = query(&url, &format!("select n from {table}"), &none()).unwrap();
        change(&url, &format!("drop table {table}"), &none()).unwrap();
        assert_eq!(left, "[]");
    }

    #[test]
    fn a_postgres_connection_the_server_closed_is_replaced() {
        let Some(url) = postgres_for("quill_closed") else {
            return;
        };
        let first = connection_id(&url);
        let Some(other) = postgres_for("quill_closer") else {
            return;
        };
        let ends = "select pg_terminate_backend(pid) as ended from pg_stat_activity \
                    where application_name = 'quill_closed'";
        query(&other, ends, &none()).unwrap();
        std::thread::sleep(Duration::from_millis(1_200));
        assert_ne!(connection_id(&url), first);
    }

    #[test]
    fn many_postgres_calls_at_once_share_twenty_connections() {
        let Some(url) = postgres_for("quill_many") else {
            return;
        };
        let count = "select count(*) as open, pg_sleep(0.05)::text as slept \
                     from pg_stat_activity where application_name = 'quill_many'";
        std::thread::scope(|scope| {
            for _ in 0..60 {
                scope.spawn(|| query(&url, count, &none()).unwrap());
            }
        });
        let open = query(
            &url,
            "select count(*) as open from pg_stat_activity where application_name = 'quill_many'",
            &none(),
        )
        .unwrap();
        let rows: Json = serde_json::from_str(&open).unwrap();
        let open = rows[0]["open"].as_i64().unwrap();
        assert!((2..=20).contains(&open), "{open} connections");
    }

    #[test]
    fn a_postgres_cast_is_not_a_value() {
        let values = record(&[("fee", Value::Text("2.50".into()))]);
        let (sql, bound) = shared::rewrite("select :fee::text, n::text", &values, true).unwrap();
        assert_eq!(sql, "select $1::text, n::text");
        assert_eq!(bound.len(), 1);
    }
}
