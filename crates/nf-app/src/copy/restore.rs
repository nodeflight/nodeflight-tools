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

//! What the paste of a cut restores beside the items: the wires to the blocks that
//! stayed, and the stages.
//!
//! The text of a cut names the revision of the graph before the cut. Everything else
//! comes from the undo history, which leads from the present state back to the cut. A
//! text that no step belongs to restores nothing.

use std::collections::BTreeMap;

use nf_core::model::{Graph, Name, Project, ProjectPath, SourceFile};

use super::stages::{LostStage, stage_commands};
use super::wires::{LeftWire, Wire, connect};
use crate::command::Command;
use crate::revision::{Revision, Revisions};
use crate::snapshot::Snapshot;
use crate::storage::Storage;
use crate::workspace::{Cause, Step, Workspace};

/// Cut whose items a paste adds, for [`Workspace::restore_cut`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedCut {
    /// `None` for a paste into another graph.
    pub(super) origin: Option<CutOrigin>,
    /// Wires that the paste rules out already.
    pub(super) left: Vec<LeftWire>,
}

/// Cut from the graph that takes the items again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CutOrigin {
    /// Project path of the graph.
    pub(super) path: String,
    pub(super) revision: Revision,
    /// Whether the blocks are at the places that they had.
    pub(super) is_in_place: bool,
    /// New names of the blocks by the old ones.
    pub(super) blocks: BTreeMap<Name, Name>,
    /// Wires from outputs that the new blocks have.
    pub(super) wires: Vec<Wire>,
}

/// Result of [`Workspace::restore_cut`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestoredCut {
    /// Commands for the batch of the paste, after those that add the blocks.
    pub commands: Vec<Command>,
    /// Revisions of the files that the result depends on, beside those of the paste.
    pub revisions: Revisions,
    pub wires: Vec<LeftWire>,
    pub stages: Vec<LostStage>,
}

/// State of the files before a step of the history, of those that the step changes.
pub(super) struct Past<'a> {
    pub(super) step: &'a Step,
    pub(super) texts: BTreeMap<ProjectPath, Option<Vec<u8>>>,
    /// Graph of the cut, when the step changes it.
    pub(super) graph: Option<Graph>,
}

impl Past<'_> {
    /// Returns the content of a file. The outer `None` is a file that the step does not
    /// change, the inner one no file.
    pub(super) fn text(&self, path: &str) -> Option<Option<&[u8]>> {
        let mut texts = self.texts.iter();
        let (_, text) = texts.find(|(own, _)| own.as_str() == path)?;
        Some(text.as_deref())
    }

    /// Returns whether an item that both states have under `name` is the same one.
    /// `is_equal` compares the contents: a reload or a restore can replace anything.
    pub(super) fn keeps(&self, name: &Name, is_equal: impl FnOnce() -> bool) -> bool {
        match self.step.cause() {
            Cause::Commands { names, .. } => !names.contains(name),
            Cause::Texts => is_equal(),
        }
    }
}

pub(super) fn source_file(path: &str, bytes: &[u8]) -> SourceFile {
    SourceFile {
        name: path.to_owned(),
        bytes: bytes.to_vec(),
    }
}

pub(super) fn parse_graph(path: &str, bytes: &[u8]) -> Option<Graph> {
    Graph::parse(&source_file(path, bytes)).ok()
}

pub(super) fn parse_project(path: &str, bytes: &[u8]) -> Option<Project> {
    Project::parse(&source_file(path, bytes)).ok()
}

/// Way from the present state back to a cut.
pub(super) struct History<'a> {
    /// Project path of the graph of the cut.
    pub(super) path: &'a str,
    pub(super) project_path: &'a str,
    pub(super) present: &'a Snapshot,
    /// The newest step first. The last one is the cut.
    pub(super) steps: Vec<Past<'a>>,
}

impl<S: Storage> Workspace<S> {
    /// Returns the commands that lead the wires of a cut from the pasted blocks to the
    /// inputs that they had, and that put the blocks into the stages that they had.
    ///
    /// A wire or a stage is left out unless the history shows that its input or the
    /// stage is the one of the cut.
    pub fn restore_cut(&self, cut: &PastedCut) -> RestoredCut {
        let mut restored = RestoredCut {
            wires: cut.left.clone(),
            ..RestoredCut::default()
        };
        let Some((origin, present)) = cut.origin.as_ref().zip(self.snapshot()) else {
            return restored;
        };
        let history = self.history_to(&present, origin);
        for wire in &origin.wires {
            match connect(origin, wire, &present, history.as_ref()) {
                Ok(command) => restored.commands.push(command),
                Err(reason) => restored.wires.push(wire.left(reason)),
            }
        }
        if origin.path == present.project().top().path() && !origin.blocks.is_empty() {
            let (commands, lost) = stage_commands(origin, &present, history.as_ref());
            restored.commands.extend(commands);
            restored.stages = lost;
            // Another stage can be the first one, or have the name, when the user confirms
            // the batch.
            let project = self.project.as_str();
            let revision = present.revision(project);
            let revision = revision.map(|revision| (project.to_owned(), revision));
            restored.revisions.extend(revision);
        }
        restored
    }

    /// Walks back to the last step that took the blocks of the cut from the graph of the
    /// cut. A cut that was taken back is not among the steps.
    fn history_to<'a>(&'a self, present: &'a Snapshot, cut: &'a CutOrigin) -> Option<History<'a>> {
        let mut texts = self.present_texts();
        let mut steps: Vec<Past<'a>> = Vec::new();
        for step in self.undo_steps() {
            let before = step.before(&texts)?;
            let mut past = Past {
                step,
                texts: before.clone(),
                graph: None,
            };
            texts.extend(before);
            let mut is_cut = false;
            if let Some(text) = past.text(&cut.path) {
                let text = text?;
                let before = parse_graph(&cut.path, text)?;
                let after = steps.iter().rev().find_map(|later| later.graph.as_ref());
                let after = after.or_else(|| Some(present.graph(&cut.path)?.1))?;
                let mut blocks = cut.blocks.keys();
                is_cut = Revision::of(text) == cut.revision
                    && blocks.all(|block| {
                        before.blocks.get(block).is_some() && after.blocks.get(block).is_none()
                    });
                past.graph = Some(before);
            }
            steps.push(past);
            if is_cut {
                return Some(History {
                    path: &cut.path,
                    project_path: self.project.as_str(),
                    present,
                    steps,
                });
            }
        }
        None
    }
}
