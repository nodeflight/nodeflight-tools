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

//! Host of the simulation: runs a compiled project with the native firmware.
//!
//! 1. [`Configuration`] compiles a project for the disk of the native firmware.
//! 2. [`Stimulus`] samples a [`Signal`] at the runs of the schedule that reads
//!    an input.
//! 3. [`Batch`] runs the program and returns the records of the outputs.
//! 4. [`Identity`] checks that the records are of the expected firmware,
//!    configuration and params.
//!
//! The process needs Unix, and is tested on Linux.

mod clock;
mod configuration;
mod identity;
mod image;
mod playback;
#[cfg(unix)]
mod process;
mod signal;
mod stimulus;
mod value;

pub use clock::Clock;
pub use configuration::{Configuration, ConfigurationError};
pub use identity::{Identity, IdentityValue, Mismatch, RecordError};
pub use image::{Image, ImageError};
pub use playback::{Playback, PlaybackError};
#[cfg(unix)]
pub use process::{Batch, Captured, End, MAX_CAPTURED_BYTES, Report, RunError, Running};
pub use signal::{Chirp, Signal, Swing, Window};
pub use stimulus::Stimulus;
pub use value::{Frequency, Level, SimulatedTime, Time, ValueError};
