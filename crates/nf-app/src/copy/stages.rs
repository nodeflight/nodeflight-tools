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

//! Stages of cut blocks, on their way through a cut and a paste.
//!
//! No text names a stage. The project file before the cut tells the stage of a block, and
//! the undo history tells what has become of the stage since: a rename is followed, and a
//! stage that went and came back under its name is another one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::model::{Name, Project};

use super::restore::{CutOrigin, History, parse_project};
use crate::command::Command;
use crate::snapshot::Snapshot;
use crate::workspace::Cause;

/// Stage of a cut that the blocks do not come back to. They go to the first stage.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LostStage {
    /// The project has no stage of this name, which is the last one that it had.
    Removed(Name),
    /// The stage of this name can be another one than at the cut.
    Changed(Name),
    /// The undo history does not have the cut, so the stages have no names.
    UnknownCut,
}

impl fmt::Display for LostStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Removed(name) => write!(f, "{name} (removed since cut)"),
            Self::Changed(name) => write!(f, "{name} (changed since cut)"),
            Self::UnknownCut => f.write_str("cut not in history"),
        }
    }
}

/// Returns the name of the stage of a block of the top graph.
fn stage_of<'p>(project: &'p Project, block: &Name) -> &'p Name {
    let stages = &project.output.stages;
    let has_block = |stage: &&nf_core::model::Stage| {
        let mut included = stage.include.iter().flat_map(|include| &include.blocks);
        included.any(|own| own.value == *block)
    };
    let stage = stages.iter().find(has_block);
    let stage = stage.or_else(|| stages.iter().next());
    stage.map_or(&project.name.value, |stage| &stage.name.value)
}

/// Returns the blocks that a stage names; `None` when the project has no such stage.
fn content<'p>(project: &'p Project, name: &Name) -> Option<BTreeSet<&'p Name>> {
    let stages = &project.output.stages;
    if stages.is_empty() {
        return (project.name.value == *name).then(BTreeSet::new);
    }
    let include = stages.get(name)?.include.iter();
    let blocks = include.flat_map(|include| &include.blocks);
    Some(blocks.map(|block| &block.value).collect())
}

impl History<'_> {
    /// Returns the project file before the cut; `None` when it had an error, or when
    /// another graph was the top graph.
    fn project_of_cut(&self) -> Option<Project> {
        let mut oldest = self.steps.iter().rev();
        let project = match oldest.find_map(|past| past.text(self.project_path)) {
            Some(text) => parse_project(self.project_path, text?)?,
            None => self.present.project().project().content().clone(),
        };
        (project.top.value.as_str() == self.path).then_some(project)
    }

    /// Follows a stage from the cut to the present state and returns its name there.
    fn present_stage(&self, name: &Name) -> Result<Name, LostStage> {
        let present = self.present.stages();
        let lost = |name: Name| match present.iter().any(|stage| *stage.name == name) {
            true => LostStage::Changed(name),
            false => LostStage::Removed(name),
        };
        let mut name = name.clone();
        for (index, past) in self.steps.iter().enumerate().rev() {
            match past.step.cause() {
                Cause::Commands { stages, .. } => match stages.get(&name) {
                    None => {}
                    Some(Some(to)) => name = to.clone(),
                    Some(None) => return Err(lost(name)),
                },
                Cause::Texts => {
                    let Some(before) = past.text(self.project_path) else {
                        continue;
                    };
                    let before = before.and_then(|text| parse_project(self.project_path, text));
                    let mut later = self.steps[..index].iter().rev();
                    let after = match later.find_map(|past| past.text(self.project_path)) {
                        Some(text) => text.and_then(|text| parse_project(self.project_path, text)),
                        None => Some(self.present.project().project().content().clone()),
                    };
                    let [before, after] =
                        [&before, &after].map(|project| content(project.as_ref()?, &name));
                    if before.is_none() || before != after {
                        return Err(lost(name));
                    }
                }
            }
        }
        Ok(name)
    }
}

/// Returns the commands that put the new blocks into the stages that they had, and the
/// stages that are gone. A block of the first stage needs no command.
pub(super) fn stage_commands(
    cut: &CutOrigin,
    present: &Snapshot,
    history: Option<&History<'_>>,
) -> (Vec<Command>, Vec<LostStage>) {
    let stages = present.stages();
    let Some(history) = history else {
        // The only stage of a project takes every block.
        let is_choice = stages.len() > 1;
        return (
            Vec::new(),
            is_choice
                .then_some(LostStage::UnknownCut)
                .into_iter()
                .collect(),
        );
    };
    let Some(project) = history.project_of_cut() else {
        return (Vec::new(), Vec::new());
    };
    let mut members: BTreeMap<&Name, Vec<Name>> = BTreeMap::new();
    for (old, new) in &cut.blocks {
        let stage = members.entry(stage_of(&project, old)).or_default();
        stage.push(new.clone());
    }
    let first = stages.first().map(|stage| stage.name);
    let (mut commands, mut lost) = (Vec::new(), Vec::new());
    for (stage, blocks) in members {
        match history.present_stage(stage) {
            Ok(stage) if Some(&stage) == first => {}
            Ok(stage) => commands.push(Command::SetBlockStage { blocks, stage }),
            Err(stage) => lost.push(stage),
        }
    }
    (commands, lost)
}
