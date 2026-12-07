//! `bring passwords`: keeping passwords safe.
//!
//! `hash_password(password)` gives back text to store in place of the password:
//! Argon2id, with a new random salt each time, written as one line like
//! `$argon2id$v=19$m=19456,t=2,p=1$...`. The line holds its own settings, so
//! `check_password(password, stored)` can check it later, even after the settings
//! change. Argon2id is slow on purpose, so someone who steals the stored lines
//! can't try billions of guesses. `hash` (SHA-256) is fast, and isn't for passwords.

use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use rand::RngCore;

/// The text to store in place of `password`.
pub fn hash(password: &str) -> Result<String, String> {
    let mut salt = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let salt = SaltString::encode_b64(&salt).map_err(|_| internal("make a salt"))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hashed| hashed.to_string())
        .map_err(|_| internal("hash a password"))
}

/// Whether `password` is the one `stored` was made from. `stored` has to be text
/// `hash_password` made; anything else stops the program, so a mix-up in the data
/// is found at once instead of turning every login away.
pub fn check(password: &str, stored: &str) -> Result<bool, String> {
    let parsed = PasswordHash::new(stored).map_err(|_| not_stored())?;
    if !parsed.algorithm.as_str().starts_with("argon2") {
        return Err(not_stored());
    }
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

/// The stored text is not repeated in the message: it belongs to a user.
fn not_stored() -> String {
    "check_password's second value isn't a stored password.\n\
     Give it the text hash_password made, like check_password(typed, user.password)."
        .to_string()
}

fn internal(what: &str) -> String {
    format!(
        "Quill made an internal mistake: it couldn't {what}.\n\
         This is a bug in Quill, not in your code. Please report it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_checks_against_its_own_hash() {
        let stored = hash("correct horse").unwrap();
        assert!(
            stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{stored}"
        );
        assert_eq!(check("correct horse", &stored), Ok(true));
        assert_eq!(check("Correct horse", &stored), Ok(false));
        assert_eq!(check("", &stored), Ok(false));
    }

    #[test]
    fn the_same_password_hashes_differently_each_time() {
        let first = hash("secret").unwrap();
        let second = hash("secret").unwrap();
        assert_ne!(first, second);
        assert_eq!(check("secret", &first), Ok(true));
        assert_eq!(check("secret", &second), Ok(true));
    }

    #[test]
    fn the_hash_does_not_hold_the_password() {
        let stored = hash("amina-2026").unwrap();
        assert!(!stored.contains("amina-2026"));
    }

    #[test]
    fn text_that_isnt_a_stored_password_is_refused_without_repeating_it() {
        let sha = "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b";
        for wrong in ["", "secret", sha, "$2b$12$abcdefghijklmnopqrstuv"] {
            let problem = check("secret", wrong).unwrap_err();
            assert!(problem.contains("isn't a stored password"), "{problem}");
            if !wrong.is_empty() {
                assert!(!problem.contains(wrong), "{problem}");
            }
        }
    }
}
