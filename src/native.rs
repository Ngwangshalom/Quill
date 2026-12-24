//! Quill's own functions, and the permits that guard them.
//!
//! A native function is called like any function, `read_file("config/rates.txt")`,
//! and can fail like one, so `on` and `try` work the same way. A function that
//! reaches outside the program (a file, a setting, the network) needs a `permit`
//! at the top of the program. A path, host or name written in the call is checked
//! before running; any other value is checked when the call runs.

use std::fs;
use std::path::{Path, PathBuf};

use crate::parser::Permission;
use crate::value::Value;

/// A kind a native function takes or gives back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Bool,
    MaybeText,
    /// Any value at all, as `json` takes.
    Any,
    /// A list of text, like the headers of a request.
    TextList,
    /// The answer to a web request: a record with `status` (a number) and `body` (text).
    Answer,
    /// A number.
    Number,
    /// What a route sends back: `status`, `body`, and `kind`, the type of the body.
    Response,
    /// The `request` record a route gets.
    Request,
}

/// One of Quill's own functions.
#[derive(Debug)]
pub struct Native {
    pub name: &'static str,
    pub params: &'static [(&'static str, Kind)],
    /// Absent when the function gives nothing back.
    pub result: Option<Kind>,
    /// Failures the caller has to handle with `on` or `try`.
    pub fails: &'static [&'static str],
    /// The permit it needs, and which argument names what it touches.
    pub guard: Option<(Permission, usize)>,
    /// The Quill module a program brings to use it, like `bring http`.
    pub module: Option<&'static str>,
}

pub const NATIVES: &[Native] = &[
    Native {
        name: "read_file",
        params: &[("path", Kind::Text)],
        result: Some(Kind::Text),
        fails: &["FileMissing"],
        guard: Some((Permission::Read, 0)),
        module: None,
    },
    Native {
        name: "write_file",
        params: &[("path", Kind::Text), ("text", Kind::Text)],
        result: None,
        fails: &["CantWrite"],
        guard: Some((Permission::Write, 0)),
        module: None,
    },
    Native {
        name: "file_exists",
        params: &[("path", Kind::Text)],
        result: Some(Kind::Bool),
        fails: &[],
        guard: Some((Permission::Read, 0)),
        module: None,
    },
    Native {
        name: "fetch",
        params: &[("url", Kind::Text)],
        result: Some(Kind::Answer),
        fails: &["NetworkDown"],
        guard: Some((Permission::Net, 0)),
        module: Some("http"),
    },
    Native {
        name: "post",
        params: &[("url", Kind::Text), ("body", Kind::Text)],
        result: Some(Kind::Answer),
        fails: &["NetworkDown"],
        guard: Some((Permission::Net, 0)),
        module: Some("http"),
    },
    Native {
        name: "send",
        params: &[
            ("method", Kind::Text),
            ("url", Kind::Text),
            ("body", Kind::Text),
            ("headers", Kind::TextList),
        ],
        result: Some(Kind::Answer),
        fails: &["NetworkDown"],
        guard: Some((Permission::Net, 1)),
        module: Some("http"),
    },
    Native {
        name: "respond",
        params: &[
            ("status", Kind::Number),
            ("value", Kind::Any),
            ("headers", Kind::TextList),
        ],
        result: Some(Kind::Response),
        fails: &[],
        guard: None,
        module: Some("web"),
    },
    Native {
        name: "query_param",
        params: &[("request", Kind::Request), ("name", Kind::Text)],
        result: Some(Kind::MaybeText),
        fails: &[],
        guard: None,
        module: Some("web"),
    },
    Native {
        name: "cookie",
        params: &[("request", Kind::Request), ("name", Kind::Text)],
        result: Some(Kind::MaybeText),
        fails: &[],
        guard: None,
        module: Some("web"),
    },
    Native {
        name: "signed_by",
        params: &[
            ("request", Kind::Request),
            ("service", Kind::Text),
            ("secret", Kind::Text),
        ],
        result: Some(Kind::Bool),
        fails: &[],
        guard: None,
        module: Some("web"),
    },
    Native {
        name: "sqrt",
        params: &[("n", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "sin",
        params: &[("angle", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "cos",
        params: &[("angle", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "tan",
        params: &[("angle", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "asin",
        params: &[("n", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "acos",
        params: &[("n", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "atan2",
        params: &[("y", Kind::Number), ("x", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "radians",
        params: &[("degrees", Kind::Number)],
        result: Some(Kind::Number),
        fails: &[],
        guard: None,
        module: Some("math"),
    },
    Native {
        name: "query",
        params: &[
            ("target", Kind::Text),
            ("sql", Kind::Text),
            ("values", Kind::Any),
        ],
        result: Some(Kind::Text),
        fails: &[crate::database::FAILED],
        // Path → permit read; postgres URL → permit net. Checked in call and the checker.
        guard: None,
        module: Some("db"),
    },
    Native {
        name: "change",
        params: &[
            ("target", Kind::Text),
            ("sql", Kind::Text),
            ("values", Kind::Any),
        ],
        result: Some(Kind::Number),
        fails: &[crate::database::FAILED],
        // Path → permit write; postgres URL → permit net. Checked in call and the checker.
        guard: None,
        module: Some("db"),
    },
    Native {
        name: "hash_password",
        params: &[("password", Kind::Text)],
        result: Some(Kind::Text),
        fails: &[],
        guard: None,
        module: Some("passwords"),
    },
    Native {
        name: "check_password",
        params: &[("password", Kind::Text), ("stored", Kind::Text)],
        result: Some(Kind::Bool),
        fails: &[],
        guard: None,
        module: Some("passwords"),
    },
    Native {
        name: "issue_token",
        params: &[],
        result: Some(Kind::Text),
        fails: &[],
        guard: None,
        module: Some("sessions"),
    },
    Native {
        name: "json",
        params: &[("value", Kind::Any)],
        result: Some(Kind::Text),
        fails: &[],
        guard: None,
        module: None,
    },
    Native {
        name: "env",
        params: &[("name", Kind::Text)],
        result: Some(Kind::MaybeText),
        fails: &[],
        guard: Some((Permission::Env, 0)),
        module: None,
    },
];

/// Whether the last parameter of `name` may be left out. `query(file, sql)` is
/// `query(file, sql, values)` with no values, for SQL without a `:name` in it.
pub fn last_is_optional(name: &str) -> bool {
    matches!(name, "query" | "change")
}

/// The native function with this name, and its number.
pub fn find(name: &str) -> Option<(usize, &'static Native)> {
    NATIVES
        .iter()
        .enumerate()
        .find(|(_, native)| native.name == name)
}

/// The permits a program wrote, and the folder its paths are counted from.
#[derive(Debug, Clone, Default)]
pub struct Permits {
    pub list: Vec<(Permission, String)>,
    pub folder: PathBuf,
}

impl Permits {
    /// Whether a permit covers `target`. A folder covers everything inside it.
    pub fn allows(&self, access: Permission, target: &str) -> bool {
        self.list
            .iter()
            .filter(|(kind, _)| *kind == access)
            .any(|(_, permitted)| covers(access, permitted, target))
    }
}

fn covers(access: Permission, permitted: &str, target: &str) -> bool {
    match access {
        Permission::Read | Permission::Write => {
            let permitted = normal(permitted);
            let target = normal(target);
            // `permit read "."` is the program's folder and everything below it.
            if permitted.is_empty() {
                return !target.starts_with("..") && !target.starts_with('/');
            }
            inside(&target, &permitted)
        }
        Permission::Env => permitted == target,
        Permission::Net => {
            let permitted = as_requested(permitted).to_ascii_lowercase();
            let hosts = hosts_of(target);
            !hosts.is_empty() && hosts.iter().all(|host| host_fits(&permitted, host))
        }
    }
}

/// Whether `host`, like `api.stripe.com:443`, is the one `permitted` names.
fn host_fits(permitted: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    // A permit without a port allows any port of that host.
    let host = if without_port(permitted) == permitted {
        without_port(&host)
    } else {
        &host
    };
    match permitted.strip_prefix("*.") {
        Some(domain) => host.ends_with(&format!(".{domain}")),
        None => !host.is_empty() && host == permitted,
    }
}

/// `api.stripe.com:443` is `api.stripe.com`, and `[::1]:443` is `[::1]`.
fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port))
            if port.chars().all(|c| c.is_ascii_digit())
                && (!name.contains(':') || name.ends_with(']')) =>
        {
            name
        }
        _ => host,
    }
}

/// A permitted host as a request writes it: `münchen.de` is `xn--mnchen-3ya.de`.
#[cfg(feature = "host")]
fn as_requested(permitted: &str) -> String {
    if permitted.is_ascii() {
        return permitted.to_string();
    }
    let (any, name) = match permitted.strip_prefix("*.") {
        Some(name) => ("*.", name),
        None => ("", permitted),
    };
    match url::Url::parse(&format!("http://{name}")) {
        Ok(url) => format!("{any}{}", with_port(&url, url.port())),
        Err(_) => permitted.to_string(),
    }
}

#[cfg(not(feature = "host"))]
fn as_requested(permitted: &str) -> String {
    permitted.to_string()
}

#[cfg(feature = "host")]
fn with_port(url: &url::Url, port: Option<u16>) -> String {
    let host = url.host_str().unwrap_or_default();
    match port {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// Every host that using `target` reaches, with its port. The address is read by the
/// same code that makes the request, so what a permit is compared with is always where
/// the request goes, however the address is written.
#[cfg(feature = "host")]
fn hosts_of(target: &str) -> Vec<String> {
    if crate::database::is_postgres(target) {
        return crate::database::hosts(target);
    }
    match url::Url::parse(target) {
        Ok(url) if url.has_host() => vec![with_port(&url, url.port_or_known_default())],
        _ => vec![host_of(target).to_string()],
    }
}

#[cfg(not(feature = "host"))]
fn hosts_of(target: &str) -> Vec<String> {
    vec![host_of(target).to_string()]
}

fn inside(target: &str, folder: &str) -> bool {
    target == folder || target.starts_with(&format!("{folder}/"))
}

/// A path with `.` and `..` worked out, and `/` between folders: `./a/../b/` is `b`.
/// `..` that leaves the start is kept, so it can never pass as a folder inside.
pub fn normal(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

/// `https://api.stripe.com:443/v1` is `api.stripe.com:443`; a bare host stays as it is.
pub fn host_of(target: &str) -> &str {
    let rest = target.split_once("://").map_or(target, |(_, rest)| rest);
    // A web address may be written with `\\` for `/`.
    let host = rest.split(['/', '\\', '?', '#']).next().unwrap_or(rest);
    host.rsplit_once('@').map_or(host, |(_, host)| host)
}

/// What a missing permit should say to add: the folder of a file, or the name itself.
pub fn permit_for(access: Permission, target: &str) -> String {
    let shown = match access {
        Permission::Read | Permission::Write => {
            let path = normal(target);
            match path.rsplit_once('/') {
                Some((folder, _)) if !folder.is_empty() => folder.to_string(),
                _ => path,
            }
        }
        // The host that isn't permitted yet is the last one an address can name.
        Permission::Net => hosts_of(target)
            .last()
            .map(|host| without_port(host).to_string())
            .unwrap_or_else(|| without_port(host_of(target)).to_string()),
        Permission::Env => target.to_string(),
    };
    format!("permit {} \"{shown}\"", access.word())
}

/// What a native function does with what it touches, for a missing permit's message.
pub fn verb(access: Permission) -> &'static str {
    match access {
        Permission::Read => "read",
        Permission::Write => "write",
        Permission::Net => "reach",
        Permission::Env => "read the setting",
    }
}

/// What a call gave back: a value, nothing, or a failure the caller handles.
pub enum Outcome {
    Value(Value),
    Nothing,
}

/// Runs native function number `index`. An `Err` stops the program with that message.
/// `transaction "data/shop.db"`: the permit a change on that database needs, then begin.
/// A path is counted from the program's folder, as `query` and `change` count it.
pub fn begin_transaction(
    target: &str,
    permits: &Permits,
) -> Result<crate::database::Transaction, crate::database::Trouble> {
    let mistake = crate::database::Trouble::Mistake;
    let path_or_url = if crate::database::is_postgres(target) {
        if !permits.allows(Permission::Net, target) {
            return Err(mistake(format!(
                "transaction can't reach {}, because the program has no permit for it.\n\
                 A program touches only what its permits allow. If it should, add this \
                 at the top of the program: {}",
                host_of(target),
                permit_for(Permission::Net, target)
            )));
        }
        target.trim().to_string()
    } else {
        if !permits.allows(Permission::Write, target) {
            return Err(mistake(format!(
                "transaction can't {} {target}, because the program has no permit for it.\n\
                 A program touches only what its permits allow. If it should, add this \
                 at the top of the program: {}",
                verb(Permission::Write),
                permit_for(Permission::Write, target)
            )));
        }
        permitted_place(permits, Permission::Write, "transaction", target)
            .map_err(mistake)?
            .to_string_lossy()
            .into_owned()
    };
    crate::database::begin(&path_or_url)
}

pub fn call(
    index: usize,
    args: Vec<Value>,
    permits: &Permits,
    transaction: &mut Option<crate::database::Transaction>,
) -> Result<Outcome, String> {
    let native = &NATIVES[index];
    let text = |at: usize| match args.get(at) {
        Some(Value::Text(text)) => Ok(text.clone()),
        _ => Err(format!(
            "Quill made an internal mistake calling {} (an argument isn't text).\n\
             This is a bug in Quill, not in your code. Please report it.",
            native.name
        )),
    };
    if let Some((access, at)) = native.guard {
        let target = text(at)?;
        if !permits.allows(access, &target) {
            return Err(format!(
                "{} can't {} {target}, because the program has no permit for it.\n\
                 A program touches only what its permits allow. If it should, add this \
                 at the top of the program: {}",
                native.name,
                verb(access),
                permit_for(access, &target)
            ));
        }
    }
    let failure = |name: &str, reason: String| Ok(Outcome::Value(Value::failure(name, reason)));
    match native.name {
        "read_file" => {
            let written = text(0)?;
            match fs::read_to_string(permitted_place(
                permits,
                Permission::Read,
                native.name,
                &written,
            )?) {
                Ok(contents) => Ok(Outcome::Value(Value::Text(contents))),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    failure("FileMissing", format!("there's no file at {written}"))
                }
                Err(err) => failure("FileMissing", format!("{written} can't be read: {err}")),
            }
        }
        "write_file" => {
            let written = text(0)?;
            let path = permitted_place(permits, Permission::Write, native.name, &written)?;
            if let Some(folder) = path.parent() {
                if !folder.as_os_str().is_empty() {
                    if let Err(err) = fs::create_dir_all(folder) {
                        return failure(
                            "CantWrite",
                            format!("the folder for {written} can't be made: {err}"),
                        );
                    }
                }
            }
            match fs::write(&path, text(1)?) {
                Ok(()) => Ok(Outcome::Nothing),
                Err(err) => failure("CantWrite", format!("{written} can't be written: {err}")),
            }
        }
        "respond" => {
            let status = match args.first() {
                Some(Value::Number(number)) => {
                    number.whole().filter(|code| (100..=599).contains(code))
                }
                _ => None,
            };
            let Some(status) = status else {
                return Err(format!(
                    "respond needs a status from 100 through 599, but got {}.\n\
                     200 means it worked, 201 that something was made, 400 that the request \
                     was wrong, 404 that it wasn't found.",
                    args.first().map(Value::written).unwrap_or_default()
                ));
            };
            let (body, kind) = match args.get(1) {
                Some(Value::Text(text)) => (text.clone(), "text/plain; charset=utf-8"),
                Some(value) => (crate::json::write(value), "application/json"),
                None => (String::new(), "text/plain; charset=utf-8"),
            };
            let headers = match args.get(2) {
                Some(Value::List(items)) => {
                    let mut headers = Vec::new();
                    for item in items {
                        match item {
                            Value::Text(text) => {
                                if !text.contains(':') {
                                    return Err(format!(
                                        "The header {text:?} needs a name, a colon, and a value.\n\
                                         A header looks like \"Authorization: Bearer KEY\"."
                                    ));
                                }
                                headers.push(Value::Text(text.clone()));
                            }
                            other => {
                                return Err(format!(
                                    "respond's headers are a list of text, but one item is {}.\n\
                                     Each header looks like \"Authorization: Bearer KEY\".",
                                    other.written()
                                ));
                            }
                        }
                    }
                    Value::List(headers)
                }
                Some(other) => {
                    return Err(format!(
                        "respond's headers are a list of text, but got {}.\n\
                         Each header looks like \"Authorization: Bearer KEY\".",
                        other.written()
                    ));
                }
                None => Value::List(Vec::new()),
            };
            Ok(Outcome::Value(Value::Record(vec![
                (
                    "status".to_string(),
                    Value::Number(crate::decimal::Decimal::from_int(status)),
                ),
                ("body".to_string(), Value::Text(body)),
                ("kind".to_string(), Value::Text(kind.to_string())),
                ("headers".to_string(), headers),
            ])))
        }
        "json" => Ok(Outcome::Value(Value::Text(crate::json::write(
            args.first().unwrap_or(&Value::Missing),
        )))),
        "fetch" => request("GET", &text(0)?, None, Vec::new(), permits),
        "post" => request(
            "POST",
            &text(0)?,
            Some(text(1)?),
            vec!["Content-Type: application/json".to_string()],
            permits,
        ),
        "send" => {
            let headers = match args.get(3) {
                Some(Value::List(items)) => items
                    .iter()
                    .map(|item| match item {
                        Value::Text(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let body = text(2)?;
            let body = (!body.is_empty()).then_some(body);
            request(&text(0)?.to_uppercase(), &text(1)?, body, headers, permits)
        }
        "hash_password" => {
            crate::passwords::hash(&text(0)?).map(|stored| Outcome::Value(Value::Text(stored)))
        }
        "check_password" => crate::passwords::check(&text(0)?, &text(1)?)
            .map(|same| Outcome::Value(Value::Bool(same))),
        "issue_token" => Ok(Outcome::Value(Value::Text(crate::sessions::issue_token()))),
        "query_param" => {
            let request = args.first().unwrap_or(&Value::Missing);
            crate::web::query_param(request, &text(1)?).map(Outcome::Value)
        }
        "cookie" => {
            let request = args.first().unwrap_or(&Value::Missing);
            crate::web::cookie(request, &text(1)?).map(Outcome::Value)
        }
        "signed_by" => {
            let request = args.first().unwrap_or(&Value::Missing);
            let now = crate::clock::now()?.as_second();
            crate::signatures::signed_by(request, &text(1)?, &text(2)?, now)
                .map(|signed| Outcome::Value(Value::Bool(signed)))
        }
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan2" | "radians" => {
            let number = |at: usize| match args.get(at) {
                Some(Value::Number(number)) => Ok(*number),
                _ => Err(format!(
                    "Quill made an internal mistake calling {} (an argument isn't a number).\n\
                     This is a bug in Quill, not in your code. Please report it.",
                    native.name
                )),
            };
            let second = if native.name == "atan2" {
                Some(number(1)?)
            } else {
                None
            };
            crate::math::run(native.name, number(0)?, second)
                .map(|value| Outcome::Value(Value::Number(value)))
        }
        "query" | "change" => {
            let target = text(0)?;
            let sql = text(1)?;
            let values = args.get(2).unwrap_or(&Value::Missing);
            if crate::database::is_postgres(&target) {
                if !permits.allows(Permission::Net, &target) {
                    return Err(format!(
                        "{} can't reach {}, because the program has no permit for it.\n\
                         A program touches only what its permits allow. If it should, add this \
                         at the top of the program: {}",
                        native.name,
                        host_of(&target),
                        permit_for(Permission::Net, &target)
                    ));
                }
            } else {
                let access = if native.name == "query" {
                    Permission::Read
                } else {
                    Permission::Write
                };
                if !permits.allows(access, &target) {
                    return Err(format!(
                        "{} can't {} {target}, because the program has no permit for it.\n\
                         A program touches only what its permits allow. If it should, add this \
                         at the top of the program: {}",
                        native.name,
                        verb(access),
                        permit_for(access, &target)
                    ));
                }
            }
            let path_or_url = if crate::database::is_postgres(&target) {
                target.clone()
            } else {
                let access = if native.name == "query" {
                    Permission::Read
                } else {
                    Permission::Write
                };
                permitted_place(permits, access, native.name, &target)?
                    .to_string_lossy()
                    .into_owned()
            };
            let done = match transaction.as_mut() {
                Some(open) => {
                    if open.target != path_or_url {
                        return Err(format!(
                            "{} works on {target}, but this transaction is on {}.\n\
                             A transaction works on one database. Write the same path or URL \
                             on the transaction line and in each call inside it.",
                            native.name, open.target
                        ));
                    }
                    if native.name == "query" {
                        crate::database::query_in(open, &sql, values).map(Value::Text)
                    } else {
                        crate::database::change_in(open, &sql, values).map(|count| {
                            Value::Number(crate::decimal::Decimal::from_int(count as i128))
                        })
                    }
                }
                None if native.name == "query" => {
                    crate::database::query(&path_or_url, &sql, values).map(Value::Text)
                }
                None => crate::database::change(&path_or_url, &sql, values)
                    .map(|count| Value::Number(crate::decimal::Decimal::from_int(count as i128))),
            };
            match done {
                Ok(value) => Ok(Outcome::Value(value)),
                Err(crate::database::Trouble::Failed(reason)) => {
                    failure(crate::database::FAILED, reason)
                }
                Err(crate::database::Trouble::Mistake(message)) => Err(message),
            }
        }
        "file_exists" => Ok(Outcome::Value(Value::Bool(
            permitted_place(permits, Permission::Read, native.name, &text(0)?)?.is_file(),
        ))),
        "env" => Ok(Outcome::Value(match std::env::var(text(0)?) {
            Ok(value) => Value::Found(Box::new(Value::Text(value))),
            Err(_) => Value::Missing,
        })),
        other => Err(format!(
            "Quill made an internal mistake: it has no way to run {other}.\n\
             This is a bug in Quill, not in your code. Please report it."
        )),
    }
}

/// How long a web request may take before it counts as `NetworkDown`.
#[cfg(feature = "host")]
const WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// How many times a request may be sent on to another address.
#[cfg(feature = "host")]
const MOST_REDIRECTS: usize = 5;

/// Sends a web request. Any answer, even 404 or 500, is an answer: its status says how
/// it went. Not reaching the host at all is the failure `NetworkDown`.
#[cfg(not(feature = "host"))]
fn request(
    method: &str,
    url: &str,
    body: Option<String>,
    headers: Vec<String>,
    permits: &Permits,
) -> Result<Outcome, String> {
    let _ = (method, url, body, headers, permits);
    Err("The playground can't call other services.\n\
         Run this program with quill on your computer."
        .to_string())
}

/// Sends a web request. Any answer, even 404 or 500, is an answer: its status says how
/// it went. Not reaching the host at all is the failure `NetworkDown`.
#[cfg(feature = "host")]
fn request(
    method: &str,
    url: &str,
    body: Option<String>,
    headers: Vec<String>,
    permits: &Permits,
) -> Result<Outcome, String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!(
            "{url} isn't a web address.\n\
             A web address starts with https:// or http://, like https://api.example.com/rates."
        ));
    }
    if !matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD") {
        return Err(format!(
            "{method} isn't a way to send a web request.\n\
             Use GET, POST, PUT, PATCH, DELETE or HEAD."
        ));
    }
    let mut sent_headers = Vec::new();
    for header in &headers {
        let Some((name, value)) = header.split_once(':') else {
            return Err(format!(
                "The header {header:?} needs a name, a colon, and a value.\n\
                 A header looks like \"Authorization: Bearer KEY\"."
            ));
        };
        sent_headers.push((name.trim(), value.trim()));
    }
    let down = |url: &str, why: String| {
        let reason = format!("{} couldn't be reached: {why}", host_of(url));
        Ok(Outcome::Value(Value::failure("NetworkDown", reason)))
    };
    // Redirects are followed here and not by ureq, so each host is checked first.
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let started = std::time::Instant::now();
    let mut method = method;
    let mut url = url.to_string();
    let mut body = body;
    let mut redirects = 0;
    let answer = loop {
        let left = WAIT.saturating_sub(started.elapsed());
        if left.is_zero() {
            return down(&url, "it took too long to answer".to_string());
        }
        let mut request = agent.request(method, &url).timeout(left);
        for (name, value) in &sent_headers {
            request = request.set(name, value);
        }
        let sent = match &body {
            Some(body) => request.send_string(body),
            None => request.call(),
        };
        let answer = match sent {
            Ok(answer) | Err(ureq::Error::Status(_, answer)) => answer,
            Err(ureq::Error::Transport(err)) => return down(&url, err.to_string()),
        };
        let next_method = match answer.status() {
            301..=303 if method == "HEAD" => "HEAD",
            301..=303 => "GET",
            307 | 308 if matches!(method, "GET" | "HEAD") => method,
            _ => break answer,
        };
        let Some(location) = answer.header("location") else {
            break answer;
        };
        let from = url::Url::parse(&url);
        let next = match from.as_ref().map(|from| from.join(location)) {
            Ok(Ok(next)) if matches!(next.scheme(), "http" | "https") => next,
            _ => {
                return down(
                    &url,
                    format!("it sent the request on to {location:?}, which isn't a web address"),
                )
            }
        };
        if !permits.allows(Permission::Net, next.as_str()) {
            return Err(format!(
                "{} sent the request on to {}, and the program has no permit for it.\n\
                 A program touches only what its permits allow. If it should, add this at the \
                 top of the program: {}",
                host_of(&url),
                host_of(next.as_str()),
                permit_for(Permission::Net, next.as_str())
            ));
        }
        redirects += 1;
        if redirects > MOST_REDIRECTS {
            return down(
                &url,
                format!("the request was sent on more than {MOST_REDIRECTS} times"),
            );
        }
        // A key meant for one service isn't shown to another.
        if from.map(|from| from.origin()) != Ok(next.origin()) {
            sent_headers.clear();
        }
        method = next_method;
        body = None;
        sent_headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        url = next.to_string();
    };
    let status = answer.status();
    // An answer that was cut off isn't an answer: `""` would look like one that worked.
    let body = match answer.into_string() {
        Ok(body) => body,
        Err(err) => {
            let reason = format!("the answer from {} couldn't be read: {err}", host_of(&url));
            return Ok(Outcome::Value(Value::failure("NetworkDown", reason)));
        }
    };
    Ok(Outcome::Value(answer_record(status, body)))
}

/// The record a web request gives back.
pub fn answer_record(status: u16, body: String) -> Value {
    Value::Record(vec![
        (
            "status".to_string(),
            Value::Number(crate::decimal::Decimal::from_int(i128::from(status))),
        ),
        ("body".to_string(), Value::Text(body)),
    ])
}

/// A path counted from the program's folder, with `..` worked out as the permits do.
fn place(permits: &Permits, path: &str) -> PathBuf {
    let path = normal(path);
    let path = Path::new(&path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        permits.folder.join(path)
    }
}

/// The place of `path`, once a permit covers where it really is. A folder may hold a
/// link to a file somewhere else, and the permit for the folder doesn't cover that.
fn permitted_place(
    permits: &Permits,
    access: Permission,
    name: &str,
    path: &str,
) -> Result<PathBuf, String> {
    let place_of_it = place(permits, path);
    let Some(target) = real_place(&place_of_it, MOST_LINKS) else {
        return Err(format!(
            "{name} can't {} {path}, because Quill can't tell where it leads.\n\
             It goes through links that never end, or through a folder Quill can't open.",
            verb(access)
        ));
    };
    let covered = permits
        .list
        .iter()
        .filter(|(kind, _)| *kind == access)
        .filter_map(|(_, permitted)| real_place(&place(permits, permitted), MOST_LINKS))
        .any(|permitted| target.starts_with(permitted));
    if covered {
        return Ok(place_of_it);
    }
    let target = target.display().to_string();
    Err(format!(
        "{name} can't {} {path}, because it is a link to {target}, and the program has no \
         permit for that.\n\
         A permit covers the files that are in a folder, not the ones a link leads to. If the \
         program should touch it, add this at the top: permit {} \"{target}\"",
        verb(access),
        access.word(),
    ))
}

/// How many links one path may go through.
const MOST_LINKS: usize = 40;

/// Where `path` really is, with every link followed. The end of it needn't exist yet, as
/// when a file is about to be written. `None` when that can't be worked out.
fn real_place(path: &Path, links: usize) -> Option<PathBuf> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    if let Ok(real) = fs::canonicalize(path) {
        return Some(real);
    }
    let parent = path.parent()?;
    match fs::symlink_metadata(path) {
        // A link to a file that isn't there: writing to it would make that file.
        Ok(found) if found.file_type().is_symlink() => {
            let leads_to = fs::read_link(path).ok()?;
            real_place(&parent.join(leads_to), links.checked_sub(1)?)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Some(real_place(parent, links)?.join(path.file_name()?))
        }
        // It is there, but can't be looked into. Its folder still says where it is.
        Ok(_) => Some(real_place(parent, links)?.join(path.file_name()?)),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permits(list: &[(Permission, &str)]) -> Permits {
        Permits {
            list: list
                .iter()
                .map(|(access, target)| (*access, target.to_string()))
                .collect(),
            folder: PathBuf::new(),
        }
    }

    #[test]
    fn a_folder_permit_covers_what_is_inside_it() {
        let read = permits(&[(Permission::Read, "./config")]);
        assert!(read.allows(Permission::Read, "config/rates.txt"));
        assert!(read.allows(Permission::Read, "config"));
        assert!(!read.allows(Permission::Read, "configs/rates.txt"));
        assert!(!read.allows(Permission::Read, "config/../secrets.txt"));
        assert!(!read.allows(Permission::Write, "config/rates.txt"));
        let here = permits(&[(Permission::Read, ".")]);
        assert!(here.allows(Permission::Read, "a/b.txt"));
        assert!(!here.allows(Permission::Read, "../outside.txt"));
        assert!(!here.allows(Permission::Read, "/etc/passwd"));
    }

    #[test]
    fn hosts_and_settings_match_exactly() {
        let net = permits(&[
            (Permission::Net, "api.stripe.com"),
            (Permission::Net, "*.example.com"),
        ]);
        assert!(net.allows(Permission::Net, "https://api.stripe.com/v1/charges"));
        assert!(net.allows(Permission::Net, "https://API.stripe.com:443/v1"));
        assert!(!net.allows(Permission::Net, "https://evil.com/?api.stripe.com"));
        assert!(!net.allows(Permission::Net, "https://api.stripe.com.evil.com/"));
        assert!(net.allows(Permission::Net, "https://shop.example.com/"));
        assert!(!net.allows(Permission::Net, "https://example.com/"));
        let env = permits(&[(Permission::Env, "STRIPE_KEY")]);
        assert!(env.allows(Permission::Env, "STRIPE_KEY"));
        assert!(!env.allows(Permission::Env, "STRIPE_KEY_2"));
    }

    #[test]
    fn a_missing_permit_suggests_the_folder_or_the_name() {
        assert_eq!(
            permit_for(Permission::Read, "config/rates.txt"),
            "permit read \"config\""
        );
        assert_eq!(
            permit_for(Permission::Write, "today.txt"),
            "permit write \"today.txt\""
        );
        assert_eq!(
            permit_for(Permission::Net, "https://api.stripe.com:443/v1"),
            "permit net \"api.stripe.com\""
        );
        assert_eq!(permit_for(Permission::Env, "KEY"), "permit env \"KEY\"");
        assert_eq!(normal("./a/../b/"), "b");
        assert_eq!(normal("../x"), "../x");
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_host_permit_is_compared_with_where_the_request_goes() {
        let net = permits(&[
            (Permission::Net, "good.com"),
            (Permission::Net, "*.shop.com"),
            (Permission::Net, "api.pay.com:443"),
            (Permission::Net, "münchen.de"),
        ]);
        for allowed in [
            "https://good.com/a@evil.com",
            "https://evil.com@good.com/",
            "https://GOOD.com:8443/?x=\\@evil.com",
            "https://eu.shop.com/",
            "https://api.pay.com/v1",
            "https://münchen.de/",
            "postgres://me:pw@good.com:5432/shop",
        ] {
            assert!(net.allows(Permission::Net, allowed), "{allowed}");
        }
        for refused in [
            "http://evil.com\\@good.com/",
            "http://evil.com\\.shop.com/",
            "http://evil.com\t/@good.com",
            "http:///evil.com/@good.com",
            "http://evil.com#@good.com",
            "http://good.com.evil.com/",
            "http://api.pay.com/v1",
            "http://[::1]/",
            "postgres://good.com/shop?host=evil.com",
            "postgres://good.com/shop?hostaddr=10.0.0.1",
            "postgres://good.com,evil.com/shop",
        ] {
            assert!(!net.allows(Permission::Net, refused), "{refused}");
        }
        assert_eq!(
            permit_for(Permission::Net, "http://evil.com\\@good.com/"),
            "permit net \"evil.com\""
        );
        let six = permits(&[(Permission::Net, "[::1]")]);
        assert!(six.allows(Permission::Net, "http://[::1]:8080/"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_a_permitted_folder_is_refused() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("quill-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("app/data/deep")).unwrap();
        fs::create_dir_all(base.join("disk")).unwrap();
        fs::write(base.join("secret.txt"), "secret").unwrap();
        fs::write(base.join("app/data/real.txt"), "real").unwrap();
        let link = |to: &str, from: &str| symlink(to, base.join("app").join(from)).unwrap();
        link("../../secret.txt", "data/out.txt");
        link("../../not-there.txt", "data/new.txt");
        link("../..", "data/up");
        link("real.txt", "data/in.txt");
        link("circle.txt", "data/circle.txt");
        // The permitted folder may be a link itself, as when a server keeps data on a disk.
        link("../disk", "store");

        let mut permits = permits(&[
            (Permission::Read, "data"),
            (Permission::Write, "data"),
            (Permission::Write, "store"),
        ]);
        permits.folder = base.join("app");
        let place = |access, path: &str| permitted_place(&permits, access, "read_file", path);
        for path in [
            "data/real.txt",
            "data/in.txt",
            "data/none.txt",
            "data/a/b/c.txt",
        ] {
            assert!(place(Permission::Read, path).is_ok(), "{path}");
        }
        assert!(place(Permission::Write, "store/shop.db").is_ok());
        for path in [
            "data/out.txt",
            "data/new.txt",
            "data/up/secret.txt",
            "data/up/x/y.txt",
            "data/circle.txt",
        ] {
            assert!(place(Permission::Read, path).is_err(), "{path}");
            assert!(place(Permission::Write, path).is_err(), "{path}");
        }
        let said = place(Permission::Read, "data/out.txt").unwrap_err();
        assert!(
            said.contains("it is a link to") && said.contains("secret.txt"),
            "{said}"
        );
        // `..` is worked out before links are followed, in the permit and the file alike.
        assert!(place(Permission::Read, "data/up/../real.txt")
            .unwrap()
            .ends_with("data/real.txt"));

        let write = NATIVES
            .iter()
            .position(|native| native.name == "write_file")
            .unwrap();
        let args = vec![Value::Text("data/new.txt".into()), Value::Text("x".into())];
        assert!(call(write, args, &permits, &mut None).is_err());
        assert!(!base.join("not-there.txt").exists());
        fs::remove_dir_all(base).unwrap();
    }
}
