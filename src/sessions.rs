//! `bring sessions`: tokens that keep someone signed in.
//!
//! `issue_token()` gives opaque text to send once. Store `hash token` (SHA-256),
//! never the token itself. `bearer of request` reads `Authorization: Bearer …`
//! as a maybe, so a missing header is `missing` instead of a crash.

use rand::RngCore;

use crate::value::Value;

/// How many random bytes go into a token. 32 bytes is 64 hex letters.
const TOKEN_BYTES: usize = 32;

/// Opaque text for a new sign-in. Each call is different.
pub fn issue_token() -> String {
    let mut bytes = [0u8; TOKEN_BYTES];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The token after `Bearer ` on the request's Authorization header, or `missing`.
///
/// `request` is the record a route gets. A header that isn't Bearer, or a request
/// without Authorization, is `missing`.
pub fn bearer_of(request: &Value) -> Result<Value, String> {
    let Value::Record(fields) = request else {
        return Err(
            "bearer of needs the request a route gets.\n\
             Write bearer of request inside a route."
                .to_string(),
        );
    };
    let headers = fields
        .iter()
        .find(|(name, _)| name == "headers")
        .map(|(_, value)| value);
    let Some(Value::Record(headers)) = headers else {
        return Ok(Value::Missing);
    };
    let Some((_, Value::Text(authorization))) = headers
        .iter()
        .find(|(name, _)| name == "authorization")
    else {
        return Ok(Value::Missing);
    };
    let Some(token) = authorization.strip_prefix("Bearer ") else {
        return Ok(Value::Missing);
    };
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Ok(Value::Missing);
    }
    Ok(Value::Found(Box::new(Value::Text(token.to_string()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{headers_record, request_record};

    #[test]
    fn issue_token_is_long_hex_and_changes() {
        let first = issue_token();
        let second = issue_token();
        assert_eq!(first.len(), TOKEN_BYTES * 2);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn bearer_reads_the_token_after_bearer() {
        let request = request_record(
            "GET",
            "/me",
            "",
            String::new(),
            headers_record([("Authorization", "Bearer desk-key")]),
        );
        assert_eq!(
            bearer_of(&request).unwrap(),
            Value::Found(Box::new(Value::Text("desk-key".into())))
        );
    }

    #[test]
    fn bearer_is_missing_without_authorization() {
        let request = request_record(
            "GET",
            "/me",
            "",
            String::new(),
            headers_record([]),
        );
        assert_eq!(bearer_of(&request).unwrap(), Value::Missing);
    }

    #[test]
    fn bearer_is_missing_for_a_non_bearer_header() {
        let request = request_record(
            "GET",
            "/me",
            "",
            String::new(),
            headers_record([("Authorization", "Basic abc")]),
        );
        assert_eq!(bearer_of(&request).unwrap(), Value::Missing);
    }

    #[test]
    fn bearer_is_missing_for_an_empty_token() {
        let request = request_record(
            "GET",
            "/me",
            "",
            String::new(),
            headers_record([("Authorization", "Bearer ")]),
        );
        assert_eq!(bearer_of(&request).unwrap(), Value::Missing);
    }

    #[test]
    fn bearer_needs_a_request_record() {
        let problem = bearer_of(&Value::Text("no".into())).unwrap_err();
        assert!(problem.contains("bearer of needs the request"), "{problem}");
    }
}
