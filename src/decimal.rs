//! Exact decimal numbers.
//!
//! Quill numbers are decimals, not binary floating point, so `0.1 + 0.2` is
//! exactly `0.3`. A number is stored as a whole number of "units" plus how many
//! digits sit after the decimal point: `12.50` is 1250 with scale 2.
//!
//! Adding, subtracting and multiplying are always exact. Dividing keeps up to
//! `DIVISION_DIGITS` digits after the point, rounding the last one half to even.

use std::cmp::Ordering;
use std::fmt;

/// How many digits after the decimal point a division keeps.
pub const DIVISION_DIGITS: u32 = 20;

#[derive(Debug, Clone, Copy)]
pub struct Decimal {
    units: i128,
    scale: u32,
}

/// Why an arithmetic step couldn't produce a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MathError {
    /// The result has more digits than a Quill number can hold.
    TooLarge,
    DivideByZero,
}

impl Decimal {
    pub const ZERO: Decimal = Decimal { units: 0, scale: 0 };

    /// Reads a number written like `42` or `0.10`. `None` if it has too many digits.
    pub fn parse(written: &str) -> Option<Decimal> {
        let (whole, fraction) = written.split_once('.').unwrap_or((written, ""));
        if whole.is_empty() || !(whole.chars().chain(fraction.chars())).all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let digits = format!("{whole}{fraction}");
        let units = digits.parse::<i128>().ok()?;
        Some(Decimal {
            units,
            scale: u32::try_from(fraction.len()).ok()?,
        })
    }

    pub fn from_int(value: i128) -> Decimal {
        Decimal {
            units: value,
            scale: 0,
        }
    }

    pub fn is_zero(&self) -> bool {
        self.units == 0
    }

    /// This number as a whole number, when nothing sits after the point.
    /// `1.0` is `1`. `1.5` is `None`.
    pub fn whole(self) -> Option<i128> {
        let value = self.trimmed();
        if value.scale == 0 {
            Some(value.units)
        } else {
            None
        }
    }

    pub fn checked_add(self, other: Decimal) -> Result<Decimal, MathError> {
        summed(self, other, i128::checked_add)
    }

    pub fn checked_sub(self, other: Decimal) -> Result<Decimal, MathError> {
        summed(self, other, i128::checked_sub)
    }

    /// Exact when the answer fits in 38 digits. When it doesn't, but has more than
    /// `DIVISION_DIGITS` digits after the point, those are rounded half to even, as
    /// dividing does: `sin(x) * sin(x) * cos(y)` keeps 20 places instead of stopping.
    pub fn checked_mul(self, other: Decimal) -> Result<Decimal, MathError> {
        let (a, b) = (self.trimmed(), other.trimmed());
        let scale = a.scale + b.scale;
        let Some(units) = a.units.checked_mul(b.units) else {
            return wide_product(a.units, b.units, scale);
        };
        // Keep the precision people wrote: 0.10 * 3 is 0.30, not 0.3.
        let wanted = self.scale.max(other.scale);
        Decimal { units, scale }.with_scale_at_least(wanted)
    }

    pub fn checked_div(self, other: Decimal) -> Result<Decimal, MathError> {
        if other.is_zero() {
            return Err(MathError::DivideByZero);
        }
        let (a, b) = (self.trimmed(), other.trimmed());
        // a / b = (a.units / b.units) * 10^(b.scale - a.scale)
        // Use as many result digits as fit, up to DIVISION_DIGITS.
        for digits in (0..=DIVISION_DIGITS).rev() {
            let Some(units) = divide_to(a, b, digits) else {
                continue;
            };
            let result = Decimal {
                units,
                scale: digits,
            }
            .trimmed();
            return result.with_scale_at_least(self.scale.max(other.scale).min(digits));
        }
        Err(MathError::TooLarge)
    }

    /// What is left over after dividing, with the sign of `self` (like `7 % 3` is 1).
    pub fn checked_rem(self, other: Decimal) -> Result<Decimal, MathError> {
        if other.is_zero() {
            return Err(MathError::DivideByZero);
        }
        let (a, b, scale) = align(self, other)?;
        Ok(Decimal {
            units: a.checked_rem(b).ok_or(MathError::TooLarge)?,
            scale,
        })
    }

    pub fn checked_neg(self) -> Result<Decimal, MathError> {
        let units = self.units.checked_neg().ok_or(MathError::TooLarge)?;
        Ok(Decimal {
            units,
            scale: self.scale,
        })
    }

    /// This number with exactly `places` digits after the point, rounded by `rule`.
    /// `round 10.125 to 2 places` is 10.12 to nearest (half to even), 10.13 up, 10.12 down.
    pub fn round_to(self, places: u32, rule: Rounding) -> Result<Decimal, MathError> {
        if self.scale <= places {
            let units = pow10(places - self.scale)
                .and_then(|p| self.units.checked_mul(p))
                .ok_or(MathError::TooLarge)?;
            return Ok(Decimal {
                units,
                scale: places,
            });
        }
        let divisor = pow10(self.scale - places).ok_or(MathError::TooLarge)?;
        let units = match rule {
            Rounding::Nearest => divide_rounding(self.units, divisor),
            Rounding::Up => {
                self.units.div_euclid(divisor) + i128::from(self.units.rem_euclid(divisor) != 0)
            }
            Rounding::Down => self.units.div_euclid(divisor),
            // The divisor is a power of ten, so half of it is exact: 10.125 + 0.005 = 10.13.
            Rounding::HalfUp => self
                .units
                .checked_add(divisor / 2)
                .ok_or(MathError::TooLarge)?
                .div_euclid(divisor),
        };
        Ok(Decimal {
            units,
            scale: places,
        })
    }

    /// This number as a whole count of `10^-places`, such as cents for `places` 2.
    /// `None` when it has a part smaller than that: 10.005 has no whole count of cents.
    pub fn count_of(self, places: u32) -> Option<i128> {
        let value = self.trimmed();
        if value.scale > places {
            return None;
        }
        pow10(places - value.scale).and_then(|p| value.units.checked_mul(p))
    }

    /// `units` counted in `10^-places`: `from_count(1050, 2)` is 10.50.
    pub fn from_count(units: i128, places: u32) -> Decimal {
        Decimal {
            units,
            scale: places,
        }
    }

    /// An amount of money as it is shown: whole (`150`), or with every digit of its
    /// smallest unit (`7.50`, not `7.5`). Digits beyond that stay, so nothing is hidden.
    pub fn as_money(self, places: u32) -> String {
        let value = self.trimmed();
        if value.scale == 0 {
            return value.to_string();
        }
        value
            .with_scale_at_least(places)
            .unwrap_or(value)
            .to_string()
    }

    /// The same number without trailing zeros after the point: 1.500 becomes 1.5.
    fn trimmed(self) -> Decimal {
        let mut result = self;
        while result.scale > 0 && result.units % 10 == 0 {
            result.units /= 10;
            result.scale -= 1;
        }
        result
    }

    /// Adds trailing zeros until there are at least `scale` digits after the point.
    /// If that doesn't fit, the number is kept as it is (it is still exact).
    fn with_scale_at_least(self, scale: u32) -> Result<Decimal, MathError> {
        if self.scale >= scale {
            return Ok(self);
        }
        match pow10(scale - self.scale).and_then(|p| self.units.checked_mul(p)) {
            Some(units) => Ok(Decimal { units, scale }),
            None => Ok(self),
        }
    }
}

/// How `round` treats the digits it removes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rounding {
    /// To the nearest value. Exactly half goes to the even digit, as banks do.
    Nearest,
    /// To the next larger value.
    Up,
    /// To the next smaller value.
    Down,
    /// To the nearest value. Exactly half goes to the larger value, like JavaScript's
    /// `Math.round`: 2.5 becomes 3, and -2.5 becomes -2.
    HalfUp,
}

/// How many digits a currency's smallest unit has. Most have cents (2). Some, like the
/// Central African franc (XAF) and the yen (JPY), have none. A few have 3.
pub fn minor_digits(currency: &str) -> u32 {
    match currency {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX"
        | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Decimal) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Decimal {}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Decimal) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Decimal) -> Ordering {
        let (a, b) = (self.trimmed(), other.trimmed());
        match align(a, b) {
            Ok((a, b, _)) => a.cmp(&b),
            // Only possible for numbers near the size limit: compare signs, then sizes.
            Err(_) => {
                let sign = a.units.signum();
                let sizes = compare_sizes(a, b);
                sign.cmp(&b.units.signum())
                    .then(if sign < 0 { sizes.reverse() } else { sizes })
            }
        }
    }
}

/// Which of two numbers is larger without its sign, whatever number of digits they have.
fn compare_sizes(a: Decimal, b: Decimal) -> Ordering {
    // The digits after the point order like words: "5" comes after "49".
    let parts = |d: Decimal| {
        let digits = d.units.unsigned_abs().to_string();
        let padded = format!("{digits:0>width$}", width = d.scale as usize + 1);
        let (whole, fraction) = padded.split_at(padded.len() - d.scale as usize);
        (
            whole.parse::<u128>().unwrap_or(u128::MAX),
            fraction.trim_end_matches('0').to_string(),
        )
    };
    parts(a).cmp(&parts(b))
}

/// Shows the number with the digits it has: 0.30, 42, -1.5.
impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let digits = self.units.unsigned_abs().to_string();
        let sign = if self.units < 0 { "-" } else { "" };
        let scale = self.scale as usize;
        if scale == 0 {
            return write!(f, "{sign}{digits}");
        }
        let padded = format!("{digits:0>width$}", width = scale + 1);
        let (whole, fraction) = padded.split_at(padded.len() - scale);
        write!(f, "{sign}{whole}.{fraction}")
    }
}

/// The sum or the difference. It is worked out again without zeros at the end when they
/// are what makes it too large.
fn summed(
    a: Decimal,
    b: Decimal,
    step: fn(i128, i128) -> Option<i128>,
) -> Result<Decimal, MathError> {
    let once = |a, b| {
        let (a, b, scale) = align(a, b).ok()?;
        step(a, b).map(|units| Decimal { units, scale })
    };
    once(a, b)
        .or_else(|| once(a.trimmed(), b.trimmed()))
        .ok_or(MathError::TooLarge)
}

/// Both numbers as units with the same scale. Zeros at the end are dropped only when
/// there is no room for them.
fn align(a: Decimal, b: Decimal) -> Result<(i128, i128, u32), MathError> {
    let widened = |a: Decimal, b: Decimal| {
        let scale = a.scale.max(b.scale);
        let widen = |d: Decimal| pow10(scale - d.scale).and_then(|p| d.units.checked_mul(p));
        Some((widen(a)?, widen(b)?, scale))
    };
    widened(a, b)
        .or_else(|| widened(a.trimmed(), b.trimmed()))
        .ok_or(MathError::TooLarge)
}

/// `a / b` as a count of `10^-digits`, rounded half to even. `None` when it doesn't fit.
fn divide_to(a: Decimal, b: Decimal, digits: u32) -> Option<i128> {
    let numerator = pow10(b.scale + digits).and_then(|p| a.units.checked_mul(p));
    let denominator = pow10(a.scale).and_then(|p| b.units.checked_mul(p));
    if let (Some(numerator), Some(denominator)) = (numerator, denominator) {
        return Some(divide_rounding(numerator, denominator));
    }
    // Long numbers don't fit side by side, so divide one digit at a time, as on paper.
    let (top, bottom) = (a.units.unsigned_abs(), b.units.unsigned_abs());
    let (mut units, mut rest) = (top / bottom, top % bottom);
    let shift = i64::from(b.scale) + i64::from(digits) - i64::from(a.scale);
    for _ in 0..shift {
        // `rest * 10` may not fit, so add it ten times and count what goes over.
        let (mut digit, mut sum) = (0, 0);
        for _ in 0..10 {
            sum += rest;
            if sum >= bottom {
                sum -= bottom;
                digit += 1;
            }
        }
        units = units.checked_mul(10)?.checked_add(digit)?;
        rest = sum;
    }
    let up = if shift >= 0 {
        match (rest * 2).cmp(&bottom) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => units % 2 == 1,
        }
    } else {
        let (mut last, mut sticky) = (0, rest != 0);
        for _ in shift..0 {
            sticky |= last != 0;
            last = units % 10;
            units /= 10;
        }
        last > 5 || (last == 5 && (sticky || units % 2 == 1))
    };
    let units = i128::try_from(units.checked_add(u128::from(up))?).ok()?;
    Some(if (a.units < 0) != (b.units < 0) {
        -units
    } else {
        units
    })
}

/// `left * right / 10^scale`, worked out in 256 bits and rounded half to even to the
/// most digits after the point, up to `DIVISION_DIGITS`, that fit in a Quill number.
fn wide_product(left: i128, right: i128, scale: u32) -> Result<Decimal, MathError> {
    let negative = (left < 0) != (right < 0);
    let product = multiply_wide(left.unsigned_abs(), right.unsigned_abs());
    for digits in (0..=DIVISION_DIGITS.min(scale)).rev() {
        let mut value = product;
        let (mut last, mut sticky) = (0, false);
        for _ in 0..scale - digits {
            sticky |= last != 0;
            last = divide_by_ten(&mut value);
        }
        if value[2] != 0 || value[3] != 0 {
            continue;
        }
        let mut units = (u128::from(value[1]) << 64) | u128::from(value[0]);
        if last > 5 || (last == 5 && (sticky || units % 2 == 1)) {
            units += 1;
        }
        let Ok(units) = i128::try_from(units) else {
            continue;
        };
        let units = if negative { -units } else { units };
        return Ok(Decimal {
            units,
            scale: digits,
        }
        .trimmed());
    }
    Err(MathError::TooLarge)
}

/// `a * b` as four 64-bit limbs, the lowest first.
fn multiply_wide(a: u128, b: u128) -> [u64; 4] {
    let a = [a as u64, (a >> 64) as u64];
    let b = [b as u64, (b >> 64) as u64];
    let mut out = [0u64; 4];
    for (i, &x) in a.iter().enumerate() {
        let mut carry: u128 = 0;
        for (j, &y) in b.iter().enumerate() {
            let sum = u128::from(out[i + j]) + u128::from(x) * u128::from(y) + carry;
            out[i + j] = sum as u64;
            carry = sum >> 64;
        }
        out[i + 2] = carry as u64;
    }
    out
}

/// Divides the limbs by ten in place and gives back the remainder.
fn divide_by_ten(value: &mut [u64; 4]) -> u8 {
    let mut rest: u128 = 0;
    for limb in value.iter_mut().rev() {
        let current = (rest << 64) | u128::from(*limb);
        *limb = (current / 10) as u64;
        rest = current % 10;
    }
    rest as u8
}

fn pow10(exponent: u32) -> Option<i128> {
    10i128.checked_pow(exponent)
}

/// `numerator / denominator`, rounding half to even.
fn divide_rounding(numerator: i128, denominator: i128) -> i128 {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder == 0 {
        return quotient;
    }
    // Compare |2 * remainder| with |denominator| without overflowing.
    let remainder = remainder.unsigned_abs();
    let half = denominator.unsigned_abs();
    let twice = remainder.saturating_mul(2);
    let away = match twice.cmp(&half) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => quotient % 2 != 0,
    };
    if !away {
        return quotient;
    }
    if (numerator < 0) != (denominator < 0) {
        quotient - 1
    } else {
        quotient + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(written: &str) -> Decimal {
        if let Some(positive) = written.strip_prefix('-') {
            return Decimal::parse(positive).unwrap().checked_neg().unwrap();
        }
        Decimal::parse(written).unwrap()
    }

    #[test]
    fn dividing_long_numbers_keeps_twenty_places() {
        let divided = |a: &str, b: &str| d(a).checked_div(d(b)).unwrap().to_string();
        // These kept only 7 digits, because the numbers didn't fit side by side.
        assert_eq!(
            divided("8.8889", "777.45412545634156757777777702"),
            "0.01143334340760297612"
        );
        assert_eq!(
            divided("-8.8889", "777.45412545634156757777777702"),
            "-0.01143334340760297612"
        );
        assert_eq!(
            divided(
                "0.00000000000000000000000000000000000005",
                "0.0000000000000000000000000000000000001"
            ),
            "0.50000000000000000000"
        );
        assert_eq!(divided("1", "170141183460469231731687303715884105727"), "0");
    }

    #[test]
    fn zeros_at_the_end_never_stop_an_exact_sum() {
        let sum = d("1.00000000000000000000")
            .checked_add(d("12345678901234567890"))
            .unwrap();
        assert_eq!(sum.to_string(), "12345678901234567891");
        let sum = d("7").checked_add(d("10.1430000000000000000000000000000000000"));
        assert_eq!(sum.unwrap().to_string(), "17.143");
    }

    #[test]
    fn long_numbers_that_differ_after_the_point_are_not_equal() {
        let long = "1.70141183460469231731687303715884105727";
        assert!(d("1.8") > d(long));
        assert!(d(long) < d("1.8"));
        assert!(d("-1.8") < d(&format!("-{long}")));
        assert!(d("1.8") > d(&format!("-{long}")));
        assert!(d("1.8") != d(long));
    }

    #[test]
    fn a_long_product_keeps_twenty_places() {
        let x = d("0.123456789012345");
        let product = x
            .checked_mul(x)
            .unwrap()
            .checked_mul(x)
            .unwrap()
            .checked_mul(x)
            .unwrap();
        // x * x * x needs 45 places, so it keeps 20; times x again is exact.
        assert_eq!(product.to_string(), "0.00023230572289117642340707549198185");
        assert_eq!(
            d("-0.123456789012345").checked_mul(x).unwrap().to_string(),
            "-0.015241578753238669120562399025"
        );
        let big = d("99999999999999999999");
        assert_eq!(big.checked_mul(big), Err(MathError::TooLarge));
        assert_eq!(d("2.5").checked_mul(d("4")).unwrap().to_string(), "10.0");
    }

    #[test]
    fn rounding_follows_its_rule() {
        let round = |x: &str, places, rule| d(x).round_to(places, rule).unwrap().to_string();
        assert_eq!(round("10.125", 2, Rounding::Nearest), "10.12");
        assert_eq!(round("10.135", 2, Rounding::Nearest), "10.14");
        assert_eq!(round("10.121", 2, Rounding::Up), "10.13");
        assert_eq!(round("10.129", 2, Rounding::Down), "10.12");
        assert_eq!(round("-2.1", 0, Rounding::Up), "-2");
        assert_eq!(round("-2.1", 0, Rounding::Down), "-3");
        assert_eq!(round("10.1", 2, Rounding::Nearest), "10.10");
        assert_eq!(round("10.125", 2, Rounding::HalfUp), "10.13");
        assert_eq!(round("10.124", 2, Rounding::HalfUp), "10.12");
        assert_eq!(round("1234.5", 0, Rounding::HalfUp), "1235");
        assert_eq!(round("2.5", 0, Rounding::HalfUp), "3");
        assert_eq!(round("-2.5", 0, Rounding::HalfUp), "-2");
        assert_eq!(round("-2.51", 0, Rounding::HalfUp), "-3");
    }

    #[test]
    fn money_shows_whole_units_or_every_cent() {
        assert_eq!(d("90.00").as_money(2), "90");
        assert_eq!(d("7.5").as_money(2), "7.50");
        assert_eq!(d("0.125").as_money(2), "0.125");
        assert_eq!(d("1.5").as_money(3), "1.500");
        assert_eq!(d("5000").as_money(0), "5000");
        assert_eq!(minor_digits("XAF"), 0);
        assert_eq!(minor_digits("USD"), 2);
        assert_eq!(minor_digits("KWD"), 3);
        assert_eq!(d("10.50").count_of(2), Some(1050));
        assert_eq!(d("10.005").count_of(2), None);
    }

    fn show(result: Result<Decimal, MathError>) -> String {
        result.unwrap().to_string()
    }

    #[test]
    fn parses_and_shows_numbers_as_written() {
        for written in ["0", "42", "0.10", "3.14159", "1000000", "0.001"] {
            assert_eq!(d(written).to_string(), written);
        }
        assert_eq!(d("-0.05").to_string(), "-0.05");
    }

    #[test]
    fn rejects_numbers_that_are_too_long() {
        assert!(Decimal::parse("1".repeat(38).as_str()).is_some());
        assert!(Decimal::parse("9".repeat(40).as_str()).is_none());
    }

    #[test]
    fn point_one_plus_point_two_is_point_three() {
        assert_eq!(show(d("0.1").checked_add(d("0.2"))), "0.3");
        assert_eq!(d("0.1").checked_add(d("0.2")).unwrap(), d("0.3"));
    }

    #[test]
    fn adding_keeps_the_most_digits() {
        assert_eq!(show(d("0.10").checked_add(d("0.2"))), "0.30");
        assert_eq!(show(d("100").checked_add(d("50"))), "150");
        assert_eq!(show(d("5").checked_sub(d("7.5"))), "-2.5");
    }

    #[test]
    fn multiplying_is_exact() {
        assert_eq!(show(d("0.10").checked_mul(d("3"))), "0.30");
        assert_eq!(show(d("1.5").checked_mul(d("1.5"))), "2.25");
        assert_eq!(show(d("100").checked_mul(d("1.05"))), "105.00");
        assert_eq!(show(d("-2").checked_mul(d("3"))), "-6");
    }

    #[test]
    fn dividing() {
        assert_eq!(show(d("10").checked_div(d("4"))), "2.5");
        assert_eq!(show(d("10").checked_div(d("2"))), "5");
        assert_eq!(show(d("1.00").checked_div(d("4"))), "0.25");
        assert_eq!(show(d("1").checked_div(d("3"))), "0.33333333333333333333");
        assert_eq!(show(d("2").checked_div(d("3"))), "0.66666666666666666667");
        assert_eq!(show(d("-1").checked_div(d("8"))), "-0.125");
        assert_eq!(show(d("9.00").checked_div(d("3"))), "3.00");
    }

    #[test]
    fn rounding_is_half_to_even() {
        assert_eq!(divide_rounding(5, 2), 2);
        assert_eq!(divide_rounding(7, 2), 4);
        assert_eq!(divide_rounding(-5, 2), -2);
        assert_eq!(divide_rounding(-7, 2), -4);
        assert_eq!(divide_rounding(5, 3), 2);
    }

    #[test]
    fn checked_rem() {
        assert_eq!(show(d("7").checked_rem(d("3"))), "1");
        assert_eq!(show(d("15").checked_rem(d("5"))), "0");
        assert_eq!(show(d("7.5").checked_rem(d("2"))), "1.5");
        assert_eq!(show(d("-7").checked_rem(d("3"))), "-1");
    }

    #[test]
    fn dividing_by_zero_is_an_error() {
        assert_eq!(
            d("1").checked_div(d("0")).unwrap_err(),
            MathError::DivideByZero
        );
        assert_eq!(
            d("1").checked_rem(d("0.0")).unwrap_err(),
            MathError::DivideByZero
        );
    }

    #[test]
    fn overflow_is_an_error_not_a_panic() {
        let big = Decimal::from_int(i128::MAX);
        assert_eq!(big.checked_add(d("1")).unwrap_err(), MathError::TooLarge);
        assert_eq!(big.checked_mul(d("2")).unwrap_err(), MathError::TooLarge);
        assert_eq!(
            Decimal::from_int(i128::MIN).checked_neg().unwrap_err(),
            MathError::TooLarge
        );
        assert!(big.checked_div(d("0.0000001")).is_err());
    }

    #[test]
    fn comparing_ignores_trailing_zeros() {
        assert_eq!(d("0.10"), d("0.1"));
        assert_eq!(d("5"), d("5.000"));
        assert!(d("2.5") < d("10"));
        assert!(d("-1") < d("0"));
        assert!(d("0.3") > d("0.29999"));
    }
}
