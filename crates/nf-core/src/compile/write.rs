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

//! Text of the netlists.

use std::collections::BTreeSet;

use super::design::{Argument, Block, BlockId, Design, Origin, ScheduleId};
use super::hardware::Peripherals;
use super::order::Execution;
use super::stages::{StageId, Stages};
use super::timing::Timing;
use super::value::Constant;
use crate::catalog::Direction;
use crate::diagnostic::Diagnostic;
use crate::model::{At, File, HierarchicalName, Name, ParamKind, Project, Real};
use crate::netlist::{Keyword, MAX_LINE_BYTES, MAX_WORDS, WriteError, Writer};
use crate::reader::OUTPUT;

/// What every netlist of a project needs.
pub(super) struct Context<'a> {
    pub(super) project: &'a File<Project>,
    /// Version of the netlist format, for `begin` lines.
    pub(super) format: String,
}

/// Text of a netlist with the errors of the lines that have no spelling.
struct Output {
    writer: Writer,
    errors: Vec<Diagnostic>,
}

impl Output {
    /// Starts a file with the comment that names its source.
    fn new(context: &Context<'_>) -> Self {
        let mut output = Self {
            writer: Writer::default(),
            errors: Vec::new(),
        };
        output.comment(&format!(
            "Compiled by {} {} from {}; do not edit",
            super::TOOL,
            super::VERSION,
            context.project.path()
        ));
        output
    }

    /// Adds a comment. One that exceeds a limit of the loader is left out: it
    /// changes nothing on the device.
    fn comment(&mut self, text: &str) {
        let _: Result<(), WriteError> = self.writer.comment(text);
    }

    /// Adds an annotation, under the rule of [`comment`](Self::comment).
    fn annotation(&mut self, words: &[&str]) {
        let _: Result<(), WriteError> = self.writer.annotation(words);
    }

    /// Adds an instruction. `error` builds the error at the item that the
    /// line is for.
    fn line<S: AsRef<str>>(
        &mut self,
        keyword: Keyword,
        words: &[S],
        item: &str,
        error: impl FnOnce(&'static str, String) -> Diagnostic,
    ) {
        if self.writer.instruction(keyword, words).is_err() {
            let headline = format!(
                "Invalid line of {item}, expected at most {MAX_LINE_BYTES} bytes and {MAX_WORDS} words"
            );
            self.errors.push(error(OUTPUT, headline));
        }
    }

    /// Adds a `begin` or `end` line. `name` is the item of the project file
    /// that names the stage.
    fn stage<S: AsRef<str>>(
        &mut self,
        context: &Context<'_>,
        keyword: Keyword,
        words: &[S],
        name: &At<Name>,
    ) {
        self.line(keyword, words, &name.value, |code, headline| {
            context.project.error(name.span, code, headline)
        });
    }

    fn finish(self) -> Result<String, Vec<Diagnostic>> {
        if self.errors.is_empty() {
            Ok(self.writer.finish())
        } else {
            Err(self.errors)
        }
    }
}

/// Writes `main.nfnet`, which includes the files `includes` in their order.
pub(super) fn main(context: &Context<'_>, includes: &[&str]) -> Result<String, Vec<Diagnostic>> {
    let mut output = Output::new(context);
    let directory = &context.project.content().output.directory;
    for path in includes {
        output.line(Keyword::Inc, &[path], path, |code, headline| {
            context.project.error(directory.span, code, headline)
        });
    }
    output.finish()
}

/// Writes `vars.nfnet`, the params with their values.
pub(super) fn vars(
    context: &Context<'_>,
    design: &Design<'_, Argument<'_>>,
) -> Result<String, Vec<Diagnostic>> {
    let mut output = Output::new(context);
    let variables = &context.project.content().variables;
    if !variables.is_empty() {
        let files: Vec<_> = variables.iter().map(|path| path.value.as_str()).collect();
        let files = files.join(", ");
        output.comment(&format!(
            "Values from {files}, else the default of the declaration"
        ));
    }
    output.writer.blank();
    let name = &context.project.content().name;
    output.stage(context, Keyword::Begin, &["vars", &context.format], name);
    for param in &design.params {
        origin(&mut output, &param.origin, "param", &param.item.name.value);
        let kind = param.kind();
        let mut words = vec![param.name.to_string(), kind.to_string()];
        words.push(param.value.to_string());
        words.extend(limits(kind));
        output.line(Keyword::Var, &words, &param.name, |code, headline| {
            let place = param.item.name.span;
            param.origin.graph.error(place, code, headline)
        });
    }
    output.stage(context, Keyword::End, &["vars"], name);
    output.finish()
}

/// Returns the words of the range of a param; none when it is the one of the
/// type.
fn limits(kind: &ParamKind) -> Vec<String> {
    let limits = match kind {
        ParamKind::Float(param) => {
            let value = |real: &Real| Constant::Float(real.get());
            let limits = param.limits.as_ref();
            limits.map(|limits| [value(&limits.min.value), value(&limits.max.value)])
        }
        ParamKind::Int(param) => {
            let limits = param.limits.as_ref();
            limits.map(|limits| [limits.min.value, limits.max.value].map(Constant::Int))
        }
        ParamKind::Bool { .. } => None,
    };
    let limits = limits.into_iter().flatten();
    limits.map(|limit| limit.to_string()).collect()
}

/// Adds the annotation that names the file and the node of an item.
fn origin(output: &mut Output, origin: &Origin<'_>, key: &str, name: &str) {
    let item = format!("{key}={name}");
    let instance = |name: &HierarchicalName| format!("instance={name}");
    let instance = origin.instance.as_ref().map(instance);
    let file = origin.graph.label();
    let mut words = vec!["origin", &file, &item];
    words.extend(instance.as_deref());
    output.annotation(&words);
}

/// Parts of the file of a stage.
pub(super) struct Stage<'a, 'p> {
    pub(super) id: StageId,
    pub(super) name: &'a At<Name>,
    pub(super) stages: &'a Stages<'p>,
    pub(super) design: &'a Design<'p, Argument<'p>>,
    pub(super) peripherals: &'a Peripherals<'p>,
    pub(super) execution: &'a Execution,
    pub(super) timing: &'a Timing<'a, 'p>,
}

impl<'p> Stage<'_, 'p> {
    /// Writes the file of the stage.
    pub(super) fn write(&self, context: &Context<'_>) -> Result<String, Vec<Diagnostic>> {
        let mut output = Output::new(context);
        self.joins(&mut output);
        output.writer.blank();
        let name = self.name.value.as_str();
        output.stage(context, Keyword::Begin, &[name, &context.format], self.name);
        self.schedules(&mut output);
        self.peripherals(&mut output);
        self.blocks(&mut output, &self.execution.unscheduled);
        for group in &self.execution.groups {
            output.writer.blank();
            let name = &self.design.schedule(group.schedule).name.value;
            let rate = match self.timing.rate(group.schedule) {
                Some(rate) => format!("{rate} Hz, "),
                None => String::new(),
            };
            output.comment(&format!("Schedule {name}, {rate}in execution order"));
            self.blocks(&mut output, &group.blocks);
        }
        if !self.execution.followers.is_empty() {
            output.writer.blank();
            output.comment("Blocks without schedule, after those that they name");
            self.blocks(&mut output, &self.execution.followers);
        }
        output.writer.blank();
        output.stage(context, Keyword::End, &[name], self.name);
        output.finish()
    }

    /// Returns the blocks of the stage.
    fn own_blocks(&self) -> impl Iterator<Item = &Block<'p, Argument<'p>>> {
        let blocks = self.design.blocks.iter();
        blocks.filter(|block| self.stages.of(&block.name) == self.id)
    }

    /// Returns the schedules that have their source in the stage `id`, in the
    /// order of the top graph.
    fn schedules_of(&self, id: StageId) -> impl Iterator<Item = ScheduleId> {
        let stages = self.stages.of_schedules(self.design).into_iter();
        let stages = stages.enumerate();
        stages.filter_map(move |(index, stage)| (stage == Some(id)).then_some(ScheduleId(index)))
    }

    /// Adds a comment per earlier stage whose schedules this one uses.
    fn joins(&self, output: &mut Output) {
        let used: BTreeSet<ScheduleId> = self
            .own_blocks()
            .flat_map(|block| block.schedules(Direction::In))
            .map(|(_, schedule)| schedule)
            .collect();
        for (id, stage) in self.stages.iter().take_while(|(id, _)| *id < self.id) {
            let names = self.schedules_of(id).filter(|id| used.contains(id));
            let names: Vec<_> = names
                .map(|id| self.design.schedule(id).name.value.as_str())
                .collect();
            let names = match &names[..] {
                [] => continue,
                [name] => format!("schedule {name}"),
                [names @ .., last] => format!("schedules {} and {last}", names.join(", ")),
            };
            output.comment(&format!("Uses the {names} of stage {}", stage.value));
        }
    }

    /// Adds the `sch` lines of the schedules that the stage has the source of.
    fn schedules(&self, output: &mut Output) {
        let mut is_first = true;
        for id in self.schedules_of(self.id) {
            if is_first {
                output.writer.blank();
                is_first = false;
            }
            let schedule = self.design.schedule(id);
            let name = &schedule.name.value;
            let priority = schedule.priority.to_string();
            let words = [name.as_str(), &priority];
            output.line(Keyword::Sch, &words, name, |code, headline| {
                schedule.graph.error(schedule.name.span, code, headline)
            });
        }
    }

    /// Adds the `per` lines of the peripherals that blocks of the stage use,
    /// sorted by tag.
    fn peripherals(&self, output: &mut Output) {
        let Some(file) = self.peripherals.file() else {
            return;
        };
        let values = self.own_blocks().flat_map(|block| &block.arguments);
        let tags = values.filter_map(|value| match value {
            Argument::Peripheral(tag) => Some(*tag),
            _ => None,
        });
        let mut tags: Vec<&str> = tags.collect();
        tags.sort_unstable();
        let mut is_first = true;
        for tag in tags {
            let Some((item, wiring)) = self.peripherals.assigned(tag) else {
                continue;
            };
            if is_first {
                output.writer.blank();
                is_first = false;
            }
            let annotation = format!("peripheral={tag}");
            output.annotation(&["origin", file.path(), &annotation]);
            let mut words = vec![tag.to_owned(), item.instance.value.to_string()];
            words.extend(wiring.resources.iter().map(ToString::to_string));
            output.line(Keyword::Per, &words, tag, |code, headline| {
                file.error(item.name.span, code, headline)
            });
        }
    }

    /// Adds the `mod` lines of blocks after a blank line.
    fn blocks(&self, output: &mut Output, blocks: &[BlockId]) {
        if !blocks.is_empty() {
            output.writer.blank();
        }
        for id in blocks {
            self.block(output, *id, self.design.block(*id));
        }
    }

    fn block(&self, output: &mut Output, id: BlockId, block: &Block<'_, Argument<'_>>) {
        origin(output, &block.origin, "block", &block.item.name.value);
        for (operand, link) in block.links() {
            if self.timing.is_delayed(id, link) {
                let source = self.design.link_word(link);
                output.annotation(&["feedback", operand.name, &source]);
            }
        }
        for (operand, link) in block.links() {
            if let Some(transition) = self.timing.transition(id, link) {
                let source = self.design.link_word(link);
                let producer = self.schedule_words(transition.producer);
                let consumer = self.schedule_words(transition.consumer);
                output.annotation(&[
                    "rate",
                    operand.name,
                    &source,
                    &producer[0],
                    &producer[1],
                    &consumer[0],
                    &consumer[1],
                ]);
            }
        }
        let mut words = vec![block.name.to_string(), block.module.name.clone()];
        words.extend(block.arguments.iter().map(|value| self.word(*value)));
        output.line(Keyword::Mod, &words, &block.name, |code, headline| {
            let place = block.item.node.span;
            block.origin.graph.error(place, code, headline)
        });
    }

    /// Returns the name and the rate of a schedule as an annotation has them.
    fn schedule_words(&self, id: ScheduleId) -> [String; 2] {
        let rate = self.timing.rate(id);
        [
            self.design.schedule(id).name.value.to_string(),
            rate.map_or("-".to_owned(), |rate| rate.to_string()),
        ]
    }

    fn word(&self, value: Argument<'_>) -> String {
        match value {
            Argument::LeftOut => "-".to_owned(),
            Argument::Schedule(id) => self.design.schedule(id).name.value.to_string(),
            Argument::Peripheral(tag) => tag.to_owned(),
            Argument::Constant(value) => value.to_string(),
            Argument::Text(text) => text.to_owned(),
            Argument::Block(block) => self.design.block(block).name.to_string(),
            Argument::Link(link) => self.design.link_word(link),
        }
    }
}
