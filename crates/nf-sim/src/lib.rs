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

//! Host of the simulation with the native firmware.

mod clock;
mod image;
mod playback;
#[cfg(unix)]
mod process;
mod signal;
mod stimulus;
mod value;

pub use clock::Clock;
pub use image::{Image, ImageError};
pub use playback::{Playback, PlaybackError};
#[cfg(unix)]
pub use process::{Batch, Captured, End, MAX_CAPTURED_BYTES, Report, RunError, Running};
pub use signal::{Chirp, Signal, Swing, Window};
pub use stimulus::Stimulus;
pub use value::{Frequency, Level, SimulatedTime, Time, ValueError};
