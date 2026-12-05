//! `bring math`: square roots and angles, for things like the distance between two
//! points on a map.
//!
//! Quill's numbers are exact, but a square root or a sine usually has no end to its
//! digits. These functions work it out in floating point and give back the answer
//! rounded to 15 digits after the point, so `sqrt(2)` is `1.414213562373095` and
//! `cos(radians(90))` is `0`, not `0.0000000000000000612`. Angles are in radians;
//! `radians(180)` turns degrees into radians.

use crate::decimal::Decimal;

/// Digits kept after the point.
const PLACES: usize = 15;

/// Runs the math function `name` on `n` (and `x`, for `atan2`). An `Err` stops the program.
pub fn run(name: &str, n: Decimal, x: Option<Decimal>) -> Result<Decimal, String> {
    let value = float(n);
    let answer = match name {
        "sqrt" => {
            if value < 0.0 {
                return Err(format!(
                    "sqrt can't take the square root of {n}, because it is below zero.\n\
                     Only zero and numbers above it have a square root."
                ));
            }
            value.sqrt()
        }
        "sin" => value.sin(),
        "cos" => value.cos(),
        "tan" => value.tan(),
        "asin" | "acos" => {
            if !(-1.0..=1.0).contains(&value) {
                return Err(format!(
                    "{name} needs a number from -1 through 1, but got {n}.\n\
                     A sine or cosine is never outside that range."
                ));
            }
            if name == "asin" {
                value.asin()
            } else {
                value.acos()
            }
        }
        "atan2" => value.atan2(x.map_or(0.0, float)),
        "radians" => value.to_radians(),
        other => {
            return Err(format!(
                "Quill made an internal mistake: it has no math function {other}.\n\
                 This is a bug in Quill, not in your code. Please report it."
            ))
        }
    };
    exact(answer).ok_or_else(|| {
        format!(
            "{name}({n}) is too large for a Quill number.\n\
             Numbers can have up to 38 digits in total, before and after the point."
        )
    })
}

fn float(n: Decimal) -> f64 {
    n.to_string().parse().unwrap_or(0.0)
}

/// A float as a Quill number with 15 digits after the point, without trailing zeros.
fn exact(value: f64) -> Option<Decimal> {
    if !value.is_finite() {
        return None;
    }
    let written = format!("{value:.PLACES$}");
    let written = written.trim_end_matches('0').trim_end_matches('.');
    let (negative, digits) = match written.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, written),
    };
    let number = Decimal::parse(digits)?;
    if negative && digits.chars().any(|c| c.is_ascii_digit() && c != '0') {
        number.checked_neg().ok()
    } else {
        Some(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_on(name: &str, n: &str) -> String {
        let n = match n.strip_prefix('-') {
            Some(digits) => Decimal::parse(digits).unwrap().checked_neg().unwrap(),
            None => Decimal::parse(n).unwrap(),
        };
        run(name, n, None)
            .map(|value| value.to_string())
            .unwrap_or_else(|problem| problem)
    }

    #[test]
    fn answers_are_rounded_to_fifteen_places() {
        assert_eq!(run_on("sqrt", "16"), "4");
        assert_eq!(run_on("sqrt", "2"), "1.414213562373095");
        assert_eq!(run_on("sin", "0"), "0");
        assert_eq!(run_on("radians", "180"), "3.141592653589793");
        assert_eq!(run_on("cos", "1.570796326794897"), "0");
        assert_eq!(run_on("sin", "-1.570796326794897"), "-1");
        assert!(run_on("sqrt", "-4").starts_with("sqrt can't take the square root of -4"));
        assert!(run_on("asin", "2").starts_with("asin needs a number from -1 through 1"));
        let angle = run(
            "atan2",
            Decimal::parse("1").unwrap(),
            Some(Decimal::parse("1").unwrap()),
        )
        .unwrap();
        assert_eq!(angle.to_string(), "0.785398163397448");
    }
}
