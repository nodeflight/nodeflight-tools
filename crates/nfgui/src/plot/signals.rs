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

//! Signals of a plot, and their rows.

use std::fmt;

use nf_core::catalog::{DisplayUnit, Measure, Units};
use nf_record::Name;

/// Largest number of signals of a plot.
pub const MAX_SIGNALS: usize = 16;
/// Places of a row. Each has a colour of its own.
pub const PLACES: usize = 8;

/// Channel of the samples, with the form of its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub name: Name,
    pub values: Values,
}

/// Values of a signal in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Values {
    Float(Unit),
    Int,
    Bool,
}

/// Unit that the window shows floats in. Samples have the unit of the files, `angle/time` rad/s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unit {
    /// Unit of the samples by its symbol, which is empty for a value without a unit.
    Stored(String),
    AngularVelocity(DisplayUnit),
}

impl Unit {
    /// Returns the unit of the values of a declaration.
    pub fn new(measure: &Measure, units: &Units) -> Self {
        match measure.unit() {
            Some(unit) => Self::AngularVelocity(unit),
            None => Self::Stored(measure.symbol(units)),
        }
    }
}

impl Unit {
    /// Returns the symbol of the unit of the samples.
    fn stored(&self) -> &str {
        match self {
            Self::Stored(symbol) => symbol,
            Self::AngularVelocity(_) => "rad/s",
        }
    }
}

/// Values that share an axis.
#[derive(Debug, PartialEq, Eq)]
enum Group {
    Bool,
    /// Numbers with the symbol of their unit.
    Number(String),
}

impl Values {
    /// Returns the symbol behind a value; empty without a unit.
    pub fn symbol(&self) -> String {
        match self {
            Self::Float(Unit::Stored(symbol)) => symbol.clone(),
            Self::Float(Unit::AngularVelocity(unit)) => unit.to_string(),
            Self::Int | Self::Bool => String::new(),
        }
    }

    /// Returns the number in the window for one of a sample.
    pub fn number(&self, value: f64) -> f64 {
        match self {
            Self::Float(Unit::AngularVelocity(unit)) => unit.number(value),
            Self::Float(Unit::Stored(_)) | Self::Int | Self::Bool => value,
        }
    }

    /// Returns whether samples of both have the same type and unit, also when the window shows
    /// them in different ones.
    pub fn is_comparable(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Float(own), Self::Float(other)) => own.stored() == other.stored(),
            (Self::Int, Self::Int) | (Self::Bool, Self::Bool) => true,
            _ => false,
        }
    }

    fn group(&self) -> Group {
        match self {
            Self::Bool => Group::Bool,
            Self::Float(_) | Self::Int => Group::Number(self.symbol()),
        }
    }
}

/// Reason why a plot does not take a signal: it has [`MAX_SIGNALS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Full;

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[limit error]: Too many signals, limit {MAX_SIGNALS}")
    }
}

impl std::error::Error for Full {}

/// Signals with one axis. The place of a signal gives its colour, so a signal that goes leaves
/// its place empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// At least one place has a signal, and all signals have the same group.
    places: [Option<Signal>; PLACES],
}

impl Row {
    fn new(signal: Signal) -> Self {
        let mut places = [const { None }; PLACES];
        places[0] = Some(signal);
        Self { places }
    }

    /// Returns the signals with their places.
    pub fn signals(&self) -> impl Iterator<Item = (usize, &Signal)> {
        let places = self.places.iter().enumerate();
        places.filter_map(|(place, signal)| Some((place, signal.as_ref()?)))
    }

    /// Returns the symbol of the unit of the axis.
    pub fn symbol(&self) -> String {
        let first = self.signals().next();
        first.map_or_else(String::new, |(_, signal)| signal.values.symbol())
    }

    pub fn is_bool(&self) -> bool {
        self.has(&Group::Bool)
    }

    fn has(&self, group: &Group) -> bool {
        let mut signals = self.signals();
        signals.any(|(_, signal)| signal.values.group() == *group)
    }
}

/// Signals of a plot in rows below each other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signals {
    rows: Vec<Row>,
}

impl Signals {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn iter(&self) -> impl Iterator<Item = &Signal> {
        let signals = self.rows.iter().flat_map(Row::signals);
        signals.map(|(_, signal)| signal)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Adds a signal to the first row of its unit with a free place, or to a new one. A signal
    /// whose name the plot has stays as it is.
    pub fn add(&mut self, signal: Signal) -> Result<(), Full> {
        if self.iter().any(|own| own.name == signal.name) {
            return Ok(());
        }
        if self.iter().count() >= MAX_SIGNALS {
            return Err(Full);
        }
        let group = signal.values.group();
        let mut rows = self.rows.iter_mut().filter(|row| row.has(&group));
        match rows.find_map(|row| row.places.iter_mut().find(|place| place.is_none())) {
            Some(place) => *place = Some(signal),
            None => self.rows.push(Row::new(signal)),
        }
        Ok(())
    }

    /// Removes a signal, and its row with the last one of it.
    pub fn remove(&mut self, name: &Name) {
        for row in &mut self.rows {
            for place in &mut row.places {
                place.take_if(|signal| signal.name == *name);
            }
        }
        self.rows.retain(|row| row.signals().next().is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(name: &str, values: Values) -> Signal {
        let name = Name::new(name).expect("name is valid");
        Signal { name, values }
    }

    fn float(name: &str, symbol: &str) -> Signal {
        signal(name, Values::Float(Unit::Stored(symbol.to_owned())))
    }

    /// Returns the places and names of each row.
    fn rows(signals: &Signals) -> Vec<Vec<(usize, &str)>> {
        let rows = signals.rows().iter();
        rows.map(|row| {
            let signals = row.signals();
            signals
                .map(|(place, signal)| (place, signal.name.as_str()))
                .collect()
        })
        .collect()
    }

    #[test]
    fn values_of_one_stored_unit_are_comparable() {
        let stored = |symbol: &str| Values::Float(Unit::Stored(symbol.to_owned()));
        let shown = |unit| Values::Float(Unit::AngularVelocity(unit));
        assert!(stored("m").is_comparable(&stored("m")));
        assert!(!stored("m").is_comparable(&stored("rad")));
        assert!(shown(DisplayUnit::Hertz).is_comparable(&stored("rad/s")));
        assert!(!shown(DisplayUnit::Hertz).is_comparable(&stored("rad")));
        assert!(!Values::Int.is_comparable(&stored("")));
        assert!(Values::Bool.is_comparable(&Values::Bool));
    }

    #[test]
    fn rows_have_one_unit() {
        let mut signals = Signals::default();
        for signal in [
            float("a", "rad/s"),
            float("b", ""),
            signal("c", Values::Bool),
            signal("d", Values::Int),
            float("e", "rad/s"),
            signal(
                "f",
                Values::Float(Unit::AngularVelocity(DisplayUnit::Hertz)),
            ),
            signal("g", Values::Bool),
        ] {
            assert_eq!(signals.add(signal), Ok(()));
        }
        let expected = [
            vec![(0, "a"), (1, "e")],
            vec![(0, "b"), (1, "d")],
            vec![(0, "c"), (1, "g")],
            vec![(0, "f")],
        ];
        assert_eq!(rows(&signals), expected);
        let symbols: Vec<_> = signals.rows().iter().map(Row::symbol).collect();
        assert_eq!(symbols, ["rad/s", "", "", "Hz"]);
        assert!(signals.rows()[2].is_bool() && !signals.rows()[1].is_bool());
    }

    #[test]
    fn places_stay_when_a_signal_goes() {
        let mut signals = Signals::default();
        for name in ["a", "b", "c"] {
            signals.add(float(name, "m")).expect("there is room");
        }
        let name = |name| Name::new(name).expect("name is valid");
        signals.remove(&name("b"));
        assert_eq!(rows(&signals), [[(0, "a"), (2, "c")]]);
        signals.add(float("d", "m")).expect("there is room");
        assert_eq!(rows(&signals), [[(0, "a"), (1, "d"), (2, "c")]]);
        for gone in ["a", "c", "d", "none"] {
            signals.remove(&name(gone));
        }
        assert!(signals.is_empty());
    }

    #[test]
    fn a_full_row_gets_a_second_one_up_to_the_limit() {
        let mut signals = Signals::default();
        for number in 0..MAX_SIGNALS {
            signals
                .add(float(&format!("s{number}"), ""))
                .expect("there is room");
        }
        assert_eq!(signals.rows().len(), 2);
        assert_eq!(signals.add(float("more", "")), Err(Full));
        // A present one changes nothing, also with another unit.
        let before = signals.clone();
        assert_eq!(signals.add(float("s3", "m")), Ok(()));
        assert_eq!(signals, before);
        assert_eq!(
            Full.to_string(),
            "[limit error]: Too many signals, limit 16"
        );
    }

    #[test]
    fn angular_velocities_have_the_chosen_unit() {
        let values = Values::Float(Unit::AngularVelocity(DisplayUnit::Rpm));
        let turn = std::f64::consts::TAU;
        assert!((values.number(turn) - 60.0).abs() < 1e-9);
        assert_eq!(values.symbol(), "rpm");
        assert_eq!(Values::Int.number(3.0).to_bits(), 3.0_f64.to_bits());
    }
}
