//! `quill lsp` speaks the Language Server Protocol on standard input and output.
//!
//! Cursor, VS Code, Vim, Neovim, Emacs, Helix, Zed, and Sublime can all use it.
//! Quill checks the file the same way `quill check` does, and sends each problem
//! back so the editor can underline it. When the editor asks to tidy a file, on save
//! for example, Quill answers with the layout `quill format` gives. The program is not
//! run.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::ExitCode;

use serde_json::{json, Value};

use quill::compile_file;
use quill::diagnostic::Diagnostic;
use quill::layout;

const MAX_MESSAGE: usize = 2_000_000;

/// The text of each open file, by its URI. It can be newer than the file on disk.
type Open = HashMap<String, String>;

/// Serve one editor session until the editor closes the input or sends `exit`.
pub fn serve() -> ExitCode {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    serve_with(&mut input, &mut output);
    ExitCode::SUCCESS
}

fn serve_with(input: &mut impl BufRead, output: &mut impl Write) {
    let mut open = Open::new();
    while let Some(body) = read_message(input) {
        let Ok(message) = serde_json::from_slice::<Value>(&body) else {
            continue;
        };
        if dispatch(&message, &mut open, output) {
            break;
        }
    }
}

/// Handle one message. Returns true when the editor asked Quill to exit.
fn dispatch(message: &Value, open: &mut Open, output: &mut impl Write) -> bool {
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    match method {
        "initialize" => {
            reply(
                output,
                message.get("id").cloned(),
                json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "documentFormattingProvider": true
                    }
                }),
            );
        }
        "shutdown" => {
            reply(output, message.get("id").cloned(), Value::Null);
        }
        "exit" => return true,
        "textDocument/didOpen" => {
            let document = &message["params"]["textDocument"];
            let uri = document["uri"].as_str().unwrap_or("");
            let text = document["text"].as_str().unwrap_or("");
            open.insert(uri.to_string(), text.to_string());
            write_diagnostics(output, uri, text);
        }
        "textDocument/didChange" => {
            let uri = message["params"]["textDocument"]["uri"]
                .as_str()
                .unwrap_or("");
            let text = message["params"]["contentChanges"]
                .as_array()
                .and_then(|changes| changes.last())
                .and_then(|change| change.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            open.insert(uri.to_string(), text.to_string());
            write_diagnostics(output, uri, text);
        }
        "textDocument/formatting" => {
            let uri = message["params"]["textDocument"]["uri"]
                .as_str()
                .unwrap_or("");
            let edits = open.get(uri).map_or(Value::Null, |text| tidy(text));
            reply(output, message.get("id").cloned(), edits);
        }
        "textDocument/didClose" => {
            let uri = message["params"]["textDocument"]["uri"]
                .as_str()
                .unwrap_or("");
            open.remove(uri);
            if !uri.is_empty() {
                send(
                    output,
                    json!({
                        "jsonrpc": "2.0",
                        "method": "textDocument/publishDiagnostics",
                        "params": { "uri": uri, "diagnostics": [] }
                    }),
                );
            }
        }
        _ if message.get("id").is_some() => {
            send(
                output,
                json!({
                    "jsonrpc": "2.0",
                    "id": message.get("id"),
                    "error": { "code": -32601, "message": "Quill doesn't handle that request." }
                }),
            );
        }
        _ => {}
    }
    false
}

/// The edits that give a file Quill's layout: none when it has it already, and null
/// when Quill can't read the file. The underline shows that problem already.
fn tidy(source: &str) -> Value {
    match layout::format(source) {
        Ok(tidied) if tidied == source => json!([]),
        Ok(tidied) => json!([{
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": end_of(source)
            },
            "newText": tidied
        }]),
        Err(_) => Value::Null,
    }
}

/// The position after the last character. A line ends at `\n`, `\r\n` or a lone `\r`.
fn end_of(source: &str) -> Value {
    let mut line = 0;
    let mut character = 0;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' || (c == '\r' && chars.peek() != Some(&'\n')) {
            line += 1;
            character = 0;
        } else {
            character += c.len_utf16();
        }
    }
    json!({ "line": line, "character": character })
}

fn write_diagnostics(output: &mut impl Write, uri: &str, source: &str) {
    if uri.is_empty() {
        return;
    }
    send(
        output,
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": diagnostics_for(uri, source)
            }
        }),
    );
}

fn diagnostics_for(uri: &str, source: &str) -> Vec<Value> {
    // The document's own path, so `bring billing` finds billing.quill next to it.
    let path = path_of(uri);
    let (result, files) = compile_file(&path, source);
    let problems = match result {
        Ok(_) => Vec::new(),
        Err(problems) => problems,
    };
    problems
        .iter()
        .map(|problem| {
            if problem.file == 0 {
                return diagnostic_json(source, problem);
            }
            // A problem in a brought file is shown on this file's first bring line.
            let brought = files
                .get(problem.file)
                .map_or("", |file| file.path.as_str());
            let line = source
                .lines()
                .position(|line| line.trim_start().starts_with("bring"))
                .map_or(1, |index| index + 1);
            let moved = Diagnostic {
                file: 0,
                line,
                column: 1,
                length: 5,
                message: format!("In {brought}, line {}: {}", problem.line, problem.message),
                suggestion: problem.suggestion.clone(),
            };
            diagnostic_json(source, &moved)
        })
        .collect()
}

/// The file path in a `file://` URI, with `%20` and similar escapes undone.
fn path_of(uri: &str) -> String {
    let Some(path) = uri.strip_prefix("file://") else {
        return "example.quill".to_string();
    };
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(byte) = quill::web::escaped(&bytes[i..]) {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&out).into_owned();
    // On Windows, file:///C:/x arrives as /C:/x.
    if cfg!(windows) {
        decoded.trim_start_matches('/').to_string()
    } else {
        decoded
    }
}

fn diagnostic_json(source: &str, problem: &Diagnostic) -> Value {
    let mut message = problem.message.clone();
    if let Some(suggestion) = &problem.suggestion {
        message.push_str("\n\nDid you mean:  ");
        message.push_str(suggestion);
    }
    let start_chars = problem.column.saturating_sub(1);
    let end_chars = start_chars.saturating_add(problem.length.max(1));
    json!({
        "range": {
            "start": position(source, problem.line, start_chars),
            "end": position(source, problem.line, end_chars)
        },
        "severity": 1,
        "source": "quill",
        "message": message
    })
}

/// LSP positions are 0-based, and the column counts UTF-16 code units.
fn position(source: &str, line: usize, char_index: usize) -> Value {
    let line_text = source.lines().nth(line.saturating_sub(1)).unwrap_or("");
    let character: usize = line_text
        .chars()
        .take(char_index)
        .map(char::len_utf16)
        .sum();
    json!({
        "line": line.saturating_sub(1),
        "character": character
    })
}

fn reply(output: &mut impl Write, id: Option<Value>, result: Value) {
    let Some(id) = id else {
        return;
    };
    send(
        output,
        json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    );
}

fn send(output: &mut impl Write, message: Value) {
    let Ok(body) = serde_json::to_vec(&message) else {
        return;
    };
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    if output.write_all(header.as_bytes()).is_ok() && output.write_all(&body).is_ok() {
        let _ = output.flush();
    }
}

fn read_message(input: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some(rest) = line.strip_prefix("Content-Length:") {
            length = rest.trim().parse::<usize>().ok();
        }
    }
    let length = length.filter(|length| *length <= MAX_MESSAGE)?;
    let mut body = vec![0; length];
    input.read_exact(&mut body).ok()?;
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn a_percent_sign_in_a_folder_name_is_kept() {
        // On Windows a path starts at its drive, so the first / goes.
        let root = if cfg!(windows) { "" } else { "/" };
        let place = |path: &str| format!("{root}{path}");
        assert_eq!(path_of("file:///a%20b/x.quill"), place("a b/x.quill"));
        // The two bytes after % end in the middle of a letter. This stopped the server.
        assert_eq!(path_of("file:///50%aé/x.quill"), place("50%aé/x.quill"));
        assert_eq!(path_of("file:///50%"), place("50%"));
    }

    fn frame(value: Value) -> Vec<u8> {
        let body = serde_json::to_vec(&value).unwrap();
        let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        bytes.extend(body);
        bytes
    }

    fn messages_from(bytes: &[u8]) -> Vec<Value> {
        let mut input = Cursor::new(bytes);
        let mut messages = Vec::new();
        while let Some(body) = read_message(&mut input) {
            messages.push(serde_json::from_slice(&body).unwrap());
        }
        messages
    }

    #[test]
    fn an_unknown_name_is_underlined() {
        let mut input = frame(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }));
        input.extend(frame(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "file:///shop.quill", "text": "say missing" } }
        })));
        let mut output = Vec::new();
        serve_with(&mut Cursor::new(input), &mut output);
        let messages = messages_from(&output);

        assert!(messages.iter().any(|message| {
            message["id"] == 1 && message["result"]["capabilities"]["textDocumentSync"] == 1
        }));
        let published = messages
            .iter()
            .find(|message| message["method"] == "textDocument/publishDiagnostics")
            .expect("an underline");
        assert_eq!(published["params"]["uri"], "file:///shop.quill");
        let diagnostic = &published["params"]["diagnostics"][0];
        assert_eq!(diagnostic["range"]["start"]["line"], 0);
        assert!(diagnostic["message"].as_str().unwrap().contains("missing"));
    }

    /// What the server answers when the editor sends `before` and then asks to tidy
    /// shop.quill.
    fn answer_to_formatting(before: &[Value]) -> Value {
        let mut input = Vec::new();
        for message in before {
            input.extend(frame(message.clone()));
        }
        input.extend(frame(json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "textDocument/formatting",
            "params": {
                "textDocument": { "uri": "file:///shop.quill" },
                "options": { "tabSize": 2, "insertSpaces": true }
            }
        })));
        let mut output = Vec::new();
        serve_with(&mut Cursor::new(input), &mut output);
        let answer = messages_from(&output)
            .into_iter()
            .find(|message| message["id"] == 7)
            .expect("an answer");
        assert!(answer.get("error").is_none(), "{answer}");
        answer["result"].clone()
    }

    fn opened(text: &str) -> Value {
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "file:///shop.quill", "text": text } }
        })
    }

    fn changed(text: &str) -> Value {
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": "file:///shop.quill" },
                "contentChanges": [{ "text": text }]
            }
        })
    }

    #[test]
    fn the_editor_is_told_that_quill_can_tidy_a_file() {
        let mut output = Vec::new();
        let input = frame(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }));
        serve_with(&mut Cursor::new(input), &mut output);
        let answer = &messages_from(&output)[0];
        assert_eq!(
            answer["result"]["capabilities"]["documentFormattingProvider"],
            true
        );
    }

    #[test]
    fn tidying_uses_the_newest_text_and_replaces_all_of_it() {
        let edits = answer_to_formatting(&[opened("say 1\n"), changed("price=3\nsay   \"🪶\"")]);
        assert_eq!(
            edits,
            json!([{
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 1, "character": 10 }
                },
                "newText": "price = 3\nsay \"🪶\"\n"
            }])
        );
    }

    #[test]
    fn a_tidy_file_gets_no_edits() {
        assert_eq!(answer_to_formatting(&[opened("say 1\n")]), json!([]));
    }

    #[test]
    fn a_file_quill_cannot_read_or_does_not_know_is_left_alone() {
        assert_eq!(
            answer_to_formatting(&[opened("price=3\nsay \"never ends\n")]),
            Value::Null
        );
        assert_eq!(answer_to_formatting(&[]), Value::Null);
        let closed = json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didClose",
            "params": { "textDocument": { "uri": "file:///shop.quill" } }
        });
        assert_eq!(
            answer_to_formatting(&[opened("price=3\n"), closed]),
            Value::Null
        );
    }

    #[test]
    fn the_end_of_a_file_counts_every_kind_of_line_ending() {
        assert_eq!(end_of(""), json!({ "line": 0, "character": 0 }));
        assert_eq!(end_of("a\r\nbc"), json!({ "line": 1, "character": 2 }));
        assert_eq!(end_of("a\rb\n"), json!({ "line": 2, "character": 0 }));
    }

    #[test]
    fn a_correct_program_clears_underlines() {
        assert!(diagnostics_for("file:///tmp/hello.quill", "say \"Hello\"\n").is_empty());
    }

    #[test]
    fn a_character_outside_the_basic_plane_counts_as_two_utf16_units() {
        let start = position("🪶x", 1, 1);
        assert_eq!(start["line"], 0);
        assert_eq!(start["character"], 2);
    }
}
