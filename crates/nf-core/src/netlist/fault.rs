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

//! Errors of a netlist.

use std::fmt;

use nf_kdl::{LineIndex, Shown, Span};

use super::{MAX_LINE_BYTES, MAX_VARS, MAX_WORDS, PRIORITY_COUNT, Version};
use crate::diagnostic::{Detail, Diagnostic, Severity};
use crate::reader::{HARDWARE, MODULE_WARNING};

/// Error or warning in a netlist. `Display` writes `[<code>]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub kind: FaultKind,
    /// Text at fault; its start is the position of the diagnostic.
    pub span: Span,
}

/// Condition of a [`Fault`]. `Display` writes the headline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaultKind {
    /// The loader takes such a byte as it is, but the format has only ASCII.
    NonAscii(u8),
    NulByte,
    LineTooLong,
    TooManyWords,
    UnknownInstruction(String),
    /// Counts of the words after the instruction.
    Arguments {
        found: usize,
        needed: usize,
    },
    NotInStage,
    IncInStage,
    BeginInStage,
    BadStageName,
    BadVersion(String),
    DuplicateStage(String),
    EndMismatch {
        found: String,
        open: String,
    },
    MissingEnd(String),
    BadInt(String),
    BadFloat(String),
    BadBool(String),
    Priority(i32),
    DuplicateSchedule(String),
    UnknownVarType(String),
    BadVarName,
    DuplicateVar(String),
    TooManyVars,
    /// The value of a `var` line that is outside its range.
    Range(String),
    QueueFull,
    /// The file includes itself, directly or not: the load never ends.
    RecursiveInclude(String),
    CannotRead(String),
    /// The firmware does not accept a stage of this version.
    UnsupportedVersion {
        found: String,
        firmware: Version,
    },
    UnknownPeripheral(String),
    BadResource(String),
    /// Module type that the firmware does not have.
    UnknownModule(String),
    /// Peripheral tag without a `per` line.
    UnknownTag(String),
    /// The module takes another type of peripheral than this instance.
    PeripheralType(String),
    /// Another module or argument uses the instance, under this tag or another one.
    PeripheralBusy(String),
    /// Another module or argument uses the resource.
    ResourceBusy(String),
    /// Hardware that the peripheral shares with others cannot do what both modules ask,
    /// which the firmware reports with other words: the headline.
    SharedHardware(String),
    UnknownSchedule(String),
    ScheduleHasSource(String),
    /// The line closes a circle of schedules that follow each other: none of them would run.
    ScheduleFollowsItself(String),
    /// The module runs only in schedules of its own stage.
    ScheduleOfOtherStage(String),
    /// No module drives the schedule when its stage ends.
    NoPeriod(String),
    DuplicateSource(String),
    BadLinkName(String),
    UnknownLink(String),
    LinkType(String),
    /// Output of a type that a module converts to that of the argument, which the
    /// firmware reports as [`LinkType`](Self::LinkType).
    MissingConverter {
        link: String,
        module: &'static str,
    },
    /// Constant outside the range of the module description, which the
    /// firmware does not know.
    ConstantRange {
        value: String,
        argument: String,
        range: String,
    },
    /// The module has a warning, which the firmware does not know: the headline.
    ModuleWarning(String),
}

impl FaultKind {
    /// Returns the weight of the condition.
    pub fn severity(&self) -> Severity {
        match self {
            Self::ModuleWarning(_) => Severity::Warning,
            _ => Severity::Error,
        }
    }

    /// Returns the error code, without brackets.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NonAscii(_) => "encoding error",
            Self::CannotRead(_) => "io error",
            Self::DuplicateSource(_)
            | Self::BadLinkName(_)
            | Self::UnknownLink(_)
            | Self::LinkType(_)
            | Self::MissingConverter { .. } => "link error",
            Self::ModuleWarning(_) => MODULE_WARNING,
            Self::SharedHardware(_) => HARDWARE,
            Self::ConstantRange { .. } => "range error",
            _ => "config error",
        }
    }
}

impl fmt::Display for FaultKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonAscii(byte) => write!(f, "Invalid byte 0x{byte:02x}, expected ASCII"),
            Self::NulByte => f.write_str("NUL byte"),
            Self::LineTooLong => write!(f, "Line >{MAX_LINE_BYTES}B"),
            Self::TooManyWords => write!(f, "Words >{MAX_WORDS}"),
            Self::UnknownInstruction(word) => write!(f, "Unknown instr {}", Shown(word)),
            Self::Arguments { found, needed } => write!(f, "Args {found}, need {needed}"),
            Self::NotInStage => f.write_str("Not in stage"),
            Self::IncInStage => f.write_str("Inc in stage"),
            Self::BeginInStage => f.write_str("Begin in stage"),
            Self::BadStageName => f.write_str("Bad stage name"),
            Self::BadVersion(word) => write!(f, "Bad version {}", Shown(word)),
            Self::DuplicateStage(name) => write!(f, "Dup stage {}", Shown(name)),
            Self::EndMismatch { found, open } => {
                write!(f, "End {}, open {}", Shown(found), Shown(open))
            }
            Self::MissingEnd(name) => write!(f, "No end {}", Shown(name)),
            Self::BadInt(word) => write!(f, "Bad int {}", Shown(word)),
            Self::BadFloat(word) => write!(f, "Bad float {}", Shown(word)),
            Self::BadBool(word) => write!(f, "Bad bool {}", Shown(word)),
            Self::Priority(value) => write!(f, "Prio {value}, 0<=x<{PRIORITY_COUNT}"),
            Self::DuplicateSchedule(name) => write!(f, "Dup sch {}", Shown(name)),
            Self::UnknownVarType(word) => write!(f, "Unknown type {}", Shown(word)),
            Self::BadVarName => f.write_str("Bad var name"),
            Self::DuplicateVar(name) => write!(f, "Dup var {}", Shown(name)),
            Self::TooManyVars => write!(f, "Vars >{MAX_VARS}"),
            Self::Range(value) => write!(f, "Range {}", Shown(value)),
            Self::QueueFull => f.write_str("Inc queue full"),
            Self::RecursiveInclude(path) => write!(f, "Recursive inc {}", Shown(path)),
            Self::CannotRead(path) => write!(f, "Cannot read {}", Shown(path)),
            Self::UnsupportedVersion { found, firmware } => {
                write!(f, "Version {}, need {firmware}", Shown(found))
            }
            Self::UnknownPeripheral(name) => write!(f, "Unknown peripheral {}", Shown(name)),
            Self::BadResource(name) => write!(f, "Bad resource {}", Shown(name)),
            Self::UnknownModule(name) => write!(f, "Unknown type {}", Shown(name)),
            Self::UnknownTag(tag) => write!(f, "Unknown per {}", Shown(tag)),
            Self::PeripheralType(name) => write!(f, "Bad type {}", Shown(name)),
            Self::PeripheralBusy(name) => write!(f, "Peripheral busy {}", Shown(name)),
            Self::ResourceBusy(name) => write!(f, "Resource busy {}", Shown(name)),
            Self::UnknownSchedule(name) => write!(f, "Unknown sch {}", Shown(name)),
            Self::ScheduleHasSource(name) => write!(f, "Sch {} has source", Shown(name)),
            Self::ScheduleFollowsItself(name) => write!(f, "Sch {} follows itself", Shown(name)),
            Self::ScheduleOfOtherStage(name) => {
                write!(f, "Sch {} of other stage", Shown(name))
            }
            Self::NoPeriod(name) => write!(f, "No period {}", Shown(name)),
            Self::DuplicateSource(name) => write!(f, "Dup source {}", Shown(name)),
            Self::BadLinkName(link) => write!(f, "Bad name {}", Shown(link)),
            Self::UnknownLink(link) => write!(f, "Unknown {}", Shown(link)),
            Self::LinkType(link) => write!(f, "Bad type {}", Shown(link)),
            Self::MissingConverter { link, module } => {
                write!(f, "Bad type {}, need {module}", Shown(link))
            }
            Self::ModuleWarning(headline) | Self::SharedHardware(headline) => f.write_str(headline),
            Self::ConstantRange {
                value,
                argument,
                range,
            } => write!(
                f,
                "Invalid value {} of {argument}, range {range}",
                Shown(value)
            ),
        }
    }
}

impl Fault {
    /// Returns the diagnostic of the fault in the file `path`, whose text
    /// `index` covers.
    pub fn to_diagnostic(&self, path: &str, index: &LineIndex<'_>) -> Diagnostic {
        Diagnostic {
            path: path.to_owned(),
            position: index.position(self.span.start),
            severity: self.kind.severity(),
            code: self.kind.code(),
            headline: self.kind.to_string(),
            detail: match self.kind {
                FaultKind::ModuleWarning(_) => Detail::ModuleWarning,
                _ => Detail::None,
            },
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]: {}", self.kind.code(), self.kind)
    }
}

impl std::error::Error for Fault {}
