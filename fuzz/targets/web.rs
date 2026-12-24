//! What a caller controls in a request: the address, the query, the cookie, the body.
#![no_main]

use std::sync::OnceLock;
use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use quill::compiler::Chunk;
use quill::web::{self, Route};

const SERVICE: &str = include_str!("service.quill");

static SERVER: OnceLock<(Chunk, Vec<Route>)> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let (chunk, routes) = SERVER.get_or_init(|| {
        let chunk = quill::compile_source(SERVICE)
            .unwrap_or_else(|problems| panic!("{}", problems[0].render("service.quill", SERVICE)));
        let routes = web::routes(&chunk);
        (chunk, routes)
    });
    let text = String::from_utf8_lossy(data);
    let mut parts = text.splitn(4, '\n');
    let method = parts.next().unwrap_or("");
    let url = parts.next().unwrap_or("");
    let cookie = parts.next().unwrap_or("");
    let body = parts.next().unwrap_or("").to_string();
    let headers = web::headers_record([
        ("Cookie", cookie),
        ("cookie", url),
        ("X-Name", method),
        ("Stripe-Signature", cookie),
        ("X-Hub-Signature-256", cookie),
    ]);
    let mut log = Vec::new();
    let answer = web::answer(
        chunk,
        routes,
        method,
        url,
        body,
        headers,
        &[],
        Duration::from_secs(5),
        &mut log,
    );
    // The service handles every failure, so 500 means Quill let one through.
    assert!(
        answer.status != 500,
        "500 for {method} {url}: {} {}",
        answer.body,
        String::from_utf8_lossy(&log)
    );
});
