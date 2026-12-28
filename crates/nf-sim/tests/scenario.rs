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

//! Limits that the scenario format and the simulation share: both accept the
//! same values.

use std::num::NonZeroU32;

use nf_core::format::Format;
use nf_core::model::{ChannelName, SourceFile, check};
use nf_sim::{Clock, Frequency, Level, SimulatedTime, Swing, Time, Window};

/// Returns whether a scenario with a stimulus and further nodes is valid.
fn is_valid(duration: &str, stimulus: &str, nodes: &str) -> bool {
    let text = format!(
        "nodeflight-scenario version=1\nproject \"p.nfproj\"\ncatalog c\nduration {duration}\n\
         stimulus u {{ {stimulus}; }}\n{nodes}\n"
    );
    let file = SourceFile {
        name: "s.nfscen".to_owned(),
        bytes: text.into_bytes(),
    };
    check(&file, Format::Scenario).is_empty()
}

const NUMBERS: [f64; 22] = [
    -3e38,
    -1.0,
    -1e-9,
    0.0,
    9.99e-10,
    1e-9,
    1.01e-9,
    4e-7,
    5e-7,
    9.99e-7,
    1e-6,
    0.1,
    1.0,
    2e38,
    3.4e38,
    3.5e38,
    1e39,
    1.844_674_407_370_8e13,
    1.844_674_407_370_9e13,
    1.844_674_407_371e13,
    1.9e13,
    1e300,
];

#[test]
fn numbers_have_the_limits_of_the_simulation() {
    for number in NUMBERS {
        let sine = format!("sine frequency={number:?} amplitude=1");
        // Every number of the format is finite as an `f32`.
        let is_level = Level::new(number).is_ok();
        let is_frequency = Frequency::from_hertz(number).is_ok() && is_level;
        assert_eq!(is_valid("1", &sine, ""), is_frequency, "{number}");
        let constant = format!("constant {number:?}");
        assert_eq!(is_valid("1", &constant, ""), is_level, "{number}");
        let duration = format!("{number:?}");
        let is_duration = SimulatedTime::from_seconds(number).is_ok();
        assert_eq!(
            is_valid(&duration, "constant 1", ""),
            is_duration,
            "{number}"
        );
        let is_time = Time::from_seconds(number).is_ok() && number < 1.8e13;
        for start in [
            format!("step at={number:?} to=1"),
            format!("switch {number:?} from=#false"),
        ] {
            assert_eq!(is_valid("1.8e13", &start, ""), is_time, "{start}");
        }
        for offset in NUMBERS {
            let sine = format!("sine frequency=1 amplitude={number:?} offset={offset:?}");
            let is_swing = Swing::new(number, offset).is_ok();
            assert_eq!(is_valid("1", &sine, ""), is_swing, "{number} {offset}");
        }
    }
}

#[test]
fn windows_have_the_limits_of_the_simulation() {
    let time = |value| Time::from_seconds(value).expect("time is valid");
    for (at, until) in [(0.0, 0.5), (0.5, 0.5), (0.5, 0.4), (0.1, 0.100_000_01)] {
        let ramp = format!("ramp at={at:?} until={until:?} to=1");
        let is_window = Window::new(time(at), time(until)).is_ok();
        assert_eq!(is_valid("1", &ramp, ""), is_window, "{at} {until}");
    }
}

#[test]
fn rates_have_the_limits_of_the_simulation() {
    for rate in [0, 1, 1000, 999_999, 1_000_000, 1_000_001] {
        let schedule = format!("schedule s frequency={rate}");
        let is_rate = NonZeroU32::new(rate).is_some() && Clock::new(rate).is_ok();
        assert_eq!(is_valid("1", "constant 1", &schedule), is_rate, "{rate}");
    }
}

#[test]
fn channels_have_the_names_of_a_record() {
    let long = "n".repeat(65);
    for name in ["", "a", "a b", "a\0", "å", &long[1..], &long] {
        let is_name = nf_record::Name::new(name).is_some();
        assert_eq!(ChannelName::new(name).is_some(), is_name, "{name:?}");
    }
}
