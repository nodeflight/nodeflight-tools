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

//! Host client of the NodeFlight Control Protocol (NFCP), version 1, as
//! specified in `docs/nfcp-specification.md` of `nodeflight-fw`.
//!
//! | Layer | Modules |
//! | - | - |
//! | Framing of byte streams | [`frame`] |
//! | Header, requests and replies, without I/O | [`packet`], [`operation`], [`mgmt`], [`cap`], [`mod@file`], [`monitor`], [`state`], [`param`] |
//! | Byte stream and time | [`transport`], [`clock`] |
//! | Sessions, retries and whole operations | [`client`] |
//!
//! The feature `simulator` adds a simulated device, the module `simulator`.

pub mod cap;
pub mod client;
pub mod clock;
pub mod error;
mod fields;
pub mod file;
pub mod frame;
pub mod identity;
pub mod mgmt;
pub mod monitor;
pub mod operation;
pub mod packet;
pub mod param;
#[cfg(feature = "simulator")]
pub mod simulator;
pub mod state;
pub mod transport;

pub use client::{Client, Session, StagedFile};
pub use clock::{Clock, SystemClock};
pub use error::{
    DecodeError, Error, Failure, ReplaceError, ReplaceOutcome, StreamError, StreamStep,
};
pub use transport::Transport;
