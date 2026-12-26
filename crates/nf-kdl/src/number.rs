// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Syntax, value and canonical spelling of numbers.

use crate::value::WordClass;

/// Longest canonical spelling, in characters; a longer one is not used.
const MAX_CANONICAL_LEN: usize = 64;

/// Splits a sign off a number.
fn split_sign(text: &str) -> (bool, &str) {
    match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    }
}

/// Splits leading ASCII digits off `text`.
fn split_digits(text: &str) -> (&str, &str) {
    text.split_at(text.bytes().take_while(u8::is_ascii_digit).count())
}

/// Parts of a decimal number.
struct Decimal<'a> {
    negative: bool,
    integer: &'a str,
    /// Digits after the point; empty without a point.
    fraction: &'a str,
    /// Exponent with its sign.
    exponent: Option<&'a str>,
}

impl<'a> Decimal<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let (negative, unsigned) = split_sign(text);
        let (integer, mut rest) = split_digits(unsigned);
        if integer.is_empty() {
            return None;
        }
        let mut fraction = "";
        if let Some(after) = rest.strip_prefix('.') {
            (fraction, rest) = split_digits(after);
            if fraction.is_empty() {
                return None;
            }
        }
        let exponent = if rest.is_empty() {
            None
        } else {
            let exponent = rest.strip_prefix(['e', 'E'])?;
            let (digits, end) = split_digits(split_sign(exponent).1);
            if digits.is_empty() || !end.is_empty() {
                return None;
            }
            Some(exponent)
        };
        Some(Self {
            negative,
            integer,
            fraction,
            exponent,
        })
    }

    fn is_integer(&self) -> bool {
        self.fraction.is_empty() && self.exponent.is_none()
    }
}

/// Splits a hexadecimal integer into its sign and its digits without leading
/// zeros.
fn parse_hex(text: &str) -> Option<(bool, &str)> {
    let (negative, unsigned) = split_sign(text);
    let digits = unsigned.strip_prefix("0x")?;
    let valid = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| (negative, digits.trim_start_matches('0')))
}

/// Classifies a word that starts as a number; `None` for every other word.
pub(crate) fn classify(word: &str) -> Option<WordClass> {
    if let Some(decimal) = Decimal::parse(word) {
        return Some(if decimal.is_integer() {
            WordClass::Integer
        } else {
            WordClass::Float
        });
    }
    if parse_hex(word).is_some() {
        return Some(WordClass::Integer);
    }
    let unsigned = split_sign(word).1;
    let digits = unsigned.strip_prefix('.').unwrap_or(unsigned);
    digits
        .starts_with(|c: char| c.is_ascii_digit())
        .then_some(WordClass::UnsupportedNumber)
}

pub(crate) fn to_i64(text: &str) -> Option<i64> {
    match parse_hex(text) {
        Some((_, "")) => Some(0),
        Some((negative, digits)) => {
            let sign = if negative { "-" } else { "" };
            i64::from_str_radix(&format!("{sign}{digits}"), 16).ok()
        }
        None => text.parse().ok(),
    }
}

pub(crate) fn to_f32(text: &str) -> f32 {
    let Some((negative, digits)) = parse_hex(text) else {
        // One rounding step: a detour over binary64 would round twice.
        return text.parse().expect("number token is valid for f32");
    };
    let magnitude = match digits {
        "" => 0.0,
        // Only a value of 2^128 or more does not fit `u128`.
        _ => u128::from_str_radix(digits, 16).map_or(f32::INFINITY, |value| value as f32),
    };
    if negative { -magnitude } else { magnitude }
}

/// Returns the canonical spelling; `None` when it is too long.
pub(crate) fn canonical_integer(text: &str) -> Option<String> {
    let (negative, digits) = match parse_hex(text) {
        Some((negative, digits)) => (negative, hex_to_decimal(digits)?),
        None => {
            let (negative, digits) = split_sign(text);
            let digits = digits.trim_start_matches('0');
            if digits.len() > MAX_CANONICAL_LEN {
                return None;
            }
            (negative, digits.to_owned())
        }
    };
    let spelling = match (negative, digits.as_str()) {
        (_, "") => "0".to_owned(),
        (true, _) => format!("-{digits}"),
        (false, _) => digits,
    };
    (spelling.len() <= MAX_CANONICAL_LEN).then_some(spelling)
}

/// Converts hexadecimal digits without leading zeros to decimal ones; zero
/// is empty in both. `None` when the result exceeds [`MAX_CANONICAL_LEN`].
fn hex_to_decimal(digits: &str) -> Option<String> {
    // 16^54 has 66 decimal digits. The limit bounds the time of the
    // conversion, which is quadratic.
    if digits.len() > 54 {
        return None;
    }
    // Decimal digits, lowest first.
    let mut decimal: Vec<u8> = Vec::new();
    for digit in digits.chars() {
        let mut carry = digit.to_digit(16)?;
        for d in &mut decimal {
            let value = u32::from(*d) * 16 + carry;
            *d = (value % 10) as u8;
            carry = value / 10;
        }
        while carry > 0 {
            decimal.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    Some(decimal.iter().rev().map(|d| char::from(b'0' + d)).collect())
}

/// Returns the canonical spelling; `None` when it is too long.
pub(crate) fn canonical_float(text: &str) -> Option<String> {
    let decimal = Decimal::parse(text)?;
    let sign = if decimal.negative { "-" } else { "" };
    let all = [decimal.integer, decimal.fraction].concat();
    let without_leading = all.trim_start_matches('0');
    let digits = without_leading.trim_end_matches('0');
    if digits.is_empty() {
        return Some(format!("{sign}0.0"));
    }
    // An exponent beyond `i64` exceeds the length limit for every number
    // that fits into memory.
    let exponent: i64 = match decimal.exponent {
        Some(exponent) => exponent.parse().ok()?,
        None => 0,
    };
    let leading = i64::try_from(all.len() - without_leading.len()).ok()?;
    let integer_len = i64::try_from(decimal.integer.len()).ok()?;
    // Number of digits before the point; negative with zeros after it.
    let point = integer_len.checked_sub(leading)?.checked_add(exponent)?;

    let limit = i64::try_from(MAX_CANONICAL_LEN).ok()?;
    if digits.len() > MAX_CANONICAL_LEN || point > limit || point < -limit {
        return None;
    }
    let zeros = |count: i64| "0".repeat(usize::try_from(count).unwrap_or(0));
    let len = i64::try_from(digits.len()).ok()?;
    let spelling = if point <= 0 {
        format!("{sign}0.{}{digits}", zeros(-point))
    } else if point >= len {
        format!("{sign}{digits}{}.0", zeros(point - len))
    } else {
        let (integer, fraction) = digits.split_at(usize::try_from(point).ok()?);
        format!("{sign}{integer}.{fraction}")
    };
    (spelling.len() <= MAX_CANONICAL_LEN).then_some(spelling)
}

/// Returns the shortest decimal that rounds to `value`, with a fraction;
/// `None` for infinities and NaN.
pub(crate) fn shortest_f32(value: f32) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    // `Display` of `f32` writes the shortest digits and never an exponent.
    let mut spelling = value.to_string();
    if !spelling.contains('.') {
        spelling.push_str(".0");
    }
    Some(spelling)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_have_one_decimal_spelling() {
        for (text, expected) in [
            ("0", "0"),
            ("-0", "0"),
            ("+0", "0"),
            ("-0x0", "0"),
            ("+7", "7"),
            ("007", "7"),
            ("-010", "-10"),
            ("0x08060000", "134610944"),
            ("-0x10", "-16"),
            ("0xfF", "255"),
            (
                "0xffffffffffffffffffffffffffffffffff",
                "87112285931760246646623899502532662132735",
            ),
        ] {
            assert_eq!(canonical_integer(text).as_deref(), Some(expected), "{text}");
        }
    }

    #[test]
    fn long_spellings_have_no_canonical_form() {
        let nines = "9".repeat(64);
        assert_eq!(canonical_integer(&nines).as_deref(), Some(nines.as_str()));
        assert_eq!(canonical_integer(&format!("0{nines}")), Some(nines.clone()));
        assert_eq!(canonical_integer(&format!("-{nines}")), None);
        assert_eq!(canonical_integer(&format!("9{nines}")), None);
        assert_eq!(
            canonical_integer(&format!("0x{}", "f".repeat(53))).map(|s| s.len()),
            Some(64)
        );
        assert_eq!(canonical_integer(&format!("0x{}", "f".repeat(54))), None);
        assert_eq!(
            canonical_integer(&format!("0x1{}", "0".repeat(100_000))),
            None
        );

        assert_eq!(canonical_float("1e61").map(|s| s.len()), Some(64));
        assert_eq!(canonical_float("1e62"), None);
        assert_eq!(canonical_float("1e-62").map(|s| s.len()), Some(64));
        assert_eq!(canonical_float("1e-63"), None);
        assert_eq!(canonical_float("1e99999999999999999999999"), None);
        assert_eq!(canonical_float("1e-9223372036854775808"), None);
        assert_eq!(canonical_float(&format!("0.{}", "1".repeat(63))), None);
    }

    #[test]
    fn floats_have_one_spelling_with_a_fraction() {
        for (text, expected) in [
            ("10.0", "10.0"),
            ("0.80", "0.8"),
            ("-3.1415927", "-3.1415927"),
            ("2.5e3", "2500.0"),
            ("1e3", "1000.0"),
            ("1E+3", "1000.0"),
            ("12.5e-3", "0.0125"),
            ("+01.50", "1.5"),
            ("1234.5e-2", "12.345"),
            ("0.00125e2", "0.125"),
            ("0.00125e5", "125.0"),
            ("-0.0", "-0.0"),
            ("-0e5", "-0.0"),
            ("0e99999999999999999999999", "0.0"),
            ("0.000", "0.0"),
            ("100.0e-2", "1.0"),
        ] {
            assert_eq!(canonical_float(text).as_deref(), Some(expected), "{text}");
            assert_eq!(canonical_float(expected).as_deref(), Some(expected));
        }
    }

    #[test]
    fn binary32_values_have_the_shortest_decimal() {
        for (value, expected) in [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (std::f32::consts::PI, "3.1415927"),
            (std::f32::consts::TAU, "6.2831855"),
            (16_777_216.0, "16777216.0"),
            (1e10, "10000000000.0"),
            (f32::MAX, "340282350000000000000000000000000000000.0"),
        ] {
            assert_eq!(shortest_f32(value).as_deref(), Some(expected));
        }
        for value in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            assert_eq!(shortest_f32(value), None);
        }
    }

    #[test]
    fn shortest_decimals_round_back_and_are_canonical() {
        let extremes = [1, 0x007f_ffff, 0x0080_0000, 0x7f7f_ffff, 0x8000_0001];
        // A prime step spreads the samples over all exponents.
        for bits in (0..u32::MAX).step_by(6_700_417).chain(extremes) {
            let value = f32::from_bits(bits);
            let Some(spelling) = shortest_f32(value) else {
                continue;
            };
            assert_eq!(to_f32(&spelling).to_bits(), bits, "{spelling}");
            assert_eq!(canonical_float(&spelling), Some(spelling));
        }
    }

    #[test]
    fn conversions_respect_the_range() {
        assert_eq!(to_i64("9223372036854775807"), Some(i64::MAX));
        assert_eq!(to_i64("9223372036854775808"), None);
        assert_eq!(to_i64("-0x8000000000000000"), Some(i64::MIN));
        assert_eq!(to_i64("0x8000000000000000"), None);
        assert_eq!(to_i64("+0x00000000000000000000010"), Some(16));
        assert_eq!(to_i64("-0x0"), Some(0));
        assert_eq!(to_f32("1e39"), f32::INFINITY);
        assert_eq!(to_f32("-0x10"), -16.0);
        assert_eq!(to_f32("0x1000001"), 16_777_216.0);
        assert_eq!(
            to_f32(&format!("-0x1{}", "0".repeat(32))),
            f32::NEG_INFINITY
        );
        // Rounds up in one step; over binary64 it becomes a tie to 1.0.
        assert_eq!(to_f32("1.00000005960464477540"), 1.000_000_1);
    }

    #[test]
    fn words_are_classified_by_their_start() {
        use WordClass::{Float, Integer, UnsupportedNumber};
        for (word, class) in [
            ("1", Some(Integer)),
            ("+0x1F", Some(Integer)),
            ("1.5e-3", Some(Float)),
            ("1.", Some(UnsupportedNumber)),
            (".5", Some(UnsupportedNumber)),
            ("-.5", Some(UnsupportedNumber)),
            ("1e", Some(UnsupportedNumber)),
            ("0o10", Some(UnsupportedNumber)),
            ("0b1", Some(UnsupportedNumber)),
            ("0X10", Some(UnsupportedNumber)),
            ("0x", Some(UnsupportedNumber)),
            ("0x1_0", Some(UnsupportedNumber)),
            ("1_000", Some(UnsupportedNumber)),
            ("-", None),
            ("--1", None),
            ("..5", None),
            ("e3", None),
            ("²", None),
        ] {
            assert_eq!(classify(word), class, "{word}");
        }
    }
}
