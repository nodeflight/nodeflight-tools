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
//! JSON Schema of the edit commands.
//!
//! The table [`COMMANDS`] repeats the names and types that the parser of
//! `nf-app` accepts, since the types of `nf-core` have no schema and descriptions
//! are written for a client. The tests compare it with the parser: each command,
//! each field, which of them are required, and where `null` is valid.

use serde_json::{Map, Value, json};

/// Command of a batch.
pub(crate) struct Command {
    pub(crate) op: &'static str,
    about: &'static str,
    fields: &'static [Field],
    rule: Rule,
}

struct Field {
    name: &'static str,
    kind: Kind,
    presence: Presence,
    about: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Presence {
    Required,
    /// Required, with `null` to remove the value.
    RequiredOrNull,
    Optional,
    /// Optional, with `null` to remove the value.
    OptionalOrNull,
}

/// Relation between the fields of a command.
enum Rule {
    None,
    /// Exactly one of the fields is there.
    OneOf(&'static [&'static str]),
    /// Either all of the fields are there or none.
    Together(&'static [&'static str]),
    /// At most one of the two fields is there.
    NotBoth(&'static str, &'static str),
    /// The first field needs the second one.
    Needs(&'static str, &'static str),
}

/// Type of a field.
#[derive(Clone, Copy)]
enum Kind {
    /// Text that the parser of the command checks further.
    Text,
    Name,
    Names,
    Quantity,
    GraphReference,
    Wire,
    Point,
    Points,
    Size,
    Side,
    Orientation,
    ParamType,
    DisplayUnit,
    Number,
    Constant,
    Argument,
    Index,
    Priority,
    Arguments,
    Inputs,
    Outputs,
    Tags,
    Bindings,
    Slots,
    SlotChanges,
    Flag,
}

impl Kind {
    fn schema(self) -> Value {
        let map = |value: Value| json!({"type": "object", "additionalProperties": value});
        match self {
            Self::Text | Self::Name | Self::Quantity | Self::GraphReference | Self::Wire => {
                json!({"type": "string"})
            }
            Self::Names => json!({"type": "array", "items": {"type": "string"}}),
            Self::Point => {
                json!({"type": "array", "items": {"type": "integer"}, "minItems": 2, "maxItems": 2})
            }
            Self::Points => json!({"type": "array", "items": Self::Point.schema()}),
            Self::Size => json!({
                "type": "array",
                "items": {"type": "integer", "minimum": 1},
                "minItems": 2,
                "maxItems": 2,
            }),
            Self::Flag => json!({"type": "boolean"}),
            Self::Side => json!({"enum": ["left", "right", "top", "bottom"]}),
            Self::Orientation => json!({"enum": ["right", "left", "up", "down"]}),
            Self::ParamType => json!({"enum": ["float", "int", "bool"]}),
            Self::DisplayUnit => json!({"enum": ["Hz", "rpm"]}),
            Self::Number => json!({"type": "number"}),
            Self::Constant => json!({"type": ["number", "boolean"]}),
            Self::Argument => json!({"type": ["string", "number", "boolean"]}),
            Self::Index => json!({"type": "integer", "minimum": 0}),
            Self::Priority => json!({"type": "integer", "minimum": 0, "maximum": 255}),
            Self::Arguments => map(Self::Argument.schema()),
            Self::Inputs => map(json!({"oneOf": [
                {
                    "type": "object",
                    "properties": {
                        "from": {"type": "string", "description": SOURCE},
                        "side": Self::Side.schema(),
                        "via": Self::Points.schema(),
                    },
                    "required": ["from"],
                    "additionalProperties": false,
                },
                {
                    "type": "object",
                    "properties": {
                        "param": {"type": "string", "description": "Param of the graph"},
                    },
                    "required": ["param"],
                    "additionalProperties": false,
                },
            ]})),
            Self::Outputs => map(object("side", Self::Side.schema())),
            Self::Tags => map(json!({
                "type": "object",
                "properties": {
                    "at": Self::Point.schema(),
                    "orient": Self::Orientation.schema(),
                },
                "required": ["at"],
                "additionalProperties": false,
            })),
            Self::Bindings => map(object("from", Self::Name.schema())),
            Self::Slots => map(Self::Name.schema()),
            Self::SlotChanges => map(json!({"type": ["string", "null"]})),
        }
    }
}

/// Returns the schema of an object with one field.
fn object(name: &str, value: Value) -> Value {
    json!({
        "type": "object",
        "properties": {name: value},
        "required": [name],
        "additionalProperties": false,
    })
}

impl Command {
    fn schema(&self) -> Value {
        let mut properties = Map::new();
        properties.insert("op".to_owned(), json!({"const": self.op}));
        let mut required = vec!["op"];
        for field in self.fields {
            let mut schema = field.kind.schema();
            let is_nullable = matches!(
                field.presence,
                Presence::RequiredOrNull | Presence::OptionalOrNull
            );
            if is_nullable {
                schema = json!({"anyOf": [schema, {"type": "null"}]});
            }
            if !field.about.is_empty() {
                schema["description"] = field.about.into();
            }
            properties.insert(field.name.to_owned(), schema);
            if matches!(
                field.presence,
                Presence::Required | Presence::RequiredOrNull
            ) {
                required.push(field.name);
            }
        }
        let mut schema = json!({
            "description": self.about,
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        });
        match self.rule {
            Rule::None => {}
            Rule::OneOf(names) => {
                let choices = names.iter().map(|name| json!({"required": [name]}));
                schema["oneOf"] = choices.collect();
            }
            Rule::NotBoth(first, second) => {
                schema["not"] = json!({"required": [first, second]});
            }
            Rule::Needs(first, second) => {
                schema["dependentRequired"] = json!({first: [second]});
            }
            Rule::Together(names) => {
                let others = names.iter().map(|name| {
                    let others = names.iter().filter(|other| *other != name);
                    ((*name).to_owned(), others.copied().collect())
                });
                schema["dependentRequired"] = Value::Object(others.collect());
            }
        }
        schema
    }
}

/// Returns the names of the commands.
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    COMMANDS.iter().map(|command| command.op)
}

/// Returns the schema of a batch with the commands `ops`, or with every command
/// for an empty list. The error is the first name that is no command.
pub(crate) fn batch(ops: &[String]) -> Result<Value, &str> {
    let unknown = ops.iter().find(|op| !names().any(|name| name == *op));
    if let Some(unknown) = unknown {
        return Err(unknown);
    }
    let is_asked = |command: &&Command| ops.is_empty() || ops.iter().any(|op| op == command.op);
    let commands = COMMANDS.iter().filter(is_asked).map(Command::schema);
    Ok(json!({
        "type": "array",
        "minItems": 1,
        "items": {"oneOf": commands.collect::<Vec<_>>()},
    }))
}

/// Returns the schema of a batch for the arguments of a tool: the names of the
/// commands without their fields, a tenth of the size of [`batch`].
pub(crate) fn outline() -> Value {
    json!({
        "type": "array",
        "minItems": 1,
        "items": {
            "type": "object",
            "properties": {"op": {"enum": names().collect::<Vec<_>>()}},
            "required": ["op"],
        },
    })
}

const SOURCE: &str = "Source: <block>.<output>, <label>.<tag>, or the name of an inport";
const DIRECT: &str = "Source: <block>.<output>, or an inport; no tag";
const FLOW: &str = "Direction of the signal flow";
const PLACE: &str = "Top left corner, [x, y]";
const BENDS: &str = "Bends from the source on; none for an automatic route";
const READERS: &str = "Readers to wire, <block>.<input> or outports";
const LAST: &str = "Place in its list, counted from 0; default last";
const KEPT: &str = "New place in its list, counted from 0";
const UNIT: &str = "Display unit for quantity angle/time; numbers stay in rad/s";

const fn required(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        presence: Presence::Required,
        about,
    }
}

const fn nullable(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        presence: Presence::RequiredOrNull,
        about,
    }
}

const fn optional(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        presence: Presence::Optional,
        about,
    }
}

/// Field that keeps its value when it is left out.
const fn setting(name: &'static str, kind: Kind, about: &'static str) -> Field {
    Field {
        name,
        kind,
        presence: Presence::OptionalOrNull,
        about,
    }
}

const fn command(op: &'static str, about: &'static str, fields: &'static [Field]) -> Command {
    Command {
        op,
        about,
        fields,
        rule: Rule::None,
    }
}

const GRAPH: Field = required(
    "in",
    Kind::Text,
    "Graph: path of its file, or its name in the project",
);
const VALUES: Field = optional(
    "in",
    Kind::Text,
    "Variables file; default the last one with a value of the param",
);
const NAME: Field = required("name", Kind::Name, "");
const TO: Field = required("to", Kind::Name, "New name");
const BLOCK: Field = required("block", Kind::Name, "");
const INPUT: Field = required("input", Kind::Name, "");
const AT: Field = required("at", Kind::Point, PLACE);
const LABEL: Field = required("label", Kind::Name, "");
const DOC: Field = optional("doc", Kind::Text, "Description");
const NOTE: Field = required(
    "note",
    Kind::Index,
    "Place among the notes of the graph, counted from 0",
);
const EXPECT: Field = required(
    "expect",
    Kind::Text,
    "Present text of the note; the command fails with another one",
);
const PARAM_NAME: Field = required("name", Kind::Text, "Hierarchical name, <instance>/<param>");

/// Commands in the order of the documentation.
const COMMANDS: &[Command] = &[
    Command {
        op: "add_block",
        about: "Adds a block of a module or a graph. `param` is valid with `graph` only.",
        fields: &[
            GRAPH,
            NAME,
            optional("module", Kind::Name, "Module of the catalog"),
            optional(
                "graph",
                Kind::GraphReference,
                "Graph to instantiate: <graph> of the project, or <library>/<graph>",
            ),
            AT,
            optional("orient", Kind::Orientation, "Default right"),
            optional("size", Kind::Size, "[width, height]; default automatic"),
            DOC,
            optional("arg", Kind::Arguments, "Arguments that are no inputs"),
            optional("show", Kind::Names, "Names whose values the block shows"),
            optional("param", Kind::Bindings, "Params of the instance"),
            optional("input", Kind::Inputs, "Sources of the inputs"),
            optional("output", Kind::Outputs, "Sides of the outputs"),
        ],
        rule: Rule::OneOf(&["module", "graph"]),
    },
    command(
        "remove_block",
        "Removes a block, the wires that start at it, and the values of its params. Its labels stay without a source. Not for a block that an outport reads, also through a label.",
        &[GRAPH, NAME],
    ),
    command(
        "move_block",
        "Sets the place of a block.",
        &[GRAPH, NAME, AT],
    ),
    command(
        "resize_block",
        "Sets the size of a block; null for an automatic size.",
        &[GRAPH, NAME, nullable("size", Kind::Size, "[width, height]")],
    ),
    command(
        "orient_block",
        "Sets the orientation of a block.",
        &[GRAPH, NAME, required("orient", Kind::Orientation, "")],
    ),
    command(
        "set_block_doc",
        "Sets or removes the description of a block.",
        &[GRAPH, NAME, nullable("doc", Kind::Text, "")],
    ),
    command(
        "rename_block",
        "Renames a block and every use of the name. Blocks and labels share their names.",
        &[GRAPH, NAME, TO],
    ),
    command(
        "connect",
        "Wires an input, in place of a present wire or param.",
        &[
            GRAPH,
            BLOCK,
            INPUT,
            required("from", Kind::Wire, SOURCE),
            optional("side", Kind::Side, "Side of the port; default as before"),
            optional("via", Kind::Points, BENDS),
        ],
    ),
    command(
        "bind_input",
        "Lets an input read a param of the graph, in place of a wire.",
        &[GRAPH, BLOCK, INPUT, required("param", Kind::Name, "")],
    ),
    command(
        "disconnect",
        "Removes the wire or the param of an input.",
        &[GRAPH, BLOCK, INPUT],
    ),
    command(
        "set_via",
        "Sets the bends of the wire of an input.",
        &[GRAPH, BLOCK, INPUT, required("via", Kind::Points, BENDS)],
    ),
    command(
        "set_input_side",
        "Sets the side of the port of a wired input.",
        &[GRAPH, BLOCK, INPUT, required("side", Kind::Side, "")],
    ),
    command(
        "set_output_side",
        "Sets the side of the port of an output.",
        &[
            GRAPH,
            BLOCK,
            required("output", Kind::Name, ""),
            required("side", Kind::Side, ""),
        ],
    ),
    command(
        "set_arg",
        "Sets an argument that is no input. A name of a schedule or a peripheral is a string.",
        &[
            GRAPH,
            BLOCK,
            required("arg", Kind::Name, ""),
            required("value", Kind::Argument, ""),
        ],
    ),
    command(
        "clear_arg",
        "Removes an argument, so that its default applies.",
        &[GRAPH, BLOCK, required("arg", Kind::Name, "")],
    ),
    command(
        "set_shown",
        "Marks an argument, inport or param whose value the block shows in the drawing, or removes the mark.",
        &[
            GRAPH,
            BLOCK,
            required("name", Kind::Name, "No schedule"),
            required("shown", Kind::Flag, ""),
        ],
    ),
    command(
        "bind_param",
        "Binds a param of an instance to a param of the graph.",
        &[
            GRAPH,
            BLOCK,
            required("param", Kind::Name, "Param of the instance"),
            required("from", Kind::Name, "Param of the graph"),
        ],
    ),
    command(
        "unbind_param",
        "Removes the binding of a param of an instance.",
        &[GRAPH, BLOCK, required("param", Kind::Name, "")],
    ),
    Command {
        op: "add_param",
        about: "Adds a param to a graph. A bool has no quantity, unit, min and max; the other types need a quantity.",
        fields: &[
            GRAPH,
            NAME,
            required("type", Kind::ParamType, ""),
            optional("quantity", Kind::Quantity, "Such as 1, time or angle/time"),
            optional("unit", Kind::DisplayUnit, UNIT),
            required("default", Kind::Constant, ""),
            optional("min", Kind::Number, ""),
            optional("max", Kind::Number, ""),
            DOC,
            optional("index", Kind::Index, LAST),
        ],
        rule: Rule::Together(&["min", "max"]),
    },
    command(
        "change_param",
        "Changes the given fields of a param; null removes one.",
        &[
            GRAPH,
            NAME,
            optional("type", Kind::ParamType, ""),
            setting("quantity", Kind::Quantity, ""),
            setting("unit", Kind::DisplayUnit, UNIT),
            optional("default", Kind::Constant, ""),
            setting("min", Kind::Number, ""),
            setting("max", Kind::Number, ""),
            setting("doc", Kind::Text, ""),
            optional("index", Kind::Index, KEPT),
        ],
    ),
    command(
        "remove_param",
        "Removes a param that nothing reads, with its values.",
        &[GRAPH, NAME],
    ),
    command(
        "rename_param",
        "Renames a param and every use of the name.",
        &[GRAPH, NAME, TO],
    ),
    command(
        "add_schedule",
        "Adds a schedule. With priority it belongs to the hardware patch, without it is a port of a control loop.",
        &[
            GRAPH,
            NAME,
            optional("priority", Kind::Priority, ""),
            DOC,
            optional("index", Kind::Index, LAST),
        ],
    ),
    command(
        "change_schedule",
        "Changes the given fields of a schedule; null removes the description.",
        &[
            GRAPH,
            NAME,
            optional("priority", Kind::Priority, ""),
            setting("doc", Kind::Text, ""),
            optional("index", Kind::Index, KEPT),
        ],
    ),
    command(
        "remove_schedule",
        "Removes a schedule that no block uses.",
        &[GRAPH, NAME],
    ),
    command(
        "rename_schedule",
        "Renames a schedule and every use of the name.",
        &[GRAPH, NAME, TO],
    ),
    command(
        "add_inport",
        "Adds an inport to a graph.",
        &[
            GRAPH,
            NAME,
            optional("quantity", Kind::Quantity, "Default from the wires"),
            AT,
            DOC,
            optional("index", Kind::Index, LAST),
        ],
    ),
    command(
        "change_inport",
        "Changes the given fields of an inport; null removes one.",
        &[
            GRAPH,
            NAME,
            setting("quantity", Kind::Quantity, ""),
            optional("at", Kind::Point, PLACE),
            setting("doc", Kind::Text, ""),
            optional("index", Kind::Index, KEPT),
        ],
    ),
    command(
        "remove_inport",
        "Removes an inport that nothing reads.",
        &[GRAPH, NAME],
    ),
    command(
        "rename_inport",
        "Renames an inport and every use of the name.",
        &[GRAPH, NAME, TO],
    ),
    command(
        "add_outport",
        "Adds an outport to a graph.",
        &[
            GRAPH,
            NAME,
            required("from", Kind::Wire, SOURCE),
            AT,
            DOC,
            optional("index", Kind::Index, LAST),
        ],
    ),
    command(
        "change_outport",
        "Changes the given fields of an outport; null removes the description.",
        &[
            GRAPH,
            NAME,
            optional("from", Kind::Wire, SOURCE),
            optional("at", Kind::Point, PLACE),
            setting("doc", Kind::Text, ""),
            optional("index", Kind::Index, KEPT),
        ],
    ),
    command(
        "remove_outport",
        "Removes an outport that no wire reads.",
        &[GRAPH, NAME],
    ),
    command(
        "rename_outport",
        "Renames an outport and every use of the name.",
        &[GRAPH, NAME, TO],
    ),
    Command {
        op: "add_label",
        about: "Adds a label: a name for a source, read by its tags as <label>.<tag>. Blocks and labels share their names.",
        fields: &[
            GRAPH,
            NAME,
            optional("from", Kind::Wire, DIRECT),
            optional("via", Kind::Points, BENDS),
            required("at", Kind::Point, "End of the wire to the label"),
            optional("orient", Kind::Orientation, "Default right"),
            DOC,
            optional(
                "tag",
                Kind::Tags,
                "Places where wires leave the label, by tag",
            ),
        ],
        rule: Rule::Needs("via", "from"),
    },
    command(
        "change_label",
        "Changes the given fields of a label; null removes one. A new source without via has no bends. No null source while an outport reads the label.",
        &[
            GRAPH,
            NAME,
            setting("from", Kind::Wire, DIRECT),
            optional("via", Kind::Points, BENDS),
            optional("at", Kind::Point, "End of the wire to the label"),
            optional("orient", Kind::Orientation, FLOW),
            setting("doc", Kind::Text, ""),
        ],
    ),
    command(
        "rename_label",
        "Renames a label in every wire that reads it.",
        &[GRAPH, NAME, TO],
    ),
    command(
        "remove_label",
        "Removes a label, its tags and the wires that read them. Not for a label that an outport reads.",
        &[GRAPH, NAME],
    ),
    command(
        "add_tag",
        "Adds a tag to a label, and wires readers to it in place of their source.",
        &[
            GRAPH,
            LABEL,
            optional("name", Kind::Name, "Default the next free of t1, t2, ..."),
            optional(
                "at",
                Kind::Point,
                "Start of the wires; default beside the first reader",
            ),
            optional("orient", Kind::Orientation, "Default into the reader"),
            optional("reader", Kind::Names, READERS),
        ],
    ),
    command(
        "change_tag",
        "Sets the place or the direction of a tag.",
        &[
            GRAPH,
            LABEL,
            NAME,
            optional("at", Kind::Point, "Start of the wires"),
            optional("orient", Kind::Orientation, FLOW),
        ],
    ),
    command(
        "remove_tag",
        "Removes a tag and the wires that read it. Not for a tag that an outport reads.",
        &[GRAPH, LABEL, NAME],
    ),
    command(
        "wires_to_label",
        "Replaces the wires from a source by a new label with a tag for each reader.",
        &[
            GRAPH,
            required("from", Kind::Wire, DIRECT),
            required("name", Kind::Name, "Name of the label"),
            optional("at", Kind::Point, "Default beside the source"),
            optional(
                "reader",
                Kind::Names,
                "Readers to replace, <block>.<input> or outports; default all",
            ),
        ],
    ),
    command(
        "label_to_wires",
        "Replaces a label by direct wires from its source.",
        &[GRAPH, NAME],
    ),
    command(
        "add_note",
        "Adds a note to a graph.",
        &[
            GRAPH,
            required("text", Kind::Text, ""),
            AT,
            optional("index", Kind::Index, LAST),
        ],
    ),
    command(
        "change_note",
        "Changes the text or the place of a note.",
        &[
            GRAPH,
            NOTE,
            EXPECT,
            optional("text", Kind::Text, "New text"),
            optional("at", Kind::Point, PLACE),
        ],
    ),
    command("remove_note", "Removes a note.", &[GRAPH, NOTE, EXPECT]),
    command(
        "set_graph_doc",
        "Sets or removes the description of a graph.",
        &[GRAPH, nullable("doc", Kind::Text, "")],
    ),
    command(
        "set_value",
        "Sets the value of a param of the project.",
        &[VALUES, PARAM_NAME, required("value", Kind::Constant, "")],
    ),
    command(
        "remove_value",
        "Removes the value of a param, so that its default applies.",
        &[VALUES, PARAM_NAME],
    ),
    command(
        "add_peripheral",
        "Adds a peripheral to the hardware file.",
        &[
            NAME,
            required("instance", Kind::Name, "Peripheral instance of the chip"),
            optional("slot", Kind::Slots, "Resources by slot"),
        ],
    ),
    command(
        "change_peripheral",
        "Changes the instance or slots of a peripheral. Other slots stay; null removes one.",
        &[
            NAME,
            optional("instance", Kind::Name, ""),
            optional("slot", Kind::SlotChanges, "Resources by slot"),
        ],
    ),
    command(
        "remove_peripheral",
        "Removes a peripheral that no block uses.",
        &[NAME],
    ),
    command(
        "rename_peripheral",
        "Renames a peripheral and every use of the name.",
        &[NAME, TO],
    ),
    command(
        "add_stage",
        "Adds a stage of the netlist, with blocks of the top graph that leave their stages. The first stage has the blocks that no other one includes; without stages in the project file, there is one with the name of the project.",
        &[
            NAME,
            optional(
                "blocks",
                Kind::Names,
                "Blocks of the top graph; required unless the stage is the first one",
            ),
            optional("before", Kind::Name, "Stage that loads next; default last"),
        ],
    ),
    Command {
        op: "remove_stage",
        about: "Removes a stage. One with blocks needs `into` or `delete`.",
        fields: &[
            NAME,
            optional("into", Kind::Name, "Stage that takes the blocks"),
            optional(
                "delete",
                Kind::Names,
                "Every block of the stage, to remove them as remove_block does",
            ),
        ],
        rule: Rule::NotBoth("into", "delete"),
    },
    command(
        "move_stage",
        "Changes the place of a stage in the load order, the most critical first. Every block keeps its stage.",
        &[
            NAME,
            nullable(
                "before",
                Kind::Name,
                "Stage that loads next; null for the last place",
            ),
        ],
    ),
    command(
        "rename_stage",
        "Renames a stage, also the one with the name of the project.",
        &[NAME, TO],
    ),
    command(
        "set_block_stage",
        "Moves blocks of the top graph to a stage. A stage other than the first that keeps no block is removed.",
        &[
            required("blocks", Kind::Names, "Blocks of the top graph"),
            required("stage", Kind::Name, "Stage to move them to"),
        ],
    ),
    command(
        "add_graph",
        "Adds an empty graph to the project.",
        &[
            NAME,
            optional(
                "path",
                Kind::Text,
                "File of the new graph; default <name>.nfgraph",
            ),
        ],
    ),
    command(
        "create_subsystem",
        "Moves blocks into a new graph of the project, with an instance in their place. A label goes to each side that reads it.",
        &[
            GRAPH,
            required("blocks", Kind::Names, "Blocks to move"),
            required("name", Kind::Name, "Name of the instance"),
            required("graph", Kind::Name, "Name of the new graph"),
            optional(
                "path",
                Kind::Text,
                "File of the new graph; default <graph>.nfgraph",
            ),
            optional("at", Kind::Point, "Place of the instance"),
        ],
    ),
];

#[cfg(test)]
mod tests;
