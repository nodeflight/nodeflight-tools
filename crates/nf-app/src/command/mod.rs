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

//! Edit commands and their JSON form.
//!
//! A command names what it changes by the names of the files. The field `in`
//! names the graph: the project path of its file, or the name that the
//! project file gives it. A field that is left out has its default when a
//! command adds an item, and keeps its value when a command changes one, where
//! `null` removes it.
//!
//! ```
//! use nf_app::command::{Command, from_json};
//!
//! let text = r#"[{"op": "connect", "in": "system.nfgraph",
//!                 "block": "lp", "input": "in", "from": "gen.out"}]"#;
//! let commands = from_json(text).expect("text is valid");
//! assert!(matches!(&commands[..], [Command::Connect { block, .. }] if *block == "lp"));
//! ```

pub(crate) mod json;
mod label;
mod param;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::catalog::DisplayUnit;
use nf_core::compile::WireTarget;
use nf_core::model::{
    ArgumentValue, GraphReference, HierarchicalName, InnerPath, Literal, Name, Orientation, Point,
    QuantityText, Side, Size, WireReference,
};
use serde::{Deserialize, Serialize};

pub(crate) use json::{graph_reference, wire_reference};
pub use label::{ChangedLabel, LabelWire, NewLabel, NewTag, WireChange};
pub use param::NewParam;

use crate::error::{BatchError, Error};

/// Change of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Adds a block.
    AddBlock(NewBlock),
    /// Removes a block with the wires that read it, the values of its params
    /// and its name in the stages.
    RemoveBlock {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },
    /// Sets the top left corner of a block. Its wires keep their bends.
    MoveBlock {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        at: Point,
    },
    /// Sets the size of a block, or leaves it to the editor.
    ResizeBlock {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        /// `None` for the default size.
        #[serde(with = "json::one")]
        size: Option<Size>,
    },
    OrientBlock {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        orient: Orientation,
    },
    /// Sets or removes the description of a block.
    SetBlockDoc {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        doc: Option<String>,
    },
    /// Gives a block another name, also in its wires, the values of its params
    /// and the stages.
    RenameBlock {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },

    /// Wires an input. A present wire is replaced; its side stays, its bends
    /// do not.
    Connect {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        input: Name,
        #[serde(with = "json::one")]
        from: WireReference,
        /// `None` keeps the side.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        side: Option<Side>,
        #[serde(default, skip_serializing_if = "Vec::is_empty", with = "json::many")]
        via: Vec<Point>,
    },
    /// Lets an input read a param of the graph.
    BindInput {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        input: Name,
        #[serde(with = "json::one")]
        param: Name,
    },
    /// Leaves an input in its place without a source, which is an error of the graph. An
    /// input that the block does not have yet is added.
    OpenInput {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        input: Name,
    },
    /// Removes an input with its wire or param.
    Disconnect {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        input: Name,
    },
    /// Sets the bends of the wire of an input, from its source on. Without one,
    /// the wire is routed automatically.
    SetVia {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        input: Name,
        #[serde(with = "json::many")]
        via: Vec<Point>,
    },
    /// Sets the side of the port of a wired input.
    SetInputSide {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        input: Name,
        #[serde(with = "json::one")]
        side: Side,
    },
    /// Sets the side of the port of an output.
    SetOutputSide {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        output: Name,
        #[serde(with = "json::one")]
        side: Side,
    },

    /// Sets an argument of a block that is not a wire.
    SetArg {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        arg: Name,
        #[serde(with = "json::one")]
        value: ArgumentValue,
    },
    ClearArg {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        arg: Name,
    },
    /// Marks an argument, an inport or a param whose value the block shows in the
    /// drawing, or removes the mark.
    SetShown {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        name: Name,
        shown: bool,
    },
    /// Binds a param of an instance to a param of the graph that holds it.
    BindParam {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        /// Param of the instance.
        #[serde(with = "json::one")]
        param: Name,
        /// Param of the graph.
        #[serde(with = "json::one")]
        from: Name,
    },
    UnbindParam {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        block: Name,
        #[serde(with = "json::one")]
        param: Name,
    },

    AddParam(NewParam),
    ChangeParam {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            rename = "type",
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        kind: Option<ParamType>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        quantity: Setting<QuantityText>,
        /// Unit that tools show the values in.
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        unit: Setting<DisplayUnit>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        default: Option<Constant>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        min: Setting<Literal>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        max: Setting<Literal>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        doc: Setting<String>,
        /// Place among the params, counted from 0.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Removes a param that nothing reads, with its values.
    RemoveParam {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },
    RenameParam {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },

    /// Adds a schedule of the hardware patch, or a schedule port without
    /// `priority`.
    AddSchedule {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        priority: Option<u8>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        doc: Option<String>,
        /// Place among the schedules, counted from 0; `None` for the last.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    ChangeSchedule {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        priority: Option<u8>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        doc: Setting<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Removes a schedule that no block uses.
    RemoveSchedule {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },
    RenameSchedule {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },

    AddInport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        quantity: Option<QuantityText>,
        #[serde(with = "json::one")]
        at: Point,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        doc: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    ChangeInport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        quantity: Setting<QuantityText>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        doc: Setting<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Removes an inport that no instance wires. Its readers stay without a source.
    RemoveInport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },
    RenameInport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },

    /// Adds an outport. Without `from` it has no source, which is an error of the graph.
    AddOutport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        from: Option<WireReference>,
        #[serde(with = "json::one")]
        at: Point,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        doc: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    ChangeOutport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        from: Setting<WireReference>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
        #[serde(
            default,
            skip_serializing_if = "Setting::is_keep",
            with = "json::setting"
        )]
        doc: Setting<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    /// Removes an outport that no wire of an instance reads.
    RemoveOutport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },
    RenameOutport {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },

    /// Adds a label, with its tags.
    AddLabel(NewLabel),
    /// Sets the source, the bends of its wire, the place, the direction or the
    /// description of a label. The bends go with the source that they led to.
    ChangeLabel(ChangedLabel),
    /// Gives a label another name, also in the wires that read it.
    RenameLabel {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },
    /// Removes a label with its tags and the wires that read them.
    RemoveLabel {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },
    /// Adds a tag to a label, and lets inputs and outports read it.
    AddTag {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        label: Name,
        /// `None` for the next free name, `t1` first.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        name: Option<Name>,
        /// `None` for the place beside the input of the first reader.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
        /// `None` for the direction into the first reader, or to the right.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        orient: Option<Orientation>,
        /// Inputs and outports whose wires start at the tag from now on.
        #[serde(default, skip_serializing_if = "Vec::is_empty", with = "json::many")]
        reader: Vec<WireTarget>,
    },
    ChangeTag {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        label: Name,
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        orient: Option<Orientation>,
    },
    /// Removes a tag with the wires that read it.
    RemoveTag {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        label: Name,
        #[serde(with = "json::one")]
        name: Name,
    },
    /// Replaces wires from one source by a new label at the source, with a tag at
    /// each reader.
    WiresToLabel {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        from: WireReference,
        /// Name of the new label.
        #[serde(with = "json::one")]
        name: Name,
        /// Place of the label; `None` for the place beside the source.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
        /// Readers of the wires; `None` for every reader of the source.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        reader: Option<Vec<WireTarget>>,
    },
    /// Replaces a label by direct wires from its source.
    LabelToWires {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        name: Name,
    },

    AddNote {
        #[serde(rename = "in")]
        graph: String,
        text: String,
        #[serde(with = "json::one")]
        at: Point,
        /// Place among the notes, counted from 0; `None` for the last.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    ChangeNote {
        #[serde(rename = "in")]
        graph: String,
        /// Place of the note among the notes of the graph, counted from 0.
        note: usize,
        /// Present text of the note. The command does not apply to another one.
        expect: String,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        text: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
    },
    RemoveNote {
        #[serde(rename = "in")]
        graph: String,
        note: usize,
        /// Present text of the note.
        expect: String,
    },
    /// Sets or removes the description of a graph.
    SetGraphDoc {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::one")]
        doc: Option<String>,
    },

    /// Sets the value of a param of the project.
    SetValue {
        /// Variables file. `None` for the last one that has a value of the
        /// param, which is the one that applies, else the last one.
        #[serde(
            default,
            rename = "in",
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        file: Option<String>,
        #[serde(with = "json::one")]
        name: HierarchicalName,
        #[serde(with = "json::one")]
        value: Constant,
    },
    RemoveValue {
        /// Variables file. `None` for the last one that has a value of the
        /// param.
        #[serde(
            default,
            rename = "in",
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        file: Option<String>,
        #[serde(with = "json::one")]
        name: HierarchicalName,
    },

    AddPeripheral {
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        instance: Name,
        /// Resources by slot.
        #[serde(
            default,
            skip_serializing_if = "BTreeMap::is_empty",
            with = "json::map"
        )]
        slot: BTreeMap<Name, Name>,
    },
    ChangePeripheral {
        #[serde(with = "json::one")]
        name: Name,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        instance: Option<Name>,
        /// Resources by slot, `None` to remove one. The other slots stay.
        #[serde(
            default,
            skip_serializing_if = "BTreeMap::is_empty",
            with = "json::map"
        )]
        slot: BTreeMap<Name, Option<Name>>,
    },
    /// Removes a peripheral that no block uses.
    RemovePeripheral {
        #[serde(with = "json::one")]
        name: Name,
    },
    RenamePeripheral {
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },

    /// Adds a stage of the netlist, with blocks of the top graph that leave
    /// their stages.
    AddStage {
        #[serde(with = "json::one")]
        name: Name,
        #[serde(default, skip_serializing_if = "Vec::is_empty", with = "json::many")]
        blocks: Vec<Name>,
        /// Stage that loads next; `None` for the last place.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        before: Option<Name>,
    },
    /// Removes a stage. One with blocks needs a choice for them.
    RemoveStage(RemovedStage),
    /// Changes the place of a stage in the order of loading. Every block keeps
    /// its stage.
    MoveStage {
        #[serde(with = "json::one")]
        name: Name,
        /// Stage that loads next; `None` for the last place.
        #[serde(with = "json::one")]
        before: Option<Name>,
    },
    RenameStage {
        #[serde(with = "json::one")]
        name: Name,
        #[serde(with = "json::one")]
        to: Name,
    },
    /// Moves blocks of the top graph to a stage. A later stage that keeps no
    /// block goes.
    SetBlockStage {
        #[serde(with = "json::many")]
        blocks: Vec<Name>,
        #[serde(with = "json::one")]
        stage: Name,
    },

    /// Adds a graph without content to the project.
    AddGraph {
        #[serde(with = "json::one")]
        name: Name,
        /// File of the graph; `None` for `<name>.nfgraph` beside the project file.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        path: Option<InnerPath>,
    },

    /// Moves blocks into a new graph of the project, and puts an instance of it
    /// in their place.
    CreateSubsystem {
        #[serde(rename = "in")]
        graph: String,
        #[serde(with = "json::many")]
        blocks: Vec<Name>,
        /// Name of the instance.
        #[serde(with = "json::one")]
        name: Name,
        /// Name of the new graph.
        #[serde(rename = "graph", with = "json::one")]
        new_graph: Name,
        /// File of the new graph; `None` for `<graph>.nfgraph` beside the
        /// project file.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        path: Option<InnerPath>,
        /// Place of the instance; `None` for the top left corner of the blocks.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "json::optional"
        )]
        at: Option<Point>,
    },
}

/// Reads a list of commands, the JSON form of a batch.
pub fn from_json(text: &str) -> Result<Vec<Command>, Error> {
    serde_json::from_str(text).map_err(|error| Error::new("json error", capitalized(&error)))
}

/// Reads the commands of a batch, each parsed as JSON already. An error names the
/// index of the command in place of a position in the text.
pub fn from_values(values: Vec<serde_json::Value>) -> Result<Vec<Command>, BatchError> {
    let count = values.len();
    let commands = values.into_iter().enumerate().map(|(index, value)| {
        serde_json::from_value(value).map_err(|error| {
            let error = Error::new("json error", capitalized(&error));
            BatchError::at(index, count, error)
        })
    });
    commands.collect()
}

/// Writes the JSON form of a batch.
pub fn to_json(commands: &[Command]) -> Result<String, Error> {
    serde_json::to_string(commands).map_err(|error| Error::new("json error", capitalized(&error)))
}

/// Returns the text of an error as a headline.
fn capitalized(error: &serde_json::Error) -> String {
    let text = nf_core::Shown(&error.to_string()).to_string();
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(chars).collect()
}

/// Change of a value that may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Setting<T> {
    #[default]
    Keep,
    /// Removes the value.
    Clear,
    Set(T),
}

/// Returns whether an orientation is the default, which the JSON form leaves out.
pub(crate) fn is_right(orientation: &Orientation) -> bool {
    *orientation == Orientation::default()
}

impl<T> Setting<T> {
    fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

/// Type of a param.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    Float,
    Int,
    Bool,
}

impl ParamType {
    pub(crate) fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "float" => Self::Float,
            "int" => Self::Int,
            "bool" => Self::Bool,
            _ => return None,
        })
    }
}

impl fmt::Display for ParamType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Float => "float",
            Self::Int => "int",
            Self::Bool => "bool",
        })
    }
}

/// Value of a param.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constant {
    Number(Literal),
    Bool(bool),
}

/// Stage to remove.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RemovedStageFields", into = "RemovedStageFields")]
pub struct RemovedStage {
    pub name: Name,
    /// `None` for a stage without blocks.
    pub blocks: Option<BlocksOfStage>,
}

/// What happens to the blocks of a stage that is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlocksOfStage {
    /// They move to the stage with this name.
    Merge(Name),
    /// They are removed. The list has every block of the stage, so that none goes
    /// that the client has not seen.
    Delete(Vec<Name>),
}

/// JSON form of [`RemovedStage`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemovedStageFields {
    #[serde(with = "json::one")]
    name: Name,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    into: Option<Name>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    delete: Option<Vec<Name>>,
}

impl TryFrom<RemovedStageFields> for RemovedStage {
    type Error = &'static str;

    fn try_from(fields: RemovedStageFields) -> Result<Self, Self::Error> {
        let blocks = match (fields.into, fields.delete) {
            (Some(_), Some(_)) => return Err("Unexpected delete beside into"),
            (Some(into), None) => Some(BlocksOfStage::Merge(into)),
            (None, Some(blocks)) => Some(BlocksOfStage::Delete(blocks)),
            (None, None) => None,
        };
        Ok(Self {
            name: fields.name,
            blocks,
        })
    }
}

impl From<RemovedStage> for RemovedStageFields {
    fn from(stage: RemovedStage) -> Self {
        let (into, delete) = match stage.blocks {
            None => (None, None),
            Some(BlocksOfStage::Merge(into)) => (Some(into), None),
            Some(BlocksOfStage::Delete(blocks)) => (None, Some(blocks)),
        };
        Self {
            name: stage.name,
            into,
            delete,
        }
    }
}

/// Block to add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BlockFields", into = "BlockFields")]
pub struct NewBlock {
    /// Graph that takes the block.
    pub graph: String,
    pub name: Name,
    pub kind: NewBlockKind,
    pub at: Point,
    pub orient: Orientation,
    /// `None` for the default size.
    pub size: Option<Size>,
    pub doc: Option<String>,
    pub arguments: BTreeMap<Name, ArgumentValue>,
    /// Names whose values the block shows, in any order.
    pub shown: BTreeSet<Name>,
    pub inputs: BTreeMap<Name, NewInput>,
    /// Outputs on another side than the default.
    pub outputs: BTreeMap<Name, NewOutput>,
}

/// What a [`NewBlock`] instantiates.
#[derive(Debug, Clone, PartialEq)]
pub enum NewBlockKind {
    Module(Name),
    Graph {
        reference: GraphReference,
        /// Bindings by the param of the instance.
        params: BTreeMap<Name, NewBinding>,
    },
}

/// Param of the graph that a param of an instance follows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewBinding {
    #[serde(with = "json::one")]
    pub from: Name,
}

/// Place of an output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewOutput {
    #[serde(with = "json::one")]
    pub side: Side,
}

/// Source of an input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "InputFields", into = "InputFields")]
pub enum NewInput {
    Wire {
        from: WireReference,
        side: Side,
        via: Vec<Point>,
    },
    Param(Name),
    /// Leaves the input without a source, which is an error of the graph.
    Open,
}

/// JSON form of [`NewInput`].
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct InputFields {
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    from: Option<WireReference>,
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    param: Option<Name>,
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    side: Option<Side>,
    #[serde(skip_serializing_if = "Vec::is_empty", with = "json::many")]
    via: Vec<Point>,
}

impl TryFrom<InputFields> for NewInput {
    type Error = &'static str;

    fn try_from(fields: InputFields) -> Result<Self, Self::Error> {
        match (fields.from, fields.param) {
            (Some(from), None) => Ok(Self::Wire {
                from,
                side: fields.side.unwrap_or(Side::INPUT),
                via: fields.via,
            }),
            (None, Some(_)) if fields.side.is_some() => Err("Unexpected side beside param"),
            (None, Some(_)) if !fields.via.is_empty() => Err("Unexpected via beside param"),
            (None, Some(param)) => Ok(Self::Param(param)),
            (None, None) if fields.side.is_some() => Err("Unexpected side without from"),
            (None, None) if !fields.via.is_empty() => Err("Unexpected via without from"),
            (None, None) => Ok(Self::Open),
            (Some(_), Some(_)) => Err("Expected at most one of from, param"),
        }
    }
}

impl From<NewInput> for InputFields {
    fn from(input: NewInput) -> Self {
        match input {
            NewInput::Wire { from, side, via } => Self {
                from: Some(from),
                side: (side != Side::INPUT).then_some(side),
                via,
                param: None,
            },
            NewInput::Param(param) => Self {
                param: Some(param),
                ..Self::default()
            },
            NewInput::Open => Self::default(),
        }
    }
}

impl NewInput {
    /// Returns the command that gives the source to an input of a present block.
    pub(crate) fn command(self, graph: &str, block: &Name, input: Name) -> Command {
        let (graph, block) = (graph.to_owned(), block.clone());
        match self {
            Self::Wire { from, side, via } => Command::Connect {
                graph,
                block,
                input,
                from,
                side: Some(side),
                via,
            },
            Self::Param(param) => Command::BindInput {
                graph,
                block,
                input,
                param,
            },
            Self::Open => Command::OpenInput {
                graph,
                block,
                input,
            },
        }
    }
}

/// JSON form of [`NewBlock`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockFields {
    #[serde(rename = "in")]
    into: String,
    #[serde(with = "json::one")]
    name: Name,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    module: Option<Name>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    graph: Option<GraphReference>,
    #[serde(with = "json::one")]
    at: Point,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    orient: Option<Orientation>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    size: Option<Size>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    doc: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "json::map"
    )]
    arg: BTreeMap<Name, ArgumentValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "json::many")]
    show: Vec<Name>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "json::map"
    )]
    param: BTreeMap<Name, NewBinding>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "json::map"
    )]
    input: BTreeMap<Name, NewInput>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "json::map"
    )]
    output: BTreeMap<Name, NewOutput>,
}

impl TryFrom<BlockFields> for NewBlock {
    type Error = &'static str;

    fn try_from(fields: BlockFields) -> Result<Self, Self::Error> {
        let kind = match (fields.module, fields.graph) {
            (Some(_), None) if !fields.param.is_empty() => {
                return Err("Unexpected param beside module");
            }
            (Some(module), None) => NewBlockKind::Module(module),
            (None, Some(reference)) => NewBlockKind::Graph {
                reference,
                params: fields.param,
            },
            _ => return Err("Expected one of module, graph"),
        };
        let count = fields.show.len();
        let shown: BTreeSet<Name> = fields.show.into_iter().collect();
        if shown.len() < count {
            return Err("Duplicate name in show");
        }
        Ok(Self {
            graph: fields.into,
            name: fields.name,
            kind,
            at: fields.at,
            orient: fields.orient.unwrap_or_default(),
            size: fields.size,
            doc: fields.doc,
            arguments: fields.arg,
            shown,
            inputs: fields.input,
            outputs: fields.output,
        })
    }
}

impl From<NewBlock> for BlockFields {
    fn from(block: NewBlock) -> Self {
        let (module, graph, param) = match block.kind {
            NewBlockKind::Module(module) => (Some(module), None, BTreeMap::new()),
            NewBlockKind::Graph { reference, params } => (None, Some(reference), params),
        };
        Self {
            into: block.graph,
            name: block.name,
            module,
            graph,
            at: block.at,
            orient: (block.orient != Orientation::default()).then_some(block.orient),
            size: block.size,
            doc: block.doc,
            arg: block.arguments,
            show: block.shown.into_iter().collect(),
            param,
            input: block.inputs,
            output: block.outputs,
        }
    }
}
