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

//! Numbers and times as texts.

use std::time::Duration;

use nf_record::Value;

use super::signals::Values;

/// Text in place of a value that does not exist.
pub const NONE: &str = "–";
/// Digits that count, of the largest value in view.
const DIGITS: i32 = 4;
/// Largest number of decimals. Smaller values have an exponent.
const MAX_DECIMALS: i32 = 5;

/// Form of the numbers of one signal. It follows from the largest number in view, so that the
/// decimal point stays at its place while the value changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Digits {
    Decimals(usize),
    Exponent,
}

impl Digits {
    /// Returns the form for numbers up to `largest`, without regard to the sign.
    pub fn new(largest: f64) -> Self {
        if largest == 0.0 || !largest.is_finite() {
            return Self::Decimals(1);
        }
        let decimals = DIGITS - 1 - exponent(largest);
        if (-DIGITS..=MAX_DECIMALS).contains(&decimals) {
            Self::Decimals(usize::try_from(decimals).unwrap_or(0))
        } else {
            Self::Exponent
        }
    }

    fn text(self, number: f64) -> String {
        match self {
            _ if !number.is_finite() => number.to_string(),
            Self::Decimals(decimals) => without_minus_zero(format!("{number:.decimals$}")),
            Self::Exponent => format!("{number:.2e}"),
        }
    }
}

/// Returns the exponent of the first digit of a number other than 0.
fn exponent(number: f64) -> i32 {
    number.abs().log10().floor() as i32
}

/// A small negative number has no sign when only zeros are left of it.
fn without_minus_zero(text: String) -> String {
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|byte| matches!(byte, b'0' | b'.')) => rest.to_owned(),
        _ => text,
    }
}

/// Returns the text of a value, without its unit.
pub fn value(values: &Values, value: Value, digits: Digits) -> String {
    match value {
        Value::Float(value) => digits.text(values.number(value.into())),
        Value::Int(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
    }
}

/// Returns the text of a mark of an axis with the distance `step` to the next one.
pub fn mark(value: f64, step: f64) -> String {
    let decimals = -exponent(step);
    let largest = if value == 0.0 { 0 } else { exponent(value) };
    if decimals > MAX_DECIMALS || largest > MAX_DECIMALS {
        return match value.abs() < step / 2.0 {
            true => "0".to_owned(),
            false => format!("{value:.1e}"),
        };
    }
    let decimals = usize::try_from(decimals).unwrap_or(0);
    without_minus_zero(format!("{value:.decimals$}"))
}

/// Returns a time on the axis in seconds, with a step of at most a thousandth of the width of
/// the view.
pub fn time(time: Duration, width: Duration) -> String {
    let decimals = match width.as_secs_f64() {
        0.0 => MAX_DECIMALS,
        width => (3 - exponent(width)).clamp(0, 6),
    };
    let decimals = usize::try_from(decimals).unwrap_or(0);
    format!("{:.decimals$} s", time.as_secs_f64())
}

/// Returns a rate without its unit.
pub fn rate(hertz: f64) -> String {
    let decimals = usize::try_from(DIGITS - 1 - exponent(hertz)).unwrap_or(0);
    let text = format!("{hertz:.decimals$}");
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::signals::Unit;

    #[test]
    fn numbers_keep_their_decimals() {
        let values = Values::Float(Unit::Stored(String::new()));
        let text =
            |number: f32, largest| value(&values, Value::Float(number), Digits::new(largest));
        assert_eq!(text(183.25, 183.25), "183.2");
        assert_eq!(text(-0.5, 183.25), "-0.5");
        assert_eq!(text(-0.01, 183.25), "0.0");
        assert_eq!(text(0.5, 0.9), "0.5000");
        assert_eq!(text(123_456.0, 123_456.0), "123456");
        assert_eq!(text(0.0, 0.0), "0.0");
        assert_eq!(text(1.5e-6, 2e-6), "1.50e-6");
        assert_eq!(text(3e9, 3e9), "3.00e9");
        assert_eq!(text(f32::NAN, 1.0), "NaN");
        let exact = |value| super::value(&Values::Int, value, Digits::new(0.0));
        assert_eq!(exact(Value::Int(-12_345_678)), "-12345678");
        assert_eq!(exact(Value::Bool(true)), "true");
    }

    #[test]
    fn marks_have_the_decimals_of_their_step() {
        assert_eq!(mark(0.5, 0.5), "0.5");
        assert_eq!(mark(-100.0, 50.0), "-100");
        assert_eq!(mark(-0.0, 0.05), "0.00");
        assert_eq!(mark(2e7, 1e7), "2.0e7");
        assert_eq!(mark(0.0, 1e-8), "0");
    }

    #[test]
    fn times_follow_the_width_of_the_view() {
        let at = Duration::from_micros(12_345_678);
        assert_eq!(time(at, Duration::from_secs(250)), "12.3 s");
        assert_eq!(time(at, Duration::from_secs(10)), "12.35 s");
        assert_eq!(time(at, Duration::from_millis(5)), "12.345678 s");
    }

    #[test]
    fn rates_are_rounded() {
        assert_eq!(rate(1.0 / f64::from(1.0_f32 / 8000.0)), "8000");
        assert_eq!(rate(8000.0 / 3.0), "2667");
        assert_eq!(rate(1000.0 / 3.0), "333.3");
        assert_eq!(rate(0.5), "0.5");
        assert_eq!(rate(32_000.0), "32000");
    }
}
