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

//! Numbers of a table as text.

/// Returns the text with the fewest digits that gives the same number back, in
/// the form of `%g` of C.
pub fn float_text(value: f32) -> String {
    if !value.is_finite() {
        // The payload of a NaN has no text.
        let text = if value.is_nan() { "nan" } else { "inf" };
        let sign = if value == f32::NEG_INFINITY { "-" } else { "" };
        return format!("{sign}{text}");
    }
    let scientific = |digits: usize| format!("{:.*e}", digits - 1, f64::from(value));
    let is_same = |text: &String| parse_float(text).map(f32::to_bits) == Some(value.to_bits());
    // 9 digits give every binary32 back.
    let text = (1..9).map(scientific).find(is_same);
    let text = text.unwrap_or_else(|| scientific(9));
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or_default();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let count = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let point = usize::try_from(exponent + 1).unwrap_or_default();
    if exponent < -4 || exponent >= count {
        let fraction = match &digits[1..] {
            "" => String::new(),
            fraction => format!(".{fraction}"),
        };
        let direction = if exponent < 0 { '-' } else { '+' };
        let size = exponent.unsigned_abs();
        format!("{sign}{}{fraction}e{direction}{size:02}", &digits[..1])
    } else if exponent < 0 {
        let zeros = "0".repeat(usize::try_from(-exponent - 1).unwrap_or_default());
        format!("{sign}0.{zeros}{digits}")
    } else if point == digits.len() {
        format!("{sign}{digits}")
    } else {
        format!("{sign}{}.{}", &digits[..point], &digits[point..])
    }
}

/// Reads a float; `None` for a text that is no number, or a number beyond the
/// largest binary32.
pub(super) fn parse_float(text: &str) -> Option<f32> {
    // The tool of the firmware rounds to binary64 first, which can differ by one
    // unit in the last place from rounding once.
    let wide: f64 = text.trim().parse().ok()?;
    let value = wide as f32;
    (value.is_finite() || !wide.is_finite()).then_some(value)
}

/// Reads an integer.
pub(super) fn parse_integer<T: TryFrom<i64>>(text: &str) -> Option<T> {
    let value: i64 = text.trim().parse().ok()?;
    T::try_from(value).ok()
}

/// Reads a time in seconds, and returns it in microseconds, rounded down.
/// `None` for a text that is no number, for a time below 0, and for one that
/// `u64` does not hold.
pub(super) fn parse_seconds(text: &str) -> Option<u64> {
    let text = text.trim();
    let (is_negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (text, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // Leading zeros would make the digits longer than the number.
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    if is_negative {
        return None;
    }
    // Digits before the point, in microseconds.
    let length = i64::try_from(digits.len()).ok()? - i64::try_from(fraction.len()).ok()?;
    let length = length + i64::from(exponent) + 6;
    let Ok(length @ 1..) = usize::try_from(length) else {
        return Some(0);
    };
    if length > 20 {
        return None;
    }
    let kept = &digits[..digits.len().min(length)];
    format!("{kept:0<length$}").parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{float_text, parse_float, parse_seconds};

    #[test]
    fn floats_have_the_fewest_digits() {
        for (value, expected) in [
            (0.0, "0"),
            (-0.0, "-0"),
            (1.5, "1.5"),
            (-0.5, "-0.5"),
            (0.1, "0.1"),
            (100.0, "1e+02"),
            (120.0, "1.2e+02"),
            (123.0, "123"),
            (123.25, "123.25"),
            (0.000_125, "0.000125"),
            (0.000_012_5, "1.25e-05"),
            (f32::MAX, "3.4028235e+38"),
            (f32::MIN_POSITIVE, "1.1754944e-38"),
            (f32::from_bits(1), "1e-45"),
            (16_777_216.0, "16777216"),
            (f32::INFINITY, "inf"),
            (f32::NEG_INFINITY, "-inf"),
            (f32::NAN, "nan"),
        ] {
            assert_eq!(float_text(value), expected);
        }
    }

    #[test]
    fn floats_come_back() {
        // Every exponent, with a spread of mantissas.
        for bits in (0..0x7f80_0000_u32).step_by(65_521) {
            for bits in [bits, bits | 0x8000_0000] {
                let text = float_text(f32::from_bits(bits));
                let value = parse_float(&text).map(f32::to_bits);
                assert_eq!(value, Some(bits), "{text}");
            }
        }
        assert_eq!(parse_float("1e39"), None);
        assert_eq!(parse_float("3.40282357e38"), None);
        assert_eq!(parse_float(" -inf "), Some(f32::NEG_INFINITY));
        assert_eq!(parse_float("1_0"), None);
    }

    #[test]
    fn seconds_round_down_to_microseconds() {
        for (text, expected) in [
            ("0", Some(0)),
            ("-0.0", Some(0)),
            ("0.1", Some(100_000)),
            (" 1.5 ", Some(1_500_000)),
            ("+.5", Some(500_000)),
            ("2.", Some(2_000_000)),
            ("0.0000019", Some(1)),
            ("0.00000099999999999999999999999999999", Some(0)),
            ("1e-3", Some(1000)),
            ("1E+3", Some(1_000_000_000)),
            ("12345678.9e-7", Some(1_234_567)),
            ("1e-99", Some(0)),
            ("000000000000000000000000000001", Some(1_000_000)),
            ("18446744073709.551615", Some(u64::MAX)),
            ("18446744073709.551616", None),
            ("1e99", None),
            ("1e99999999999", None),
            ("-1", None),
            ("", None),
            (".", None),
            ("1.2.3", None),
            ("1 2", None),
            ("nan", None),
            ("é", None),
        ] {
            assert_eq!(parse_seconds(text), expected, "{text}");
        }
    }
}
