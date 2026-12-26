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

use super::design::{Argument, Block, BlockId, Design, Origin, ScheduleId};
use super::hardware::Peripherals;
use super::order::Execution;
use super::timing::Timing;
use super::value::Constant;
use crate::diagnostic::Diagnostic;
use crate::model::{File, HierarchicalName, ParamKind, Project, Real};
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

    /// Adds a `begin` or `end` line.
    fn stage<S: AsRef<str>>(&mut self, context: &Context<'_>, keyword: Keyword, words: &[S]) {
        let name = &context.project.content().name;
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
    output.stage(context, Keyword::Begin, &["vars", &context.format]);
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
    output.stage(context, Keyword::End, &["vars"]);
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
    let mut words = vec!["origin", origin.graph.path(), &item];
    words.extend(instance.as_deref());
    output.annotation(&words);
}

/// Parts of the file of a stage.
pub(super) struct Stage<'a, 'p> {
    pub(super) name: &'a str,
    pub(super) design: &'a Design<'p, Argument<'p>>,
    pub(super) peripherals: &'a Peripherals<'p>,
    pub(super) execution: &'a Execution,
    pub(super) timing: &'a Timing<'a, 'p>,
}

impl Stage<'_, '_> {
    /// Writes the file of the stage.
    pub(super) fn write(&self, context: &Context<'_>) -> Result<String, Vec<Diagnostic>> {
        let mut output = Output::new(context);
        output.writer.blank();
        output.stage(context, Keyword::Begin, &[self.name, &context.format]);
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
        output.writer.blank();
        output.stage(context, Keyword::End, &[self.name]);
        output.finish()
    }

    fn schedules(&self, output: &mut Output) {
        if !self.design.schedules.is_empty() {
            output.writer.blank();
        }
        for schedule in &self.design.schedules {
            let name = &schedule.name.value;
            let priority = schedule.priority.to_string();
            let words = [name.as_str(), &priority];
            output.line(Keyword::Sch, &words, name, |code, headline| {
                schedule.graph.error(schedule.name.span, code, headline)
            });
        }
    }

    /// Adds the `per` lines of the peripherals that blocks use, sorted by tag.
    fn peripherals(&self, output: &mut Output) {
        let Some(file) = self.peripherals.file() else {
            return;
        };
        let blocks = self.design.blocks.iter();
        let values = blocks.flat_map(|block| &block.arguments);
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
        for (argument, link) in block.links() {
            if self.timing.is_delayed(id, link) {
                let source = self.design.link_word(link);
                output.annotation(&["feedback", &argument.name, &source]);
            }
        }
        for (argument, link) in block.links() {
            if let Some(transition) = self.timing.transition(id, link) {
                let source = self.design.link_word(link);
                let producer = self.schedule_words(transition.producer);
                let consumer = self.schedule_words(transition.consumer);
                output.annotation(&[
                    "rate",
                    &argument.name,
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
            Argument::Link(link) => self.design.link_word(link),
        }
    }
}
