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

//! Netlists, `.nfnet`: parser, checks, loading, digests and writer.
//!
//! The rules are those of the configuration loader of `nodeflight-fw`: a
//! configuration that the loader rejects is an error here, with the same text.
//! The checks of modules and peripherals need a [`Catalog`](crate::catalog::Catalog).
//!
//! ```
//! use nf_core::netlist::{Load, PathMap, SourceFile, load};
//!
//! let boot = SourceFile {
//!     name: "boot.nfnet".to_owned(),
//!     bytes: b"begin boot 0.1\nvar kp float 1.5\nend boot\n".to_vec(),
//! };
//! let Load::Complete(loaded) = load(boot, &PathMap::default()) else {
//!     panic!("configuration loads");
//! };
//! assert_eq!(loaded.vars().next().map(|(name, _)| name), Some("kp"));
//! println!("{}", loaded.config_digest());
//! ```

mod check;
mod fault;
mod files;
mod instruction;
mod load;
mod parser;
mod semantics;
mod write;

pub use fault::{Fault, FaultKind};
pub use files::{DeviceDirectory, Directory, Files, PathMap, ReadError, SourceFile};
pub use instruction::{Instruction, Keyword, Range, VarValue, Version};
pub use load::{Inspection, Load, Loaded, LoadedFile, check, inspect, load};
pub use parser::{Comment, Content, Line, Netlist, Statement, Word};
pub use write::{WriteError, Writer, format_float};

/// Bytes of a line, without its newline.
pub const MAX_LINE_BYTES: usize = 509;
/// Words of a line, comments included.
pub const MAX_WORDS: usize = 32;
/// Files that wait in the `inc` queue.
pub const MAX_QUEUED_FILES: usize = 15;
/// Bytes of a stage name.
pub const MAX_STAGE_NAME_BYTES: usize = 31;
/// Bytes of the name of a `var` line.
pub const MAX_VAR_NAME_BYTES: usize = 64;
/// `var` lines of a load.
pub const MAX_VARS: usize = 65535;
/// Number of priorities of a `sch` line, which count from 0.
pub const PRIORITY_COUNT: u8 = 8;
