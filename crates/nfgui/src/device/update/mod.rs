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

//! Window for the update of the firmware, for the restore of a backup, and for the repair of a
//! board after an interrupted write.
//!
//! The window makes a [`Job`]. The thread with the port gives it to [`run`], whose reports are
//! all that the window learns of it.

mod assignment;
mod job;
mod place;
mod state;
mod text;
mod updates;
mod view;

#[cfg(test)]
mod tests;

pub use assignment::{Aftermath, Assignment};
pub use job::{Connected, Report};
pub use state::{Act, Choice, Order};
pub use updates::{Demand, Updates};

#[cfg(test)]
use {
    job::{Job, run},
    nf_device::cancel::Cancel,
    state::Update,
    view::show,
};
