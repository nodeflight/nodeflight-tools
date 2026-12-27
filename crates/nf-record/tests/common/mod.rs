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

//! Records for the tests.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

use std::num::NonZeroU32;

use nf_record::{
    BuildId, Channel, Channels, Digest, Header, Name, Period, ReadError, Reader, Sample, Type,
    Value, Writer,
};

pub fn name(text: &str) -> Name {
    Name::new(text).expect("name is valid")
}

pub fn channels(channels: &[(&str, Type)]) -> Channels {
    let channels = channels.iter().map(|(text, value_type)| Channel {
        name: name(text),
        value_type: *value_type,
    });
    Channels::new(channels.collect()).expect("channels are valid")
}

/// Returns the header and the samples of the example of the specification.
pub fn example() -> (Header, Vec<Sample>) {
    let build_id: Vec<u8> = (0x10..0x24).collect();
    let header = Header {
        build_id: BuildId::new(&build_id),
        config_digest: Digest::new([0xc0; 32]),
        parameter_digest: Digest::new([0xd0; 32]),
        period: Period::from_seconds(1.0 / 8000.0),
        decimation: NonZeroU32::new(2).expect("number is not 0"),
        schedule: Some(name("fast")),
        channels: channels(&[
            ("gyro.x", Type::Float),
            ("armed", Type::Bool),
            ("n", Type::Int),
        ]),
    };
    let sample = |number, time_us, float, bool, int| Sample {
        number,
        time_us,
        values: vec![Value::Float(float), Value::Bool(bool), Value::Int(int)],
    };
    let samples = vec![sample(0, 0, 1.5, true, -7), sample(3, 751, -0.5, false, 8)];
    (header, samples)
}

pub fn write(header: &Header, samples: &[Sample]) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new(), header).expect("header is written");
    for sample in samples {
        writer.write(sample).expect("sample is written");
    }
    writer.finish().expect("record is flushed")
}

pub fn read(bytes: &[u8]) -> Result<(Header, Vec<Sample>), ReadError> {
    let reader = Reader::new(bytes)?;
    let header = reader.header().clone();
    let samples = reader.collect::<Result<_, _>>()?;
    Ok((header, samples))
}

/// Returns the bits of a value, which tell one NaN from another.
pub fn bits(value: &Value) -> (Type, u32) {
    let bits = match value {
        Value::Float(value) => value.to_bits(),
        Value::Bool(value) => u32::from(*value),
        Value::Int(value) => value.cast_unsigned(),
    };
    (value.value_type(), bits)
}

/// Checks that samples are equal, also in the bits of a NaN.
pub fn assert_same(found: &[Sample], expected: &[Sample]) {
    let parts = |sample: &Sample| {
        let values: Vec<_> = sample.values.iter().map(bits).collect();
        (sample.number, sample.time_us, values)
    };
    let found: Vec<_> = found.iter().map(parts).collect();
    let expected: Vec<_> = expected.iter().map(parts).collect();
    assert_eq!(found, expected);
}

/// Xorshift generator, so that every run tests the same records.
pub struct Random(pub u64);

impl Random {
    pub fn bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        // The upper half is the better one.
        u32::try_from(self.0 >> 32).expect("half of a number")
    }

    /// Returns a number below `limit`.
    pub fn below(&mut self, limit: u32) -> u32 {
        self.bits() % limit
    }

    fn name(&mut self) -> Name {
        const PARTS: [&str; 8] = ["a", "gyro", ".", ",", "\"", "é", " ", "\n"];
        let count = 1 + self.below(6);
        let parts = (0..count).map(|_| PARTS[self.below(8) as usize]);
        name(&parts.collect::<String>())
    }

    /// Returns a header and samples of any content.
    pub fn record(&mut self) -> (Header, Vec<Sample>) {
        let mut channels: Vec<Channel> = Vec::new();
        for _ in 0..=self.below(8) {
            let value_type = [Type::Float, Type::Bool, Type::Int][self.below(3) as usize];
            let name = self.name();
            if channels.iter().all(|channel| channel.name != name) {
                channels.push(Channel { name, value_type });
            }
        }
        let mut digest = || Digest::new([u8::try_from(self.below(3)).expect("small"); 32]);
        let digests = (digest(), digest());
        let header = Header {
            build_id: BuildId::new(&[7; 20][..self.below(21) as usize]),
            config_digest: digests.0,
            parameter_digest: digests.1,
            period: Period::from_seconds(f32::from_bits(self.bits())),
            decimation: NonZeroU32::new(self.bits()).unwrap_or(NonZeroU32::MIN),
            schedule: (self.below(2) == 0).then(|| self.name()),
            channels: Channels::new(channels).expect("channels are valid"),
        };
        let mut number = self.bits();
        let mut samples = Vec::new();
        for index in 0..self.below(20) {
            let values = header.channels.iter().map(|channel| {
                let bits = self.bits();
                match channel.value_type {
                    Type::Float => Value::Float(f32::from_bits(bits)),
                    Type::Bool => Value::Bool(bits & 1 == 1),
                    Type::Int => Value::Int(bits.cast_signed()),
                }
            });
            samples.push(Sample {
                number,
                values: values.collect(),
                time_us: if index == 0 { 0 } else { self.bits() },
            });
            number = number.wrapping_add(match self.below(4) {
                0 => 1 + self.below(i32::MAX.unsigned_abs()),
                _ => 1,
            });
        }
        (header, samples)
    }
}
