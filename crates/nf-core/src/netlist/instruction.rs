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

//! Typed instructions, and the checks of a single line.

use std::fmt;

use super::fault::{Fault, FaultKind};
use super::parser::{Statement, Word};
use super::{MAX_STAGE_NAME_BYTES, MAX_VAR_NAME_BYTES, PRIORITY_COUNT};

/// First word of an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Begin,
    End,
    Per,
    Mod,
    Sch,
    Var,
    Inc,
}

/// Valid instruction. The words belong to its [`Statement`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Instruction<'a> {
    Begin {
        name: &'a Word,
        version: Version,
    },
    End {
        name: &'a Word,
    },
    Per {
        tag: &'a Word,
        peripheral: &'a Word,
        resources: &'a [Word],
    },
    Mod {
        /// `None` for an unnamed instance, written as `-`.
        name: Option<&'a Word>,
        module: &'a Word,
        arguments: &'a [Word],
    },
    Sch {
        name: &'a Word,
        /// Below [`PRIORITY_COUNT`].
        priority: u8,
    },
    Var {
        name: &'a Word,
        value: VarValue,
    },
    Inc {
        path: &'a Word,
    },
}

/// Version of `nodeflight-fw` that a stage is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

/// Type and value of a `var` line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VarValue {
    /// `range` is `None` when the line has no bounds.
    Float {
        value: f32,
        range: Option<Range<f32>>,
    },
    Int {
        value: i32,
        range: Option<Range<i32>>,
    },
    Bool(bool),
}

/// Bounds of a `var` line, both inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range<T> {
    pub min: T,
    pub max: T,
}

impl Keyword {
    pub const ALL: [Self; 7] = [
        Self::Begin,
        Self::End,
        Self::Per,
        Self::Mod,
        Self::Sch,
        Self::Var,
        Self::Inc,
    ];

    /// Returns the word of the netlist.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Begin => "begin",
            Self::End => "end",
            Self::Per => "per",
            Self::Mod => "mod",
            Self::Sch => "sch",
            Self::Var => "var",
            Self::Inc => "inc",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == word)
    }
}

impl Version {
    /// Parses `<major>.<minor>`, two decimal integers in the range of
    /// `int32_t`.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let number = |text: &str| parse_int(text).and_then(|value| u32::try_from(value).ok());
        let (major, minor) = text.split_once('.')?;
        // `-0` is an integer, and no part of a version.
        if !is_digits(major) || !is_digits(minor) {
            return None;
        }
        Some(Self {
            major: number(major)?,
            minor: number(minor)?,
        })
    }

    /// Returns whether firmware of this version accepts a stage that is
    /// written for `other`.
    pub(super) fn accepts(self, other: Self) -> bool {
        self.major == other.major && self.minor >= other.minor
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl VarValue {
    /// Returns the value type and the value as the parameter digest and the
    /// `value` fields of NFCP encode them.
    pub(super) fn encode(self) -> (u8, [u8; 4]) {
        match self {
            Self::Float { value, .. } => (1, value.to_be_bytes()),
            Self::Bool(value) => (2, u32::from(value).to_be_bytes()),
            Self::Int { value, .. } => (3, value.to_be_bytes()),
        }
    }
}

impl Statement {
    /// Returns the instruction that the first word names.
    pub fn keyword(&self) -> Result<Keyword, Fault> {
        Keyword::from_word(&self.name.value)
            .ok_or_else(|| self.name.fault(FaultKind::UnknownInstruction))
    }

    /// Checks the line on its own and returns its instruction, or the first
    /// error in the order of the loader. Rules across lines are not checked.
    pub fn instruction(&self) -> Result<Instruction<'_>, Fault> {
        let arguments = self.arguments.as_slice();
        match (self.keyword()?, arguments) {
            (Keyword::Begin, [name, version]) => {
                if !is_name(&name.value, MAX_STAGE_NAME_BYTES) {
                    return Err(name.fault(|_| FaultKind::BadStageName));
                }
                let version = Version::parse(&version.value)
                    .ok_or_else(|| version.fault(FaultKind::BadVersion))?;
                Ok(Instruction::Begin { name, version })
            }
            (Keyword::End, [name]) => Ok(Instruction::End { name }),
            (Keyword::Per, [tag, peripheral, resources @ ..]) => Ok(Instruction::Per {
                tag,
                peripheral,
                resources,
            }),
            (Keyword::Mod, [name, module, arguments @ ..]) => Ok(Instruction::Mod {
                name: (name.value != "-").then_some(name),
                module,
                arguments,
            }),
            (Keyword::Sch, [name, priority]) => {
                let value = int(priority)?;
                match u8::try_from(value) {
                    Ok(priority) if priority < PRIORITY_COUNT => {
                        Ok(Instruction::Sch { name, priority })
                    }
                    _ => Err(priority.fault(|_| FaultKind::Priority(value))),
                }
            }
            (Keyword::Var, [name, kind, values @ ..]) if !values.is_empty() => {
                self.var(name, kind, values)
            }
            (Keyword::Inc, [path]) => Ok(Instruction::Inc { path }),
            (Keyword::Begin | Keyword::Per | Keyword::Mod | Keyword::Sch, _) => {
                Err(self.arguments_fault(2))
            }
            (Keyword::End | Keyword::Inc, _) => Err(self.arguments_fault(1)),
            (Keyword::Var, _) => Err(self.arguments_fault(3)),
        }
    }

    /// Builds the error of a wrong number of words.
    pub(super) fn arguments_fault(&self, needed: usize) -> Fault {
        let found = self.arguments.len();
        self.name.fault(|_| FaultKind::Arguments { found, needed })
    }

    fn var<'a>(
        &self,
        name: &'a Word,
        kind: &Word,
        values: &[Word],
    ) -> Result<Instruction<'a>, Fault> {
        let checked_name = || {
            is_name(&name.value, MAX_VAR_NAME_BYTES)
                .then_some(name)
                .ok_or_else(|| name.fault(|_| FaultKind::BadVarName))
        };
        let (name, value) = match kind.value.as_str() {
            "float" => {
                let numbers = self.numbers(values)?;
                let name = checked_name()?;
                let (value, range) = numbers.parse(float)?;
                (name, VarValue::Float { value, range })
            }
            "int" => {
                let numbers = self.numbers(values)?;
                let name = checked_name()?;
                let (value, range) = numbers.parse(int)?;
                (name, VarValue::Int { value, range })
            }
            "bool" => {
                let [value] = values else {
                    return Err(self.arguments_fault(3));
                };
                (checked_name()?, VarValue::Bool(bool(value)?))
            }
            _ => return Err(kind.fault(FaultKind::UnknownVarType)),
        };
        Ok(Instruction::Var { name, value })
    }

    fn numbers<'a>(&self, values: &'a [Word]) -> Result<Numbers<'a>, Fault> {
        match values {
            [value] => Ok(Numbers::Value(value)),
            [value, min, max] => Ok(Numbers::Ranged { value, min, max }),
            _ => Err(self.arguments_fault(5)),
        }
    }
}

/// Words of a number with or without a range.
enum Numbers<'a> {
    Value(&'a Word),
    Ranged {
        value: &'a Word,
        min: &'a Word,
        max: &'a Word,
    },
}

impl Numbers<'_> {
    fn parse<T: PartialOrd>(
        &self,
        parse: impl Fn(&Word) -> Result<T, Fault>,
    ) -> Result<(T, Option<Range<T>>), Fault> {
        match self {
            Self::Value(value) => Ok((parse(value)?, None)),
            Self::Ranged { value, min, max } => {
                let number = parse(value)?;
                let range = Range {
                    min: parse(min)?,
                    max: parse(max)?,
                };
                // A value inside the range also proves min <= max.
                if number < range.min || number > range.max {
                    return Err(value.fault(FaultKind::Range));
                }
                Ok((number, Some(range)))
            }
        }
    }
}

/// Checks a name: 1 to `max` bytes of printable ASCII without space.
fn is_name(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Parses a decimal integer as `strops_parse_int()` of `nodeflight-fw` does.
/// It negates the digits, so the smallest `int32_t` is out of range.
fn parse_int(text: &str) -> Option<i32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if !is_digits(digits) {
        return None;
    }
    let value: i32 = digits.parse().ok()?;
    Some(if text.starts_with('-') { -value } else { value })
}

/// Parses a decimal number as `strops_parse_float()` of `nodeflight-fw` does:
/// the nearest binary32 value, ties to even; `None` when it is infinite.
fn parse_float(text: &str) -> Option<f32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (integer, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let valid = [integer, fraction]
        .iter()
        .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()));
    if !valid || (integer.is_empty() && fraction.is_empty()) {
        return None;
    }
    text.parse().ok().filter(|value: &f32| value.is_finite())
}

pub(super) fn int(word: &Word) -> Result<i32, Fault> {
    parse_int(&word.value).ok_or_else(|| word.fault(FaultKind::BadInt))
}

pub(super) fn float(word: &Word) -> Result<f32, Fault> {
    parse_float(&word.value).ok_or_else(|| word.fault(FaultKind::BadFloat))
}

pub(super) fn bool(word: &Word) -> Result<bool, Fault> {
    match word.value.as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(word.fault(FaultKind::BadBool)),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_float, parse_int};

    #[test]
    fn integers_are_decimal_int32() {
        for (text, value) in [
            ("0", 0),
            ("-0", 0),
            ("007", 7),
            ("2147483647", i32::MAX),
            ("-2147483647", -i32::MAX),
        ] {
            assert_eq!(parse_int(text), Some(value), "{text}");
        }
        for text in [
            "",
            "-",
            "+1",
            "1.",
            "0x1",
            "--1",
            " 1",
            "1\r",
            "2147483648",
            "-2147483648",
        ] {
            assert_eq!(parse_int(text), None, "{text}");
        }
    }

    /// Cases of the unit test of `strops_parse_float()` in `nodeflight-fw`.
    #[test]
    fn floats_round_to_the_nearest_binary32() {
        for (text, bits) in [
            ("0", 0x0000_0000),
            ("-0", 0x8000_0000),
            ("-0.0", 0x8000_0000),
            ("1.", 0x3f80_0000),
            (".5", 0x3f00_0000),
            ("-.5", 0xbf00_0000),
            ("00012.5000", 0x4148_0000),
            ("6.2831855", 0x40c9_0fdb),
            ("16777217", 0x4b80_0000),
            ("16777219", 0x4b80_0002),
            ("1.000000059604644775390625", 0x3f80_0000),
            (
                "1.0000000596046447753906250000000000000000000000000000001",
                0x3f80_0001,
            ),
            (
                "1.0000000596046447753906249999999999999999999999999999999999999999",
                0x3f80_0000,
            ),
            ("0.00000000000000000000000000000000000000000000001", 0),
            (
                "0.0000000000000000000000000000000000000000000014012984643248170709237295832899161312802619418765",
                1,
            ),
            ("340282346638528859811704183484516925440", 0x7f7f_ffff),
            ("340282356779733661637539395458142568447.9", 0x7f7f_ffff),
        ] {
            assert_eq!(parse_float(text).map(f32::to_bits), Some(bits), "{text}");
        }
        for text in [
            "",
            "-",
            ".",
            "-.",
            "1e3",
            "+1",
            "1.2.3",
            "inf",
            "nan",
            "1f",
            "340282356779733661637539395458142568448",
        ] {
            assert_eq!(parse_float(text), None, "{text}");
        }
    }
}
