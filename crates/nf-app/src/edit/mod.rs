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

//! Application of commands to the texts of a project.
//!
//! A command changes the lossless trees of the files, see [`tree`]. The file
//! is then printed from its tree, in the canonical form when it had that form
//! before, and read again: a command whose result is not a valid file of its
//! format does not apply. Rules across files are left to the compiler, whose
//! diagnostics a client reads after the batch, with these exceptions:
//!
//! - A name in a command is one that exists, as far as the project tells: the
//!   source of a wire, at the end of the batch, a param, an input of a module.
//! - An item that is used is not removed.
//! - A rename and a new subsystem leave the netlist the same, apart from names
//!   and order, when the project compiles.

mod block;
mod function;
mod interface;
mod label;
mod lock;
mod names;
mod source;
mod stage;
mod subsystem;
mod tree;
mod values;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use nf_core::Shown;
use nf_core::catalog::{ArgumentKind, Listing, Module};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Hardware, Items, LoadedProject, Name, Project,
    ProjectPath, SourceFile, WireReference,
};
use nf_core::netlist::{Files, ReadError};
use nf_kdl::Document;

use crate::command::{Command, Setting, WireChange, graph_reference};
use crate::error::{ACCESS, BatchError, EDIT, Error, Evidence, Refusal};
use crate::policy::{Policy, hidden};
use crate::revision::{Basis, Revisions};
use crate::storage::Storage;
pub(crate) use block::bare;
pub(crate) use lock::lock;
pub use lock::{LockChange, LockError, Locked, Relock};
use source::{Content, Kind, Source};

type Outcome<T = ()> = Result<T, Refusal>;

/// Files of a project with the changes of a batch so far.
pub(crate) struct Draft<'w> {
    /// Project before the batch. No command changes its libraries and its
    /// catalog.
    base: &'w LoadedProject,
    policy: &'w Policy,
    storage: &'w dyn Storage,
    /// Files as the workspace sees them, for the check of a new path.
    present: &'w dyn Files,
    /// Path of the project file.
    project: ProjectPath,
    sources: BTreeMap<ProjectPath, Arc<Source>>,
    /// References that the end of the batch has to resolve, with the index of
    /// their command.
    pending: Vec<(usize, ProjectPath, Pending)>,
    command: usize,
    reading: Reading,
    /// Files whose items the commands name, with the first command of each.
    /// Hidden files are left out. In a cell, since look-ups borrow the draft.
    addressed: RefCell<BTreeMap<String, usize>>,
    /// Project of the present sources, when a check of a command has loaded it. The
    /// end of the batch needs it again, and the load is half of its time.
    loaded: RefCell<Option<LoadedProject>>,
    /// Present names of the stages by those before the batch; `None` for one that a
    /// command has removed.
    stages: BTreeMap<Name, Option<Name>>,
}

/// When the text of a changed tree is read again.
enum Reading {
    EachCommand,
    /// After several commands that change one file and do not depend on each
    /// other, with the tree of this file once a command has changed it.
    AfterRun(Option<(ProjectPath, Document)>),
}

/// Reference that a later command of a batch may resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Source(WireReference),
    /// Source of a label, which is no tag.
    LabelSource(WireReference),
    Param(Name),
}

/// Ports of a module or a graph, in the order of a block.
struct Interface<'d> {
    /// Name in messages: the module, or the graph reference.
    shown: String,
    /// Arguments other than wires.
    arguments: Vec<&'d str>,
    params: Vec<&'d str>,
    inputs: Vec<&'d str>,
    outputs: Vec<&'d str>,
    /// Names whose values the block can show.
    showable: Vec<&'d str>,
}

/// What a block instantiates.
enum Target<'d> {
    Module(&'d Module),
    /// Graph of the project.
    Own(&'d ProjectPath, &'d Graph),
    /// Graph of a library, with the path of its file.
    Library(&'d str, &'d Graph),
}

/// Returns the files that a project lists itself, with their kinds.
pub(crate) fn own_files(project: &Project) -> impl Iterator<Item = (&ProjectPath, Kind)> {
    let graphs = project.graphs.iter().map(|graph| &graph.path.value);
    let graphs = [&project.top.value].into_iter().chain(graphs);
    let hardware = project.hardware.iter().map(|path| &path.value);
    let variables = project.variables.iter().map(|path| &path.value);
    graphs
        .map(|path| (path, Kind::Graph))
        .chain(hardware.map(|path| (path, Kind::Hardware)))
        .chain(variables.map(|path| (path, Kind::Variables)))
}

/// Returns the names of the stages. Without a `stage` node, the one stage has the name of
/// the project.
fn stage_names(project: &Project) -> Vec<Name> {
    let stages = project.output.stages.iter();
    let names: Vec<Name> = stages.map(|stage| stage.name.value.clone()).collect();
    if names.is_empty() {
        return vec![project.name.value.clone()];
    }
    names
}

/// Checks that each file of a project has one path only.
fn check_paths(draft: &Draft<'_>) -> Outcome {
    let mut resolved: BTreeMap<String, &ProjectPath> = BTreeMap::new();
    for path in draft.sources.keys() {
        let Ok(place) = draft.storage.resolve(path) else {
            let headline = format!("Cannot resolve {path}");
            return Err(Refusal::from_files(headline, vec![path.clone()]));
        };
        if let Some(other) = resolved.insert(place, path) {
            let headline = format!("Cannot edit project, {other} and {path} name one file");
            let files = vec![other.clone(), path.clone()];
            return Err(Refusal::from_files(headline, files));
        }
    }
    Ok(())
}

/// Returns the number of commands at the start of a batch that change one file and
/// do not read what another one of them writes.
fn independent(commands: &[Command]) -> usize {
    let values = valuations(commands);
    let labels = run_of(commands, |command| match command {
        // Apart from blocks, since a name of both is an error of the project and not
        // of the file.
        Command::AddLabel(label) => Some(&label.graph),
        _ => None,
    });
    let drawn = placements(commands).max(additions(commands));
    drawn.max(values).max(labels)
}

/// Counts the first commands that add blocks, params and notes to one graph. The
/// ends of the wires are checked after the batch, and the names when the result
/// is read.
fn additions(commands: &[Command]) -> usize {
    run_of(commands, |command| match command {
        Command::AddBlock(block) => Some(&block.graph),
        Command::AddParam(param) => Some(&param.graph),
        Command::AddNote { graph, .. } => Some(graph),
        _ => None,
    })
}

/// Counts the first commands that set values. Those of different files do not run
/// together.
fn valuations(commands: &[Command]) -> usize {
    let is_value = |command: &&Command| matches!(command, Command::SetValue { .. });
    commands.iter().take_while(is_value).count()
}

/// Counts the first commands that set nothing but the drawing of one graph.
fn placements(commands: &[Command]) -> usize {
    run_of(commands, |command| match command {
        Command::MoveBlock { graph, .. }
        | Command::OrientBlock { graph, .. }
        | Command::ResizeBlock { graph, .. }
        | Command::SetInputSide { graph, .. }
        | Command::SetShown { graph, .. }
        | Command::ChangeTag { graph, .. }
        | Command::SetVia { graph, .. } => Some(graph),
        Command::ChangeLabel(label) => {
            let is_drawing = matches!(label.wire, WireChange::Keep | WireChange::Route(_));
            (is_drawing && label.doc == Setting::Keep).then_some(&label.graph)
        }
        Command::ChangeNote {
            graph, text: None, ..
        } => Some(graph),
        Command::ChangeInport {
            graph,
            quantity: Setting::Keep,
            doc: Setting::Keep,
            index: None,
            ..
        }
        | Command::ChangeOutport {
            graph,
            from: None,
            doc: Setting::Keep,
            index: None,
            ..
        } => Some(graph),
        _ => None,
    })
}

/// Counts the first commands that have the same `target`.
fn run_of(commands: &[Command], target: impl Fn(&Command) -> Option<&String>) -> usize {
    let Some(first) = commands.first().and_then(&target) else {
        return 0;
    };
    let same = commands.iter().map(target);
    same.take_while(|graph| *graph == Some(first)).count()
}

/// Result of a batch.
pub(crate) struct Edited {
    /// Files whose text differs.
    pub(crate) texts: BTreeMap<ProjectPath, Vec<u8>>,
    pub(crate) project: LoadedProject,
    /// Stages with another name than before, `None` for a removed one.
    pub(crate) stages: BTreeMap<Name, Option<Name>>,
}

/// Applies commands to a project, all or none.
pub(crate) fn apply(
    base: &LoadedProject,
    policy: &Policy,
    storage: &dyn Storage,
    present: &dyn Files,
    commands: &[Command],
    basis: Basis<'_>,
) -> Result<Edited, BatchError> {
    if commands.is_empty() {
        let headline = "Missing command in batch".to_owned();
        return Err(Error::new(EDIT, headline).into());
    }
    let mut draft = Draft::new(base, policy, storage, present)?;
    let start = draft.sources.clone();
    check_paths(&draft).map_err(|refusal| draft.disclosed(refusal))?;
    if let Err(refusal) = draft.run_all(commands) {
        let error = draft.disclosed(refusal);
        return Err(BatchError::at(draft.command, commands.len(), error));
    }
    if let Some((index, refusal)) = draft.unresolved() {
        let error = draft.disclosed(refusal);
        return Err(BatchError::at(index, commands.len(), error));
    }
    if let Basis::Complete(revisions) = basis {
        draft
            .check_basis(revisions)
            .map_err(|(index, error)| BatchError::at(index, commands.len(), error))?;
    }
    // The checks above keep every rule of the load, so this is the last resort.
    let loaded = draft.loaded.take();
    let project = loaded.map_or_else(|| draft.load(), Ok).map_err(|errors| {
        let reason = errors.first().map_or("", |error| &error.headline);
        draft.disclosed(Refusal::from_project(format!("Invalid batch, {reason}")))
    })?;
    let mut stages = draft.stages;
    stages.retain(|before, after| after.as_ref() != Some(before));
    let sources = draft.sources.into_iter();
    let changed = sources.filter(|(path, source)| {
        let old = start.get(path);
        old.is_none_or(|old| old.file.bytes != source.file.bytes)
    });
    let texts = changed.map(|(path, source)| (path, source.file.bytes.clone()));
    Ok(Edited {
        texts: texts.collect(),
        project,
        stages,
    })
}

/// Returns the content of the graph at `path` after commands; `None` when one of
/// them is refused.
pub(crate) fn preview(base: &LoadedProject, path: &str, commands: &[Command]) -> Option<Graph> {
    // A command that changes a graph of the project reads no other file.
    let files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut draft = Draft::new(base, &Policy::Unrestricted, &files, &files).ok()?;
    draft.run_all(commands).ok()?;
    let path = ProjectPath::new(path)?;
    draft.graph(&path).ok().cloned()
}

/// Returns the reason why one of the commands is refused.
pub(crate) fn refusal(base: &LoadedProject, commands: &[Command]) -> Option<Error> {
    let files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut draft = match Draft::new(base, &Policy::Unrestricted, &files, &files) {
        Ok(draft) => draft,
        Err(error) => return Some(error),
    };
    let refusal = draft.run_all(commands).err()?;
    Some(draft.disclosed(refusal))
}

impl<'w> Draft<'w> {
    fn new(
        base: &'w LoadedProject,
        policy: &'w Policy,
        storage: &'w dyn Storage,
        present: &'w dyn Files,
    ) -> Result<Self, Error> {
        let file = base.project();
        let error = |path: &str| Error::new(EDIT, format!("Cannot read {path}"));
        let project = ProjectPath::new(file.path()).ok_or_else(|| error(file.path()))?;
        let mut sources = BTreeMap::new();
        let own = own_files(file.content()).map(|(path, kind)| (path.clone(), kind));
        for (path, kind) in own.chain([(project.clone(), Kind::Project)]) {
            let mut inputs = base.inputs();
            let input = inputs.find(|input| input.name == *path);
            let source = input.and_then(|input| {
                // The project is loaded, so the file has no error.
                Source::parse(&path, input.bytes.clone(), kind).ok()
            });
            let source = source.ok_or_else(|| error(&path))?;
            sources.insert(path, source);
        }
        let stages = stage_names(file.content()).into_iter();
        Ok(Self {
            stages: stages.map(|name| (name.clone(), Some(name))).collect(),
            base,
            policy,
            storage,
            present,
            project,
            sources,
            pending: Vec::new(),
            command: 0,
            reading: Reading::EachCommand,
            addressed: RefCell::default(),
            loaded: RefCell::default(),
        })
    }

    /// Records that the present command names an item of a file.
    fn address(&self, path: &str) {
        if !self.is_hidden(path) {
            let mut addressed = self.addressed.borrow_mut();
            addressed.entry(path.to_owned()).or_insert(self.command);
        }
    }

    /// Checks that every file that a command addresses has a revision. One
    /// that the batch adds has none. The error comes with the index of the command.
    fn check_basis(&self, revisions: &Revisions) -> Result<(), (usize, Error)> {
        let addressed = self.addressed.borrow();
        let is_missing = |path: &str| {
            !revisions.contains_key(path) && self.base.inputs().any(|file| file.name == path)
        };
        let missing = addressed.iter().filter(|(path, _)| is_missing(path));
        match missing.min_by_key(|(_, command)| **command) {
            Some((path, command)) => {
                let error = Error::new(EDIT, format!("Missing revision of {path}"));
                Err((*command, error))
            }
            None => Ok(()),
        }
    }

    /// Returns the error of a refusal, without the content of hidden files.
    fn disclosed(&self, refusal: Refusal) -> Error {
        let is_hidden = match &refusal.evidence {
            Evidence::Files(files) => files.iter().any(|path| self.is_hidden(path)),
            Evidence::Project => {
                self.policy.may_hide() && self.base.inputs().any(|file| self.is_hidden(&file.name))
            }
        };
        if is_hidden { hidden() } else { refusal.error }
    }

    fn is_hidden(&self, path: &str) -> bool {
        self.policy.is_hidden(path, self.storage)
    }

    /// Runs the commands of a batch in their order. After a refusal, the present
    /// command is the refused one.
    fn run_all(&mut self, commands: &[Command]) -> Outcome {
        let mut index = 0;
        while let Some(command) = commands.get(index) {
            let run = independent(&commands[index..]);
            if run > 1 && self.run_together(index, &commands[index..index + run]) {
                index += run;
                continue;
            }
            self.command = index;
            self.run(command)?;
            self.follow_stages(command);
            index += 1;
        }
        Ok(())
    }

    /// Follows the stages through a command that has run. A command that removes one never
    /// adds one of the same name, so a name that is still there is the same stage.
    fn follow_stages(&mut self, command: &Command) {
        let present = stage_names(self.project());
        for stage in self.stages.values_mut() {
            if let Command::RenameStage { name, to } = command
                && stage.as_ref() == Some(name)
            {
                *stage = Some(to.clone());
            }
            stage.take_if(|name| !present.contains(name));
        }
    }

    /// Runs the commands that [`independent`] counts and reads the text of their
    /// graph once, since a move of many blocks has two commands or more for
    /// each. `first` is the index of the first one. Returns `false` and changes
    /// nothing when one is refused; run one by one, they give the error.
    fn run_together(&mut self, first: usize, commands: &[Command]) -> bool {
        let pending = self.pending.len();
        self.reading = Reading::AfterRun(None);
        let is_accepted = commands.iter().enumerate().all(|(index, command)| {
            self.command = first + index;
            self.run(command).is_ok()
        });
        let reading = std::mem::replace(&mut self.reading, Reading::EachCommand);
        let is_accepted = match reading {
            Reading::AfterRun(Some((path, document))) if is_accepted => self
                .edit(&path, |present| {
                    *present = document;
                    Ok(())
                })
                .is_ok(),
            _ => is_accepted,
        };
        if !is_accepted {
            self.pending.truncate(pending);
        }
        is_accepted
    }

    fn run(&mut self, command: &Command) -> Outcome {
        use Command as C;
        use names::Symbol as S;
        match command {
            C::AddBlock(block) => self.add_block(block),
            C::RemoveBlock { graph, name } => self.remove_block(graph, name),
            C::MoveBlock { graph, name, at } => {
                self.edit_block(graph, name, |node| tree::set_at(node, *at))
            }
            C::ResizeBlock { graph, name, size } => self.resize_block(graph, name, *size),
            C::OrientBlock {
                graph,
                name,
                orient,
            } => self.edit_block(graph, name, |node| block::orient(node, *orient)),
            C::SetBlockDoc { graph, name, doc } => self.edit_block(graph, name, |node| {
                tree::set_doc(node.children_mut(), tree::ITEM, doc.as_deref())
            }),
            C::RenameBlock { graph, name, to } => {
                self.rename_in(graph, S::Block, name, to)?;
                self.edit_block(graph, to, |_| Ok(()))
            }
            C::Connect {
                graph,
                block,
                input,
                from,
                side,
                via,
            } => self.connect(graph, block, input, from, *side, via),
            C::BindInput {
                graph,
                block,
                input,
                param,
            } => self.bind_input(graph, block, input, param),
            C::Disconnect {
                graph,
                block,
                input,
            } => self.disconnect(graph, block, input),
            C::SetVia {
                graph,
                block,
                input,
                via,
            } => self.edit_wire(graph, block, input, "via", |node| tree::set_via(node, via)),
            C::SetInputSide {
                graph,
                block,
                input,
                side,
            } => self.edit_wire(graph, block, input, "side", |node| {
                block::set_side(node, *side, nf_core::model::Side::INPUT)
            }),
            C::SetOutputSide {
                graph,
                block,
                output,
                side,
            } => self.set_output_side(graph, block, output, *side),
            C::SetArg {
                graph,
                block,
                arg,
                value,
            } => self.set_arg(graph, block, arg, value),
            C::ClearArg { graph, block, arg } => self.clear_arg(graph, block, arg),
            C::SetShown {
                graph,
                block,
                name,
                shown,
            } => self.set_shown(graph, block, name, *shown),
            C::BindParam {
                graph,
                block,
                param,
                from,
            } => self.bind_param(graph, block, param, from),
            C::UnbindParam {
                graph,
                block,
                param,
            } => self.unbind_param(graph, block, param),
            C::AddParam(param) => self.add_param(param),
            C::ChangeParam {
                graph,
                name,
                kind,
                quantity,
                unit,
                default,
                min,
                max,
                doc,
                index,
            } => {
                let change = interface::ParamChange {
                    kind: *kind,
                    quantity,
                    unit,
                    default: default.as_ref(),
                    limits: [min, max],
                };
                self.change_item(graph, S::Param, name, doc, *index, |node| {
                    change.apply(node)
                })
            }
            C::RemoveParam { graph, name } => self.remove_item(graph, S::Param, name),
            C::RenameParam { graph, name, to } => self.rename_in(graph, S::Param, name, to),
            C::AddSchedule {
                graph,
                name,
                priority,
                doc,
                index,
            } => self.add_item(graph, S::Schedule, name, doc.as_deref(), *index, |node| {
                interface::set_priority(node, *priority)
            }),
            C::ChangeSchedule {
                graph,
                name,
                priority,
                doc,
                index,
            } => self.change_item(graph, S::Schedule, name, doc, *index, |node| {
                interface::set_priority(node, *priority)
            }),
            C::RemoveSchedule { graph, name } => self.remove_item(graph, S::Schedule, name),
            C::RenameSchedule { graph, name, to } => self.rename_in(graph, S::Schedule, name, to),
            C::AddInport {
                graph,
                name,
                quantity,
                at,
                doc,
                index,
            } => self.add_item(graph, S::Inport, name, doc.as_deref(), *index, |node| {
                if let Some(quantity) = quantity {
                    node.set_prop(tree::word("quantity")?, tree::quoted(quantity));
                }
                tree::set_at(node, *at)
            }),
            C::ChangeInport {
                graph,
                name,
                quantity,
                at,
                doc,
                index,
            } => self.change_item(graph, S::Inport, name, doc, *index, |node| {
                interface::set_quantity(node, quantity)?;
                at.map_or(Ok(()), |at| tree::set_at(node, at))
            }),
            C::RemoveInport { graph, name } => self.remove_item(graph, S::Inport, name),
            C::RenameInport { graph, name, to } => self.rename_in(graph, S::Inport, name, to),
            C::AddOutport {
                graph,
                name,
                from,
                at,
                doc,
                index,
            } => {
                self.expect_source(graph, from)?;
                self.add_item(graph, S::Outport, name, doc.as_deref(), *index, |node| {
                    node.set_prop(tree::word("from")?, tree::quoted(&from.to_string()));
                    tree::set_at(node, *at)
                })
            }
            C::ChangeOutport {
                graph,
                name,
                from,
                at,
                doc,
                index,
            } => {
                if let Some(from) = from {
                    self.expect_source(graph, from)?;
                }
                self.change_item(graph, S::Outport, name, doc, *index, |node| {
                    if let Some(from) = from {
                        node.set_prop(tree::word("from")?, tree::quoted(&from.to_string()));
                    }
                    at.map_or(Ok(()), |at| tree::set_at(node, at))
                })
            }
            C::RemoveOutport { graph, name } => self.remove_item(graph, S::Outport, name),
            C::RenameOutport { graph, name, to } => self.rename_in(graph, S::Outport, name, to),
            C::AddLabel(label) => self.add_label(label),
            C::ChangeLabel(label) => self.change_label(label),
            C::RenameLabel { graph, name, to } => self.rename_in(graph, S::Label, name, to),
            C::RemoveLabel { graph, name } => self.remove_label(graph, name),
            C::AddTag {
                graph,
                label,
                name,
                at,
                orient,
                reader,
            } => self.add_tag(&label::TagRequest {
                graph,
                label,
                name: name.as_ref(),
                at: *at,
                orient: *orient,
                readers: reader,
            }),
            C::ChangeTag {
                graph,
                label,
                name,
                at,
                orient,
            } => self.change_tag(graph, label, name, *at, *orient),
            C::RemoveTag { graph, label, name } => self.remove_tag(graph, label, name),
            C::WiresToLabel {
                graph,
                from,
                name,
                at,
                reader,
            } => self.wires_to_label(&label::LabelRequest {
                graph,
                from,
                name,
                at: *at,
                readers: reader.as_deref(),
            }),
            C::LabelToWires { graph, name } => self.label_to_wires(graph, name),
            C::AddNote {
                graph,
                text,
                at,
                index,
            } => self.add_note(graph, text, *at, *index),
            C::ChangeNote {
                graph,
                note,
                expect,
                text,
                at,
            } => self.edit_note(graph, *note, expect, |nodes, place| {
                interface::change_note(&mut nodes[place], text.as_deref(), *at)
            }),
            C::RemoveNote {
                graph,
                note,
                expect,
            } => self.edit_note(graph, *note, expect, |nodes, place| {
                nodes.remove(place);
                Ok(())
            }),
            C::SetGraphDoc { graph, doc } => {
                let path = self.graph_path(graph)?;
                self.edit(&path, |document| {
                    tree::set_doc(document.nodes_mut(), tree::GRAPH, doc.as_deref())
                })
            }
            C::SetValue { file, name, value } => self.set_value(file.as_deref(), name, value),
            C::RemoveValue { file, name } => self.remove_value(file.as_deref(), name),
            C::AddPeripheral {
                name,
                instance,
                slot,
            } => self.add_peripheral(name, instance, slot),
            C::ChangePeripheral {
                name,
                instance,
                slot,
            } => self.change_peripheral(name, instance.as_ref(), slot),
            C::RemovePeripheral { name } => self.remove_peripheral(name),
            C::RenamePeripheral { name, to } => {
                let path = self.hardware_path()?;
                self.rename(&path, S::Peripheral, name, to)
            }
            C::AddStage {
                name,
                blocks,
                before,
            } => self.add_stage(name, blocks, before.as_ref()),
            C::RemoveStage(stage) => self.remove_stage(&stage.name, stage.blocks.as_ref()),
            C::MoveStage { name, before } => self.move_stage(name, before.as_ref()),
            C::RenameStage { name, to } => self.rename_stage(name, to),
            C::SetBlockStage { blocks, stage } => self.set_block_stage(blocks, stage),
            C::AddGraph { name, path } => self.add_graph(name, path.as_ref()),
            C::CreateSubsystem {
                graph,
                blocks,
                name,
                new_graph,
                path,
                at,
            } => self.create_subsystem(&subsystem::Request {
                graph: self.graph_path(graph)?,
                blocks,
                name,
                new_graph,
                path: path.as_ref(),
                at: *at,
            }),
        }
    }

    /// Returns the content of the project file.
    fn project(&self) -> &Project {
        match self
            .sources
            .get(&self.project)
            .map(|source| &source.content)
        {
            Some(Content::Project(project)) => project,
            // No command removes the project file or changes its kind.
            _ => self.base.project().content(),
        }
    }

    fn graph(&self, path: &ProjectPath) -> Outcome<&Graph> {
        match self.sources.get(path).map(|source| &source.content) {
            Some(Content::Graph(graph)) => Ok(graph),
            _ => Err(Refusal::new(format!("Unknown graph {path}"))),
        }
    }

    /// Returns the paths of the graphs, the top graph first.
    fn graph_paths(&self) -> Vec<ProjectPath> {
        let own = own_files(self.project());
        let graphs = own.filter(|(_, kind)| *kind == Kind::Graph);
        graphs.map(|(path, _)| path.clone()).collect()
    }

    fn is_top(&self, path: &ProjectPath) -> bool {
        self.project().top.value == *path
    }

    fn hardware(&self, path: &ProjectPath) -> Option<&Hardware> {
        match &self.sources.get(path)?.content {
            Content::Hardware(hardware) => Some(hardware),
            _ => None,
        }
    }

    /// Finds the graph that a command names, by the path of its file or by its
    /// name in the project file. A hidden graph is as unknown as one that does
    /// not exist.
    fn graph_path(&self, target: &str) -> Outcome<ProjectPath> {
        let unknown = || Refusal::new(format!("Unknown graph {}", Shown(target)));
        let own = self.graph_paths().into_iter().find(|path| path == target);
        if let Some(path) = own {
            let is_hidden = self.is_hidden(&path);
            self.address(&path);
            return if is_hidden { Err(unknown()) } else { Ok(path) };
        }
        let mut library_files = self.base.libraries().iter().flat_map(|library| {
            let graphs = library.graphs().map(|(_, file)| file.path());
            graphs.map(|path| (path, library.entry().name.value.as_str()))
        });
        let mut found = library_files.find(|(path, _)| *path == target);
        // The names of the graphs are content of the project file.
        if found.is_none()
            && !self.is_hidden(&self.project)
            && let Some(reference) = graph_reference(target)
        {
            match reference {
                GraphReference::Own(name) => {
                    let entry = self.project().graphs.get(&name);
                    let path = entry.map(|entry| entry.path.value.clone());
                    let path = path.filter(|path| !self.is_hidden(path));
                    if let Some(path) = &path {
                        self.address(path);
                    }
                    return path.ok_or_else(unknown);
                }
                GraphReference::Library { library, graph } => {
                    let entry = self.base.libraries().get(&library);
                    found = entry.and_then(|entry| {
                        let file = entry.graph(&graph)?;
                        Some((file.path(), entry.entry().name.value.as_str()))
                    });
                }
            }
        }
        match found {
            Some((path, library)) if !self.is_hidden(path) => Err(library_file(path, library)),
            _ => Err(unknown()),
        }
    }

    /// Refuses a file of a library, which other projects use as well, in every
    /// way to name it.
    fn check_library(&self, path: &ProjectPath) -> Outcome {
        for library in self.project().libraries.iter() {
            if self.is_below(path, &library.path.value)? {
                return Err(library_file(path, &library.name.value));
            }
        }
        Ok(())
    }

    /// Returns whether a file is in a directory, by its path or by the one
    /// that the storage resolves.
    fn is_below(&self, path: &ProjectPath, directory: &ProjectPath) -> Outcome<bool> {
        let resolve = |path: &ProjectPath| {
            let error = |_| Refusal::new(format!("Cannot resolve {path}"));
            self.storage.resolve(path).map_err(error)
        };
        let (file, below) = (resolve(path)?, resolve(directory)?);
        let rest = file.strip_prefix(below.as_str());
        let is_resolved = rest.is_some_and(|rest| rest.starts_with('/'));
        Ok(is_resolved || path.is_within(directory))
    }

    /// Changes the tree of a file.
    fn edit(
        &mut self,
        path: &ProjectPath,
        change: impl FnOnce(&mut Document) -> Outcome,
    ) -> Outcome {
        let Some(source) = self.sources.get(path) else {
            return Err(Refusal::new(format!("Unknown file {path}")));
        };
        if let Reading::AfterRun(changed) = &mut self.reading {
            let (present, document) =
                changed.get_or_insert_with(|| (path.clone(), source.document.clone()));
            if present != path {
                return Err(Refusal::new(format!("Unexpected file {path}")));
            }
            return change(document);
        }
        self.policy.check_edit(path, self.storage)?;
        self.check_library(path)?;
        let mut document = source.document.clone();
        change(&mut document)?;
        if document == source.document {
            return Ok(());
        }
        let changed = source.with(path, &document);
        let changed = changed.map_err(|errors| invalid_result(path, &errors))?;
        if *path == self.project
            && !matches!(self.policy, Policy::Unrestricted)
            && access_nodes(&changed.document) != access_nodes(&source.document)
        {
            let headline = format!("Cannot change ai node of {path}");
            return Err(Error::new(ACCESS, headline).into());
        }
        self.set_source(path, changed);
        Ok(())
    }

    /// Adds a file with the canonical form of `document`.
    fn create(&mut self, path: &ProjectPath, kind: Kind, document: &Document) -> Outcome {
        self.policy.check_create(path, self.storage)?;
        self.check_library(path)?;
        let is_same = |other: &ProjectPath| other.eq_ignore_ascii_case(path);
        let is_missing = matches!(self.present.read(path), Err(ReadError::Missing));
        if self.sources.keys().any(is_same) || !is_missing {
            return Err(Refusal::new(format!("Duplicate file {path}")));
        }
        let file = SourceFile {
            name: path.to_string(),
            bytes: document.to_source().into_bytes(),
        };
        let source = nf_core::model::canonical(&file, kind.format())
            .and_then(|text| Source::parse(path, text.into_bytes(), kind));
        let source = source.map_err(|errors| invalid_result(path, &errors))?;
        self.set_source(path, source);
        Ok(())
    }

    fn set_source(&mut self, path: &ProjectPath, source: Arc<Source>) {
        self.sources.insert(path.clone(), source);
        self.loaded = RefCell::default();
    }

    /// Returns what a block instantiates; `None` when the project does not
    /// tell.
    fn target(&self, block: &Block) -> Option<Target<'_>> {
        match &block.kind {
            BlockKind::Module(module) => {
                let modules = &self.base.catalog().modules;
                modules.get(&module.value).map(Target::Module)
            }
            BlockKind::Graph { reference, .. } => self.referenced(&reference.value),
        }
    }

    fn referenced(&self, reference: &GraphReference) -> Option<Target<'_>> {
        match reference {
            GraphReference::Own(name) => {
                let path = &self.project().graphs.get(name)?.path.value;
                let (path, source) = self.sources.get_key_value(path)?;
                match &source.content {
                    Content::Graph(graph) => Some(Target::Own(path, graph)),
                    _ => None,
                }
            }
            GraphReference::Library { library, graph } => {
                let file = self.base.libraries().get(library)?.graph(graph)?;
                Some(Target::Library(file.path(), file.content()))
            }
        }
    }

    /// Returns the ports of a block; `None` when they are unknown or in a
    /// hidden file, so that neither an error nor the place of a new input
    /// discloses them.
    fn interface(&self, block: &Block) -> Option<Interface<'_>> {
        let target = self.visible_target(block)?;
        let shown = match &block.kind {
            BlockKind::Module(module) => module.value.to_string(),
            BlockKind::Graph { reference, .. } => reference.value.to_string(),
        };
        Some(match target {
            Target::Module(module) => {
                let is_link = |kind: &ArgumentKind| matches!(kind, ArgumentKind::Link { .. });
                let names = |wanted: bool| {
                    let arguments = module.arguments.iter();
                    let arguments = arguments.filter(|a| is_link(&a.kind) == wanted);
                    arguments.map(|argument| argument.name.as_str()).collect()
                };
                let outputs = module.outputs.iter();
                Interface {
                    shown,
                    arguments: names(false),
                    params: Vec::new(),
                    inputs: names(true),
                    outputs: outputs.map(|output| output.name.as_str()).collect(),
                    showable: module.showable().map(|a| a.name.as_str()).collect(),
                }
            }
            Target::Own(_, graph) | Target::Library(_, graph) => Interface {
                shown,
                arguments: item_names(&graph.schedules),
                params: item_names(&graph.params),
                inputs: item_names(&graph.inports),
                outputs: item_names(&graph.outports),
                showable: graph.showable().collect(),
            },
        })
    }

    /// Returns what a block instantiates, and records that the present command reads
    /// it; `None` when it is unknown or hidden.
    fn visible_target(&self, block: &Block) -> Option<Target<'_>> {
        let target = self.target(block)?;
        let file: &str = match &target {
            Target::Module(module) => &module.location.path,
            Target::Own(path, _) => path,
            Target::Library(path, _) => path,
        };
        if self.is_hidden(file) {
            return None;
        }
        // Of a module, only an update of the catalog changes the names.
        if !matches!(target, Target::Module(_)) {
            self.address(file);
        }
        Some(target)
    }

    /// Records the source of a wire for the end of the batch.
    fn expect_source(&mut self, graph: &str, from: &WireReference) -> Outcome {
        let path = self.graph_path(graph)?;
        self.expect(path, Pending::Source(from.clone()));
        Ok(())
    }

    fn expect(&mut self, path: ProjectPath, reference: Pending) {
        self.pending.push((self.command, path, reference));
    }

    /// Returns the first reference that the batch has added and that leads
    /// nowhere, with the index of its command.
    fn unresolved(&mut self) -> Option<(usize, Refusal)> {
        for (index, path, reference) in std::mem::take(&mut self.pending) {
            // The look-up addresses files on behalf of this command.
            self.command = index;
            let Ok(graph) = self.graph(&path) else {
                continue;
            };
            if let Pending::LabelSource(from) = &reference
                && graph.label_of(from).is_some()
                && let Some(label) = names::label_from(graph, from)
            {
                return Some((index, label::names_a_label(from, label)));
            }
            let is_missing = match &reference {
                Pending::Source(from) | Pending::LabelSource(from) => {
                    names::reads(graph, from) && !self.has_source(graph, from)
                }
                Pending::Param(param) => {
                    names::reads_param(graph, param) && graph.params.get(param).is_none()
                }
            };
            if is_missing {
                return Some((index, unknown_reference(&reference)));
            }
        }
        None
    }

    /// Returns whether a graph has the source of a wire, as far as is known.
    fn has_source(&self, graph: &Graph, from: &WireReference) -> bool {
        if graph.label_of(from).is_some() {
            return true;
        }
        match from {
            WireReference::Inport(inport) => graph.inports.get(inport).is_some(),
            WireReference::Output { block, output } => graph.blocks.get(block).is_some_and(|b| {
                let interface = self.interface(b);
                interface.is_none_or(|i| i.outputs.contains(&output.as_str()))
            }),
        }
    }

    /// Loads the project with the changes so far.
    fn load(&self) -> Result<LoadedProject, Vec<Diagnostic>> {
        let files = Snapshot {
            draft: self,
            base: self.base.files().map(|f| (f.name.as_str(), f)).collect(),
        };
        let project = match self.sources.get(&self.project) {
            Some(source) => source.file.clone(),
            None => self.base.project().source().clone(),
        };
        LoadedProject::load(project, &files)
    }
}

fn unknown_reference(reference: &Pending) -> Refusal {
    Refusal::new(match reference {
        Pending::Source(from) | Pending::LabelSource(from) => format!("Unknown source {from}"),
        Pending::Param(param) => format!("Unknown param {param}"),
    })
}

fn item_names<T: nf_core::model::Named>(items: &Items<T>) -> Vec<&str> {
    items.iter().map(nf_core::model::Named::name).collect()
}

fn library_file(path: &str, library: &str) -> Refusal {
    Refusal::new(format!("Cannot change {path}, file of library {library}"))
}

fn invalid_result(path: &ProjectPath, errors: &[Diagnostic]) -> Refusal {
    let reason = errors.first().map_or("", |error| &error.headline);
    Refusal::new(format!("Invalid change of {path}, {reason}"))
}

/// Returns the text of the `ai` nodes with their comments.
fn access_nodes(document: &Document) -> String {
    let nodes = document.nodes().iter();
    let mut found = Document::default();
    let nodes = nodes.filter(|node| tree::kind(node) == "ai");
    found.nodes_mut().extend(nodes.cloned());
    found.to_layout()
}

/// Files of a project with the changes of a draft.
struct Snapshot<'d> {
    draft: &'d Draft<'d>,
    base: BTreeMap<&'d str, &'d SourceFile>,
}

impl Files for Snapshot<'_> {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let source = self.draft.sources.get(path);
        let file = source.map(|source| &source.file);
        let file = file.or_else(|| self.base.get(path).copied());
        file.map(|file| file.bytes.clone())
            .ok_or(ReadError::Missing)
    }
}

impl Listing for Snapshot<'_> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        // The libraries and the catalog, the only directories that a project
        // lists, are those of the base.
        let below = self.base.keys().filter_map(|path| {
            let rest = path.strip_prefix(directory)?;
            rest.strip_prefix('/')
        });
        let below: Vec<&str> = below.collect();
        if below.is_empty() {
            return Err(ReadError::Missing);
        }
        let names = below.into_iter().filter(|path| !path.contains('/'));
        Ok(names.map(str::to_owned).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use nf_core::model::{Access, LoadedProject, ProjectPath, SourceFile};
    use nf_core::netlist::Directory;

    use super::{Draft, tree};
    use crate::policy::{Origin, Policy};

    /// No command changes the `ai` node, so this calls the function below
    /// them.
    #[test]
    fn an_edit_for_an_ai_client_keeps_the_ai_node() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let root = fixtures.join("examples/bench");
        let mut bytes = std::fs::read(root.join("bench.nfproj")).expect("example is readable");
        bytes.extend(b"ai default=edit\n");
        let source = SourceFile {
            name: "bench.nfproj".to_owned(),
            bytes,
        };
        let storage = Directory(root);
        // The names of the inputs are project paths, as in a workspace.
        let project = LoadedProject::load(source, &Names(storage.clone())).expect("example loads");
        let content = project.project().content();
        let path = ProjectPath::new("bench.nfproj").expect("path is valid");
        for (origin, expected) in [
            (Origin::User, None),
            (
                Origin::Ai,
                Some("[access error]: Cannot change ai node of bench.nfproj"),
            ),
        ] {
            let policy = Policy::new(origin, Some(content), Access::Edit, &storage);
            let mut draft = Draft::new(&project, &policy, &storage, &storage).expect("files fit");
            let result = draft.edit(&path, |document| {
                let node = tree::child(document.nodes_mut(), "ai").expect("node exists");
                node.set_prop(tree::word("default")?, tree::bare("read"));
                Ok(())
            });
            let error = result.err().map(|refusal| refusal.error.to_string());
            assert_eq!(error.as_deref(), expected);
        }
    }

    /// Files of a directory under their project paths.
    struct Names(Directory);

    impl nf_core::netlist::Files for Names {
        fn name(&self, path: &str) -> String {
            path.to_owned()
        }

        fn read(&self, path: &str) -> Result<Vec<u8>, nf_core::netlist::ReadError> {
            self.0.read(path)
        }
    }

    impl nf_core::catalog::Listing for Names {
        fn list(&self, directory: &str) -> Result<Vec<String>, nf_core::netlist::ReadError> {
            self.0.list(directory)
        }
    }
}
