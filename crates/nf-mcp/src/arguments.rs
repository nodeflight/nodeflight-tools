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
//! Arguments of the tools.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::time::Duration;

use nf_app::command::{Command, from_values};
use nf_app::{Revisions, StepId};
use nf_core::Shown;
use rmcp::ErrorData;
use rmcp::handler::server::common::FromContextPart;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::schemars::{self, JsonSchema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::answer::Failure;
use crate::device::{LogRange, ValuesQuestion};
use crate::editor::{Item, Panel};
use crate::schema;

/// Arguments of a call, or the reason why they do not fit.
///
/// Stands in for the type of `rmcp` with this name, whose error has another
/// form. The macro `tool` finds the schema by the name of the type.
pub(crate) struct Parameters<P>(pub(crate) Result<P, Failure>);

impl<P: DeserializeOwned> Parameters<P> {
    pub(crate) fn new(arguments: Value) -> Self {
        let arguments = serde_json::from_value(arguments);
        Self(arguments.map_err(|error| Failure::Argument(headline(&error.to_string()))))
    }
}

impl<S, P: DeserializeOwned> FromContextPart<ToolCallContext<'_, S>> for Parameters<P> {
    fn from_context_part(context: &mut ToolCallContext<'_, S>) -> Result<Self, ErrorData> {
        let arguments = context.arguments.take().unwrap_or_default();
        Ok(Self::new(Value::Object(arguments)))
    }
}

impl<P: JsonSchema> JsonSchema for Parameters<P> {
    fn schema_name() -> Cow<'static, str> {
        P::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        P::json_schema(generator)
    }
}

/// Returns the text of an error with an uppercase letter at the start.
fn headline(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    let text: String = first.into_iter().chain(chars).collect();
    Shown(&text).to_string()
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoArguments {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GraphArguments {
    /// Path of a graph file, name of a graph of the project, or
    /// <library>/<graph>. Default: the top graph.
    pub(crate) graph: Option<String>,
    /// Parts of the answer. Default: all.
    pub(crate) fields: Option<Vec<GraphField>>,
}

/// Field of a graph that an answer can leave out.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub(crate) enum GraphField {
    Schedule,
    Param,
    Inport,
    Outport,
    Label,
    Reader,
    Block,
    Note,
    Interface,
    DefaultSize,
    Computed,
}

impl GraphField {
    pub(crate) const ALL: [Self; 11] = [
        Self::Schedule,
        Self::Param,
        Self::Inport,
        Self::Outport,
        Self::Label,
        Self::Reader,
        Self::Block,
        Self::Note,
        Self::Interface,
        Self::DefaultSize,
        Self::Computed,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Param => "param",
            Self::Inport => "inport",
            Self::Outport => "outport",
            Self::Label => "label",
            Self::Reader => "reader",
            Self::Block => "block",
            Self::Note => "note",
            Self::Interface => "interface",
            Self::DefaultSize => "default_size",
            Self::Computed => "computed",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlockArguments {
    /// Graph that has the block, as in get_graph.
    pub(crate) graph: String,
    /// Name of the block.
    pub(crate) block: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ParamsArguments {
    /// Hierarchical name of an instance: only its params, at any depth.
    pub(crate) below: Option<String>,
}

impl ParamsArguments {
    /// Returns whether the answer has the param or the instance with the name.
    pub(crate) fn has(&self, name: &str) -> bool {
        let Some(instance) = &self.below else {
            return true;
        };
        let rest = name.strip_prefix(instance);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LogArguments {
    /// Number of a line: only later ones, the oldest first. Default: the newest lines.
    after: Option<u64>,
    /// Largest number of lines.
    #[serde(default = "lines")]
    #[schemars(range(min = 1, max = 500))]
    count: usize,
}

fn lines() -> usize {
    100
}

impl LogArguments {
    const LINES: usize = 500;

    pub(crate) fn parse(self) -> Result<LogRange, Failure> {
        let Self { after, count } = self;
        if !(1..=Self::LINES).contains(&count) {
            let headline = format!("Invalid count {count}, range 1 to {}", Self::LINES);
            return Err(Failure::Argument(headline));
        }
        Ok(match after {
            Some(number) => LogRange::After { number, count },
            None => LogRange::Last(count),
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ValuesArguments {
    /// Different outputs `<block>.<output>` or params `@<name>`, by hierarchical names, such as
    /// `lp/err.out` and `@lp/gain`.
    #[schemars(length(min = 1, max = 16))]
    sources: Vec<String>,
    /// Time of the samples.
    #[serde(default = "one_second")]
    #[schemars(range(max = 10))]
    seconds: f64,
    /// Largest number of samples per second.
    #[serde(default = "ten_samples")]
    #[schemars(range(min = 1, max = 500))]
    rate: u32,
}

fn one_second() -> f64 {
    1.0
}

fn ten_samples() -> u32 {
    10
}

impl ValuesArguments {
    const SOURCES: usize = 16;
    const SECONDS: f64 = 10.0;
    const RATE: u32 = 500;
    /// Numbers of an answer at most, with the time of each sample. More can exceed the limit of
    /// the text.
    pub(crate) const NUMBERS: usize = 3000;

    pub(crate) fn parse(self) -> Result<ValuesQuestion, Failure> {
        self.check().map_err(Failure::Argument)
    }

    fn check(self) -> Result<ValuesQuestion, String> {
        let Self {
            sources,
            seconds,
            rate,
        } = self;
        let count = sources.len();
        if !(1..=Self::SOURCES).contains(&count) {
            let most = Self::SOURCES;
            return Err(format!(
                "Invalid number of sources {count}, range 1 to {most}"
            ));
        }
        for (index, source) in sources.iter().enumerate() {
            if sources[..index].contains(source) {
                return Err(format!("Repeated source {}", Shown(source)));
            }
        }
        if !(seconds > 0.0 && seconds <= Self::SECONDS) {
            let most = Self::SECONDS;
            return Err(format!(
                "Invalid seconds {seconds}, range above 0 to {most}"
            ));
        }
        let rate = NonZeroU32::new(rate).filter(|rate| rate.get() <= Self::RATE);
        let rate = rate.ok_or_else(|| format!("Invalid rate, range 1 to {}", Self::RATE))?;
        let samples = (seconds * f64::from(rate.get())).ceil() as usize;
        let numbers = samples * (count + 1);
        if numbers > Self::NUMBERS {
            let most = Self::NUMBERS;
            return Err(format!(
                "Too many numbers, {samples} samples of {count} values and time: {numbers} of {most}"
            ));
        }
        Ok(ValuesQuestion {
            sources,
            duration: Duration::from_secs_f64(seconds),
            rate,
            samples,
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModuleArguments {
    /// Name of a module, from get_catalog.
    pub(crate) module: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChipArguments {
    /// Name of a peripheral instance, from get_catalog. Default: the pins and
    /// DMA streams of the whole chip.
    pub(crate) instance: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiagnosticsArguments {
    /// Only those of this file.
    pub(crate) path: Option<String>,
    /// Only those of this severity.
    pub(crate) severity: Option<Severity>,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub(crate) enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileArguments {
    /// Project path of the file, from get_project.
    pub(crate) path: String,
    /// First line, counted from 1. Default: 1.
    #[serde(default = "first")]
    #[schemars(range(min = 1))]
    pub(crate) line: usize,
    /// Number of lines. Default: up to the end.
    pub(crate) count: Option<usize>,
}

fn first() -> usize {
    1
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DrawingArguments {
    /// Graph, as in get_graph. Default: the top graph.
    pub(crate) graph: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SchemaArguments {
    /// Names of commands. Default: all.
    #[serde(default)]
    pub(crate) op: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PreviewArguments {
    /// Commands, applied in order, all or none. get_command_schema has the
    /// fields of each `op`.
    #[schemars(schema_with = "outline")]
    commands: Vec<Value>,
    /// Revisions of the files that the commands were made from, by path, from
    /// the field `revision` of the answers.
    #[schemars(with = "BTreeMap<String, String>")]
    revision: Revisions,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct EditArguments {
    /// What the edit does, for the undo history of the user, such as `Add
    /// low-pass`. One line.
    #[schemars(length(min = 1, max = 100))]
    label: String,
    /// Commands, as in preview_commands.
    #[schemars(schema_with = "outline")]
    commands: Vec<Value>,
    /// Revisions, as in preview_commands.
    #[schemars(with = "BTreeMap<String, String>")]
    revision: Revisions,
}

/// Commands with the revisions of the files that they were made from.
pub(crate) struct Batch {
    pub(crate) commands: Vec<Command>,
    pub(crate) revision: Revisions,
}

/// Batch with the label of its step.
pub(crate) struct Edit {
    pub(crate) label: Label,
    pub(crate) batch: Batch,
}

impl PreviewArguments {
    pub(crate) fn parse(self) -> Result<Batch, Failure> {
        Ok(Batch {
            commands: from_values(self.commands)?,
            revision: self.revision,
        })
    }
}

impl EditArguments {
    pub(crate) fn parse(self) -> Result<Edit, Failure> {
        Ok(Edit {
            label: Label::new(self.label)?,
            batch: Batch {
                commands: from_values(self.commands)?,
                revision: self.revision,
            },
        })
    }
}

/// Text of one line for the undo history.
pub(crate) struct Label(String);

impl Label {
    const LENGTH: usize = 100;

    fn new(text: String) -> Result<Self, Failure> {
        let is_line = !text.trim().is_empty() && !text.contains(char::is_control);
        if is_line && text.chars().count() <= Self::LENGTH {
            Ok(Self(text))
        } else {
            let headline = "Invalid label, expected one line of 1 to 100 characters";
            Err(Failure::Argument(headline.to_owned()))
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StepArguments {
    /// Identifier of the step, from the answer of the edit or from get_steps.
    #[schemars(with = "String")]
    pub(crate) step: StepId,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShowArguments {
    /// Graph, as in get_graph.
    graph: String,
    /// Items of the graph. Default: none, and nothing is selected then.
    #[serde(default)]
    #[schemars(length(max = 200))]
    items: Vec<Item>,
    /// Revisions of the files that the names come from, by path, from the field
    /// `revision` of the answers. The one of the graph is required.
    #[schemars(with = "BTreeMap<String, String>")]
    revision: Revisions,
}

/// Items of a graph with the revisions of the files that they were read from.
pub(crate) struct Pointer {
    /// Name or path of the graph.
    pub(crate) graph: String,
    pub(crate) items: Vec<Item>,
    pub(crate) revision: Revisions,
}

impl ShowArguments {
    /// The window finds each item by itself between two frames.
    const ITEMS: usize = 200;

    pub(crate) fn parse(self) -> Result<Pointer, Failure> {
        if self.items.len() > Self::ITEMS {
            let headline = format!("Invalid number of items, limit {}", Self::ITEMS);
            return Err(Failure::Argument(headline));
        }
        Ok(Pointer {
            graph: self.graph,
            items: self.items,
            revision: self.revision,
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PanelArguments {
    pub(crate) panel: Panel,
    /// Whether the panel is open afterwards.
    pub(crate) open: bool,
}

fn outline(_: &mut SchemaGenerator) -> Schema {
    match schema::outline() {
        Value::Object(keywords) => keywords.into(),
        _ => Schema::default(),
    }
}
