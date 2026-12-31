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

//! Application layer of NodeFlight: what the GUI and the MCP server share.
//!
//! A [`Workspace`] holds an open project. [`Command`](command::Command)s change
//! it in batches: every command of a batch applies or none does, and a batch is
//! one step of the undo history.
//!
//! ```
//! use std::collections::BTreeMap;
//! use nf_app::{Origin, Workspace, command};
//!
//! # fn run(files: BTreeMap<String, Vec<u8>>) -> Result<(), Box<dyn std::error::Error>> {
//! let mut workspace = Workspace::open(files, "bench.nfproj")?;
//! let batch = r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "lp", "to": "filter"}]"#;
//! workspace.apply(Origin::User, "Rename block", &command::from_json(batch)?)?;
//! workspace.undo(Origin::User)?;
//! workspace.save(Origin::User)?;
//! # Ok(())
//! # }
//! ```
//!
//! [`View::query`] describes the project, for a script or an AI client, with the
//! names and values that the commands take.
//!
//! # Inverses
//!
//! A command has no inverse command. Its effect is recorded as the bytes that
//! it removes and inserts in each file, and the inverse exchanges the two. An
//! undo therefore restores comments, layout, and the spelling of numbers and
//! strings, whatever the command does.
//!
//! A command changes the lossless syntax tree of a file. The text of the nodes
//! that it does not touch stays. A file that is in the canonical form before a
//! command has it afterwards; any other file keeps its layout.
//!
//! # Outdated views
//!
//! A client that is not alone names the [`Revision`] of each file that it has
//! read. [`Workspace::apply_from`] refuses an edit when one of them has changed,
//! so that a command does not reach another item with the same name or place.
//! [`Workspace::undo_step`] does the same for a step of the history.
//!
//! # Changes by others
//!
//! The files of the project can change in the storage. A client compares with
//! [`Workspace::storage_changes`] and lets the user choose:
//! [`Workspace::reload_from`] loads the new contents as a step of the history, and
//! [`Workspace::keep_present`] takes them as known, so that the next save
//! overwrites them. [`Workspace::save`] refuses until then.
//!
//! [`Workspace::recovery`] gives the unsaved texts for a file outside the project,
//! which [`Workspace::restore`] applies after a crash.
//!
//! # Work beside the window
//!
//! [`Workspace::snapshot`] gives the loaded project with its [`Version`]. The
//! compiler runs on it in another thread, and its [`Analysis`] names the version
//! that it belongs to.
//!
//! Each [`Problem`] of the analysis has a [`Site`], the item that the diagnostic is about,
//! by its name. It comes from the state that the compiler ran on, so a position in another
//! text of the file gives no item. [`Workspace::load_problems`] does the same for a
//! project that does not load, whose window shows an earlier state.
//!
//! [`Snapshot::flagged_blocks`] lists the blocks in a graph, at any depth, whose modules
//! have a warning or a class.
//!
//! [`Snapshot::misplaced`] tells why only the top graph can have a block, which the
//! commands add to any graph.
//!
//! # Confirmations
//!
//! A batch that adds a block of a module with a warning is refused with
//! [`BatchError::Unconfirmed`], which has the [`Additions`]. Once the user agrees to
//! them, [`Workspace::apply_confirmed`] applies the batch, unless it adds others by then.
//! The batch keeps the [`Origin`] of its maker, but only the user can agree: a program
//! calls it for an answer that the user gave in its window.
//!
//! # Scenarios
//!
//! A scenario names its project, and the project does not know it. A batch that renames a
//! block, a param, a schedule, an inport or an outport therefore gives a [`ScenarioSearch`],
//! which looks for the scenarios that have the old name in the directory of the project file
//! and those below it. The caller runs it with [`Applied::scenarios`], or in a thread of its
//! own. It changes no scenario, and its failure takes nothing back.
//! Hidden directories, output, ignored directories, other repositories, exported catalogs and
//! symbolic links are left out, as in the language server.
//!
//! [`Workspace::project_scenarios`] lists the scenarios of the project, and loads one over the
//! open texts for a run.
//!
//! # Copies
//!
//! [`Snapshot::copy`] gives a [`Selection`] of blocks, labels and notes of a graph as
//! a [`GraphCopy`], whose text other programs can read and write. [`Snapshot::paste`]
//! gives the batch that adds them to a graph of the same or another project. The
//! values of the variables files follow the blocks. Both name the values that do not.
//!
//! [`Snapshot::cut`] also names the wires that the removal of the items takes from other
//! ones. [`Workspace::restore_cut`] gives the commands that bring them back and put the
//! blocks into their stages, as far as the undo history leads back to the cut.
//!
//! # Pins
//!
//! [`Snapshot::allocation`] gives the peripherals with their pins and DMA streams, as the
//! compiler counts them. [`Snapshot::choose_instance`] and its neighbours give the batches
//! that change the peripheral of a block.
//!
//! # Variables
//!
//! [`Snapshot::variables`] gives the params of the netlist with their values, and the
//! values of the variables files that no param takes. A [`VariableFilter`] selects and
//! sorts them.
//!
//! # Unsaved changes
//!
//! [`Workspace::unsaved_files`] gives the files that a save would write. Their
//! [`changes`](UnsavedFiles::changes) are those of `nfutil diff`, each with the item of the
//! present state that it is about.
//!
//! # New projects
//!
//! [`create::new_project`] creates a project without blocks. For a project with content,
//! [`create::project::files`] gives the files of a project with one stage and a copy of
//! a catalog, which [`create::catalog::read`] checks. [`create::create`] writes them into
//! a missing or empty directory, and leaves nothing of them after a failure.
//!
//! # Access of AI clients
//!
//! Each batch, undo, redo and save has an [`Origin`]. For [`Origin::Ai`], the
//! workspace checks the level of every file at the place where its text
//! changes, so the rule covers files that a command does not name. The levels
//! are those of the project before the batch. The `ai` node does not change in
//! an AI batch. [`Workspace::view`] gives the reads, which cover the whole project.
//!
//! [`Workspace::lock`] writes the digests of accepted contents. It is no
//! [`Command`](command::Command) and takes no [`Origin`], since only the user accepts.

mod additions;
mod change;
pub mod command;
mod contents;
mod copy;
pub mod create;
mod edit;
mod error;
mod external;
mod flagged;
mod labels;
mod misplaced;
mod pins;
mod policy;
mod problem;
pub mod query;
mod recovery;
mod revision;
mod scenario;
mod shown;
mod snapshot;
mod stages;
mod storage;
mod types;
mod unbind;
mod unsaved;
mod variables;
mod view;
mod workspace;

pub use additions::{Addition, Additions, Confirmation};
pub use copy::{
    Copying, GraphCopy, KeptValue, LeftReason, LeftWire, LostStage, MergedLabel, Paste, PastedCut,
    PastedParam, RestoredCut, Selection, UnsetReason, UnsetValue,
};
pub use edit::{LockChange, LockError, Locked, Relock};
pub use error::{BatchError, Error};
pub use external::{Dependency, StorageChanges};
pub use flagged::FlaggedBlock;
pub use misplaced::{Misplaced, Place};
pub use nf_core::model::Access;
pub use pins::{
    InstanceChoice, InstanceState, NamedPeripheral, PeripheralEdit, ResourceChoice,
    ResourceFunction, SlotChange, TagChoice, TagState, natural,
};
pub use policy::Origin;
pub use problem::{Fault, Faults, GraphItem, Problem, Site, Unplaced};
pub use recovery::Recovery;
pub use revision::{Basis, Revision, Revisions, StepId};
pub use scenario::{
    Draft, DraftNeeds, Extent, Missing, ProjectScenarios, Recorded, ScenarioList, ScenarioSearch,
    ScenarioState, ScenarioUse,
};
pub use shown::Scope;
pub use snapshot::{Analysis, GraphFile, GraphOwner, Part, Snapshot, Version};
pub use stages::Stage;
pub use storage::{ChangeError, Storage};
pub use unbind::Unbinding;
pub use unsaved::{
    ChangeSite, ChangedItem, ContentChanges, FileChanges, FileRole, ItemChange, UnsavedFiles,
};
pub use variables::{
    GivenValue, ParamPlace, SortDirection, StrayReason, StrayValue, TunableParam, Variable,
    VariableColumn, VariableFilter, VariableOrder, VariableTable,
};
pub use view::{InputFile, View};
pub use workspace::{Applied, Step, Workspace};
