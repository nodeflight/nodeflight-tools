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

//! Text of what a device reports.

use nf_core::netlist::format_float;
use nfcp::mgmt::LogMessage;
use nfcp::param::Value;
use nfcp::state::LoadStatus;

/// Returns the state of the load, with place and reason of a stop.
pub fn load(status: &LoadStatus) -> String {
    match status {
        LoadStatus::Loading => "loading".to_owned(),
        LoadStatus::Complete => "complete".to_owned(),
        LoadStatus::StoppedAtFile { path, reason } => format!("stopped at {path}: {reason}"),
        LoadStatus::StoppedAtLine { path, line, reason } => {
            format!("stopped at {path}:{line}: {reason}")
        }
        LoadStatus::StoppedAtLink { reason } => format!("stopped at links: {reason}"),
        LoadStatus::StoppedAtSchedule { reason } => format!("stopped at schedules: {reason}"),
    }
}

/// Returns a line of the log: the task, a colon and the text.
pub fn log(message: &LogMessage) -> String {
    match message {
        LogMessage::Task { task, text } => format!("{task}: {}", text.replace('\t', " ")),
        LogMessage::Text(text) => text.clone(),
        LogMessage::Unknown { context, data } => {
            format!(
                "[log warning]: Unknown context {context}, {} bytes",
                data.len()
            )
        }
    }
}

/// Returns the spelling of a value in a netlist, which reads back to the same
/// value.
pub fn value(value: Value) -> String {
    match value {
        // The device has no parameter that is not finite.
        Value::Float(value) => format_float(value).unwrap_or_else(|| value.to_string()),
        Value::Bool(value) => value.to_string(),
        Value::Int(value) => value.to_string(),
    }
}

/// Returns a limit of [`values::limits`](crate::values::limits); `-` for the one
/// of the type.
pub fn limit(limit: Option<Value>) -> String {
    limit.map_or_else(|| "-".to_owned(), value)
}
