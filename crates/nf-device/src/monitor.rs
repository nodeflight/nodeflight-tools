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

//! Choice of the monitor for a stream.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::fmt;

use nfcp::monitor::{Monitor, MonitorState};

/// Reason why no monitor fits a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorError {
    /// The configuration has no monitor.
    Missing,
    /// Every monitor with enough channels is in use, or none has enough.
    NoneFree { channels: usize },
    /// No monitor has the name.
    Unknown { name: String },
    /// The named monitor has fewer channels than the stream has sources.
    TooManySources {
        name: String,
        sources: usize,
        channels: u8,
    },
    /// The named monitor has another stream.
    InUse { name: String },
}

impl fmt::Display for MonitorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[monitor error]: ")?;
        match self {
            Self::Missing => f.write_str("Missing monitor in configuration"),
            Self::NoneFree { channels } => {
                write!(f, "Missing free monitor with {channels} channels")
            }
            Self::Unknown { name } => write!(f, "Unknown monitor {name}"),
            Self::TooManySources {
                name,
                sources,
                channels,
            } => write!(
                f,
                "Too many sources for monitor {name}, {sources} of {channels}"
            ),
            Self::InUse { name } => write!(f, "Monitor {name} in use"),
        }
    }
}

impl std::error::Error for MonitorError {}

/// Returns the monitor with the name, or without a name the free one with the
/// largest buffer, for a stream of `channels` sources.
///
/// A monitor that is not free counts as in use, also when this session has it.
pub fn choose<'m>(
    monitors: &'m [Monitor],
    name: Option<&str>,
    channels: usize,
) -> Result<&'m Monitor, MonitorError> {
    if monitors.is_empty() {
        return Err(MonitorError::Missing);
    }
    let has_channels = |monitor: &Monitor| usize::from(monitor.channels) >= channels;
    let is_free = |monitor: &Monitor| monitor.state == MonitorState::Free;
    let Some(name) = name else {
        let free = monitors.iter();
        let free = free.filter(|monitor| has_channels(monitor) && is_free(monitor));
        // The first of equal ones.
        let largest = free.min_by_key(|monitor| Reverse(monitor.buffer));
        return largest.ok_or(MonitorError::NoneFree { channels });
    };
    let named = monitors.iter().find(|monitor| monitor.name == name);
    let name = name.to_owned();
    let Some(monitor) = named else {
        return Err(MonitorError::Unknown { name });
    };
    if !has_channels(monitor) {
        return Err(MonitorError::TooManySources {
            name,
            sources: channels,
            channels: monitor.channels,
        });
    }
    if !is_free(monitor) {
        return Err(MonitorError::InUse { name });
    }
    Ok(monitor)
}

/// Returns the monitor for live values: the one with the most channels, then
/// with the larger buffer, then the first. Only monitors that are free or
/// `own` count, without the indexes in `claimed`, which another use of the
/// program has.
pub fn choose_live<'m>(
    monitors: &'m [Monitor],
    own: Option<u8>,
    claimed: &BTreeSet<u8>,
) -> Option<&'m Monitor> {
    let usable = monitors.iter().filter(|monitor| {
        let is_reachable = monitor.state == MonitorState::Free || own == Some(monitor.index);
        is_reachable && !claimed.contains(&monitor.index)
    });
    // The first of equal ones.
    usable.min_by_key(|monitor| Reverse((monitor.channels, monitor.buffer)))
}

/// Returns the monitor for a stream of `channels` sources beside the live values: the free
/// one with the largest buffer, or without one the monitor `live`, which the live values
/// leave then.
///
/// The live values work with any monitor, so the stream does not take theirs without need.
pub fn choose_beside(
    monitors: &[Monitor],
    channels: usize,
    live: Option<u8>,
) -> Result<&Monitor, MonitorError> {
    choose(monitors, None, channels).or_else(|error| {
        let mut monitors = monitors.iter().filter(|own| live == Some(own.index));
        let own = monitors.find(|own| usize::from(own.channels) >= channels);
        own.ok_or(error)
    })
}
