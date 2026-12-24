//! `signed_by(request, "stripe", secret)`: whether a request really comes from a service.
//!
//! A service like Stripe signs each message it sends with a secret that only it and the
//! program know. The program names the service, and Quill never guesses it from the
//! headers: whoever sends a request chooses its headers, and could pick weaker rules.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::value::Value;

/// The services whose signatures Quill checks.
pub const SERVICES: [&str; 2] = ["stripe", "github"];

/// How old a message may be, in seconds, when its service signs the time: 5 minutes, as
/// in Stripe's own libraries. Someone who copied a message can't send it again later.
const OLDEST: i64 = 5 * 60;

/// What to say about a service Quill doesn't know.
pub fn unknown(service: &str) -> String {
    format!(
        "signed_by doesn't know the service \"{service}\".\n\
         It checks messages from {}, like signed_by(request, \"stripe\", secret).",
        SERVICES.map(|name| format!("\"{name}\"")).join(" and ")
    )
}

/// Whether `service` signed this request with `secret`. A signature that is missing,
/// wrong or too old is `false`. `now` is in seconds since 1970.
pub fn signed_by(request: &Value, service: &str, secret: &str, now: i64) -> Result<bool, String> {
    let (Some(body), Some(Value::Record(headers))) =
        (text(request, "body"), field(request, "headers"))
    else {
        return Err("signed_by needs the request a route gets.\n\
             Write signed_by(request, \"stripe\", secret) inside a route."
            .to_string());
    };
    if !SERVICES.contains(&service) {
        return Err(unknown(service));
    }
    if secret.trim().is_empty() {
        return Err(
            "signed_by was given an empty secret, and anyone can sign with that.\n\
             Check that the setting with the secret has a value where the program runs."
                .to_string(),
        );
    }
    let header = |name: &str| {
        headers.iter().find_map(|(held, value)| match value {
            Value::Text(value) if held == name => Some(value.as_str()),
            _ => None,
        })
    };
    Ok(match service {
        "stripe" => {
            header("stripe_signature").is_some_and(|signature| stripe(signature, body, secret, now))
        }
        _ => header("x_hub_signature_256")
            .and_then(|signature| signature.strip_prefix("sha256="))
            .is_some_and(|signature| matches(secret, &[body], signature)),
    })
}

fn field<'v>(record: &'v Value, name: &str) -> Option<&'v Value> {
    let Value::Record(fields) = record else {
        return None;
    };
    fields
        .iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value)
}

fn text<'v>(record: &'v Value, name: &str) -> Option<&'v str> {
    match field(record, name) {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

/// `t=1796378400,v1=5257a8...`. While a secret is being changed there is a `v1` for the
/// old one and for the new one. Anything that isn't `v1` is no proof, and is passed over.
fn stripe(signature: &str, body: &str, secret: &str, now: i64) -> bool {
    let parts = || {
        signature
            .split(',')
            .filter_map(|part| part.trim().split_once('='))
    };
    let Some((_, time)) = parts().find(|(name, _)| *name == "t") else {
        return false;
    };
    let recent = time
        .parse::<i64>()
        .is_ok_and(|sent| now.saturating_sub(sent) <= OLDEST);
    recent
        && parts().any(|(name, given)| name == "v1" && matches(secret, &[time, ".", body], given))
}

/// Whether `given`, in hex, is the HMAC-SHA256 of the pieces together. The comparison
/// takes the same time wherever the two differ, so its time gives nothing away.
fn matches(secret: &str, pieces: &[&str], given: &str) -> bool {
    let Some(given) = from_hex(given) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    for piece in pieces {
        mac.update(piece.as_bytes());
    }
    mac.verify_slice(&given).is_ok()
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let (pairs, rest) = hex.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| Some((digit(*high)? * 16 + digit(*low)?) as u8))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{headers_record, request_record};

    const NOW: i64 = 1_796_378_400;
    const BODY: &str = "{\"id\":\"evt_1\",\"paid\":true}";
    // Worked out with Python's hmac module, not with this code.
    const RIGHT: &str = "0ea53517d825a3927d1f6d91b9a4983f393784fdacc06fe780da2e35dd7293e9";
    const OLD_SECRET: &str = "4e0dd7ed0118e1248936a24f8a8401a87b546df1b0aa05d6bbc80c6f4cec83ff";

    fn request(header: &str, value: &str, body: &str) -> Value {
        let headers = headers_record([(header, value)]);
        request_record("POST", "/paid", "", body.to_string(), headers)
    }

    fn from_stripe(signature: &str, body: &str, now: i64) -> bool {
        let request = request("Stripe-Signature", signature, body);
        signed_by(&request, "stripe", "whsec_test", now).unwrap()
    }

    #[test]
    fn a_message_stripe_signed_is_accepted() {
        assert!(from_stripe(&format!("t={NOW},v1={RIGHT}"), BODY, NOW));
        assert!(from_stripe(
            &format!("t={NOW}, v1={RIGHT},v0=00"),
            BODY,
            NOW
        ));
        // While the secret is changed there is one for each.
        let both = format!("t={NOW},v1={OLD_SECRET},v1={RIGHT}");
        assert!(from_stripe(&both, BODY, NOW));
    }

    #[test]
    fn a_message_that_was_changed_or_made_up_is_refused() {
        let right = format!("t={NOW},v1={RIGHT}");
        assert!(!from_stripe(
            &right,
            "{\"id\":\"evt_1\",\"paid\":false}",
            NOW
        ));
        assert!(!from_stripe(
            &format!("{right} "),
            &format!("{BODY}\n"),
            NOW
        ));
        // The time is signed too.
        assert!(!from_stripe(
            &format!("t={},v1={RIGHT}", NOW + 1),
            BODY,
            NOW
        ));
        for made_up in [
            String::new(),
            "t=".to_string(),
            format!("v1={RIGHT}"),
            format!("t={NOW}"),
            format!("t={NOW},v1="),
            format!("t={NOW},v1={}", &RIGHT[..62]),
            format!("t={NOW},v1={}", &RIGHT[..63]),
            format!("t={NOW},v1=é{RIGHT}"),
            format!("t={NOW},v0={RIGHT}"),
            format!("t={NOW},v1={OLD_SECRET}"),
            format!("t=99999999999999999999,v1={RIGHT}"),
            format!("t={},v1={RIGHT}", i64::MIN),
        ] {
            assert!(!from_stripe(&made_up, BODY, NOW), "{made_up}");
        }
    }

    #[test]
    fn a_message_older_than_five_minutes_is_refused() {
        let right = format!("t={NOW},v1={RIGHT}");
        assert!(from_stripe(&right, BODY, NOW + 300));
        assert!(!from_stripe(&right, BODY, NOW + 301));
        // The other computer's clock may be a little ahead.
        assert!(from_stripe(&right, BODY, NOW - 20));
    }

    #[test]
    fn a_message_github_signed_is_accepted() {
        // The example in GitHub's own documentation.
        let secret = "It's a Secret to Everybody";
        let signature = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        let sent = request("X-Hub-Signature-256", signature, "Hello, World!");
        assert_eq!(signed_by(&sent, "github", secret, NOW), Ok(true));
        assert_eq!(signed_by(&sent, "github", "another", NOW), Ok(false));
        let changed = request("X-Hub-Signature-256", signature, "Hello, World?");
        assert_eq!(signed_by(&changed, "github", secret, NOW), Ok(false));
    }

    #[test]
    fn the_sender_cannot_choose_the_rules() {
        // A copied Stripe message, dressed up as GitHub's, which has no time limit.
        let copied = request(
            "X-Hub-Signature-256",
            &format!("sha256={RIGHT}"),
            &format!("{NOW}.{BODY}"),
        );
        assert_eq!(signed_by(&copied, "stripe", "whsec_test", NOW), Ok(false));
    }

    #[test]
    fn an_empty_secret_and_an_unknown_service_stop_the_program() {
        let sent = request("Stripe-Signature", "t=1,v1=00", BODY);
        let empty = signed_by(&sent, "stripe", " ", NOW).unwrap_err();
        assert!(empty.contains("empty secret"), "{empty}");
        let other = signed_by(&sent, "Stripe", "x", NOW).unwrap_err();
        assert!(
            other.contains("doesn't know the service \"Stripe\""),
            "{other}"
        );
        let nothing = signed_by(&Value::Missing, "stripe", "x", NOW).unwrap_err();
        assert!(nothing.contains("needs the request"), "{nothing}");
    }
}
