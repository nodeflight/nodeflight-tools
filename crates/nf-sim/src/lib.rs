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
//! 5. [`Recording`] reads the values of a record, one per run of its schedule.
//! 6. [`evaluate`] and [`evaluate_bool`] check the values of a signal against a
//!    limit.
//!
//! [`Simulation`] is this sequence for a scenario, as `nfsim` runs it.
//!
//! [`signal`], [`Clock::of_schedule`] and the checks take the items of a
//! scenario and its test bench from `nf-core`.
//!
//! The process needs Unix, and is tested on Linux.

mod bool_limit;
mod clock;
mod configuration;
mod details;
mod identity;
mod image;
mod limit;
mod playback;
#[cfg(unix)]
mod process;
mod recording;
mod signal;
mod simulation;
mod stimulus;
mod stop;
mod value;
mod waveform;

pub use bool_limit::{
    BoolLimitError, BoolOutcome, Change, ChangesOutcome, HoldsOutcome, MissingChange, evaluate_bool,
};
pub use clock::{Clock, Run};
pub use configuration::{Configuration, ConfigurationError};
pub use identity::{Identity, IdentityValue, Mismatch, RecordError};
pub use image::{Image, ImageError};
pub use limit::{Bounds, EmptyWindow, Outcome, Point, bounds, evaluate};
pub use playback::{Playback, PlaybackError};
#[cfg(unix)]
pub use process::{Batch, Captured, End, MAX_CAPTURED_BYTES, Report, RunError, Running};
#[cfg(target_os = "linux")]
pub use process::{Launcher, become_firmware};
pub use recording::{Recording, RecordingError};
pub use signal::{BoolSignal, Chirp, FloatSignal, Signal, Swing, Window};
pub use simulation::{
    CheckedLimit, Firmware, LimitResult, Records, Simulated, Simulation, SimulationError,
};
pub use stimulus::Stimulus;
pub use stop::Stop;
pub use value::{Frequency, Level, SimulatedTime, Time, ValueError};
pub use waveform::{WaveformError, signal};
