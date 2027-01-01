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

//! What an AI client reads of the device that is connected to an editor.
//!
//! The values are those that the window has. They name neither the chip nor the port: both
//! identify a board or a computer, and go to the service behind the client.

use std::num::NonZeroU32;
use std::time::Duration;

use serde::{Serialize, Serializer};

use crate::host::Unavailable;

/// Read of a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceQuestion {
    State,
    Params,
    Log(LogRange),
}

/// Lines of the log to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogRange {
    /// The newest lines, at most this number.
    Last(usize),
    /// The oldest lines after the one with the number, at most `count`.
    After { number: u64, count: usize },
}

/// Answer to the [`DeviceQuestion`] of the same name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum DeviceAnswer {
    State(DeviceState),
    Params(DeviceParams),
    Log(DeviceLog),
}

/// Reason why there is no answer about a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceError {
    Unavailable(Unavailable),
    /// The user does not let clients read the device. Says nothing about whether there is one.
    Denied,
    /// The window has not answered in time.
    Silent,
    /// No device answers at present.
    Missing,
    /// The window does not have the params yet.
    Unread,
    /// The device does not give its params.
    Refused,
    /// The source cannot be the name of one.
    Source(String),
    /// Another client reads live values.
    Busy,
    /// The device has no values of the project, for this reason.
    Barred(&'static str),
    /// The live values have ended with this error, which names neither the chip nor the port.
    Failed(String),
}

/// Live values to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValuesQuestion {
    /// Different names, at least one.
    pub sources: Vec<String>,
    pub duration: Duration,
    /// Largest number of samples per second.
    pub rate: NonZeroU32,
    /// Largest number of samples.
    pub samples: usize,
}

/// Waits for the values of a read that runs, and for no lock.
pub type PendingValues = Box<dyn FnOnce() -> Result<DeviceValues, DeviceError> + Send>;

/// Connection with the last state of the device.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "link", rename_all = "snake_case")]
pub enum DeviceState {
    None,
    Connecting,
    Connected(DeviceReport),
    Lost(DeviceReport),
    /// A firmware update has the port.
    Update,
    /// A deployment has the port.
    Deployment,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceReport {
    /// Another number belongs to another start, connection or board.
    pub run: u64,
    /// Seconds since the window got this state.
    pub age: f64,
    pub target: String,
    pub build: String,
    pub load: String,
    /// Seconds since the start of the device.
    pub uptime: f64,
    pub reset: String,
    /// Restarts since the connection.
    pub restarts: usize,
    pub heap: Heap,
    /// Comparison with the project, as the window shows it; `None` after the loss of the link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The catalog of the project is that of another firmware.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub other_firmware: bool,
    pub schedule: Vec<ScheduleReport>,
}

/// Sizes in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Heap {
    pub used: u32,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduleReport {
    pub name: String,
    pub runs: u32,
    /// `None` before the second run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_us: Option<Micros>,
    /// `None` before the first run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_us: Option<Micros>,
}

/// Times in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Micros {
    pub last: u64,
    pub max: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceParams {
    /// That of [`DeviceReport`].
    pub run: u64,
    /// The device has the configuration of the project apart from the values, so that
    /// [`DeviceParam::project`] tells which ones differ.
    pub compared: bool,
    pub param: Vec<DeviceParam>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceParam {
    /// Hierarchical name.
    pub name: String,
    #[serde(rename = "type")]
    pub value_type: &'static str,
    /// In the SI unit.
    pub value: DeviceValue,
    /// Value of the project when it differs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<DeviceValue>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeviceValue {
    Float(f32),
    Bool(bool),
    Int(i32),
}

impl Serialize for DeviceValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            // JSON has no number for these, and a `null` would not tell them apart.
            Self::Float(own) if !own.is_finite() => serializer.collect_str(&own),
            Self::Float(own) => serializer.serialize_f32(own),
            Self::Bool(own) => serializer.serialize_bool(own),
            Self::Int(own) => serializer.serialize_i32(own),
        }
    }
}

/// Samples of live values, all of one schedule.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceValues {
    /// That of [`DeviceReport`].
    pub run: u64,
    /// Schedule that takes the samples.
    pub schedule: String,
    /// Nominal period of the schedule; `None` without a period source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_us: Option<u64>,
    /// Runs of the schedule per sample.
    pub decimation: u16,
    /// In the order of the values.
    pub source: Vec<ValueSource>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<RefusedSource>,
    pub sample: Vec<ValueSample>,
    /// Number of samples that are missing, with those of gaps that are not listed.
    #[serde(skip_serializing_if = "is_zero")]
    pub missing: u64,
    /// The first gaps.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gap: Vec<ValueGap>,
}

impl DeviceValues {
    /// Gaps of an answer at most.
    pub const GAPS: usize = 50;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValueSource {
    pub name: String,
    #[serde(rename = "type")]
    pub value_type: &'static str,
}

/// Source that the device has no value for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefusedSource {
    pub name: String,
    pub reason: String,
}

/// Row of an answer: the time, then the values.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueSample {
    /// Time since the first sample.
    pub at: Duration,
    pub values: Vec<DeviceValue>,
}

impl Serialize for ValueSample {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(untagged)]
        enum Cell<'a> {
            Time(f64),
            Value(&'a DeviceValue),
        }

        let time = Cell::Time(seconds(self.at));
        serializer.collect_seq(
            [time]
                .into_iter()
                .chain(self.values.iter().map(Cell::Value)),
        )
    }
}

/// Samples that are missing before the one of a time.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValueGap {
    #[serde(serialize_with = "serialize_seconds")]
    pub at: Duration,
    pub missing: u32,
    pub cause: GapCause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GapCause {
    /// The buffer of the device was full.
    Device,
    /// Frames were lost on the link, so the times from here on are estimated.
    Link,
}

/// Returns a time in seconds, with the microseconds as the last digits.
fn seconds(time: Duration) -> f64 {
    time.as_micros() as f64 / 1e6
}

fn serialize_seconds<S: Serializer>(time: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64(seconds(*time))
}

/// Lines of the present connection, the oldest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceLog {
    /// That of [`DeviceReport`].
    pub run: u64,
    /// Number of the newest line of the window; `None` without a line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<u64>,
    /// Number of lines after the asked one that the window does not have any more, or that
    /// are of an earlier connection.
    #[serde(skip_serializing_if = "is_zero")]
    pub missed: u64,
    pub line: Vec<LogLine>,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogLine {
    pub number: u64,
    /// Seconds from the begin of the connection to the arrival.
    pub at: f64,
    #[serde(flatten)]
    pub content: LogContent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogContent {
    /// Text of the device.
    Text(String),
    /// Place at which lines can be missing, in the words of the window.
    Mark(String),
}
