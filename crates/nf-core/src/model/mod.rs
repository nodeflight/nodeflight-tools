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

//! Project files: typed models, checks, canonical form and loading.
//!
//! Each format has a type with `parse` and `to_text`. Reading checks a file
//! in the first two phases of the diagnostics: its text, then its nodes
//! against the table of the format. [`check`] adds the rules that need no
//! other file, and [`LoadedProject`] reads a project with every file that it
//! names.
//!
//! ```
//! use nf_core::model::{SourceFile, Variables};
//!
//! let file = SourceFile {
//!     name: "variables.nfvars".to_owned(),
//!     bytes: b"nodeflight-vars version=1; value \"lp/gain\" 1e1; value amp 2".to_vec(),
//! };
//! let variables = Variables::parse(&file).expect("file is valid");
//! assert!(variables.values.get("lp/gain").is_some());
//! assert_eq!(
//!     variables.to_text(),
//!     "nodeflight-vars version=1\n\nvalue amp 2\nvalue \"lp/gain\" 10.0\n"
//! );
//! ```

mod file;
mod graph;
mod hardware;
mod items;
mod library;
mod load;
mod manifest;
mod project;
mod rules;
mod scenario;
pub mod simulation;
mod variables;

pub use file::{File, canonical, canonical_text, check, format_of};
pub use graph::{
    Argument, Binding, Block, BlockKind, FloatQuantity, Graph, Inport, Input, Label, LabelSource,
    Limits, MovedOutput, Note, NumericParam, Outport, Param, ParamKind, Point, Schedule,
    ScheduleRole, Size, Source, Tag,
};
pub use hardware::{Hardware, Peripheral, SlotAssignment};
pub use items::{Items, Named};
pub use library::{GraphEntry, Library, LibraryRequirement};
pub(crate) use load::BlockOrder;
pub use load::{LoadedLibrary, LoadedProject, LoadedScenario};
pub use manifest::{FileDigest, Firmware, Manifest, ManifestComments, Tool};
pub use nf_kdl::Word as Key;
pub use project::{Ai, CatalogEntry, Include, Level, LibraryEntry, Lock, Output, Project, Stage};
pub use scenario::{
    BoolLimit, BoolWaveform, Check, FloatLimit, FloatWaveform, Limit, LimitBounds, RecordedChannel,
    Scenario, ScenarioCatalog, ScenarioSchedule, SchedulePause, ScheduleRates, Stimulus, Waveform,
};
pub use variables::{VariableValue, Variables};

pub use crate::digest::Digest;
pub use crate::netlist::SourceFile;
pub use crate::schema::types::{
    Access, ArgumentValue, At, BuildId, ChannelName, Commit, CommitTime, DevicePath,
    GraphReference, HierarchicalName, InnerPath, Literal, MAX_NAME_BYTES, Name, Orientation,
    ParamValue, Place, ProjectPath, QuantityText, Real, Release, Requirement, Side, SignalParts,
    SignalReference, WireReference, Word,
};
