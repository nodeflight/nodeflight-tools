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

//! Quantities of floats with the units that tools show them in.
//!
//! Every stored value of the quantity `angle/time` is in rad/s. A conversion to
//! another unit happens here only, for display and for entries.

use std::fmt;
use std::sync::LazyLock;

use nf_kdl::Shown;

use super::quantity::Quantity;
use super::range::Bounds;
use super::units::Units;
use crate::reader::{QUANTITY, RANGE, TYPE};
use crate::schema::field::Keyword;
use crate::schema::types::{Literal, Real};

/// Quantity that has a choice of units.
pub(crate) const ANGULAR_VELOCITY: &str = "angle/time";

static ANGULAR_VELOCITY_QUANTITY: LazyLock<Quantity> =
    LazyLock::new(|| Quantity::parse(ANGULAR_VELOCITY).expect("expression is valid"));

/// Digits that tell every binary64 number from its neighbors.
const MAX_DIGITS: usize = 17;

/// Unit that a description or a declaration chooses for values of the quantity
/// `angle/time`. `Display` writes the word of a file, which stands behind a
/// number as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayUnit {
    /// Turns per second.
    Hertz,
    /// Turns per minute.
    Rpm,
}

/// Quantity of a float with the unit of its values in a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Measure {
    /// The values have the unit of the catalog, `angle/time` rad/s.
    Quantity(Quantity),
    /// Quantity `angle/time`, whose values have another unit than rad/s.
    AngularVelocity(DisplayUnit),
}

/// Reason why an entered text is no value. `Display` writes a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryError {
    pub code: &'static str,
    pub headline: String,
}

/// Unit that an entry can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryUnit {
    RadiansPerSecond,
    Display(DisplayUnit),
}

impl Keyword for DisplayUnit {
    const TABLE: &'static [(&'static str, Self)] = &[("Hz", Self::Hertz), ("rpm", Self::Rpm)];
}

impl DisplayUnit {
    /// Returns the unit of a word of a file; `None` for another word.
    pub fn parse(word: &str) -> Option<Self> {
        let mut entries = Self::TABLE.iter();
        entries.find(|(own, _)| *own == word).map(|(_, unit)| *unit)
    }

    /// Returns whether the values of a quantity can have the unit.
    pub fn fits(quantity: &Quantity) -> bool {
        *quantity == *ANGULAR_VELOCITY_QUANTITY
    }

    /// Returns the shortest decimal number of the unit that gives exactly
    /// `value`, which is in rad/s, when it is entered. Of several, the nearest
    /// to the value.
    ///
    /// The number has no exponent, and at most nine digits that count. A value that
    /// was not entered in the unit can need them: 10 rad/s is 1.5915494 Hz.
    pub fn text(self, value: f32) -> String {
        if value == 0.0 || !value.is_finite() {
            return value.to_string();
        }
        let exact = f64::from(value) / self.factor();
        let candidates = (1..=MAX_DIGITS).filter_map(|digits| self.nearest(value, exact, digits));
        candidates
            .map(|number| number.to_string())
            .next()
            .unwrap_or_else(|| exact.to_string())
    }

    /// Returns a value in rad/s as a number of the unit. A plot shows it; [`text`](Self::text)
    /// writes the number that gives the value again.
    pub fn number(self, value: f64) -> f64 {
        value / self.factor()
    }

    /// Returns the number of `digits` digits nearest to `exact` that gives `value`.
    fn nearest(self, value: f32, exact: f64, digits: usize) -> Option<f64> {
        let text = format!("{exact:.*e}", digits - 1);
        let (mantissa, exponent) = text.split_once('e')?;
        let mantissa: i64 = mantissa.replace('.', "").parse().ok()?;
        let exponent = exponent.parse::<i32>().ok()? - i32::try_from(digits).ok()? + 1;
        // Below a power of two, binary32 values are closer together than above it. The
        // nearest number can miss a value there that the next one gives.
        let numbers = [mantissa, mantissa - 1, mantissa + 1];
        let numbers = numbers.map(|mantissa| format!("{mantissa}e{exponent}").parse::<f64>());
        let numbers = numbers.into_iter().flatten();
        let mut fitting: Vec<f64> = numbers.filter(|n| self.value(*n) == value).collect();
        fitting.sort_by(|a, b| (a - exact).abs().total_cmp(&(b - exact).abs()));
        fitting.first().copied()
    }

    /// Returns the value in rad/s, infinite for a number that is too large.
    fn value(self, number: f64) -> f32 {
        EntryUnit::Display(self).value(number)
    }

    /// Returns the unit in rad/s.
    fn factor(self) -> f64 {
        EntryUnit::Display(self).factor()
    }
}

impl fmt::Display for DisplayUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

impl EntryUnit {
    const ALL: [Self; 3] = [
        Self::RadiansPerSecond,
        Self::Display(DisplayUnit::Hertz),
        Self::Display(DisplayUnit::Rpm),
    ];

    fn word(self) -> &'static str {
        match self {
            Self::RadiansPerSecond => "rad/s",
            Self::Display(unit) => unit.word(),
        }
    }

    /// Returns the unit in rad/s.
    fn factor(self) -> f64 {
        match self {
            Self::RadiansPerSecond => 1.0,
            Self::Display(DisplayUnit::Hertz) => std::f64::consts::TAU,
            Self::Display(DisplayUnit::Rpm) => std::f64::consts::TAU / 60.0,
        }
    }

    // The files hold binary32 values.
    #[allow(clippy::cast_possible_truncation)]
    fn value(self, number: f64) -> f32 {
        (number * self.factor()) as f32
    }

    /// Reads the number of an entry in rad/s; `None` when it is no number or its
    /// value is not finite.
    fn read(self, number: &str) -> Option<Literal> {
        let literal = Literal::parse(number)?;
        let Self::Display(_) = self else {
            // Keeps the spelling.
            return literal.to_f32().map(|_| literal);
        };
        // The literal can be beyond binary32, and it drops the sign of `-0`. The
        // standard library does not read every spelling of a file, such as `0x10`.
        let exact = number.parse().or_else(|_| literal.to_string().parse());
        Real::new(self.value(exact.ok()?)).map(|value| value.literal().clone())
    }

    fn text(self, value: f32) -> String {
        match self {
            Self::RadiansPerSecond => value.to_string(),
            Self::Display(unit) => unit.text(value),
        }
    }

    /// Returns a range in the unit, as `Bounds` writes it.
    fn range(self, range: &Bounds<f32>) -> String {
        let limit = |limit: Option<f32>, none: &str| {
            limit.map_or_else(|| none.to_owned(), |value| self.text(value))
        };
        let (min, max) = (limit(range.min, "-inf"), limit(range.max, "inf"));
        format!("{min} to {max}")
    }
}

impl Measure {
    /// Returns the measure of a quantity with a chosen unit; `None` when the quantity
    /// does not have the unit.
    pub fn new(quantity: Quantity, unit: Option<DisplayUnit>) -> Option<Self> {
        match unit {
            None => Some(Self::Quantity(quantity)),
            Some(unit) => DisplayUnit::fits(&quantity).then_some(Self::AngularVelocity(unit)),
        }
    }

    /// Returns the quantity, which the unit does not change.
    pub fn quantity(&self) -> &Quantity {
        match self {
            Self::Quantity(quantity) => quantity,
            Self::AngularVelocity(_) => &ANGULAR_VELOCITY_QUANTITY,
        }
    }

    /// Returns the unit that the description chooses; `None` without a choice.
    pub fn unit(&self) -> Option<DisplayUnit> {
        match self {
            Self::Quantity(_) => None,
            Self::AngularVelocity(unit) => Some(*unit),
        }
    }

    /// Returns the unit behind a number of [`text`](Self::text), as
    /// [`Units::symbol_of`] does without a chosen unit.
    pub fn symbol(&self, units: &Units) -> String {
        match self {
            Self::Quantity(quantity) => units.symbol_of(quantity),
            Self::AngularVelocity(unit) => unit.to_string(),
        }
    }

    /// Returns the text of a stored value, without its unit. Without a chosen unit,
    /// the number keeps its spelling. [`read`](Self::read) returns the same value for
    /// the text.
    pub fn text(&self, value: &Literal) -> String {
        match (self, value.to_f32()) {
            (Self::AngularVelocity(unit), Some(value)) => unit.text(value),
            _ => value.to_string(),
        }
    }

    /// Returns the text of a stored value as [`text`](Self::text) does.
    pub fn number(&self, value: f32) -> String {
        match self {
            Self::Quantity(_) => value.to_string(),
            Self::AngularVelocity(unit) => unit.text(value),
        }
    }

    /// Returns a range of stored values, without the unit.
    pub fn range(&self, range: &Bounds<f32>) -> String {
        match self {
            Self::Quantity(_) => range.to_string(),
            Self::AngularVelocity(unit) => EntryUnit::Display(*unit).range(range),
        }
    }

    /// Reads the limits of a range as [`read`](Self::read) reads a value. A unit behind
    /// `max` alone belongs to both numbers.
    pub fn read_limits(
        &self,
        name: &str,
        [min, max]: [&str; 2],
    ) -> Result<[Literal; 2], EntryError> {
        let all = Bounds {
            min: None,
            max: None,
        };
        let limit = |text: &str| self.read(name, text, &all);
        let min = match (split(min.trim()), split(max.trim())) {
            ((number, None), (_, Some(unit))) => limit(&format!("{number} {unit}")),
            _ => limit(min),
        };
        Ok([min?, limit(max)?])
    }

    /// Reads an entered text as a value for a file, and checks the range, whose
    /// limits are stored values. `name` names the item in an error.
    ///
    /// A number alone has the unit of the measure. A value of the quantity
    /// `angle/time` also takes a number with the unit `Hz`, `rpm` or `rad/s` behind
    /// it, with or without spaces between them, in this letter case only.
    pub fn read(&self, name: &str, text: &str, range: &Bounds<f32>) -> Result<Literal, EntryError> {
        let text = text.trim();
        let (number, word) = split(text);
        let own = match self {
            Self::Quantity(quantity) if !DisplayUnit::fits(quantity) => {
                return read_plain(name, text, word, range);
            }
            Self::Quantity(_) => EntryUnit::RadiansPerSecond,
            Self::AngularVelocity(unit) => EntryUnit::Display(*unit),
        };
        let unit = match word {
            None => own,
            Some(word) => {
                let mut units = EntryUnit::ALL.into_iter();
                let unit = units.find(|unit| unit.word() == word);
                unit.ok_or_else(|| {
                    let words = EntryUnit::ALL.map(EntryUnit::word).join(", ");
                    let word = Shown(word);
                    let headline = format!("Unknown unit {word} of {name}, expected {words}");
                    EntryError::new(QUANTITY, headline)
                })?
            }
        };
        let literal = unit.read(number);
        let literal = literal.ok_or_else(|| EntryError::no_float(name, text))?;
        if !literal.to_f32().is_some_and(|value| range.contains(value)) {
            let (unit, own, range) = (unit.word(), own.word(), own.range(range));
            let headline = format!("Invalid value {number} {unit} of {name}, range {range} {own}");
            return Err(EntryError::new(RANGE, headline));
        }
        Ok(literal)
    }
}

/// Reads a value of a quantity whose entries have no unit.
fn read_plain(
    name: &str,
    text: &str,
    word: Option<&str>,
    range: &Bounds<f32>,
) -> Result<Literal, EntryError> {
    if let Some(word) = word {
        let headline = format!("Unexpected unit {} of {name}", Shown(word));
        return Err(EntryError::new(QUANTITY, headline));
    }
    let literal = Literal::parse(text);
    let value = literal.as_ref().and_then(Literal::to_f32);
    let (Some(literal), Some(value)) = (literal, value) else {
        return Err(EntryError::no_float(name, text));
    };
    if !range.contains(value) {
        let headline = format!("Invalid value {literal} of {name}, range {range}");
        return Err(EntryError::new(RANGE, headline));
    }
    Ok(literal)
}

/// Splits an entry into its number and the unit behind it. A text that starts with no
/// number is returned whole.
fn split(text: &str) -> (&str, Option<&str>) {
    let is_number = |text: &str| Literal::parse(text).is_some();
    if is_number(text) {
        return (text, None);
    }
    // The last place wins: the number of `1e3Hz` is `1e3`.
    let mut places = text.char_indices().rev();
    let place = places.find(|(at, letter)| {
        let is_start = letter.is_alphabetic() && !text[..*at].ends_with(char::is_alphabetic);
        is_start && is_number(text[..*at].trim_end())
    });
    match place {
        Some((at, _)) => (text[..at].trim_end(), Some(&text[at..])),
        None => (text, None),
    }
}

impl EntryError {
    fn new(code: &'static str, headline: String) -> Self {
        Self { code, headline }
    }

    fn no_float(name: &str, text: &str) -> Self {
        let headline = format!("Expected float for {name}, found {}", Shown(text));
        Self::new(TYPE, headline)
    }
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]: {}", self.code, self.headline)
    }
}

#[cfg(test)]
mod tests {
    use super::{DisplayUnit, EntryUnit, Measure};
    use crate::catalog::{Bounds, Quantity};

    const UNITS: [DisplayUnit; 2] = [DisplayUnit::Hertz, DisplayUnit::Rpm];

    /// Exponents of numbers with six digits, from 0.0001 to 999999000.
    const EXPONENTS: std::ops::RangeInclusive<i32> = -9..=3;

    /// Returns the numbers with up to six digits of one decade, in ascending order.
    fn decade(exponent: i32) -> impl Iterator<Item = f64> {
        let power = 10_f64.powi(exponent.abs());
        // Both operands are exact, so the result is that of the parser.
        (100_000..1_000_000).map(move |digits| match exponent {
            ..0 => f64::from(digits) / power,
            _ => f64::from(digits) * power,
        })
    }

    fn read(unit: DisplayUnit, text: &str) -> Option<f32> {
        let range = Bounds {
            min: None,
            max: None,
        };
        let measure = Measure::AngularVelocity(unit);
        let value = measure.read("a", text, &range).ok()?;
        value.to_f32()
    }

    /// Two numbers with up to six digits never share a value. The shortest number of a
    /// value is thus the one that was entered.
    #[test]
    fn numbers_with_six_digits_have_values_of_their_own() {
        for unit in UNITS {
            let mut last = 0.0;
            for number in EXPONENTS.flat_map(decade) {
                let value = unit.value(number);
                assert!(value > last, "{number} {unit}");
                last = value;
            }
        }
    }

    fn check_entries(step: usize) {
        for unit in UNITS {
            for number in EXPONENTS.flat_map(|e| decade(e).step_by(step)) {
                assert_eq!(unit.text(unit.value(number)), number.to_string(), "{unit}");
            }
        }
    }

    #[test]
    fn an_entered_number_comes_back() {
        check_entries(1009);
        for unit in UNITS {
            for text in [
                "0.0001", "0.1", "0.3", "1", "7", "50", "99.9999", "100", "6000", "123456",
                "999999", "1000000", "-0.5", "-333.333",
            ] {
                let value = read(unit, text).expect("text is a number");
                assert_eq!(unit.text(value), text, "{unit}");
            }
        }
    }

    #[test]
    #[ignore = "takes a minute with optimization"]
    fn every_entered_number_comes_back() {
        check_entries(1);
    }

    /// Checks that the text gives the value, and that no shorter number does.
    fn check_value(unit: DisplayUnit, value: f32) {
        let text = unit.text(value);
        let back = read(unit, &text).expect("text is a number");
        assert_eq!(back.to_bits(), value.to_bits(), "{text} {unit}");
        let digits = text.replace(['.', '-'], "");
        let digits = digits.trim_matches('0').len();
        assert!(digits <= 9, "{text} {unit}");
        if digits < 2 {
            return;
        }
        // The numbers around the value with one digit less.
        let exact = f64::from(value) / unit.factor();
        let shorter = format!("{exact:.*e}", digits - 2);
        let (mantissa, exponent) = shorter.split_once('e').expect("form has an exponent");
        let mantissa: i64 = mantissa
            .replace('.', "")
            .parse()
            .expect("digits are a number");
        let exponent: i32 = exponent.parse().expect("exponent is a number");
        let power = exponent - i32::try_from(digits - 2).expect("number is small");
        for mantissa in [mantissa - 1, mantissa, mantissa + 1] {
            let number = format!("{mantissa}e{power}")
                .parse()
                .expect("text is a number");
            assert_ne!(
                unit.value(number),
                value,
                "{mantissa}e{power} {text} {unit}"
            );
        }
    }

    #[test]
    fn every_value_has_a_text() {
        let limits = [
            f32::MAX,
            f32::MIN_POSITIVE,
            f32::MIN_POSITIVE.next_down(),
            f32::from_bits(1),
            f32::from_bits(2),
            f32::EPSILON,
            1.0,
            10.0,
            16_777_216.0,
        ];
        // Values below a power of two are closer to it than those above.
        let powers = (1..255).map(|exponent| f32::from_bits(exponent << 23));
        let around = powers.flat_map(|power| [power.next_down(), power, power.next_up()]);
        // Weyl sequence over the bits, subnormal numbers included.
        let mut bits = 1_u32;
        let mixed = std::iter::repeat_with(|| {
            bits = bits.wrapping_add(0x9E37_79B9);
            f32::from_bits(bits)
        });
        let subnormal = (0..1000_u32).map(|n| f32::from_bits(n.wrapping_mul(8387) & 0x007F_FFFF));
        let values = limits.into_iter().chain(around).chain(subnormal);
        let values = values.chain(mixed.take(20_000));
        for value in values.filter(|value| value.is_finite() && *value != 0.0) {
            for unit in UNITS {
                check_value(unit, value);
                check_value(unit, -value);
            }
        }
    }

    #[test]
    fn zero_keeps_its_sign() {
        for unit in UNITS {
            assert_eq!(unit.text(0.0), "0");
            assert_eq!(unit.text(-0.0), "-0");
            assert_eq!(
                read(unit, "-0").map(f32::to_bits),
                Some((-0.0_f32).to_bits())
            );
            assert_eq!(read(unit, "0").map(f32::to_bits), Some(0));
            assert_eq!(unit.text(f32::INFINITY), "inf");
            assert_eq!(unit.text(f32::NEG_INFINITY), "-inf");
            assert_eq!(unit.text(f32::NAN), "NaN");
        }
    }

    #[test]
    fn units_have_their_factors() {
        for (unit, text, value) in [
            (DisplayUnit::Hertz, "1", std::f32::consts::TAU),
            (DisplayUnit::Hertz, "100", 628.318_54),
            (DisplayUnit::Rpm, "60", std::f32::consts::TAU),
            (DisplayUnit::Rpm, "2000", 209.439_51),
        ] {
            assert_eq!(read(unit, text), Some(value));
        }
        assert_eq!(DisplayUnit::Hertz.text(10.0), "1.5915494");
        assert_eq!(EntryUnit::RadiansPerSecond.text(10.0), "10");
    }

    #[test]
    fn a_unit_behind_a_range_belongs_to_both_limits() {
        let rpm = Measure::AngularVelocity(DisplayUnit::Rpm);
        let limits = |min, max| {
            let limits = rpm.read_limits("range", [min, max]).ok()?;
            Some(limits.map(|limit| limit.to_string()))
        };
        let expected = |min: &str, max: &str| Some([min, max].map(str::to_owned));
        assert_eq!(limits("1", "2 Hz"), expected("6.2831855", "12.566371"));
        assert_eq!(limits("60", "120"), expected("6.2831855", "12.566371"));
        assert_eq!(limits("1 Hz", "120"), expected("6.2831855", "12.566371"));
        assert_eq!(limits("5 rad/s", "2 Hz"), expected("5", "12.566371"));
        assert_eq!(limits("x", "2 Hz"), None);

        let range = Bounds {
            min: Some(std::f32::consts::TAU),
            max: None,
        };
        assert_eq!(rpm.range(&range), "60 to inf");
    }

    #[test]
    fn only_an_angular_velocity_has_a_unit() {
        for (expression, expected) in [
            ("angle/time", true),
            ("1/time*angle", true),
            ("1/time", false),
            ("angle", false),
            ("angle/time/time", false),
            ("x", false),
            ("angle*x/time", false),
        ] {
            let quantity = Quantity::parse(expression).expect("expression is valid");
            let measure = Measure::new(quantity.clone(), Some(DisplayUnit::Rpm));
            assert_eq!(measure.is_some(), expected, "{expression}");
            if let Some(measure) = measure {
                assert_eq!(*measure.quantity(), quantity);
            }
            assert_eq!(
                Measure::new(quantity.clone(), None),
                Some(Measure::Quantity(quantity))
            );
        }
    }
}
