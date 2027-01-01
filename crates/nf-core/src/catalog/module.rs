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

//! Module types and their description files, `.nfmod`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::LazyLock;

use nf_kdl::{Node, Shown, Span, Spanned, Value};

use super::measure::{ANGULAR_VELOCITY, DisplayUnit, Measure};
use super::peripheral::InterfaceType;
use super::quantity::{Factor, Quantity, factors};
use super::range::{Bounds, Number};
use super::symbol::{ParamLinks, SymbolName, SymbolNames};
use super::units::Units;
use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{
    Location, ParsedFile, QUANTITY, RANGE, REFERENCE, Reader, SCHEMA, identifier, integer,
    property, show,
};
use crate::schema::field::Keyword;
use crate::schema::types::ArgumentValue;

/// Module type.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub name: String,
    pub doc: String,
    pub class: Option<Class>,
    /// One line on the effect that a user has to know before using the module.
    pub warning: Option<String>,
    /// Shapes that tools draw for the module; `None` for a rectangle.
    pub symbols: Option<SymbolNames>,
    /// In the order of the words of a `mod` line.
    pub arguments: Vec<Argument>,
    pub outputs: Vec<Output>,
    pub location: Location,
}

/// Kind of modules that tools mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Can start motors or other outputs without the usual safeguards.
    Dangerous,
}

/// Argument of a module.
#[derive(Debug, Clone, PartialEq)]
pub struct Argument {
    pub name: String,
    pub doc: String,
    pub kind: ArgumentKind,
    pub location: Location,
}

/// Output of a module.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub name: String,
    pub doc: String,
    pub signal: Signal,
    pub location: Location,
}

/// Word of the `mod` line of one block, with its argument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Operand<'a> {
    /// Name of the argument, or of the input for a link of a list.
    pub name: &'a str,
    pub argument: &'a Argument,
}

/// Words that a `mod` line gives for an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Required,
    /// One, or `-`.
    Optional,
    /// All remaining words of the line. Only the last argument is a list, of links.
    List(Least),
}

/// Least number of links of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Least {
    Zero,
    One,
}

/// What a `mod` line gives for an argument. An `optional` argument takes `-`.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgumentKind {
    /// Tag of a `per` line.
    Peripheral {
        request: PeripheralRequest,
        optional: bool,
    },
    /// Name of a schedule.
    Schedule { port: SchedulePort, optional: bool },
    /// Output of an instance, or a parameter.
    Link {
        signal: Signal,
        /// The input is meant to read single samples of a faster source.
        downsample: bool,
        presence: Presence,
    },
    /// Number, `true` or `false`.
    Const(Constant),
    /// Any word.
    Text { optional: bool },
    /// Name of a block of another module, whose line stands before in the same stage.
    Instance { module: String },
}

/// Peripheral that an argument takes, with what the module asks of the hardware that the
/// peripheral shares with others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralRequest {
    Any,
    Gpio {
        /// The module waits for an edge.
        edge: bool,
    },
    Serial,
    /// `None` for a module that tells neither the rate nor the mode.
    Pwm(Option<PulseRequest>),
    Spi,
}

/// Rate and mode that a module sets on a timer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulseRequest {
    /// `None` for a rate that the module does not tell.
    pub rate: Option<PulseRate>,
    pub mode: PulseMode,
}

/// Where the rate of a timer is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PulseRate {
    Fixed(Rate),
    /// Value of a constant of the module, an int, multiplied by the factor.
    Argument {
        name: String,
        factor: Rate,
    },
}

/// Use of the pin of a timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PulseMode {
    Output,
    /// Drives the pin and captures the signal on it.
    Capture,
}

/// Peripherals that an argument accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeripheralFilter {
    Any,
    Only(InterfaceType),
}

/// What a schedule argument does with the schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SchedulePort {
    /// The schedule runs the module.
    In {
        /// The schedule can be one of an earlier stage.
        any_stage: bool,
    },
    /// The module is the source of the schedule.
    Out {
        /// `None` for a module that does not fix the rate.
        rate: Option<Rate>,
    },
}

/// Nominal rate of a schedule in Hz, finite and above 0. The firmware has it as
/// a binary32 number as well. `Display` writes the number.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Rate(f32);

// A rate is never NaN.
impl Eq for Rate {}

/// Module that drives a schedule by the runs of another one.
pub const DIVIDER_MODULE: &str = "sch_decim";
/// Argument of [`DIVIDER_MODULE`] with the runs of the source per run.
pub const DIVIDER_FACTOR: &str = "decimation_factor";

/// Where the rate of a schedule is, that a block of a module drives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RateSource {
    /// The module fixes the rate.
    Module(Rate),
    /// The value of the argument with this index is the rate.
    Argument(usize),
    /// The rate is that of another schedule, divided by a factor.
    Divided(Divider),
}

/// Arguments of a module that drives a schedule by the runs of another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divider {
    /// Index of the argument with the schedule whose runs count.
    pub source: usize,
    /// Index of the argument with the runs of the source per run.
    pub factor: usize,
}

/// Relation of a module to a schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// The schedule runs the module.
    In,
    /// The module is the source of the schedule.
    Out,
}

/// Structural type of a constant or a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Float,
    Bool,
    Int,
}

/// Structural type of a link or an output. `Display` writes it for messages:
/// `float`, or `float size 4` for a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkType {
    /// Constants and parameters have the type as well.
    Value(ValueType),
    /// Vector of numbers on one link, such as the coefficients of a filter.
    Floats(VectorSize),
    /// Permit to drive outputs, which comes from the output of a module only.
    Arming,
    /// Sign that a schedule runs, which comes from the output of a module only.
    Heartbeat,
}

/// Number of values of a vector, 2 to 16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VectorSize(u8);

/// Value of a link or an output.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    Float(Numeric<f32, Measure>),
    /// Vector, whose values all have the quantity.
    Floats {
        size: VectorSize,
        quantity: Measure,
    },
    Int(Numeric<i32>),
    Bool,
    Arming,
    Heartbeat,
}

/// Quantity and range of a number. The quantity of a float is a [`Measure`], since
/// only a float can have a unit of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Numeric<T, Q = Quantity> {
    pub quantity: Q,
    pub range: Bounds<T>,
}

/// Value of an argument that a `mod` line writes out.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Float {
        numeric: Numeric<f32, Measure>,
        omission: Omission<f32>,
    },
    Int {
        numeric: Numeric<i32>,
        omission: Omission<i32>,
    },
    Bool {
        omission: Omission<bool>,
    },
}

/// Reason why only the top graph can have a block of a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopRole {
    /// Has an argument of a peripheral.
    Hardware,
    /// Runs a schedule.
    ScheduleSource,
}

impl fmt::Display for TopRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hardware => "hardware block",
            Self::ScheduleSource => "schedule source",
        })
    }
}

/// Effect of leaving out a constant in the source of a configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Omission<T> {
    /// The source gives a value.
    Invalid,
    /// The `mod` line has this value.
    Default(T),
    /// The argument is optional: the `mod` line has `-`.
    Dash,
}

impl Module {
    /// Returns whether an argument names a block of another module.
    fn names_blocks(&self) -> bool {
        let mut arguments = self.arguments.iter();
        arguments.any(|argument| matches!(argument.kind, ArgumentKind::Instance { .. }))
    }

    /// Returns whether a schedule runs the blocks of the module.
    fn runs_on_schedule(&self) -> bool {
        let mut arguments = self.arguments.iter();
        arguments.any(|argument| argument.kind.direction() == Some(Direction::In))
    }

    /// Returns the arguments that are inputs of a block. A list stands for all its inputs.
    pub fn links(&self) -> impl Iterator<Item = &Argument> {
        let arguments = self.arguments.iter();
        arguments.filter(|argument| matches!(argument.kind, ArgumentKind::Link { .. }))
    }

    /// Returns the argument that takes the remaining words of a `mod` line; `None` for a
    /// module without a list.
    pub fn list(&self) -> Option<&Argument> {
        self.arguments
            .last()
            .filter(|last| last.kind.least().is_some())
    }

    /// Returns the argument of the input `name` of a block; `None` for a name that no
    /// input can have. A list takes every name but those of the other arguments.
    pub fn input(&self, name: &str) -> Option<&Argument> {
        let mut own = self.arguments.iter().filter(|own| own.name == name);
        match own.next() {
            Some(own) => matches!(own.kind, ArgumentKind::Link { .. }).then_some(own),
            None => self.list(),
        }
    }

    /// Returns the argument of a word of a `mod` line, counted from the first one after
    /// the module; `None` behind the last.
    pub fn argument_at(&self, word: usize) -> Option<&Argument> {
        self.arguments.get(word).or_else(|| self.list())
    }

    /// Returns the least number of words after the module that a `mod` line has.
    pub(crate) fn least_words(&self) -> usize {
        let is_open = |list: &Argument| list.kind.least() == Some(Least::Zero);
        self.arguments.len() - usize::from(self.list().is_some_and(is_open))
    }

    /// Returns the words of the `mod` line of a block with these inputs, which are in the
    /// order of the graph file. Leaves out an input that the module does not have.
    pub fn operands<'a>(
        &'a self,
        inputs: impl Iterator<Item = &'a str>,
    ) -> impl Iterator<Item = Operand<'a>> {
        let is_single = |argument: &&Argument| argument.kind.least().is_none();
        let single = self.arguments.iter().filter(is_single);
        let single = single.map(|argument| Operand {
            name: &argument.name,
            argument,
        });
        let links = inputs.filter_map(|name| {
            let argument = self.input(name)?;
            argument.kind.least()?;
            Some(Operand { name, argument })
        });
        single.chain(links)
    }

    /// Returns the name of the next input of a list beside those of `inputs`: the first
    /// free one of a to z, aa, ab and so on. `None` for a module without a list.
    pub fn free_input<'a>(&'a self, inputs: impl Iterator<Item = &'a str>) -> Option<&'static str> {
        static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| {
            let long = ('a'..='z').flat_map(|a| ('a'..='z').map(move |b| format!("{a}{b}")));
            ('a'..='z').map(String::from).chain(long).collect()
        });
        self.list()?;
        let arguments = self.arguments.iter().map(|argument| argument.name.as_str());
        let taken: BTreeSet<&str> = arguments.chain(inputs).collect();
        let mut names = NAMES.iter().map(String::as_str);
        names.find(|name| !taken.contains(name))
    }

    /// Returns the [free input](Self::free_input) unless the list still needs it: a list of
    /// at least one link needs its first one.
    pub fn spare_input<'a>(
        &'a self,
        inputs: impl Iterator<Item = &'a str> + Clone,
    ) -> Option<&'static str> {
        let least = self.list()?.kind.least()?;
        let is_of_list = |name| {
            let argument = self.input(name);
            argument.is_some_and(|argument| argument.kind.least().is_some())
        };
        let is_needed = least == Least::One && !inputs.clone().any(is_of_list);
        (!is_needed).then(|| self.free_input(inputs)).flatten()
    }

    /// Returns the arguments whose values a block with these inputs can show, in the
    /// order of the description. A schedule has its own mark in the drawing.
    pub fn showable<'a>(
        &'a self,
        inputs: impl Iterator<Item = &'a str>,
    ) -> impl Iterator<Item = Operand<'a>> {
        let operands = self.operands(inputs);
        operands.filter(|own| !matches!(own.argument.kind, ArgumentKind::Schedule { .. }))
    }

    /// Returns the headline of the finding about a block of the module, whose name is
    /// `-` in a netlist when it has none; `None` for a module without a warning.
    pub(crate) fn finding(&self, block: &str) -> Option<String> {
        let warning = self.warning.as_ref()?;
        let block = if block == "-" { "Unnamed block" } else { block };
        let text = Shown(warning);
        Some(format!("{} uses {}: {text}", Shown(block), self.name))
    }

    /// Returns where the rate is of the schedule that the argument `schedule` of the
    /// module drives: the rate of the argument, else the only constant with the
    /// quantity `1/time`, else the schedule that a divider follows. `None` for a rate
    /// that the description does not tell, and for an argument that drives no schedule.
    pub fn rate_source(&self, schedule: &Argument) -> Option<RateSource> {
        let ArgumentKind::Schedule {
            port: SchedulePort::Out { rate },
            ..
        } = schedule.kind
        else {
            return None;
        };
        if let Some(rate) = rate {
            return Some(RateSource::Module(rate));
        }
        let frequency = Quantity::parse("1/time");
        let arguments = self.arguments.iter().enumerate();
        let mut constants = arguments.filter(|(_, argument)| match &argument.kind {
            ArgumentKind::Const(constant) => {
                let quantity = constant.quantity();
                quantity.is_some() && quantity == frequency.as_ref()
            }
            _ => false,
        });
        match (constants.next(), constants.next()) {
            (Some((index, _)), None) => Some(RateSource::Argument(index)),
            (None, _) => self.divider().map(RateSource::Divided),
            _ => None,
        }
    }

    /// Returns the arguments of a divider; `None` for another module. The description has no
    /// mark for one, so the names of [`DIVIDER_MODULE`] count.
    pub fn divider(&self) -> Option<Divider> {
        if self.name != DIVIDER_MODULE {
            return None;
        }
        let mut arguments = self.arguments.iter();
        let source = arguments.position(|own| own.kind.direction() == Some(Direction::In))?;
        let mut arguments = self.arguments.iter();
        let factor = arguments.position(|own| own.name == DIVIDER_FACTOR)?;
        Some(Divider { source, factor })
    }

    /// Returns the reasons why a control loop cannot have a block of the module; none for
    /// a module that it can have.
    pub fn top_roles(&self) -> Vec<TopRole> {
        let has = |role| {
            self.arguments
                .iter()
                .any(|a| a.kind.top_role() == Some(role))
        };
        let roles = [TopRole::Hardware, TopRole::ScheduleSource];
        roles.into_iter().filter(|role| has(*role)).collect()
    }

    /// Returns whether the quantity of an output of the module follows from
    /// what the output feeds only: it has a variable, and no argument has one of
    /// its variables.
    pub fn is_free(&self, output: &Output) -> bool {
        let Some(quantity) = output.signal.quantity() else {
            return false;
        };
        let arguments = self.arguments.iter();
        let arguments = arguments.filter_map(|argument| argument.kind.quantity());
        let bound: BTreeSet<char> = arguments.flat_map(Quantity::variables).collect();
        quantity.variables().next().is_some() && quantity.variables().all(|v| !bound.contains(&v))
    }
}

impl ArgumentKind {
    /// Returns the reason why only a block of the top graph can have the argument.
    pub fn top_role(&self) -> Option<TopRole> {
        match self {
            Self::Peripheral { .. } => Some(TopRole::Hardware),
            Self::Schedule {
                port: SchedulePort::Out { .. },
                ..
            } => Some(TopRole::ScheduleSource),
            Self::Schedule { .. }
            | Self::Link { .. }
            | Self::Const(_)
            | Self::Text { .. }
            | Self::Instance { .. } => None,
        }
    }

    /// Returns the quantity; `None` for a type and a kind without one.
    pub fn quantity(&self) -> Option<&Quantity> {
        match self {
            Self::Link { signal, .. } => signal.quantity(),
            Self::Const(constant) => constant.quantity(),
            Self::Peripheral { .. }
            | Self::Schedule { .. }
            | Self::Text { .. }
            | Self::Instance { .. } => None,
        }
    }

    /// Returns the quantity of a float with its unit; `None` for another type and for
    /// a kind without a type.
    pub fn measure(&self) -> Option<&Measure> {
        match self {
            Self::Link { signal, .. } => signal.measure(),
            Self::Const(constant) => constant.measure(),
            Self::Peripheral { .. }
            | Self::Schedule { .. }
            | Self::Text { .. }
            | Self::Instance { .. } => None,
        }
    }

    /// Returns the text of a stored value in the unit of the description, without the
    /// unit.
    pub fn text(&self, value: &ArgumentValue) -> String {
        match (self.measure(), value) {
            (Some(measure), ArgumentValue::Number(number)) => measure.text(number),
            _ => value.to_string(),
        }
    }

    /// Returns the relation to a schedule; `None` for another kind.
    pub fn direction(&self) -> Option<Direction> {
        match self {
            Self::Schedule { port, .. } => Some(port.direction()),
            Self::Peripheral { .. }
            | Self::Link { .. }
            | Self::Const(_)
            | Self::Text { .. }
            | Self::Instance { .. } => None,
        }
    }

    /// Returns whether the argument has the mark for a schedule of an earlier stage.
    pub fn takes_any_stage(&self) -> bool {
        matches!(
            self,
            Self::Schedule {
                port: SchedulePort::In { any_stage: true },
                ..
            }
        )
    }

    /// Returns whether a `mod` line may give `-`.
    pub fn is_optional(&self) -> bool {
        self.presence() == Presence::Optional
    }

    /// Returns the words that a `mod` line gives.
    pub fn presence(&self) -> Presence {
        let is_optional = match self {
            Self::Link { presence, .. } => return *presence,
            Self::Instance { .. } => return Presence::Required,
            Self::Peripheral { optional, .. }
            | Self::Schedule { optional, .. }
            | Self::Text { optional } => *optional,
            Self::Const(constant) => match constant {
                Constant::Float { omission, .. } => matches!(omission, Omission::Dash),
                Constant::Int { omission, .. } => matches!(omission, Omission::Dash),
                Constant::Bool { omission } => matches!(omission, Omission::Dash),
            },
        };
        Presence::of(is_optional)
    }

    /// Returns the least number of links of a list; `None` for another argument.
    pub fn least(&self) -> Option<Least> {
        match self.presence() {
            Presence::List(least) => Some(least),
            Presence::Required | Presence::Optional => None,
        }
    }
}

impl Operand<'_> {
    /// Returns whether the operand is an input of the block.
    pub fn is_input(&self) -> bool {
        matches!(self.argument.kind, ArgumentKind::Link { .. })
    }
}

impl Presence {
    fn of(is_optional: bool) -> Self {
        if is_optional {
            Self::Optional
        } else {
            Self::Required
        }
    }
}

impl Least {
    /// Returns the value of the property `list` of a module file.
    pub fn count(self) -> u8 {
        match self {
            Self::Zero => 0,
            Self::One => 1,
        }
    }
}

impl fmt::Display for Least {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Zero => "zero or more",
            Self::One => "one or more",
        })
    }
}

impl SchedulePort {
    /// Returns the relation of the module to the schedule.
    pub fn direction(self) -> Direction {
        match self {
            Self::In { .. } => Direction::In,
            Self::Out { .. } => Direction::Out,
        }
    }
}

impl Rate {
    /// Checks a rate; `None` unless it is finite and above 0.
    pub fn new(hertz: f32) -> Option<Self> {
        (hertz.is_finite() && hertz > 0.0).then_some(Self(hertz))
    }

    /// Returns the rate in Hz.
    pub fn hertz(self) -> f32 {
        self.0
    }
}

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl PeripheralRequest {
    /// Returns the peripherals that the argument accepts.
    pub fn filter(&self) -> PeripheralFilter {
        PeripheralFilter::Only(match self {
            Self::Any => return PeripheralFilter::Any,
            Self::Gpio { .. } => InterfaceType::Gpio,
            Self::Serial => InterfaceType::Serial,
            Self::Pwm(_) => InterfaceType::Pwm,
            Self::Spi => InterfaceType::Spi,
        })
    }
}

impl PulseRate {
    /// Returns the rate of a block, whose int constants `value` gives by name; `None` for
    /// a value that is missing or gives no rate.
    pub(crate) fn of(&self, value: impl FnOnce(&str) -> Option<i32>) -> Option<Rate> {
        match self {
            Self::Fixed(rate) => Some(*rate),
            Self::Argument { name, factor } => {
                let product = f64::from(value(name)?) * f64::from(factor.0);
                #[expect(clippy::cast_possible_truncation, reason = "rounds to the nearest")]
                Rate::new(product as f32)
            }
        }
    }
}

impl fmt::Display for PulseMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Output => "output",
            Self::Capture => "capture",
        })
    }
}

impl PeripheralFilter {
    /// Returns whether the argument accepts a peripheral of the type.
    pub fn accepts(self, interface: InterfaceType) -> bool {
        match self {
            Self::Any => true,
            Self::Only(only) => only == interface,
        }
    }
}

impl Signal {
    /// Returns the structural type.
    pub fn link_type(&self) -> LinkType {
        match self {
            Self::Float(_) => LinkType::Value(ValueType::Float),
            Self::Floats { size, .. } => LinkType::Floats(*size),
            Self::Int(_) => LinkType::Value(ValueType::Int),
            Self::Bool => LinkType::Value(ValueType::Bool),
            Self::Arming => LinkType::Arming,
            Self::Heartbeat => LinkType::Heartbeat,
        }
    }

    /// Returns the quantity; `None` for a type that has none.
    pub fn quantity(&self) -> Option<&Quantity> {
        match self {
            Self::Float(numeric) => Some(numeric.quantity.quantity()),
            Self::Floats { quantity, .. } => Some(quantity.quantity()),
            Self::Int(numeric) => Some(&numeric.quantity),
            Self::Bool | Self::Arming | Self::Heartbeat => None,
        }
    }

    /// Returns the quantity of a float or a vector with its unit; `None` for another
    /// type.
    pub fn measure(&self) -> Option<&Measure> {
        match self {
            Self::Float(numeric) => Some(&numeric.quantity),
            Self::Floats { quantity, .. } => Some(quantity),
            Self::Int(_) | Self::Bool | Self::Arming | Self::Heartbeat => None,
        }
    }
}

impl Constant {
    /// Returns the structural type.
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Float { .. } => ValueType::Float,
            Self::Int { .. } => ValueType::Int,
            Self::Bool { .. } => ValueType::Bool,
        }
    }

    /// Returns the quantity; `None` for a bool, which has none.
    pub fn quantity(&self) -> Option<&Quantity> {
        match self {
            Self::Float { numeric, .. } => Some(numeric.quantity.quantity()),
            Self::Int { numeric, .. } => Some(&numeric.quantity),
            Self::Bool { .. } => None,
        }
    }

    /// Returns the quantity of a float with its unit; `None` for another type.
    pub fn measure(&self) -> Option<&Measure> {
        match self {
            Self::Float { numeric, .. } => Some(&numeric.quantity),
            Self::Int { .. } | Self::Bool { .. } => None,
        }
    }
}

impl ValueType {
    /// Every type of a constant.
    pub const ALL: [Self; 3] = [Self::Float, Self::Bool, Self::Int];

    /// Words of [`ALL`](Self::ALL), in its order.
    pub const WORDS: [&'static str; 3] = {
        let mut words = [""; 3];
        let mut index = 0;
        while index < words.len() {
            words[index] = Self::ALL[index].as_str();
            index += 1;
        }
        words
    };

    /// Returns the type of a word; `None` for another word.
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|own| own.as_str() == word)
    }

    /// Returns the word of the file formats and of a `var` line.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Int => "int",
        }
    }
}

impl VectorSize {
    /// Limits of the firmware.
    pub const MIN: u8 = 2;
    pub const MAX: u8 = 16;

    /// Checks a size; `None` outside of the limits.
    pub fn new(size: u8) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&size)
            .then_some(Self(size))
    }

    /// Returns the number of values.
    pub fn get(self) -> u8 {
        self.0
    }
}

impl fmt::Display for VectorSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl LinkType {
    /// Every type of a link without a size.
    pub const ALL: [Self; 5] = [
        Self::Value(ValueType::Float),
        Self::Value(ValueType::Bool),
        Self::Value(ValueType::Int),
        Self::Arming,
        Self::Heartbeat,
    ];

    /// Words of [`ALL`](Self::ALL), in its order.
    pub const WORDS: [&'static str; 5] = {
        let mut words = [""; 5];
        let mut index = 0;
        while index < words.len() {
            words[index] = Self::ALL[index].as_str();
            index += 1;
        }
        words
    };

    /// Returns the type of a word; `None` for another word.
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|own| own.as_str() == word)
    }

    /// Returns the word of the module file, which a vector shares with the type
    /// of its values.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Value(value_type) => value_type.as_str(),
            Self::Floats(_) => ValueType::Float.as_str(),
            Self::Arming => "arming",
            Self::Heartbeat => "heartbeat",
        }
    }

    /// Returns the size; `None` for a type without one.
    pub fn size(self) -> Option<VectorSize> {
        match self {
            Self::Floats(size) => Some(size),
            Self::Value(_) | Self::Arming | Self::Heartbeat => None,
        }
    }

    /// Returns the vector of values of this type; `None` for a type that has none.
    pub fn with_size(self, size: VectorSize) -> Option<Self> {
        (self == Self::Value(ValueType::Float)).then_some(Self::Floats(size))
    }

    /// Returns the name of the module that belongs between a source of the type
    /// `source` and a reader of this type. A module that grants a permit without
    /// the usual safeguards is never the answer.
    pub fn converter(self, source: Self) -> Option<&'static str> {
        match (source, self) {
            (Self::Value(ValueType::Bool), Self::Arming) => Some("arming_gate"),
            (Self::Arming, Self::Value(ValueType::Bool)) => Some("arming_to_bool"),
            (Self::Value(ValueType::Bool), Self::Heartbeat) => Some("heartbeat_source_gated"),
            (Self::Heartbeat, Self::Value(ValueType::Bool)) => Some("heartbeat_monitor"),
            _ => None,
        }
    }
}

impl From<ValueType> for LinkType {
    fn from(value_type: ValueType) -> Self {
        Self::Value(value_type)
    }
}

impl Class {
    /// Every class.
    pub const ALL: [Self; 1] = [Self::Dangerous];

    /// Returns the word of the module file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dangerous => "dangerous",
        }
    }
}

impl fmt::Display for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for LinkType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())?;
        match self.size() {
            Some(size) => write!(f, " size {size}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for ValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for PeripheralFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => f.write_str("any"),
            Self::Only(interface) => interface.fmt(f),
        }
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::In => "in",
            Self::Out => "out",
        })
    }
}

/// Module types, by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Modules {
    modules: BTreeMap<String, Module>,
}

impl Modules {
    /// Returns the module type `name`.
    pub fn get(&self, name: &str) -> Option<&Module> {
        self.modules.get(name)
    }

    /// Returns the module types, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &Module> {
        self.modules.values()
    }

    /// Returns whether there are no module types.
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Returns whether the firmware refuses a module in a schedule of an earlier stage, except by
    /// an argument with a mark. Every such firmware has the module `sch_decim`, whose argument has
    /// one. A firmware without any mark is older and takes each schedule.
    pub fn confines_stages(&self) -> bool {
        let mut arguments = self.iter().flat_map(|module| &module.arguments);
        arguments.any(|argument| argument.kind.takes_any_stage())
    }

    /// Returns the module types that name a block of the module type `name` in an argument,
    /// sorted by name.
    pub fn naming(&self, name: &str) -> impl Iterator<Item = &Module> {
        self.iter().filter(move |module| {
            let mut arguments = module.arguments.iter();
            arguments.any(|argument| {
                matches!(&argument.kind, ArgumentKind::Instance { module } if module == name)
            })
        })
    }

    /// Adds a module type. Returns the one that has its name already.
    pub(crate) fn insert(&mut self, module: Module) -> Result<(), &Module> {
        use std::collections::btree_map::Entry;
        match self.modules.entry(module.name.clone()) {
            Entry::Occupied(entry) => Err(entry.into_mut()),
            Entry::Vacant(entry) => {
                entry.insert(module);
                Ok(())
            }
        }
    }
}

/// Version of a module file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Version {
    One,
    /// Adds the types `arming` and `heartbeat`, the properties `size`, `list` and `unit`, those of a
    /// peripheral for shared hardware, `any_stage` of a schedule, `instance` of a string,
    /// `privileged` of a module, and the nodes `class`, `warning` and `symbol`.
    Two,
}

impl Version {
    /// Returns the version that a format node gives, which the reader has checked.
    fn of(header: &Node) -> Self {
        match property(header, "version").map(|version| integer(&version.value)) {
            Some(Some(1)) => Self::One,
            _ => Self::Two,
        }
    }

    /// Reports an item that a file of version 1 cannot have. Returns whether the
    /// version has it.
    fn has(self, reader: &mut Reader<'_>, span: Option<Span>, item: &str) -> bool {
        if self == Self::One {
            let headline = format!("Unexpected {item} in version 1, expected version 2");
            reader.error(span, SCHEMA, headline);
        }
        self == Self::Two
    }
}

/// Reads a module description file. Without `units`, the names of quantities
/// are not checked.
pub(super) fn read(
    file: &ParsedFile<'_>,
    units: Option<&Units>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Module>> {
    file.read(Format::Modules, errors, |reader, header, nodes| {
        let version = Version::of(header);
        let errors = reader.error_count();
        let mut modules = Vec::new();
        let mut names = BTreeSet::new();
        for node in nodes {
            if node.name().value.as_str() != "module" {
                reader.unknown_node(node);
            } else if let Some(module) = module(reader, node, version, units) {
                if !names.insert(module.name.clone()) {
                    reader.duplicate(node.name().span, "module", &module.name);
                }
                modules.push(module);
            }
        }
        if nodes.is_empty() {
            reader.missing_node(header, "module");
        }
        // A module with an error may be the one that an argument names.
        if reader.error_count() == errors {
            check_instances(reader, nodes, &modules);
        }
        Some(modules)
    })
}

fn module(
    reader: &mut Reader<'_>,
    node: &Node,
    version: Version,
    units: Option<&Units>,
) -> Option<Module> {
    const CHILDREN: [&str; 6] = ["doc", "class", "warning", "symbol", "arg", "output"];
    let errors = reader.error_count();
    let name = reader.arguments(node).map(|[value]| value);
    let identifier = name.and_then(|value| reader.identifier(value));
    reader.properties(node, &["privileged"]);
    check_privileged(reader, node, version);
    reader.children(node, &CHILDREN);
    let doc = reader.doc(node);
    reader.order(node, &CHILDREN);
    let class = class(reader, node, version);
    let warning = warning(reader, node, version);
    let symbols = symbols(reader, node, version);

    let mut arguments: Vec<Argument> = Vec::new();
    let mut bound = BTreeSet::new();
    let has_kind = |kind| {
        let children = node.children().iter();
        children.filter(move |child| child.name().value.as_str() == kind)
    };
    let before_arguments = reader.error_count();
    for child in has_kind("arg") {
        let mut item = Item::new(child, version, units, &mut bound);
        if let Some(argument) = item.argument(reader) {
            if arguments.iter().any(|a| a.name == argument.name) {
                reader.duplicate(child.name().span, "arg", &argument.name);
            }
            if let Some(list) = arguments.iter().find(|a| a.kind.least().is_some()) {
                let headline = format!("Unexpected arg {} after list {}", argument.name, list.name);
                reader.node_error(child, SCHEMA, headline);
            }
            arguments.push(argument);
        }
    }
    if reader.error_count() == before_arguments {
        check_rates(reader, has_kind("arg"), &arguments);
    }
    // An argument with an error may be the one that binds a variable.
    let is_bound_known = reader.error_count() == before_arguments;

    let mut outputs: Vec<Output> = Vec::new();
    // Variables of each output, in the order of the file.
    let mut used = Vec::new();
    for child in has_kind("output") {
        let mut variables = BTreeSet::new();
        let mut item = Item::new(child, version, units, &mut variables);
        if let Some(output) = item.output(reader) {
            if outputs.iter().any(|o| o.name == output.name) {
                reader.duplicate(child.name().span, "output", &output.name);
            }
            outputs.push(output);
        }
        let quantity = property(child, "quantity");
        let text = quantity.as_ref().and_then(|value| value.value.as_text());
        // An output that is the variable alone declares it. In any other
        // expression, a letter without an argument is more likely a mistake.
        if text.is_some_and(|text| text.len() == 1) {
            bound.extend(&variables);
        }
        used.push((quantity.and_then(|value| value.span), variables));
    }
    if is_bound_known {
        for (quantity, variables) in used {
            for variable in variables.difference(&bound) {
                reader.error(quantity, QUANTITY, format!("Unbound variable {variable}"));
            }
        }
    }
    if reader.error_count() > errors {
        return None;
    }
    Some(Module {
        name: identifier?,
        doc: doc?,
        class,
        warning,
        symbols,
        arguments,
        outputs,
        location: reader.location(name?),
    })
}

/// Checks `privileged`, which selects the memory of the module on the device. The tools have no use
/// for its value.
fn check_privileged(reader: &mut Reader<'_>, module: &Node, version: Version) {
    if let Some(value) = property(module, "privileged")
        && version.has(reader, value.span, "privileged")
    {
        reader.bool(&value);
    }
}

/// Checks that each `instance` is the name of another module of the file. `modules` are those of
/// `nodes`, in their order.
///
/// The compiler writes the lines of the naming blocks after all others of the stage. That is
/// valid only for blocks without a place in the execution order that no block names.
fn check_instances(reader: &mut Reader<'_>, nodes: &[Node], modules: &[Module]) {
    for (node, module) in nodes.iter().zip(modules) {
        for argument in node.children() {
            let Some(instance) = property(argument, "instance") else {
                continue;
            };
            let shown = crate::reader::show(&instance.value);
            let name = identifier(&instance.value);
            let named = modules.iter().find(|own| Some(&own.name) == name.as_ref());
            let headline = match named {
                Some(named) if named.name != module.name => {
                    if named.names_blocks() {
                        format!("Invalid instance {shown}, has argument with instance")
                    } else if module.runs_on_schedule() {
                        format!("Unexpected instance in {}, runs on schedule", module.name)
                    } else {
                        continue;
                    }
                }
                _ => format!("Invalid instance {shown}, expected another module of the file"),
            };
            reader.error(instance.span, REFERENCE, headline);
        }
    }
}

fn class(reader: &mut Reader<'_>, module: &Node, version: Version) -> Option<Class> {
    let node = reader.at_most_one(module, "class")?;
    if !version.has(reader, node.name().span, "class") {
        return None;
    }
    let value = reader.lone_argument(node)?;
    reader.keyword(value, &Class::ALL.map(|class| (class.as_str(), class)))
}

fn warning(reader: &mut Reader<'_>, module: &Node, version: Version) -> Option<String> {
    let node = reader.at_most_one(module, "warning")?;
    if !version.has(reader, node.name().span, "warning") {
        return None;
    }
    let value = reader.lone_argument(node)?;
    let text = reader.filled_text(value, "warning")?;
    // A dialog or a terminal can also break a line at the separators of Unicode.
    let is_control = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    if text.contains(is_control) {
        let headline = "Unexpected control character in warning".to_owned();
        reader.error(value.span, SCHEMA, headline);
        return None;
    }
    Some(text)
}

fn symbols(reader: &mut Reader<'_>, module: &Node, version: Version) -> Option<SymbolNames> {
    let nodes = module.children().iter();
    let mut nodes = nodes.filter(|child| child.name().value.as_str() == "symbol");
    let first = nodes.clone().next()?;
    if !version.has(reader, first.name().span, "symbol") {
        return None;
    }
    let (mut otherwise, mut param) = (None, None);
    let errors = reader.error_count();
    for node in nodes.by_ref() {
        let name = reader.arguments(node).map(|[value]| value);
        reader.properties(node, &["when"]);
        reader.children(node, &[]);
        let links = match property(node, "when") {
            Some(value) => reader.keyword(&value, &[("param", ParamLinks::One)]),
            None => Some(ParamLinks::Other),
        };
        let name = name.and_then(|value| {
            Some(SymbolName {
                name: reader.identifier(value)?,
                location: reader.location(value),
            })
        });
        let Some(links) = links else {
            continue;
        };
        let (place, case) = match links {
            ParamLinks::One => (&mut param, "with when=param"),
            ParamLinks::Other => (&mut otherwise, "without when"),
        };
        if place.is_some() {
            reader.node_error(node, SCHEMA, format!("Duplicate symbol {case}"));
        }
        *place = Some(name);
    }
    if otherwise.is_none() && reader.error_count() == errors {
        let headline = "Missing symbol without when".to_owned();
        reader.node_error(first, SCHEMA, headline);
    }
    Some(SymbolNames {
        otherwise: otherwise??,
        param: param.flatten(),
    })
}

/// Checks that the rate of each timer is a number or the name of an int of the module.
fn check_rates<'n>(
    reader: &mut Reader<'_>,
    nodes: impl Iterator<Item = &'n Node>,
    arguments: &[Argument],
) {
    for (node, argument) in nodes.zip(arguments) {
        let ArgumentKind::Peripheral {
            request: PeripheralRequest::Pwm(Some(pulses)),
            ..
        } = &argument.kind
        else {
            continue;
        };
        let Some(PulseRate::Argument { name, .. }) = &pulses.rate else {
            continue;
        };
        let is_given = |kind: &ArgumentKind| {
            matches!(kind, ArgumentKind::Const(Constant::Int { omission, .. })
                if !matches!(omission, Omission::Dash))
        };
        if !arguments
            .iter()
            .any(|a| a.name == *name && is_given(&a.kind))
        {
            let rate = property(node, "rate");
            let headline = format!("Invalid rate {name}, expected number or int constant");
            reader.error(rate.and_then(|value| value.span), REFERENCE, headline);
        }
    }
}

/// Reads the number of values of a vector.
fn vector_size(reader: &mut Reader<'_>, value: &Spanned<Value>) -> Option<VectorSize> {
    let size = integer(&value.value).and_then(|size| u8::try_from(size).ok());
    let size = size.and_then(VectorSize::new);
    if size.is_none() {
        let code = match value.value {
            Value::Integer(_) => RANGE,
            _ => SCHEMA,
        };
        let (min, max) = (VectorSize::MIN, VectorSize::MAX);
        let shown = crate::reader::show(&value.value);
        let headline = format!("Invalid size {shown}, expected {min} to {max}");
        reader.error(value.span, code, headline);
    }
    size
}

/// Reads the least number of links of a list.
fn least(reader: &mut Reader<'_>, value: &Spanned<Value>) -> Option<Least> {
    match (integer(&value.value), &value.value) {
        (Some(0), _) => Some(Least::Zero),
        (Some(1), _) => Some(Least::One),
        (_, invalid) => {
            let code = match invalid {
                Value::Integer(_) => RANGE,
                _ => SCHEMA,
            };
            let shown = crate::reader::show(invalid);
            reader.error(
                value.span,
                code,
                format!("Invalid list {shown}, expected 0 or 1"),
            );
            None
        }
    }
}

/// Reads a number above 0.
fn positive(reader: &mut Reader<'_>, value: &Spanned<Value>, key: &str) -> Option<Rate> {
    let number = Rate::new(reader.number(value)?);
    if number.is_none() {
        let shown = crate::reader::show(&value.value);
        let headline = format!("Invalid value {shown} of {key}, expected above 0");
        reader.error(value.span, RANGE, headline);
    }
    number
}

/// `arg` or `output` node of a module.
struct Item<'n> {
    node: &'n Node,
    version: Version,
    units: Option<&'n Units>,
    /// Collects the variables of the quantity, as they are written.
    variables: &'n mut BTreeSet<char>,
}

/// Kinds of the property `kind`.
#[derive(Clone, Copy)]
enum Kind {
    Peripheral,
    Scheduler,
    Link,
    Const,
    String,
}

const KINDS: [(&str, Kind); 5] = [
    ("peripheral", Kind::Peripheral),
    ("scheduler", Kind::Scheduler),
    ("link", Kind::Link),
    ("const", Kind::Const),
    ("string", Kind::String),
];

const FILTERS: [(&str, PeripheralFilter); 5] = [
    ("any", PeripheralFilter::Any),
    ("gpio", PeripheralFilter::Only(InterfaceType::Gpio)),
    ("serial", PeripheralFilter::Only(InterfaceType::Serial)),
    ("pwm", PeripheralFilter::Only(InterfaceType::Pwm)),
    ("spi", PeripheralFilter::Only(InterfaceType::Spi)),
];

const DIRECTIONS: [(&str, Direction); 2] = [("in", Direction::In), ("out", Direction::Out)];

impl<'n> Item<'n> {
    fn new(
        node: &'n Node,
        version: Version,
        units: Option<&'n Units>,
        variables: &'n mut BTreeSet<char>,
    ) -> Self {
        Self {
            node,
            version,
            units,
            variables,
        }
    }

    fn argument(&mut self, reader: &mut Reader<'_>) -> Option<Argument> {
        let (name, doc) = self.head(reader);
        let kind = self.kind(reader);
        let name = name?;
        Some(Argument {
            location: reader.location(name),
            name: name.value.as_text()?.into_owned(),
            doc: doc?,
            kind: kind?,
        })
    }

    fn output(&mut self, reader: &mut Reader<'_>) -> Option<Output> {
        let (name, doc) = self.head(reader);
        let allowed = ["type", "size", "quantity", "unit", "min", "max"];
        reader.properties(self.node, &allowed);
        let signal = self.signal(reader);
        let name = name?;
        Some(Output {
            location: reader.location(name),
            name: name.value.as_text()?.into_owned(),
            doc: doc?,
            signal: signal?,
        })
    }

    /// Reads the name and the documentation.
    fn head(&self, reader: &mut Reader<'_>) -> (Option<&'n Spanned<Value>>, Option<String>) {
        let name = reader.arguments(self.node).map(|[value]| value);
        let name = name.filter(|value| reader.identifier(value).is_some());
        reader.children(self.node, &["doc"]);
        (name, reader.doc(self.node))
    }

    fn property<T: Copy>(
        &self,
        reader: &mut Reader<'_>,
        key: &str,
        table: &[(&str, T)],
    ) -> Option<T> {
        let value = reader.required(self.node, key)?;
        reader.keyword(&value, table)
    }

    fn kind(&mut self, reader: &mut Reader<'_>) -> Option<ArgumentKind> {
        let node = self.node;
        // Which properties are valid depends on the kind.
        let kind = self.property(reader, "kind", &KINDS)?;
        let optional = match property(node, "optional") {
            Some(value) => reader.bool(&value),
            None => Some(false),
        };
        Some(match kind {
            Kind::Peripheral => {
                let allowed = ["kind", "type", "optional", "rate", "factor", "mode", "edge"];
                reader.properties(node, &allowed);
                ArgumentKind::Peripheral {
                    request: self.request(reader)?,
                    optional: optional?,
                }
            }
            Kind::Scheduler => {
                reader.properties(node, &["kind", "dir", "rate", "any_stage", "optional"]);
                ArgumentKind::Schedule {
                    port: self.schedule_port(reader)?,
                    optional: optional?,
                }
            }
            Kind::String => {
                reader.properties(node, &["kind", "instance", "optional"]);
                match property(node, "instance") {
                    Some(module) => self.instance(reader, &module, optional?)?,
                    None => ArgumentKind::Text {
                        optional: optional?,
                    },
                }
            }
            Kind::Link => {
                let allowed = [
                    "kind",
                    "type",
                    "size",
                    "quantity",
                    "unit",
                    "min",
                    "max",
                    "downsample",
                    "optional",
                    "list",
                ];
                reader.properties(node, &allowed);
                let downsample = match property(node, "downsample") {
                    Some(value) => reader.bool(&value),
                    None => Some(false),
                };
                let is_plain = downsample != Some(true)
                    || property(node, "size").is_none()
                    || self.has_none_beside_size(reader, &["downsample"]);
                let presence = self.presence(reader, optional);
                let signal = self.signal(reader)?;
                if !is_plain {
                    return None;
                }
                ArgumentKind::Link {
                    signal,
                    downsample: downsample?,
                    presence: presence?,
                }
            }
            Kind::Const => {
                let allowed = [
                    "kind", "type", "quantity", "unit", "min", "max", "default", "optional",
                ];
                reader.properties(node, &allowed);
                ArgumentKind::Const(self.constant(reader, optional)?)
            }
        })
    }

    /// Reads the module whose blocks a string names. [`check_instances`] looks for the module.
    fn instance(
        &self,
        reader: &mut Reader<'_>,
        module: &Spanned<Value>,
        is_optional: bool,
    ) -> Option<ArgumentKind> {
        if !self.version.has(reader, module.span, "instance") {
            return None;
        }
        let name = reader.identifier(module)?;
        if is_optional {
            let headline = format!("Unexpected optional beside instance of {}", self.shown());
            reader.error(module.span, SCHEMA, headline);
            return None;
        }
        Some(ArgumentKind::Instance { module: name })
    }

    /// Reads the type of a peripheral and what the module asks of it.
    fn request(&self, reader: &mut Reader<'_>) -> Option<PeripheralRequest> {
        let filter = self.property(reader, "type", &FILTERS)?;
        let own: &[&str] = match filter {
            PeripheralFilter::Only(InterfaceType::Pwm) => &["rate", "factor", "mode"],
            PeripheralFilter::Only(InterfaceType::Gpio) => &["edge"],
            PeripheralFilter::Any
            | PeripheralFilter::Only(InterfaceType::Serial | InterfaceType::Spi) => &[],
        };
        let mut is_valid = true;
        for key in ["rate", "factor", "mode", "edge"] {
            let Some(value) = property(self.node, key) else {
                continue;
            };
            if !self.version.has(reader, value.span, key) {
                is_valid = false;
            } else if !own.contains(&key) {
                let headline = format!("Unexpected {key} on type {filter} of {}", self.shown());
                reader.error(value.span, SCHEMA, headline);
                is_valid = false;
            }
        }
        if !is_valid {
            return None;
        }
        Some(match filter {
            PeripheralFilter::Any => PeripheralRequest::Any,
            PeripheralFilter::Only(InterfaceType::Serial) => PeripheralRequest::Serial,
            PeripheralFilter::Only(InterfaceType::Spi) => PeripheralRequest::Spi,
            PeripheralFilter::Only(InterfaceType::Gpio) => PeripheralRequest::Gpio {
                edge: match property(self.node, "edge") {
                    Some(value) => reader.bool(&value)?,
                    None => false,
                },
            },
            PeripheralFilter::Only(InterfaceType::Pwm) => {
                PeripheralRequest::Pwm(self.pulses(reader)?)
            }
        })
    }

    /// Reads the rate and the mode of a timer. The outer `None` is an error.
    #[expect(clippy::option_option, reason = "an error is no missing property")]
    fn pulses(&self, reader: &mut Reader<'_>) -> Option<Option<PulseRequest>> {
        let factor = property(self.node, "factor");
        let rate = property(self.node, "rate");
        let rate = match (rate, factor) {
            (Some(rate), factor) if matches!(rate.value, Value::Text(_)) => {
                let factor = match factor {
                    Some(factor) => positive(reader, &factor, "factor")?,
                    None => Rate(1.0),
                };
                Some(PulseRate::Argument {
                    name: reader.identifier(&rate)?,
                    factor,
                })
            }
            (_, Some(factor)) => {
                let headline = "Unexpected factor without rate from argument".to_owned();
                reader.error(factor.span, SCHEMA, headline);
                return None;
            }
            (Some(rate), None) => Some(PulseRate::Fixed(positive(reader, &rate, "rate")?)),
            (None, None) => None,
        };
        let capture = match property(self.node, "mode") {
            Some(value) => Some(reader.keyword(&value, &[("capture", PulseMode::Capture)])?),
            None => None,
        };
        let is_told = rate.is_some() || capture.is_some();
        Some(is_told.then_some(PulseRequest {
            rate,
            mode: capture.unwrap_or(PulseMode::Output),
        }))
    }

    /// Reads the number of links. `optional` is `None` for a property with an error.
    fn presence(&self, reader: &mut Reader<'_>, optional: Option<bool>) -> Option<Presence> {
        let Some(list) = property(self.node, "list") else {
            return optional.map(Presence::of);
        };
        if !self.version.has(reader, list.span, "list") {
            return None;
        }
        let least = least(reader, &list);
        if optional? {
            let headline = format!("Unexpected optional beside list of {}", self.shown());
            let optional = property(self.node, "optional");
            reader.error(optional.and_then(|value| value.span), SCHEMA, headline);
            return None;
        }
        least.map(Presence::List)
    }

    /// Reads the direction of a schedule, with the mark that only `dir=in` has and the rate
    /// that only a source has.
    fn schedule_port(&self, reader: &mut Reader<'_>) -> Option<SchedulePort> {
        let direction = self.property(reader, "dir", &DIRECTIONS)?;
        let any_stage = match (direction, property(self.node, "any_stage")) {
            (_, None) => false,
            (Direction::In, Some(value)) => {
                if !self.version.has(reader, value.span, "any_stage") {
                    return None;
                }
                reader.bool(&value)?
            }
            (Direction::Out, Some(value)) => {
                let headline = format!("Unexpected any_stage on dir=out {}", self.shown());
                reader.error(value.span, SCHEMA, headline);
                return None;
            }
        };
        let rate = property(self.node, "rate");
        match (direction, rate) {
            (Direction::In, None) => Some(SchedulePort::In { any_stage }),
            (Direction::In, Some(value)) => {
                let headline = format!("Unexpected rate on dir=in {}", self.shown());
                reader.error(value.span, SCHEMA, headline);
                None
            }
            (Direction::Out, None) => Some(SchedulePort::Out { rate: None }),
            (Direction::Out, Some(value)) => {
                let rate = positive(reader, &value, "rate")?;
                Some(SchedulePort::Out { rate: Some(rate) })
            }
        }
    }

    /// Reads type, size, quantity and range of a link or an output.
    fn signal(&mut self, reader: &mut Reader<'_>) -> Option<Signal> {
        let word = reader.required(self.node, "type")?;
        let known = word.value.as_text().as_deref().and_then(LinkType::parse);
        let Some(link_type) = known else {
            // The word can also be a type of a firmware that is newer than this program.
            let headline = format!(
                "Unknown link type {}, expected {} or newer tools",
                show(&word.value),
                LinkType::WORDS.join(", ")
            );
            reader.error(word.span, SCHEMA, headline);
            return None;
        };
        let Some(size) = property(self.node, "size") else {
            return self.single(reader, link_type);
        };
        if !self.version.has(reader, size.span, "size") {
            return None;
        }
        if link_type != LinkType::Value(ValueType::Float) {
            let headline = format!("Unexpected size on {link_type} {}", self.shown());
            reader.error(size.span, SCHEMA, headline);
            self.single(reader, link_type);
            return None;
        }
        let size = vector_size(reader, &size);
        let is_plain = self.has_none_beside_size(reader, &["min", "max"]);
        let quantity = self.measure(reader);
        let (size, quantity) = (size?, quantity?);
        is_plain.then_some(Signal::Floats { size, quantity })
    }

    /// Reports the properties of `keys`, which a vector does not have. Returns
    /// whether there are none.
    fn has_none_beside_size(&self, reader: &mut Reader<'_>, keys: &[&str]) -> bool {
        let mut is_valid = true;
        for (key, _) in self.node.props() {
            let key_text = key.value.as_str();
            if keys.contains(&key_text) {
                let headline = format!("Unexpected {key_text} beside size of {}", self.shown());
                reader.error(key.span, SCHEMA, headline);
                is_valid = false;
            }
        }
        is_valid
    }

    /// Reads quantity and range of a value of a type without a size.
    fn single(&mut self, reader: &mut Reader<'_>, link_type: LinkType) -> Option<Signal> {
        match link_type {
            LinkType::Value(ValueType::Float) => {
                self.numeric(reader, Self::measure).map(Signal::Float)
            }
            LinkType::Value(ValueType::Int) => {
                self.numeric(reader, Self::int_quantity).map(Signal::Int)
            }
            LinkType::Value(ValueType::Bool) => {
                self.has_no_quantity(reader, "bool").then_some(Signal::Bool)
            }
            LinkType::Arming => self.valueless(reader, link_type, Signal::Arming),
            LinkType::Heartbeat => self.valueless(reader, link_type, Signal::Heartbeat),
            // No word of the file stands for a vector alone.
            LinkType::Floats(_) => None,
        }
    }

    /// Reads a link of a type of version 2 that has no value.
    fn valueless(
        &self,
        reader: &mut Reader<'_>,
        link_type: LinkType,
        signal: Signal,
    ) -> Option<Signal> {
        let key = property(self.node, "type").and_then(|value| value.span);
        let is_known = (self.version).has(reader, key, &format!("type {link_type}"));
        let is_plain = self.has_no_quantity(reader, link_type.as_str());
        (is_known && is_plain).then_some(signal)
    }

    /// Reports the properties of a number on an item of another type. Returns
    /// whether there are none.
    fn has_no_quantity(&self, reader: &mut Reader<'_>, kind: &str) -> bool {
        let mut is_valid = true;
        for (key, _) in self.node.props() {
            let key_text = key.value.as_str();
            if matches!(key_text, "quantity" | "unit" | "min" | "max") {
                let headline = format!("Unexpected {key_text} on {kind} {}", self.shown());
                reader.error(key.span, SCHEMA, headline);
                is_valid = false;
            }
        }
        is_valid
    }

    /// Reads the quantity with `read`, and the range.
    fn numeric<T: Number, Q>(
        &mut self,
        reader: &mut Reader<'_>,
        read: impl FnOnce(&mut Self, &mut Reader<'_>) -> Option<Q>,
    ) -> Option<Numeric<T, Q>> {
        let quantity = read(self, reader);
        let range = self.range(reader);
        Some(Numeric {
            quantity: quantity?,
            range: range?,
        })
    }

    /// Returns the place of the property `unit`.
    fn unit_key(&self) -> Option<Option<Span>> {
        let mut keys = self.node.props().map(|(key, _)| key);
        let key = keys.find(|key| key.value.as_str() == "unit");
        key.map(|key| key.span)
    }

    /// Reads the quantity of a float and its unit.
    fn measure(&mut self, reader: &mut Reader<'_>) -> Option<Measure> {
        let quantity = self.quantity(reader);
        let Some(key) = self.unit_key() else {
            return quantity.map(Measure::Quantity);
        };
        if !self.version.has(reader, key, "unit") {
            return None;
        }
        let unit = property(self.node, "unit");
        let unit = unit.and_then(|value| reader.keyword(&value, DisplayUnit::TABLE));
        let (quantity, unit) = (quantity?, unit?);
        let shown = quantity.to_string();
        let measure = Measure::new(quantity, Some(unit));
        if measure.is_none() {
            let item = self.shown();
            let headline = format!(
                "Unexpected unit beside quantity {shown} of {item}, expected {ANGULAR_VELOCITY}"
            );
            reader.error(key, SCHEMA, headline);
        }
        measure
    }

    /// Reads the quantity of an int, which has no unit of its own.
    fn int_quantity(&mut self, reader: &mut Reader<'_>) -> Option<Quantity> {
        let quantity = self.quantity(reader);
        if let Some(key) = self.unit_key() {
            let headline = format!("Unexpected unit on int {}", self.shown());
            reader.error(key, SCHEMA, headline);
            return None;
        }
        quantity
    }

    fn quantity(&mut self, reader: &mut Reader<'_>) -> Option<Quantity> {
        let value = &reader.required(self.node, "quantity")?;
        let factors = reader.parse("quantity", value, |v| factors(&v.as_text()?))?;
        let mut is_known = true;
        for (factor, _) in &factors {
            match factor {
                Factor::Variable(letter) => {
                    self.variables.insert(*letter);
                }
                Factor::Named(name) => {
                    if self.units.is_some_and(|units| units.get(name).is_none()) {
                        reader.error(value.span, REFERENCE, format!("Unknown quantity {name}"));
                        is_known = false;
                    }
                }
            }
        }
        is_known.then(|| factors.into_iter().collect())
    }

    fn range<T: Number>(&self, reader: &mut Reader<'_>) -> Option<Bounds<T>> {
        // `None` for a limit with an error.
        let mut limit = |key| match property(self.node, key) {
            Some(value) => reader.number(&value).map(Some),
            None => Some(None),
        };
        let (min, max) = (limit("min"), limit("max"));
        let range = Bounds {
            min: min?,
            max: max?,
        };
        if range.is_empty() {
            let headline = format!("Invalid range {range} of {}", self.shown());
            let min = property(self.node, "min");
            reader.error(min.and_then(|value| value.span), RANGE, headline);
            return None;
        }
        Some(range)
    }

    /// Reads type, quantity, range and default of a constant. `optional` is
    /// `None` for a property with an error.
    fn constant(&mut self, reader: &mut Reader<'_>, optional: Option<bool>) -> Option<Constant> {
        let types = ValueType::ALL.map(|value_type| (value_type.as_str(), value_type));
        Some(match self.property(reader, "type", &types)? {
            ValueType::Float => {
                let numeric = self.numeric(reader, Self::measure)?;
                Constant::Float {
                    omission: self.omission(reader, optional?, |item, reader, value| {
                        item.default(reader, value, &numeric)
                    })?,
                    numeric,
                }
            }
            ValueType::Int => {
                let numeric = self.numeric(reader, Self::int_quantity)?;
                Constant::Int {
                    omission: self.omission(reader, optional?, |item, reader, value| {
                        item.default(reader, value, &numeric)
                    })?,
                    numeric,
                }
            }
            ValueType::Bool => {
                if !self.has_no_quantity(reader, "bool") {
                    return None;
                }
                let read = |_: &Self, reader: &mut Reader<'_>, value: &_| reader.bool(value);
                Constant::Bool {
                    omission: self.omission(reader, optional?, read)?,
                }
            }
        })
    }

    /// Reads the default, which an optional constant cannot have, with `read`.
    fn omission<'s, T>(
        &self,
        reader: &mut Reader<'s>,
        optional: bool,
        read: impl FnOnce(&Self, &mut Reader<'s>, &Spanned<Value>) -> Option<T>,
    ) -> Option<Omission<T>> {
        match property(self.node, "default") {
            Some(value) if optional => {
                let headline = format!("Unexpected default on optional {}", self.shown());
                reader.error(value.span, SCHEMA, headline);
                None
            }
            Some(value) => read(self, reader, &value).map(Omission::Default),
            None if optional => Some(Omission::Dash),
            None => Some(Omission::Invalid),
        }
    }

    /// Reads the default of a number.
    fn default<T: Number, Q>(
        &self,
        reader: &mut Reader<'_>,
        value: &Spanned<Value>,
        numeric: &Numeric<T, Q>,
    ) -> Option<T> {
        let number = reader.number(value)?;
        if !numeric.range.contains(number) {
            reader.outside(&self.name(), value, &numeric.range);
            return None;
        }
        Some(number)
    }

    fn name(&self) -> String {
        let name = self.node.args().next();
        name.map_or_else(String::new, |name| crate::reader::show(&name.value))
    }

    /// Returns the node as messages name it: `arg gain`.
    fn shown(&self) -> String {
        format!("{} {}", self.node.name().value, self.name())
            .trim_end()
            .to_owned()
    }
}
