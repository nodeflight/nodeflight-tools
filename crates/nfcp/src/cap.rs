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

//! Class `CAP`: what the firmware is built with (section 7.2 of the
//! specification).

use crate::error::DecodeError;
use crate::fields::Fields;
use crate::operation::{Operation, ReplyError};
use crate::packet::Class;
use crate::param::ValueType;

/// Requests the numbers of objects, the CPU clock and the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetInfo;

/// Reply to [`GetInfo`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub resources: u16,
    pub peripherals: u16,
    pub modules: u16,
    pub cpu_mhz: u16,
    /// Firmware target, such as `nodeflight-stm32f722xe`.
    pub target: String,
}

impl Operation for GetInfo {
    type Reply = Info;
    const CLASS: Class = Class::CAP;
    const OP: u8 = 0;
    const NAME: &'static str = "CAP GET_INFO";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Info, ReplyError> {
        let mut fields = Fields::new(payload);
        Ok(Info {
            resources: fields.u16()?,
            peripherals: fields.u16()?,
            modules: fields.u16()?,
            cpu_mhz: fields.u16()?,
            target: fields.name()?,
        })
    }
}

/// Appends the reference of a field of an object.
fn encode_reference(payload: &mut Vec<u8>, object: u16, field: u8, index: u16) {
    payload.extend(object.to_be_bytes());
    payload.push(field);
    payload.extend(index.to_be_bytes());
}

/// Checks the reference and returns the field after it; `None` when the device
/// does not have the field.
fn decode_field(
    payload: &[u8],
    object: u16,
    field: u8,
    index: u16,
) -> Result<Option<Fields<'_>>, DecodeError> {
    let mut fields = Fields::new(payload);
    if (fields.u16()?, fields.u8()?, fields.u16()?) != (object, field, index) {
        return Err(DecodeError::OtherObject);
    }
    let rest = fields.data();
    Ok((!rest.is_empty()).then(|| Fields::new(rest)))
}

/// Implements [`Operation`] for the request of a field of an object. The reply
/// is `None` for an unknown object, field or index.
macro_rules! object_request {
    ($request:ident, $op:literal, $name:literal, $field:literal, $index:expr, $reply:ty, $decode:expr) => {
        impl Operation for $request {
            type Reply = Option<$reply>;
            const CLASS: Class = Class::CAP;
            const OP: u8 = $op;
            const NAME: &'static str = $name;

            fn encode_payload(&self, payload: &mut Vec<u8>) {
                let index: fn(&Self) -> u16 = $index;
                encode_reference(payload, self.object, $field, index(self));
            }

            fn decode_reply(&self, payload: &[u8]) -> Result<Self::Reply, ReplyError> {
                let index: fn(&Self) -> u16 = $index;
                let decode: fn(Fields<'_>) -> Result<$reply, DecodeError> = $decode;
                Ok(decode_field(payload, self.object, $field, index(self))?
                    .map(decode)
                    .transpose()?)
            }
        }
    };
}

/// Requests a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetResource {
    pub object: u16,
}

/// Resource, such as a pin or a DMA stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Number of the type, defined by the chip.
    pub kind: u16,
    /// Number of peripherals that can use the resource at once.
    pub count: u16,
    pub name: String,
}

object_request!(
    GetResource,
    1,
    "CAP GET_RESOURCE",
    0,
    |_| 0,
    Resource,
    |mut fields| {
        Ok(Resource {
            kind: fields.u16()?,
            count: fields.u16()?,
            name: fields.name()?,
        })
    }
);

/// Type of a peripheral.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeripheralType {
    None,
    Gpio,
    Serial,
    Pwm,
    Spi,
    /// Type that the specification does not define.
    Unknown(u8),
}

impl PeripheralType {
    fn from_code(code: u8) -> Self {
        match code {
            0 => Self::None,
            1 => Self::Gpio,
            2 => Self::Serial,
            3 => Self::Pwm,
            4 => Self::Spi,
            code => Self::Unknown(code),
        }
    }
}

/// Requests a peripheral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetPeripheral {
    pub object: u16,
}

/// Reply to [`GetPeripheral`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralHead {
    pub kind: PeripheralType,
    /// Number of resource slots.
    pub slots: u16,
    /// Number of resource options.
    pub options: u16,
    pub name: String,
}

object_request!(
    GetPeripheral,
    2,
    "CAP GET_PERIPHERAL",
    0,
    |_| 0,
    PeripheralHead,
    |mut fields| {
        Ok(PeripheralHead {
            kind: PeripheralType::from_code(fields.u8()?),
            slots: fields.u16()?,
            options: fields.u16()?,
            name: fields.name()?,
        })
    }
);

/// Requests a resource option of a peripheral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetPeripheralOption {
    pub object: u16,
    pub index: u16,
}

/// Resource that can fill a slot of a peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceOption {
    /// Number of the slot, from 0.
    pub slot: u16,
    /// Name of the resource.
    pub resource: String,
}

object_request!(
    GetPeripheralOption,
    2,
    "CAP GET_PERIPHERAL",
    1,
    |request| request.index,
    ResourceOption,
    |mut fields| {
        Ok(ResourceOption {
            slot: fields.u16()?,
            resource: fields.name()?,
        })
    }
);

/// Peripheral with its resource options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peripheral {
    pub kind: PeripheralType,
    /// Number of resource slots.
    pub slots: u16,
    pub name: String,
    pub options: Vec<ResourceOption>,
}

/// Requests a module type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetModule {
    pub object: u16,
}

/// Reply to [`GetModule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleHead {
    /// Number of arguments.
    pub arguments: u16,
    /// Number of outputs.
    pub outputs: u16,
    pub name: String,
}

object_request!(
    GetModule,
    3,
    "CAP GET_MODULE",
    0,
    |_| 0,
    ModuleHead,
    |mut fields| {
        Ok(ModuleHead {
            arguments: fields.u16()?,
            outputs: fields.u16()?,
            name: fields.name()?,
        })
    }
);

/// Requests an argument of a module type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetModuleArgument {
    pub object: u16,
    pub index: u16,
}

/// Words of a configuration for an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentMode {
    Required,
    /// `-` leaves the argument out.
    Optional,
    /// All remaining words of the line, which can be none.
    List,
    /// All remaining words of the line, at least one.
    NonEmptyList,
}

/// Argument of a module type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Argument {
    pub mode: ArgumentMode,
    pub kind: ArgumentType,
    pub name: String,
}

/// Type of a link or an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkType {
    /// Constants and parameters have the type as well.
    Value(ValueType),
    /// Permit to drive outputs.
    Arming,
    /// Sign that a schedule runs.
    Heartbeat,
    /// Vector of `float` numbers.
    Floats(VectorSize),
}

/// Number of values of a vector, 2 to 16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VectorSize(u8);

impl VectorSize {
    /// Checks a size; `None` outside of the limits.
    pub fn new(size: u8) -> Option<Self> {
        (2..=16).contains(&size).then_some(Self(size))
    }

    /// Returns the number of values.
    pub fn get(self) -> u8 {
        self.0
    }
}

/// Number of the value type of a vector without its size.
const VECTOR: u8 = 0x80;

impl LinkType {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            4 => Some(Self::Arming),
            5 => Some(Self::Heartbeat),
            VECTOR.. => VectorSize::new(code - VECTOR).map(Self::Floats),
            code => ValueType::from_code(code).map(Self::Value),
        }
    }

    fn decode(fields: &mut Fields<'_>) -> Result<Self, DecodeError> {
        let code = fields.u8()?;
        Self::from_code(code).ok_or(DecodeError::unknown_value_type(code))
    }
}

impl From<ValueType> for LinkType {
    fn from(value_type: ValueType) -> Self {
        Self::Value(value_type)
    }
}

/// Type of an argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentType {
    Peripheral(PeripheralType),
    /// Schedule that runs the module.
    ScheduleInput,
    /// Schedule that the module triggers.
    ScheduleOutput,
    Link(LinkType),
    String,
    Constant(ValueType),
    /// Pair of numbers that the specification does not define.
    Unknown {
        kind: u8,
        subtype: u8,
    },
}

impl ArgumentType {
    fn from_codes(kind: u8, subtype: u8) -> Self {
        let unknown = Self::Unknown { kind, subtype };
        match (kind, subtype) {
            (0, subtype) => Self::Peripheral(PeripheralType::from_code(subtype)),
            (1, 0) => Self::ScheduleInput,
            (1, 1) => Self::ScheduleOutput,
            (2, subtype) => LinkType::from_code(subtype).map_or(unknown, Self::Link),
            (3, _) => Self::String,
            (4, subtype) => ValueType::from_code(subtype).map_or(unknown, Self::Constant),
            _ => unknown,
        }
    }
}

object_request!(
    GetModuleArgument,
    3,
    "CAP GET_MODULE",
    1,
    |request| request.index,
    Argument,
    |mut fields| {
        Ok(Argument {
            mode: match fields.u8()? {
                0 => ArgumentMode::Required,
                1 => ArgumentMode::Optional,
                2 => ArgumentMode::List,
                3 => ArgumentMode::NonEmptyList,
                mode => {
                    return Err(DecodeError::UnknownValue {
                        field: "argument mode",
                        value: mode.into(),
                    });
                }
            },
            kind: ArgumentType::from_codes(fields.u8()?, fields.u8()?),
            name: fields.name()?,
        })
    }
);

/// Requests an output of a module type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetModuleOutput {
    pub object: u16,
    pub index: u16,
}

/// Output of a module type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub kind: LinkType,
    pub name: String,
}

object_request!(
    GetModuleOutput,
    3,
    "CAP GET_MODULE",
    2,
    |request| request.index,
    Output,
    |mut fields| {
        Ok(Output {
            kind: LinkType::decode(&mut fields)?,
            name: fields.name()?,
        })
    }
);

/// Module type with its arguments and outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub arguments: Vec<Argument>,
    pub outputs: Vec<Output>,
}

#[cfg(test)]
mod tests {
    use super::{ArgumentType, LinkType, VectorSize};
    use crate::error::DecodeError;
    use crate::fields::Fields;
    use crate::param::ValueType;

    #[test]
    fn a_vector_has_the_size_in_its_code() {
        for code in 0..=u8::MAX {
            let size = match code {
                0x82..=0x90 => VectorSize::new(code - 0x80),
                _ => None,
            };
            let expected = match code {
                4 => Some(LinkType::Arming),
                5 => Some(LinkType::Heartbeat),
                1..=3 => ValueType::from_code(code).map(LinkType::Value),
                _ => size.map(LinkType::Floats),
            };
            let decoded = LinkType::decode(&mut Fields::new(&[code]));
            let unknown = DecodeError::unknown_value_type(code);
            assert_eq!(decoded, expected.ok_or(unknown), "{code:#x}");
            let argument = |kind| ArgumentType::from_codes(kind, code);
            let link = ArgumentType::Unknown {
                kind: 2,
                subtype: code,
            };
            assert_eq!(argument(2), expected.map_or(link, ArgumentType::Link));
            if !(1..=3).contains(&code) {
                // Neither a constant nor a parameter is a permit, a heartbeat or a vector.
                let constant = ArgumentType::Unknown {
                    kind: 4,
                    subtype: code,
                };
                assert_eq!(argument(4), constant);
                assert_eq!(ValueType::from_code(code), None);
            }
        }
        let sizes = (0x82..=0x90).filter_map(LinkType::from_code);
        assert_eq!(sizes.count(), 15);
    }
}
