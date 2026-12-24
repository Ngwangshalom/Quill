//! Quill's arithmetic beside exact fractions of any size.
#![no_main]

use libfuzzer_sys::fuzz_target;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{Signed, Zero};
use quill::decimal::{Decimal, Rounding, DIVISION_DIGITS};

fn tens(count: usize) -> BigInt {
    BigInt::from(10).pow(count as u32)
}

/// The number that Quill shows, as an exact fraction.
fn exact(number: Decimal) -> BigRational {
    let shown = number.to_string();
    let (whole, fraction) = shown.split_once('.').unwrap_or((&shown, ""));
    let units: BigInt = format!("{whole}{fraction}").parse().unwrap();
    BigRational::new(units, tens(fraction.len()))
}

fn number(bytes: &[u8]) -> Option<Decimal> {
    let (sign, digits) = bytes.split_first()?;
    let text: String = digits
        .iter()
        .map(|byte| match byte {
            b'.' => '.',
            other => char::from(b'0' + other % 10),
        })
        .collect();
    let number = Decimal::parse(&text)?;
    if sign % 2 == 1 {
        number.checked_neg().ok()
    } else {
        Some(number)
    }
}

/// No further than half of the last of `places` digits from the true answer.
fn close(found: &BigRational, truth: &BigRational, places: usize) -> bool {
    (found - truth).abs() * BigRational::from(tens(places) * 2)
        <= BigRational::from(BigInt::from(1))
}

fuzz_target!(|data: &[u8]| {
    let mut parts = data.splitn(3, |byte| *byte == b',');
    let (Some(a), Some(b)) = (parts.next().and_then(number), parts.next().and_then(number)) else {
        return;
    };
    let places = u32::from(
        parts
            .next()
            .and_then(|rest| rest.first())
            .copied()
            .unwrap_or(2)
            % 45,
    );
    let (x, y) = (exact(a), exact(b));

    assert_eq!(a.cmp(&b), x.cmp(&y), "{a} compared with {b}");
    assert_eq!(a.whole().is_some(), x.is_integer(), "whole {a}");
    if let Ok(sum) = a.checked_add(b) {
        assert_eq!(exact(sum), &x + &y, "{a} + {b} = {sum}");
    }
    if let Ok(difference) = a.checked_sub(b) {
        assert_eq!(exact(difference), &x - &y, "{a} - {b} = {difference}");
    }
    // 36 digits on either side is safely inside what a number holds.
    let fits = |truth: &BigRational| {
        (0..=36).any(|places| {
            let units = truth * BigRational::from(tens(places));
            units.is_integer() && units.abs() < BigRational::from(tens(36))
        })
    };
    if fits(&x) && fits(&y) && fits(&(&x + &y)) {
        let shared = |places| {
            [&x, &y].iter().all(|n| {
                let units = *n * BigRational::from(tens(places));
                units.is_integer() && units.abs() < BigRational::from(tens(36))
            })
        };
        assert!(
            a.checked_add(b).is_ok() || !(0..=36).any(shared),
            "refused {a} + {b}"
        );
    }
    if let Ok(product) = a.checked_mul(b) {
        let truth = &x * &y;
        let found = exact(product);
        let few = (0..=DIVISION_DIGITS as usize).any(|places| close(&found, &truth, places));
        assert!(found == truth || few, "{a} * {b} = {product}");
    }
    if !y.is_zero() {
        if let Ok(quotient) = a.checked_div(b) {
            let truth = &x / &y;
            let found = exact(quotient);
            // Fewer than 20 places only when one more would not fit in a number.
            let places = (0..=DIVISION_DIGITS as usize)
                .rev()
                .find(|places| close(&found, &truth, *places));
            let Some(places) = places else {
                panic!("{a} / {b} = {quotient}");
            };
            let next = (truth.abs() * BigRational::from(tens(places + 1))).round();
            assert!(
                places == DIVISION_DIGITS as usize
                    || next > BigRational::from(BigInt::from(i128::MAX)),
                "imprecise: {a} / {b} = {quotient}"
            );
        }
        if let Ok(rest) = a.checked_rem(b) {
            let truth = &x - (&x / &y).trunc() * &y;
            assert_eq!(exact(rest), truth, "{a} % {b} = {rest}");
        }
    }
    for rule in [
        Rounding::Nearest,
        Rounding::Up,
        Rounding::Down,
        Rounding::HalfUp,
    ] {
        if let Ok(rounded) = a.round_to(places, rule) {
            let ten = BigRational::from(tens(places as usize));
            let scaled = &x * &ten;
            let half = BigRational::new(BigInt::from(1), BigInt::from(2));
            let truth = match rule {
                Rounding::Up => scaled.ceil(),
                Rounding::Down => scaled.floor(),
                Rounding::HalfUp => (&scaled + &half).floor(),
                Rounding::Nearest => {
                    let low = scaled.floor();
                    let rest = &scaled - &low;
                    let odd = !(low.to_integer() % BigInt::from(2)).is_zero();
                    if rest > half || (rest == half && odd) {
                        low + BigRational::from(BigInt::from(1))
                    } else {
                        low
                    }
                }
            } / ten;
            assert_eq!(exact(rounded), truth, "round {a} to {places} {rule:?}");
        }
    }
    if let Some(count) = a.count_of(places) {
        assert_eq!(exact(Decimal::from_count(count, places)), x);
    }
    let _ = a.as_money(places);
});
