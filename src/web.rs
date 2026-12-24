//! `bring web`: serving the program's routes.
//!
//! After the top of the program runs, `quill run` answers web requests with its
//! routes. Each request runs the route whose method and path match, with `request`
//! and each `{name}` of its path. A route that stops with a problem answers 500, and
//! the problem is shown where the server was started; the server keeps running.
//!
//! Many workers answer at once: eight for each core, from 32 to 256, or the setting
//! `QUILL_WORKERS`. When every worker is busy and as many requests are already
//! waiting, the next one is answered 503 at once, so a caller learns the server is
//! full instead of waiting. A body larger than 1 MB is refused with 413. Each
//! request gets one log line. `allow origin` adds CORS headers on every answer.
//!
//! A request reaches a worker only once all of it has arrived, so a slow or silent
//! caller never holds one. A body that takes too long is answered 408. When the
//! server is asked to stop, it finishes the requests it has before it ends.

#[cfg(feature = "host")]
use std::convert::Infallible;
#[cfg(feature = "host")]
use std::future::Future;
use std::io::Write;
#[cfg(feature = "host")]
use std::pin::Pin;
#[cfg(feature = "host")]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(feature = "host")]
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
#[cfg(feature = "host")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "host")]
use std::task::{Context, Poll};
use std::time::Duration;
#[cfg(feature = "host")]
use std::time::Instant;

#[cfg(feature = "host")]
use http_body_util::{BodyExt, Full};
#[cfg(feature = "host")]
use hyper::body::{Body, Bytes, Incoming};
#[cfg(feature = "host")]
use hyper::header::{HeaderName, HeaderValue};
#[cfg(feature = "host")]
use hyper_util::rt::{TokioIo, TokioTimer};
#[cfg(feature = "host")]
use hyper_util::server::graceful::GracefulShutdown;
#[cfg(feature = "host")]
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
#[cfg(feature = "host")]
use tokio::net::TcpStream;
#[cfg(feature = "host")]
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};

use crate::bring::{self, File};
use crate::compiler::Chunk;
use crate::parser::ROUTE;
use crate::value::Value;
use crate::vm;

/// Without `QUILL_WORKERS`, a server starts eight workers for each core, and at
/// least [`FEWEST_WORKERS`] and at most [`MOST_WORKERS`].
#[cfg(feature = "host")]
const FEWEST_WORKERS: usize = 32;
#[cfg(feature = "host")]
const MOST_WORKERS: usize = 256;
/// How long a route may work, in seconds, when `QUILL_ROUTE_SECONDS` isn't set.
#[cfg(feature = "host")]
const ROUTE_SECONDS: u64 = 30;
/// The longest `QUILL_ROUTE_SECONDS` may allow: an hour.
#[cfg(feature = "host")]
const ROUTE_SECONDS_LIMIT: u64 = 3600;
/// The most workers `QUILL_WORKERS` may ask for.
#[cfg(feature = "host")]
const WORKER_LIMIT: usize = 1024;

/// The largest body a request may send, in bytes.
pub const MAX_BODY: usize = 1_048_576;

/// How long the body of a request may take to arrive.
#[cfg(feature = "host")]
const BODY_WAIT: Duration = Duration::from_secs(30);
/// How long a connection may stay open without sending a whole request.
#[cfg(feature = "host")]
const QUIET_WAIT: Duration = Duration::from_secs(75);
/// How long the server waits for the requests it has when it is asked to stop.
#[cfg(feature = "host")]
const STOP_WAIT: Duration = Duration::from_secs(30);
/// How long a caller may go without receiving any more of its answer. All of it may
/// take this long, and a second more for each [`SLOWEST`] bytes.
#[cfg(feature = "host")]
const ANSWER_WAIT: Duration = Duration::from_secs(30);
/// The slowest a caller may receive a long answer, in bytes a second.
#[cfg(feature = "host")]
const SLOWEST: u64 = 8 * 1024;
/// The most of an answer that is sent in one piece. Windows takes a piece of any size
/// at once and keeps it in memory, so a caller that reads nothing wouldn't be noticed.
#[cfg(feature = "host")]
const PART: usize = 64 * 1024;
/// The most connections open at once. More wait until one closes.
#[cfg(feature = "host")]
const MOST_CONNECTIONS: usize = 10_000;
/// The most memory the bodies of all requests may take together, in bytes.
#[cfg(feature = "host")]
const ALL_BODIES: usize = 256 * 1024 * 1024;
/// How much of a body that is too large is thrown away before the answer, so that a
/// caller who sends first and reads after sees why.
#[cfg(feature = "host")]
const THROWN_AWAY: usize = 8 * MAX_BODY;

/// One route: its method, the parts of its path, and the function that answers it.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub method: String,
    pub path: String,
    parts: Vec<Part>,
    function: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Part {
    /// A part that has to match exactly: `bookings`.
    Fixed(String),
    /// `{id}`: any part, given to the route as text.
    Named,
}

/// The answer a route, or the server itself, sends.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
    pub kind: String,
    /// Extra headers the route named, as `"Name: value"`.
    pub headers: Vec<String>,
}

/// The routes a compiled program has, in the order they were written.
pub fn routes(chunk: &Chunk) -> Vec<Route> {
    chunk
        .functions
        .iter()
        .enumerate()
        .filter_map(|(function, compiled)| {
            let (method, path) = compiled.name.strip_prefix(ROUTE)?.split_once(' ')?;
            Some(Route {
                method: method.to_string(),
                path: path.to_string(),
                parts: parts_of(path)
                    .map(|part| {
                        if part.starts_with('{') && part.ends_with('}') {
                            Part::Named
                        } else {
                            Part::Fixed(part.to_string())
                        }
                    })
                    .collect(),
                function,
            })
        })
        .collect()
}

fn parts_of(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|part| !part.is_empty())
}

/// What a request gets: the route to run with the values of its path, or the status
/// to answer when no route fits.
#[derive(Debug, PartialEq)]
pub enum Found<'r> {
    Route(&'r Route, Vec<String>),
    /// A route has this path, but not for this method.
    WrongMethod,
    NotFound,
}

/// The route that answers `method` on `path` (the path without `?query`).
pub fn find<'r>(routes: &'r [Route], method: &str, path: &str) -> Found<'r> {
    let asked: Vec<&str> = parts_of(path).collect();
    let mut path_fits = false;
    for route in routes {
        if route.parts.len() != asked.len() {
            continue;
        }
        let mut values = Vec::new();
        let fits = route
            .parts
            .iter()
            .zip(&asked)
            .all(|(part, asked)| match part {
                Part::Fixed(fixed) => fixed == asked,
                Part::Named => {
                    values.push(decode(asked));
                    true
                }
            });
        if !fits {
            continue;
        }
        if route.method == method {
            return Found::Route(route, values);
        }
        path_fits = true;
    }
    if path_fits {
        Found::WrongMethod
    } else {
        Found::NotFound
    }
}

/// The byte that `%` and two digits, like `%20`, stand for at the start of `bytes`.
pub fn escaped(bytes: &[u8]) -> Option<u8> {
    let [b'%', high, low, ..] = bytes else {
        return None;
    };
    let digit = |byte: u8| char::from(byte).to_digit(16);
    Some((digit(*high)? * 16 + digit(*low)?) as u8)
}

/// `%20` back to a space, and so on, in one part of a path.
fn decode(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(byte) = escaped(&bytes[i..]) {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `%20` back to a space, `+` to a space, and so on, in one part of a query string.
fn decode_query(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        if let Some(byte) = escaped(&bytes[i..]) {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One parameter from `request.query`, URL-decoded, or `missing` when it isn't there.
pub fn query_param(request: &Value, name: &str) -> Result<Value, String> {
    let Value::Record(fields) = request else {
        return Err("query_param needs the request a route gets.\n\
             Write query_param(request, \"page\") inside a route."
            .to_string());
    };
    let Some(Value::Text(query)) = fields
        .iter()
        .find(|(field, _)| field == "query")
        .map(|(_, value)| value)
    else {
        return Err("query_param needs the request a route gets.\n\
             Write query_param(request, \"page\") inside a route."
            .to_string());
    };
    if query.is_empty() || name.is_empty() {
        return Ok(Value::Missing);
    }
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_val) = pair.split_once('=').unwrap_or((pair, ""));
        if decode_query(raw_key) == name {
            return Ok(Value::Found(Box::new(Value::Text(decode_query(raw_val)))));
        }
    }
    Ok(Value::Missing)
}

/// One cookie from `request.headers.cookie`, or `missing` when it isn't there.
pub fn cookie(request: &Value, name: &str) -> Result<Value, String> {
    let Value::Record(fields) = request else {
        return Err("cookie needs the request a route gets.\n\
             Write cookie(request, \"session\") inside a route."
            .to_string());
    };
    let Some(Value::Record(headers)) = fields
        .iter()
        .find(|(field, _)| field == "headers")
        .map(|(_, value)| value)
    else {
        return Err("cookie needs the request a route gets.\n\
             Write cookie(request, \"session\") inside a route."
            .to_string());
    };
    if name.is_empty() {
        return Ok(Value::Missing);
    }
    let Some(Value::Text(header)) = headers
        .iter()
        .find(|(field, _)| field == "cookie")
        .map(|(_, value)| value)
    else {
        return Ok(Value::Missing);
    };
    for pair in header.split(';') {
        let pair = pair.trim();
        let Some((raw_key, raw_val)) = pair.split_once('=') else {
            continue;
        };
        if raw_key.trim() == name {
            let val = raw_val.trim();
            let val = val
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(val);
            return Ok(Value::Found(Box::new(Value::Text(val.to_string()))));
        }
    }
    Ok(Value::Missing)
}

/// A header name as a Quill field: lowercase, with `-` written as `_`.
pub fn header_field(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}

/// The headers of a request, as a record of text fields.
pub fn headers_record<'a>(headers: impl IntoIterator<Item = (&'a str, &'a str)>) -> Value {
    let mut fields = Vec::new();
    for (name, value) in headers {
        let field = header_field(name);
        if let Some((_, held)) = fields.iter_mut().find(|(held, _)| *held == field) {
            if field == "cookie" {
                if let Value::Text(existing) = held {
                    existing.push_str("; ");
                    existing.push_str(value);
                    continue;
                }
            }
            *held = Value::Text(value.to_string());
        } else {
            fields.push((field, Value::Text(value.to_string())));
        }
    }
    Value::Record(fields)
}

/// The `request` a route gets.
pub fn request_record(
    method: &str,
    path: &str,
    query: &str,
    body: String,
    headers: Value,
) -> Value {
    Value::Record(vec![
        ("method".to_string(), Value::Text(method.to_string())),
        ("path".to_string(), Value::Text(path.to_string())),
        ("query".to_string(), Value::Text(query.to_string())),
        ("body".to_string(), Value::Text(body)),
        ("headers".to_string(), headers),
    ])
}

fn plain(status: u16, body: String) -> Answer {
    Answer {
        status,
        body,
        kind: "text/plain; charset=utf-8".to_string(),
        headers: Vec::new(),
    }
}

/// What a route's answer says: status, body, type, and any headers it named.
fn response_parts(value: Option<Value>) -> Option<Answer> {
    let Some(Value::Record(fields)) = value else {
        return None;
    };
    let field = |name: &str| {
        fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value)
    };
    let status = match field("status") {
        Some(Value::Number(number)) => u16::try_from(number.whole()?).ok()?,
        _ => return None,
    };
    let text = |name: &str| match field(name) {
        Some(Value::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let headers = match field("headers") {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Some(Answer {
        status,
        body: text("body")?,
        kind: text("kind")?,
        headers,
    })
}

/// Runs the route that fits a request, and gives back its answer.
/// A problem while it runs is shown on `log` and answered with 500.
#[allow(clippy::too_many_arguments)]
pub fn answer(
    chunk: &Chunk,
    routes: &[Route],
    method: &str,
    url: &str,
    body: String,
    headers: Value,
    files: &[File],
    limit: Duration,
    log: &mut impl Write,
) -> Answer {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let (route, values) = match find(routes, method, path) {
        Found::Route(route, values) => (route, values),
        Found::WrongMethod => {
            return plain(405, format!("{path} doesn't answer {method}."));
        }
        Found::NotFound => return plain(404, format!("There's nothing at {path}.")),
    };
    let mut args = vec![request_record(method, path, query, body, headers)];
    args.extend(values.into_iter().map(Value::Text));
    let mut printed = Vec::new();
    let result = vm::call_function(chunk, route.function, args, &mut printed, Some(limit));
    let _ = log.write_all(&printed);
    match result.map(response_parts) {
        Ok(Some(parts)) => parts,
        Ok(None) => plain(500, "The route didn't give an answer.".to_string()),
        Err(problem) => {
            let _ = write!(log, "{}", bring::render(&[problem], files));
            stopped(method, path)
        }
    }
}

fn stopped(method: &str, path: &str) -> Answer {
    plain(
        500,
        format!("The server stopped while answering {method} {path}."),
    )
}

/// A port nothing is listening on yet, or `None` when Quill couldn't find one.
#[cfg(feature = "host")]
pub fn free_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|addr| addr.port())
}

/// Serves `chunk`'s routes on `port` until the program is stopped.
#[cfg(not(feature = "host"))]
pub fn serve(chunk: &Chunk, port: u16, files: &[File]) -> Result<(), String> {
    let _ = (chunk, port, files);
    Err("The playground runs the program and shows what it says.\n\
         It doesn't serve web routes. Use quill run on your computer."
        .to_string())
}

#[cfg(feature = "host")]
pub fn serve(chunk: &Chunk, port: u16, files: &[File]) -> Result<(), String> {
    let workers = workers()?;
    let limit = route_limit()?;
    let routes = routes(chunk);
    let listener = std::net::TcpListener::bind(("0.0.0.0", port)).map_err(|err| {
        let hint = match free_port() {
            Some(open) if open != port => {
                format!("Another program is using it. Try a free one: PORT={open}.")
            }
            _ => "Another program may be using it. Set PORT to another number, like PORT=8081."
                .to_string(),
        };
        format!("Quill couldn't serve on port {port}: {err}.\n{hint}")
    })?;
    let cant_start = |err: std::io::Error| format!("Quill couldn't start the server: {err}.");
    listener.set_nonblocking(true).map_err(cant_start)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(NETWORK_THREADS)
        .enable_all()
        .build()
        .map_err(cant_start)?;

    // Requests wait in a line that holds as many as there are workers. When it is
    // full, the request is answered 503 without waiting for a worker.
    let (line, waiting) = sync_channel::<Job>(workers);
    let waiting = Mutex::new(waiting);
    let desk = Arc::new(Desk {
        workers,
        origins: chunk.origins.clone(),
        line,
        log: Mutex::new(std::io::stdout()),
        warned: AtomicBool::new(false),
        answering: AtomicUsize::new(0),
        room: Arc::new(Semaphore::new(ALL_BODIES)),
    });
    let log = Arc::clone(&desk);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                // The lock is let go as soon as a request arrives, before it is answered.
                let next = waiting.lock().ok().and_then(|line| line.recv().ok());
                match next {
                    Some(job) => work(chunk, &routes, files, limit, &log.log, job),
                    None => break,
                }
            });
        }
        let first_line = format!(
            "Serving {} {} on http://localhost:{port} with {workers} workers. Press Ctrl+C to stop.",
            routes.len(),
            if routes.len() == 1 { "route" } else { "routes" }
        );
        let stopped = runtime.block_on(accept(listener, desk, first_line));
        crate::database::close();
        // A worker may still be busy with a request nobody waits for any more, so the
        // program ends here instead of waiting for each of them.
        match stopped {
            Ok(goodbye) => {
                println!("{goodbye}");
                let _ = std::io::stdout().flush();
                std::process::exit(0)
            }
            Err(err) => {
                eprintln!("{}", cant_start(err));
                std::process::exit(1)
            }
        }
    })
}

/// The threads that read requests and send answers. They never run a route.
#[cfg(feature = "host")]
const NETWORK_THREADS: usize = 2;

/// What every connection shares.
#[cfg(feature = "host")]
struct Desk {
    workers: usize,
    origins: Vec<String>,
    line: SyncSender<Job>,
    log: Mutex<std::io::Stdout>,
    /// Whether the log already said how to start more workers.
    warned: AtomicBool,
    /// How many requests have arrived and aren't answered yet.
    answering: AtomicUsize,
    /// The memory left for the bodies of requests, one permit for each byte.
    room: Arc<Semaphore>,
}

/// A whole request, waiting for a worker.
#[cfg(feature = "host")]
struct Job {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: String,
    started: Instant,
    reply: oneshot::Sender<Answer>,
    /// Gives the body's memory back when the request is answered.
    _room: Option<OwnedSemaphorePermit>,
}

/// Counts a request as unanswered until it is dropped, also when the caller hangs up.
#[cfg(feature = "host")]
struct Answering<'d>(&'d AtomicUsize);

#[cfg(feature = "host")]
impl<'d> Answering<'d> {
    fn new(count: &'d AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Answering(count)
    }
}

#[cfg(feature = "host")]
impl Drop for Answering<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Runs the route for one request on a worker, and hands the answer back.
#[cfg(feature = "host")]
fn work(
    chunk: &Chunk,
    routes: &[Route],
    files: &[File],
    limit: Duration,
    log: &Mutex<impl Write>,
    job: Job,
) {
    let headers = headers_record(
        job.headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    let mut notes = Vec::new();
    // A mistake inside Quill itself costs this one request, not the worker.
    let answered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        answer(
            chunk,
            routes,
            &job.method,
            &job.url,
            job.body,
            headers,
            files,
            limit,
            &mut notes,
        )
    }))
    .unwrap_or_else(|_| stopped(&job.method, path_of(&job.url)));
    write_log(
        log,
        &notes,
        &job.method,
        path_of(&job.url),
        answered.status,
        job.started,
    );
    let _ = job.reply.send(answered);
}

#[cfg(feature = "host")]
fn path_of(url: &str) -> &str {
    url.split_once('?').map_or(url, |(path, _)| path)
}

/// Takes connections until the program is asked to stop, then waits for the requests
/// that are being answered. Gives back what to say at the end.
#[cfg(feature = "host")]
async fn accept(
    listener: std::net::TcpListener,
    desk: Arc<Desk>,
    first_line: String,
) -> std::io::Result<String> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let mut stop = Stop::new()?;
    println!("{first_line}");
    let _ = std::io::stdout().flush();

    let connections = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    let graceful = GracefulShutdown::new();
    let mut server = hyper::server::conn::http1::Builder::new();
    server
        .timer(TokioTimer::new())
        .header_read_timeout(QUIET_WAIT)
        .title_case_headers(true);
    loop {
        let next = async {
            let place = Arc::clone(&connections).acquire_owned().await;
            (place, listener.accept().await)
        };
        let (place, stream) = tokio::select! {
            (place, accepted) = next => match accepted {
                Ok((stream, _)) => (place, stream),
                // The caller left already, or the computer is out of connections. Either
                // way the server goes on, after a moment for others to close.
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            _ = stop.asked() => break,
        };
        let _ = stream.set_nodelay(true);
        let desk = Arc::clone(&desk);
        let service = hyper::service::service_fn(move |request| {
            let desk = Arc::clone(&desk);
            async move { Ok::<_, Infallible>(receive(&desk, request).await) }
        });
        let connection = graceful.watch(
            server.serve_connection(TokioIo::new(Patient::new(stream, ANSWER_WAIT)), service),
        );
        tokio::spawn(async move {
            let _place = place;
            let _ = connection.await;
        });
    }
    drop(listener);

    let left = desk.answering.load(Ordering::SeqCst);
    if left > 0 {
        println!(
            "Stopping. Finishing {left} {} first. Press Ctrl+C again to stop now.",
            if left == 1 { "request" } else { "requests" }
        );
    }
    // A connection that is open but asks nothing doesn't keep the server from stopping.
    let answered = async {
        while desk.answering.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    tokio::select! {
        _ = graceful.shutdown() => {}
        _ = answered => {}
        _ = tokio::time::sleep(STOP_WAIT) => {}
        _ = stop.asked() => {}
    }
    Ok(match desk.answering.load(Ordering::SeqCst) {
        0 => "Stopped.".to_string(),
        1 => "Stopped before 1 request was answered.".to_string(),
        left => format!("Stopped before {left} requests were answered."),
    })
}

/// A connection that is closed when its caller takes too long to receive an answer.
/// Otherwise a caller that asks and never reads would keep it, and the answer, forever.
#[cfg(feature = "host")]
struct Patient {
    stream: TcpStream,
    wait: Duration,
    /// When the answer being sent first had to wait for the caller.
    since: Option<tokio::time::Instant>,
    /// How much of it was sent after that.
    sent: u64,
    /// When some of it was last sent.
    moved: tokio::time::Instant,
    alarm: Pin<Box<tokio::time::Sleep>>,
}

#[cfg(feature = "host")]
impl Patient {
    fn new(stream: TcpStream, wait: Duration) -> Self {
        Patient {
            stream,
            wait,
            since: None,
            sent: 0,
            moved: tokio::time::Instant::now(),
            alarm: Box::pin(tokio::time::sleep(wait)),
        }
    }

    /// Passes on what the connection said to a write, unless the caller is too slow.
    fn watch(
        &mut self,
        context: &mut Context<'_>,
        wrote: Poll<std::io::Result<usize>>,
    ) -> Poll<std::io::Result<usize>> {
        match wrote {
            Poll::Ready(Ok(count)) => {
                self.sent += count as u64;
                self.moved = tokio::time::Instant::now();
                wrote
            }
            Poll::Ready(Err(_)) => wrote,
            Poll::Pending => {
                let now = tokio::time::Instant::now();
                let since = *self.since.get_or_insert_with(|| {
                    self.sent = 0;
                    self.moved = now;
                    now
                });
                let allowed = self.wait + Duration::from_secs(self.sent / SLOWEST);
                // What the two computers hold on the way counts as sent, so a caller that
                // reads nothing is noticed by the answer standing still.
                let end = (since + allowed).min(self.moved + self.wait);
                self.alarm.as_mut().reset(end);
                match self.alarm.as_mut().poll(context) {
                    Poll::Ready(()) => Poll::Ready(Err(std::io::ErrorKind::TimedOut.into())),
                    Poll::Pending => Poll::Pending,
                }
            }
        }
    }
}

#[cfg(feature = "host")]
impl AsyncRead for Patient {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, into)
    }
}

#[cfg(feature = "host")]
impl AsyncWrite for Patient {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let part = &bytes[..bytes.len().min(PART)];
        let wrote = Pin::new(&mut self.stream).poll_write(context, part);
        self.watch(context, wrote)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        parts: &[std::io::IoSlice<'_>],
    ) -> Poll<std::io::Result<usize>> {
        if parts.iter().map(|part| part.len()).sum::<usize>() > PART {
            let first = parts.iter().find(|part| !part.is_empty());
            return self.poll_write(context, first.map_or(&[], |part| part));
        }
        let wrote = Pin::new(&mut self.stream).poll_write_vectored(context, parts);
        self.watch(context, wrote)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    /// Called once everything so far is sent, so the next answer starts afresh.
    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.since = None;
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

/// The ways a computer asks a program to stop: Ctrl+C, and the signal that systemd,
/// Docker and hosting services send.
#[cfg(feature = "host")]
struct Stop {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
}

#[cfg(feature = "host")]
impl Stop {
    #[cfg(unix)]
    fn new() -> std::io::Result<Stop> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Stop {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    #[cfg(unix)]
    async fn asked(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.terminate.recv() => {}
        }
    }

    #[cfg(not(unix))]
    fn new() -> std::io::Result<Stop> {
        Ok(Stop {})
    }

    #[cfg(not(unix))]
    async fn asked(&mut self) {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Reads one request, has a worker answer it, and makes the reply.
#[cfg(feature = "host")]
async fn receive(desk: &Desk, request: hyper::Request<Incoming>) -> hyper::Response<Full<Bytes>> {
    let started = Instant::now();
    let _answering = Answering::new(&desk.answering);
    let method = request.method().as_str().to_uppercase();
    let url = request
        .uri()
        .path_and_query()
        .map_or("/", |url| url.as_str())
        .to_string();
    let headers = headers_of(request.headers());
    let cors = cors_origin(&desk.origins, origin_of(&headers));
    // An answer that didn't need a worker, with its line in the log.
    let at_once = |answered: Answer, note: &str, preflight: bool| {
        write_log(
            &desk.log,
            note.as_bytes(),
            &method,
            path_of(&url),
            answered.status,
            started,
        );
        reply(answered, cors.as_deref(), &headers, preflight)
    };

    if method == "OPTIONS" && !desk.origins.is_empty() {
        return at_once(plain(204, String::new()), "", true);
    }
    let read = tokio::time::timeout(BODY_WAIT, read_body(request, &desk.room)).await;
    let (body, room) = match read.unwrap_or(Err(BodyError::Slow)) {
        Ok(read) => read,
        Err(BodyError::NoRoom) => {
            let text = "The server is reading too much at once.\nTry again in a moment.";
            let mut answered = plain(503, text.to_string());
            answered.headers.push("Retry-After: 1".to_string());
            answered.headers.push("Connection: close".to_string());
            return at_once(answered, "", false);
        }
        Err(problem) => {
            let mut answered = match problem {
                BodyError::TooLarge => plain(
                    413,
                    "The request is larger than 1 MB, so it wasn't read.\n\
                     Send less at a time."
                        .to_string(),
                ),
                BodyError::Slow => plain(
                    408,
                    format!(
                        "The request didn't arrive within {} seconds, so Quill stopped waiting for it.\n\
                         Send it again.",
                        BODY_WAIT.as_secs()
                    ),
                ),
                _ => plain(400, "Quill couldn't read the request body.".to_string()),
            };
            // What is left of the body can't be told from the next request.
            answered.headers.push("Connection: close".to_string());
            return at_once(answered, "", false);
        }
    };

    let (answer_to, answered) = oneshot::channel();
    let job = Job {
        method: method.clone(),
        url: url.clone(),
        headers: headers.clone(),
        body,
        started,
        reply: answer_to,
        _room: room,
    };
    match desk.line.try_send(job) {
        Ok(()) => {
            let answered = answered.await;
            let answered = answered.unwrap_or_else(|_| stopped(&method, path_of(&url)));
            reply(answered, cors.as_deref(), &headers, false)
        }
        Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
            let note = if desk.warned.swap(true, Ordering::Relaxed) {
                String::new()
            } else {
                format!(
                    "Every worker was busy, so a request was answered 503.\n\
                     To answer more at once, start the server with more workers, like QUILL_WORKERS={}.\n",
                    (desk.workers * 2).min(WORKER_LIMIT)
                )
            };
            at_once(busy(desk.workers), &note, false)
        }
    }
}

/// How long a route may work: the setting `QUILL_ROUTE_SECONDS`, or 30 seconds.
#[cfg(feature = "host")]
pub fn route_limit() -> Result<Duration, String> {
    route_limit_from(std::env::var("QUILL_ROUTE_SECONDS").ok().as_deref())
}

#[cfg(feature = "host")]
fn route_limit_from(setting: Option<&str>) -> Result<Duration, String> {
    let Some(text) = setting else {
        return Ok(Duration::from_secs(ROUTE_SECONDS));
    };
    match text.trim().parse::<u64>() {
        Ok(seconds) if (1..=ROUTE_SECONDS_LIMIT).contains(&seconds) => {
            Ok(Duration::from_secs(seconds))
        }
        _ => Err(format!(
            "QUILL_ROUTE_SECONDS is {text:?}, which isn't a number of seconds Quill can use.\n\
             Use a whole number from 1 to {ROUTE_SECONDS_LIMIT}, like QUILL_ROUTE_SECONDS=60."
        )),
    }
}

/// How many workers to start: the setting `QUILL_WORKERS`, or eight for each core.
#[cfg(feature = "host")]
pub fn workers() -> Result<usize, String> {
    let cores = std::thread::available_parallelism()
        .map(|cores| cores.get())
        .unwrap_or(4);
    workers_from(std::env::var("QUILL_WORKERS").ok().as_deref(), cores)
}

#[cfg(feature = "host")]
fn workers_from(setting: Option<&str>, cores: usize) -> Result<usize, String> {
    let Some(text) = setting else {
        return Ok(cores.saturating_mul(8).clamp(FEWEST_WORKERS, MOST_WORKERS));
    };
    match text.trim().parse::<usize>() {
        Ok(count) if (1..=WORKER_LIMIT).contains(&count) => Ok(count),
        _ => Err(format!(
            "QUILL_WORKERS is {text:?}, which isn't a number of workers Quill can start.\n\
             Use a whole number from 1 to {WORKER_LIMIT}, like QUILL_WORKERS=200."
        )),
    }
}

/// The answer when every worker is busy and the line is full.
#[cfg(feature = "host")]
fn busy(workers: usize) -> Answer {
    let mut answered = plain(
        503,
        format!(
            "The server is busy: all {workers} workers are answering, and {workers} more requests are waiting.\n\
             Try again in a moment."
        ),
    );
    answered.headers.push("Retry-After: 1".to_string());
    answered
}

#[cfg(feature = "host")]
fn headers_of(headers: &hyper::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

#[cfg(feature = "host")]
fn origin_of(headers: &[(String, String)]) -> Option<&str> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("origin"))
        .map(|(_, value)| value.as_str())
}

#[cfg(feature = "host")]
enum BodyError {
    TooLarge,
    /// It didn't arrive in time.
    Slow,
    /// The bodies of other requests already take all the memory they may.
    NoRoom,
    Io,
}

/// The body of a request, and the memory it holds from `room`.
#[cfg(feature = "host")]
async fn read_body(
    request: hyper::Request<Incoming>,
    room: &Arc<Semaphore>,
) -> Result<(String, Option<OwnedSemaphorePermit>), BodyError> {
    let too_large = request.body().size_hint().lower() > MAX_BODY as u64;
    // A caller that asks first, with `Expect: 100-continue`, hasn't sent anything yet.
    if too_large && request.headers().contains_key("expect") {
        return Err(BodyError::TooLarge);
    }
    let mut body = request.into_body();
    let mut bytes = Vec::new();
    let mut held: Option<OwnedSemaphorePermit> = None;
    let mut seen = 0;
    while let Some(frame) = body.frame().await {
        let Ok(data) = frame.map_err(|_| BodyError::Io)?.into_data() else {
            continue;
        };
        seen += data.len();
        if seen > THROWN_AWAY {
            return Err(BodyError::TooLarge);
        }
        if too_large || seen > MAX_BODY {
            bytes = Vec::new();
            held = None;
            continue;
        }
        let more = Arc::clone(room)
            .try_acquire_many_owned(data.len() as u32)
            .map_err(|_| BodyError::NoRoom)?;
        match &mut held {
            Some(held) => held.merge(more),
            None => held = Some(more),
        }
        bytes.extend_from_slice(&data);
    }
    if too_large || seen > MAX_BODY {
        return Err(BodyError::TooLarge);
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), held))
}

/// Which `Access-Control-Allow-Origin` value to send, if any.
pub fn cors_origin(allowed: &[String], origin: Option<&str>) -> Option<String> {
    let origin = origin?;
    if allowed.iter().any(|item| item == "*") {
        return Some("*".to_string());
    }
    allowed.iter().find(|item| item.as_str() == origin).cloned()
}

/// Headers that say how an answer is sent. The server writes them itself.
#[cfg(feature = "host")]
const SENT_BY_THE_SERVER: [&str; 5] = [
    "content-length",
    "keep-alive",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

#[cfg(feature = "host")]
fn reply(
    answer: Answer,
    cors: Option<&str>,
    request_headers: &[(String, String)],
    preflight: bool,
) -> hyper::Response<Full<Bytes>> {
    let mut response = hyper::Response::new(Full::new(Bytes::from(answer.body)));
    if let Ok(status) = hyper::StatusCode::from_u16(answer.status) {
        *response.status_mut() = status;
    }
    let headers = response.headers_mut();
    let mut add = |name: &str, value: &str| {
        let name = HeaderName::from_bytes(name.trim().as_bytes());
        let value = HeaderValue::from_bytes(value.trim().as_bytes());
        let (Ok(name), Ok(value)) = (name, value) else {
            return;
        };
        if SENT_BY_THE_SERVER.contains(&name.as_str()) {
            return;
        }
        // An answer has one type, and can have many of the others, like `Set-Cookie`.
        if name == "content-type" {
            headers.insert(name, value);
        } else {
            headers.append(name, value);
        }
    };
    add("Content-Type", &answer.kind);
    for header in &answer.headers {
        if let Some((name, value)) = header.split_once(':') {
            add(name, value);
        }
    }
    if let Some(origin) = cors {
        add("Access-Control-Allow-Origin", origin);
        if preflight {
            add(
                "Access-Control-Allow-Methods",
                "GET, POST, PUT, PATCH, DELETE, OPTIONS",
            );
            let asked = request_headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("access-control-request-headers"))
                .map(|(_, value)| value.as_str())
                .unwrap_or("authorization, content-type");
            add("Access-Control-Allow-Headers", asked);
            add("Access-Control-Max-Age", "86400");
        }
    }
    response
}

#[cfg(feature = "host")]
fn write_log(
    log: &Mutex<impl Write>,
    notes: &[u8],
    method: &str,
    path: &str,
    status: u16,
    started: Instant,
) {
    let ms = started.elapsed().as_millis();
    let line = format!("{method} {path} {status} {ms}ms\n");
    if let Ok(mut out) = log.lock() {
        let _ = out.write_all(notes);
        let _ = out.write_all(line.as_bytes());
        let _ = out.flush();
    }
}

/// The port to serve on: the setting PORT, or 8080.
pub fn port() -> Result<u16, String> {
    match std::env::var("PORT") {
        Err(_) => Ok(8080),
        Ok(text) => text.trim().parse().map_err(|_| {
            format!("PORT is {text:?}, which isn't a port number.\nA port is a whole number, like 8080.")
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "host")]
    #[test]
    fn a_server_starts_eight_workers_for_each_core_from_32_to_256() {
        assert_eq!(workers_from(None, 1), Ok(32));
        assert_eq!(workers_from(None, 15), Ok(120));
        assert_eq!(workers_from(None, 64), Ok(256));
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_route_may_work_30_seconds_unless_quill_route_seconds_says() {
        assert_eq!(route_limit_from(None), Ok(Duration::from_secs(30)));
        assert_eq!(route_limit_from(Some("90")), Ok(Duration::from_secs(90)));
        assert_eq!(
            route_limit_from(Some("3600")),
            Ok(Duration::from_secs(3600))
        );
        for wrong in ["0", "3601", "soon", "1.5", ""] {
            let problem = route_limit_from(Some(wrong)).unwrap_err();
            assert!(problem.contains("isn't a number of seconds"), "{problem}");
            assert!(problem.contains("from 1 to 3600"), "{problem}");
        }
    }

    #[cfg(feature = "host")]
    #[test]
    fn quill_workers_sets_how_many() {
        assert_eq!(workers_from(Some("200"), 4), Ok(200));
        assert_eq!(workers_from(Some(" 1 "), 4), Ok(1));
        assert_eq!(workers_from(Some("1024"), 4), Ok(1024));
    }

    #[cfg(feature = "host")]
    #[test]
    fn quill_workers_that_isnt_a_count_is_refused() {
        for wrong in ["0", "1025", "many", "-3", "2.5", ""] {
            let problem = workers_from(Some(wrong), 4).unwrap_err();
            assert!(problem.contains("isn't a number of workers"), "{problem}");
            assert!(problem.contains("from 1 to 1024"), "{problem}");
        }
    }

    fn compiled(source: &str) -> Chunk {
        crate::compile_source(source).unwrap()
    }

    const DESK: &str = "bring web\ntype Booking\n  venue: text\n  guests: number where 1..500\n\
        route GET \"/hello/{name}\"\n  respond 200, \"Hello, {name}!\"\n\
        route POST \"/bookings\"\n  booking = request.body as Booking\n    on Invalid -> respond 400, \"That isn't a booking.\"\n  respond 201, booking\n\
        route GET \"/zero\"\n  n = 0\n  respond 200, 10 / n\n\
        route GET \"/token\"\n  respond 200, request.headers.authorization\n\
        route GET \"/secret\"\n  respond 200, \"ok\", list \"X-Token: secret\"\n";

    #[test]
    fn a_request_finds_its_route() {
        let chunk = compiled(DESK);
        let routes = routes(&chunk);
        assert_eq!(routes.len(), 5);
        assert!(
            matches!(find(&routes, "GET", "/hello/Amina"), Found::Route(_, values) if values == ["Amina"])
        );
        assert!(
            matches!(find(&routes, "GET", "/hello/Amina%20N/"), Found::Route(_, values) if values == ["Amina N"])
        );
        assert_eq!(find(&routes, "DELETE", "/bookings"), Found::WrongMethod);
        assert_eq!(find(&routes, "GET", "/nothing"), Found::NotFound);
    }

    #[test]
    fn routes_answer_with_status_body_and_kind() {
        let chunk = compiled(DESK);
        let routes = routes(&chunk);
        let mut log = Vec::new();
        let empty = headers_record([]);
        let mut ask = |method: &str, url: &str, body: &str| {
            answer(
                &chunk,
                &routes,
                method,
                url,
                body.to_string(),
                empty.clone(),
                &[],
                Duration::from_secs(30),
                &mut log,
            )
        };
        assert_eq!(ask("GET", "/hello/Omar?x=1", "").body, "Hello, Omar!");
        let made = ask("POST", "/bookings", r#"{"venue": "Hall", "guests": 120}"#);
        assert_eq!(made.status, 201);
        assert_eq!(made.body, r#"{"venue":"Hall","guests":120}"#);
        assert_eq!(made.kind, "application/json");
        assert_eq!(
            ask("POST", "/bookings", r#"{"venue": "Hall", "guests": 900}"#).status,
            400
        );
        assert_eq!(ask("GET", "/nothing", "").status, 404);
        assert_eq!(ask("PUT", "/hello/x", "").status, 405);
        assert_eq!(ask("GET", "/zero", "").status, 500);
        assert!(String::from_utf8_lossy(&log).contains("This divides by zero"));
    }

    #[test]
    fn a_route_reads_and_sends_headers() {
        let chunk = compiled(DESK);
        let routes = routes(&chunk);
        let mut log = Vec::new();
        let headers = headers_record([("Authorization", "Bearer secret")]);
        let got = answer(
            &chunk,
            &routes,
            "GET",
            "/token",
            String::new(),
            headers,
            &[],
            Duration::from_secs(30),
            &mut log,
        );
        assert_eq!(got.body, "Bearer secret");
        let sent = answer(
            &chunk,
            &routes,
            "GET",
            "/secret",
            String::new(),
            headers_record([]),
            &[],
            Duration::from_secs(30),
            &mut log,
        );
        assert_eq!(sent.headers, vec!["X-Token: secret".to_string()]);
    }

    #[test]
    fn header_names_become_quill_fields() {
        assert_eq!(header_field("Authorization"), "authorization");
        assert_eq!(header_field("Content-Type"), "content_type");
    }

    #[test]
    fn cors_picks_a_matching_origin() {
        assert_eq!(
            cors_origin(&["https://kopsala.app".into()], Some("https://kopsala.app")),
            Some("https://kopsala.app".into())
        );
        assert_eq!(
            cors_origin(&["https://kopsala.app".into()], Some("https://evil.test")),
            None
        );
        assert_eq!(
            cors_origin(&["*".into()], Some("https://anywhere.test")),
            Some("*".into())
        );
        assert_eq!(cors_origin(&["https://kopsala.app".into()], None), None);
    }

    #[test]
    #[cfg(feature = "host")]
    fn a_busy_port_names_a_free_one() {
        // Hold the same kind of address the server binds, so the port is really taken.
        let held = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let busy = held.local_addr().unwrap().port();
        let chunk = compiled("bring web\nroute GET \"/hi\"\n  respond 200, \"hi\"\n");
        let problem = serve(&chunk, busy, &[]).unwrap_err();
        assert!(
            problem.contains(&format!("couldn't serve on port {busy}")),
            "{problem}"
        );
        let suggested = problem
            .split("PORT=")
            .nth(1)
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|digits| digits.parse::<u16>().ok());
        let open = suggested.unwrap_or_else(|| panic!("no free PORT in: {problem}"));
        assert_ne!(open, busy);
        assert!(
            std::net::TcpListener::bind(("127.0.0.1", open)).is_ok(),
            "suggested PORT={open} isn't free"
        );
    }

    #[test]
    #[cfg(feature = "host")]
    fn free_port_finds_one_that_binds() {
        let open = free_port().expect("a free port");
        assert!(std::net::TcpListener::bind(("127.0.0.1", open)).is_ok());
    }

    #[test]
    fn query_param_reads_and_decodes_values() {
        let req = request_record(
            "GET",
            "/search",
            "q=hello+world&page=2&tag=a%26b&empty=&flag",
            String::new(),
            headers_record([]),
        );
        assert_eq!(
            query_param(&req, "q").unwrap(),
            Value::Found(Box::new(Value::Text("hello world".into())))
        );
        assert_eq!(
            query_param(&req, "page").unwrap(),
            Value::Found(Box::new(Value::Text("2".into())))
        );
        assert_eq!(
            query_param(&req, "tag").unwrap(),
            Value::Found(Box::new(Value::Text("a&b".into())))
        );
        assert_eq!(
            query_param(&req, "empty").unwrap(),
            Value::Found(Box::new(Value::Text(String::new())))
        );
        assert_eq!(
            query_param(&req, "flag").unwrap(),
            Value::Found(Box::new(Value::Text(String::new())))
        );
        assert_eq!(query_param(&req, "missing").unwrap(), Value::Missing);
    }

    #[test]
    fn cookie_reads_values_and_handles_multiple_headers() {
        let headers = headers_record([
            ("Cookie", "theme=dark; session=\"abc=123\""),
            ("Cookie", "lang=en"),
        ]);
        let req = request_record("GET", "/me", "", String::new(), headers);
        assert_eq!(
            cookie(&req, "theme").unwrap(),
            Value::Found(Box::new(Value::Text("dark".into())))
        );
        assert_eq!(
            cookie(&req, "session").unwrap(),
            Value::Found(Box::new(Value::Text("abc=123".into())))
        );
        assert_eq!(
            cookie(&req, "lang").unwrap(),
            Value::Found(Box::new(Value::Text("en".into())))
        );
        assert_eq!(cookie(&req, "absent").unwrap(), Value::Missing);
    }

    #[test]
    fn a_route_can_read_query_params_and_cookies() {
        let source = "\
bring web
route GET \"/items\"
  when query_param(request, \"page\")
    found page ->
      when cookie(request, \"session\")
        found key -> respond 200, \"{page}:{key}\"
        missing -> respond 200, \"{page}:guest\"
    missing -> respond 200, \"default\"
";
        let chunk = compiled(source);
        let routes = routes(&chunk);
        let mut log = Vec::new();
        let sent = answer(
            &chunk,
            &routes,
            "GET",
            "/items?page=3",
            String::new(),
            headers_record([("Cookie", "session=tok9")]),
            &[],
            Duration::from_secs(5),
            &mut log,
        );
        assert_eq!(sent.status, 200);
        assert_eq!(sent.body, "3:tok9");

        let sent = answer(
            &chunk,
            &routes,
            "GET",
            "/items",
            String::new(),
            headers_record([]),
            &[],
            Duration::from_secs(5),
            &mut log,
        );
        assert_eq!(sent.status, 200);
        assert_eq!(sent.body, "default");
    }

    #[test]
    fn a_broken_escape_in_an_address_stays_as_it_is() {
        assert_eq!(decode("a%20b"), "a b");
        assert_eq!(decode_query("a+b%C3%A9"), "a bé");
        for broken in ["%", "%a", "%zz", "%aé", "%é", "%+5"] {
            assert_eq!(decode(broken), broken);
        }
        assert_eq!(decode_query("%aé"), "%aé");
    }

    /// Serves one answer of `size` bytes, waiting at most `wait` for its caller, who does
    /// what `caller` says. Gives back whether all of it was sent, and how long that took.
    #[cfg(feature = "host")]
    fn sends_all(size: usize, wait: Duration, caller: fn(std::net::TcpStream)) -> (bool, Duration) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let calling = std::thread::spawn(move || {
                let mut stream = std::net::TcpStream::connect(address).unwrap();
                let asked = b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
                stream.write_all(asked).unwrap();
                caller(stream);
            });
            let (stream, _) = listener.accept().await.unwrap();
            let started = Instant::now();
            let service = hyper::service::service_fn(move |_| async move {
                let body = Full::new(Bytes::from(vec![b'x'; size]));
                Ok::<_, Infallible>(hyper::Response::new(body))
            });
            let sent = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(Patient::new(stream, wait)), service);
            let sent = tokio::time::timeout(Duration::from_secs(20), sent).await;
            let sent = sent.expect("the connection was never closed").is_ok();
            let took = started.elapsed();
            calling.join().unwrap();
            (sent, took)
        })
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_caller_that_never_reads_its_answer_is_let_go() {
        // It stays connected for much longer than the wait, so only the server can end this.
        let never_reads = |stream| {
            std::thread::sleep(Duration::from_secs(4));
            drop(stream);
        };
        let (sent, took) = sends_all(30_000_000, Duration::from_millis(200), never_reads);
        assert!(!sent);
        assert!(took < Duration::from_secs(3), "let go after {took:?}");
    }

    #[cfg(feature = "host")]
    #[test]
    fn a_slow_caller_that_keeps_reading_gets_the_whole_answer() {
        // Reading takes about a second, five times the wait, but never stops.
        let reads_slowly = |mut stream: std::net::TcpStream| {
            use std::io::Read;
            let mut part = vec![0; 300_000];
            while stream.read(&mut part).unwrap() > 0 {
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let (sent, _) = sends_all(30_000_000, Duration::from_millis(200), reads_slowly);
        assert!(sent);
    }
}
