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

//! Quantity expressions.

use std::collections::BTreeMap;
use std::fmt;

use crate::reader::is_identifier;

/// Product of powers of quantities and variables, in lowest terms.
///
/// Two expressions of one product are equal: `x*time/x` and `time`. `Display`
/// writes an expression of the description format, `1` for a dimensionless
/// value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Quantity {
    /// Exponents other than 0.
    powers: BTreeMap<Factor, i32>,
}

/// Base of a power in a [`Quantity`]. Variables sort before quantities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Factor {
    /// Lowercase letter that stands for any quantity.
    Variable(char),
    /// Name of a quantity of the units file.
    Named(String),
}

impl Quantity {
    /// Parses an expression; `None` when its syntax is invalid. Whether the
    /// quantities exist is not checked.
    pub fn parse(expression: &str) -> Option<Self> {
        Some(factors(expression)?.into_iter().collect())
    }

    /// Returns the bases with their exponents, sorted, without exponents of 0.
    pub fn powers(&self) -> impl Iterator<Item = (&Factor, i32)> {
        self.powers.iter().map(|(factor, power)| (factor, *power))
    }

    /// Returns the variables, sorted.
    pub fn variables(&self) -> impl Iterator<Item = char> {
        self.powers.keys().filter_map(|factor| match factor {
            Factor::Variable(letter) => Some(*letter),
            Factor::Named(_) => None,
        })
    }

    /// Returns whether the value has no quantity and no variable.
    pub fn is_dimensionless(&self) -> bool {
        self.powers.is_empty()
    }

    /// Returns the product of the quantity and `other` to the power
    /// `exponent`: 1 multiplies, -1 divides.
    pub fn combine(&self, other: &Self, exponent: i32) -> Self {
        let own = self.powers.iter().map(|(f, p)| (f.clone(), *p));
        let others = other.powers.iter();
        own.chain(others.map(|(f, p)| (f.clone(), p.saturating_mul(exponent))))
            .collect()
    }
}

impl FromIterator<(Factor, i32)> for Quantity {
    /// Multiplies the powers.
    fn from_iter<I: IntoIterator<Item = (Factor, i32)>>(powers: I) -> Self {
        let mut result = BTreeMap::new();
        for (factor, power) in powers {
            let sum: &mut i32 = result.entry(factor).or_default();
            *sum = sum.saturating_add(power);
        }
        result.retain(|_, power| *power != 0);
        Self { powers: result }
    }
}

impl fmt::Display for Factor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Variable(letter) => write!(f, "{letter}"),
            Self::Named(name) => f.write_str(name),
        }
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut is_first = true;
        for (factor, power) in self.powers().filter(|(_, power)| *power > 0) {
            for _ in 0..power {
                write!(f, "{}{factor}", if is_first { "" } else { "*" })?;
                is_first = false;
            }
        }
        if is_first {
            f.write_str("1")?;
        }
        for (factor, power) in self.powers().filter(|(_, power)| *power < 0) {
            for _ in power..0 {
                write!(f, "/{factor}")?;
            }
        }
        Ok(())
    }
}

/// Splits an expression into its factors with their exponents, 1 or -1, as
/// they are written; `None` when the syntax is invalid.
pub(super) fn factors(expression: &str) -> Option<Vec<(Factor, i32)>> {
    let mut result = Vec::new();
    let mut rest = expression;
    let mut power = 1;
    let mut is_first = true;
    loop {
        let end = rest.find(['*', '/']).unwrap_or(rest.len());
        let word = &rest[..end];
        let mut letters = word.chars();
        match (letters.next(), letters.next()) {
            (Some('1'), None) if is_first => {}
            (Some(letter @ 'a'..='z'), None) => result.push((Factor::Variable(letter), power)),
            _ if is_identifier(word) => result.push((Factor::Named(word.to_owned()), power)),
            _ => return None,
        }
        if end == rest.len() {
            return Some(result);
        }
        power = if rest[end..].starts_with('*') { 1 } else { -1 };
        rest = &rest[end + 1..];
        is_first = false;
    }
}

#[cfg(test)]
mod tests {
    use super::Quantity;

    fn normal(expression: &str) -> Option<String> {
        Quantity::parse(expression).map(|q| q.to_string())
    }

    #[test]
    fn expressions_print_in_normal_form() {
        for (expression, expected) in [
            ("1", "1"),
            ("time", "time"),
            ("1/time", "1/time"),
            ("1*x", "x"),
            ("time*x", "x*time"),
            ("x/time*time", "x"),
            ("x/x", "1"),
            ("1/time/time*angle", "angle/time/time"),
            ("b*a*b", "a*b*b"),
        ] {
            assert_eq!(normal(expression).as_deref(), Some(expected));
            assert_eq!(normal(expected).as_deref(), Some(expected));
        }
    }

    #[test]
    fn invalid_syntax_has_no_quantity() {
        for expression in [
            "", "*", "x*", "/x", "x**y", "x*1", "2", "11", "a b", "x^2", "ä",
        ] {
            assert_eq!(normal(expression), None, "{expression}");
        }
    }

    #[test]
    fn combine_multiplies_and_divides() {
        let quantity = |text| Quantity::parse(text).expect("expression is valid");
        let rate = quantity("angle/time");
        assert_eq!(rate.combine(&quantity("time"), 1), quantity("angle"));
        assert_eq!(rate.combine(&quantity("1/time"), -1), quantity("angle"));
        assert!(rate.combine(&rate, -1).is_dimensionless());
    }
}
