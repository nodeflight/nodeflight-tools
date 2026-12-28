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

//! Items that the findings about a project are about.
//!
//! A diagnostic has a position in a text. Only the state of the project with that text
//! can tell which item is there, so the item is looked up in this state and kept by its
//! name. A finding in another text has no item.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::compile::AllocatedPeripheral;
use nf_core::diagnostic::{Detail, Diagnostic, Severity};
use nf_core::model::{
    At, Block, BlockKind, File, Graph, Hardware, HierarchicalName, Name, Param, ParamKind, Point,
    ScheduleRole, Source, Variables,
};
use nf_kdl::{LineIndex, Span};

use crate::snapshot::Snapshot;

/// Finding with the item that it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub diagnostic: Diagnostic,
    pub site: Result<Site, Unplaced>,
}

/// Item of the project that a finding or an unsaved change is about. The names are those
/// of the state that it was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Site {
    Graph {
        /// Project path.
        graph: String,
        item: GraphItem,
    },
    /// Entry of the hardware file, by its tag.
    Peripheral(Name),
    /// Param that a variables file has a value for. The project has its instance and the
    /// graph has the param.
    Value(HierarchicalName),
}

/// Item of a graph, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphItem {
    /// The graph as a whole.
    Graph,
    Schedule(Name),
    Param(Name),
    Inport(Name),
    Outport(Name),
    Label(Name),
    Tag {
        label: Name,
        tag: Name,
    },
    Block(Name),
    /// Input of a block, with a wire or a param.
    Input {
        block: Name,
        input: Name,
    },
    /// Notes have no names, and no findings.
    Note {
        text: String,
        position: Point,
    },
}

/// Reason why a finding has no item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unplaced {
    /// The project has loaded with another text of the file, or never.
    Text,
    /// The place in the file is none of an item that a graph or a panel shows.
    Item,
    /// The project has no param with the name of the value.
    Param,
}

/// Errors and warnings of a block, at least one, without the warning of its module. Those inside its graph count, at any
/// depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    severity: Severity,
    headline: String,
    /// Project path of the graph below the block that has the finding.
    inside: Option<String>,
}

/// Faults of the blocks of every graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Faults {
    /// By the project path of the graph and the name of the block.
    graphs: BTreeMap<String, BTreeMap<String, Fault>>,
}

/// Items of a file by the offsets at which findings can be.
struct Index<'a> {
    lines: LineIndex<'a>,
    sites: BTreeMap<usize, Site>,
}

impl Unplaced {
    /// Returns the reason in one sentence, for the user.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Text => "The window shows no state with this text of the file",
            Self::Item => "No item of a graph or a panel is at this place of the file",
            Self::Param => "The project does not have the param",
        }
    }
}

impl GraphItem {
    /// Returns the block that is or has the item.
    pub fn block(&self) -> Option<&Name> {
        match self {
            Self::Block(block) | Self::Input { block, .. } => Some(block),
            Self::Graph
            | Self::Schedule(_)
            | Self::Param(_)
            | Self::Inport(_)
            | Self::Outport(_)
            | Self::Label(_)
            | Self::Tag { .. }
            | Self::Note { .. } => None,
        }
    }
}

impl Fault {
    /// Lines of [`text`](Self::text) for findings.
    const MAX_LINES: usize = 8;

    /// Returns the greatest severity.
    pub fn severity(&self) -> Severity {
        let severities = self.findings.iter().map(|finding| finding.severity);
        severities.min().unwrap_or(Severity::Warning)
    }

    /// Returns a line per finding, and one for those that are left out of a long list.
    pub fn text(&self) -> String {
        let lines = self.findings.iter().take(Self::MAX_LINES);
        let mut lines: Vec<String> = lines
            .map(|finding| {
                let Finding {
                    severity,
                    headline,
                    inside,
                } = finding;
                match inside {
                    Some(graph) => format!("{severity}: {headline}, in {graph}"),
                    None => format!("{severity}: {headline}"),
                }
            })
            .collect();
        if let Some(more @ 1..) = self.findings.len().checked_sub(Self::MAX_LINES) {
            lines.push(format!("and {more} more"));
        }
        lines.join("\n")
    }

    /// Returns `None` without findings.
    fn new(mut findings: Vec<Finding>) -> Option<Self> {
        // Two instances below the block can have the same graph.
        let mut kept: Vec<Finding> = Vec::new();
        findings.sort_by_key(|finding| finding.severity);
        for finding in findings {
            if !kept.contains(&finding) {
                kept.push(finding);
            }
        }
        (!kept.is_empty()).then_some(Self { findings: kept })
    }
}

impl Faults {
    /// Returns the fault of a block of the graph at a project path.
    pub fn of(&self, graph: &str, block: &str) -> Option<&Fault> {
        self.graphs.get(graph)?.get(block)
    }

    /// Collects the errors and warnings of the blocks of a project.
    pub(crate) fn new(project: &Snapshot, problems: &[Problem]) -> Self {
        // Findings of each graph with their block, if they have one.
        let mut own: BTreeMap<&str, Vec<(Option<&str>, Finding)>> = BTreeMap::new();
        // Findings of the hardware and the variables belong to blocks of the top graph,
        // not to every instance of a graph.
        let mut at_top: Vec<(&str, Finding)> = Vec::new();
        for problem in problems {
            let found = &problem.diagnostic;
            // The drawing tells a warning of a module by the sign of the block, for as long as
            // the block is there. A mark for it would hide the next problem.
            if found.severity == Severity::Info || found.detail == Detail::ModuleWarning {
                continue;
            }
            let finding = || Finding {
                severity: found.severity,
                headline: found.headline.clone(),
                inside: None,
            };
            match &problem.site {
                Ok(Site::Graph { graph, item }) => {
                    let block = item.block().map(Name::as_str);
                    own.entry(graph).or_default().push((block, finding()));
                }
                Ok(Site::Peripheral(tag)) => {
                    let blocks = project.peripheral_users(tag).into_iter();
                    at_top.extend(blocks.map(|block| (block, finding())));
                }
                Ok(Site::Value(param)) => {
                    if let Some((block, _)) = param.split_once('/') {
                        at_top.push((block, finding()));
                    }
                }
                Err(_) => {}
            }
        }
        if own.is_empty() && at_top.is_empty() {
            return Self::default();
        }
        let top = project.project().top().path();
        let mut inner: BTreeMap<&str, Vec<Finding>> = BTreeMap::new();
        let mut graphs = BTreeMap::new();
        for file in project.graphs() {
            let Some((_, graph)) = project.graph(file.path) else {
                continue;
            };
            let direct = own.get(file.path).map_or(&[][..], Vec::as_slice);
            let faults = graph.blocks.iter().filter_map(|block| {
                let name = block.name.value.as_str();
                let direct = direct.iter().filter(|(block, _)| *block == Some(name));
                let mut findings: Vec<Finding> =
                    direct.map(|(_, finding)| finding.clone()).collect();
                if file.path == top {
                    let direct = at_top.iter().filter(|(block, _)| *block == name);
                    findings.extend(direct.map(|(_, finding)| finding.clone()));
                }
                if let Some(target) = project.target(file.path, name) {
                    let below = inner
                        .entry(target)
                        .or_insert_with(|| findings_in(project, target, &own));
                    findings.extend(below.iter().cloned());
                }
                Some((name.to_owned(), Fault::new(findings)?))
            });
            let faults: BTreeMap<String, Fault> = faults.collect();
            if !faults.is_empty() {
                graphs.insert(file.path.to_owned(), faults);
            }
        }
        Self { graphs }
    }
}

/// Returns the findings of a graph and of those that it instantiates, at any depth.
fn findings_in(
    project: &Snapshot,
    path: &str,
    own: &BTreeMap<&str, Vec<(Option<&str>, Finding)>>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    // A graph that contains itself is an error of the project, not an endless walk.
    let mut seen = BTreeSet::new();
    let mut open = vec![path];
    while let Some(path) = open.pop() {
        if !seen.insert(path) {
            continue;
        }
        let direct = own.get(path).into_iter().flatten();
        findings.extend(direct.map(|(_, finding)| Finding {
            inside: Some(path.to_owned()),
            ..finding.clone()
        }));
        if let Some((_, graph)) = project.graph(path) {
            let blocks = graph.blocks.iter();
            open.extend(blocks.filter_map(|block| project.target(path, &block.name.value)));
        }
    }
    findings
}

impl<'a> Index<'a> {
    fn new<T>(file: &'a File<T>) -> Self {
        Self {
            lines: LineIndex::new(&file.source().bytes),
            sites: BTreeMap::new(),
        }
    }

    /// Returns the item whose node, name or value starts at the position of a finding.
    fn find(&self, found: &Diagnostic) -> Option<Site> {
        self.sites.get(&self.lines.offset(found.position)).cloned()
    }

    fn add(&mut self, span: Option<Span>, site: &Site) {
        if let Some(span) = span {
            self.sites.insert(span.start, site.clone());
        }
    }

    fn of_graph(file: &'a File<Graph>) -> Self {
        let mut index = Self::new(file);
        let graph = file.content();
        let site = |item| Site::Graph {
            graph: file.path().to_owned(),
            item,
        };
        index.add(file.header().span, &site(GraphItem::Graph));
        for schedule in &graph.schedules {
            let site = site(GraphItem::Schedule(schedule.name.value.clone()));
            index.add(schedule.node.span, &site);
            index.add(schedule.name.span, &site);
            if let ScheduleRole::Definition { priority } = &schedule.role {
                index.add(priority.span, &site);
            }
        }
        for param in &graph.params {
            let site = site(GraphItem::Param(param.name.value.clone()));
            for span in param_spans(param) {
                index.add(span, &site);
            }
        }
        for port in &graph.inports {
            let site = site(GraphItem::Inport(port.name.value.clone()));
            index.add(port.node.span, &site);
            index.add(port.name.span, &site);
            index.add(port.quantity.as_ref().and_then(|own| own.span), &site);
        }
        for port in &graph.outports {
            let site = site(GraphItem::Outport(port.name.value.clone()));
            index.add(port.node.span, &site);
            index.add(port.name.span, &site);
            index.add(port.from.span, &site);
        }
        for label in &graph.labels {
            let name = &label.name.value;
            let own = site(GraphItem::Label(name.clone()));
            index.add(label.node.span, &own);
            index.add(label.name.span, &own);
            let source = label.source.as_ref();
            index.add(source.and_then(|source| source.from.span), &own);
            for tag in &label.tags {
                let site = site(GraphItem::Tag {
                    label: name.clone(),
                    tag: tag.name.value.clone(),
                });
                index.add(tag.node.span, &site);
                index.add(tag.name.span, &site);
            }
        }
        for block in &graph.blocks {
            let name = &block.name.value;
            let own = site(GraphItem::Block(name.clone()));
            for span in block_spans(block) {
                index.add(span, &own);
            }
            for input in &block.inputs {
                let site = site(GraphItem::Input {
                    block: name.clone(),
                    input: input.name.value.clone(),
                });
                index.add(input.node.span, &site);
                index.add(input.name.span, &site);
                let source = match &input.source {
                    Source::Wire { from, .. } => from.span,
                    Source::Param(param) => param.span,
                };
                index.add(source, &site);
            }
        }
        index
    }

    fn of_hardware(file: &'a File<Hardware>) -> Self {
        let mut index = Self::new(file);
        for item in &file.content().peripherals {
            let site = Site::Peripheral(item.name.value.clone());
            index.add(item.node.span, &site);
            index.add(item.name.span, &site);
            index.add(item.instance.span, &site);
            for slot in &item.slots {
                index.add(slot.resource.span, &site);
            }
        }
        index
    }

    fn of_variables(file: &'a File<Variables>) -> Self {
        let mut index = Self::new(file);
        for value in &file.content().values {
            let site = Site::Value(value.name.value.clone());
            index.add(value.name.span, &site);
            index.add(value.value.span, &site);
        }
        index
    }
}

/// Returns the places of a param at which the compiler reports findings.
fn param_spans(param: &Param) -> Vec<Option<Span>> {
    fn span<T>(item: &At<T>) -> Option<Span> {
        item.span
    }
    let mut spans = vec![param.node.span, param.name.span];
    match &param.kind {
        ParamKind::Float(number) => {
            spans.extend([span(number.quantity.text()), span(&number.default)]);
            let limits = number.limits.iter();
            spans.extend(limits.flat_map(|limits| [span(&limits.min), span(&limits.max)]));
        }
        ParamKind::Int(number) => {
            spans.extend([span(&number.quantity), span(&number.default)]);
            let limits = number.limits.iter();
            spans.extend(limits.flat_map(|limits| [span(&limits.min), span(&limits.max)]));
        }
        ParamKind::Bool { default } => spans.push(span(default)),
    }
    spans
}

/// Returns the places of a block, without those of its inputs, at which the compiler
/// reports findings.
fn block_spans(block: &Block) -> Vec<Option<Span>> {
    let mut spans = vec![block.node.span, block.name.span];
    match &block.kind {
        BlockKind::Module(module) => spans.push(module.span),
        BlockKind::Graph {
            reference,
            bindings,
        } => {
            spans.push(reference.span);
            let bindings = bindings.iter();
            spans.extend(bindings.flat_map(|b| [b.node.span, b.name.span, b.from.span]));
        }
    }
    spans.extend(block.arguments.iter().map(|argument| argument.value.span));
    spans.extend(block.shown.iter().map(|name| name.span));
    spans.extend(block.moved_outputs.iter().map(|output| output.name.span));
    spans.extend(block.size.map(|size| size.span));
    spans
}

impl Snapshot {
    /// Returns the blocks of the top graph that use the peripheral under a tag.
    pub fn peripheral_users(&self, tag: &str) -> Vec<&str> {
        let peripheral = self.allocation().peripheral(tag);
        let uses = peripheral.map_or(&[][..], AllocatedPeripheral::uses);
        uses.iter().map(|found| found.block.as_str()).collect()
    }

    /// Finds the items of diagnostics, the errors first, then the warnings, then the
    /// infos. `is_same` tells whether a file at a project path had the text of this state
    /// when its diagnostics were made. In another text, the position can be the one of
    /// another item.
    pub(crate) fn problems(
        &self,
        found: impl IntoIterator<Item = Diagnostic>,
        is_same: impl Fn(&str) -> bool,
    ) -> Vec<Problem> {
        let mut indices: BTreeMap<String, Option<Index<'_>>> = BTreeMap::new();
        let problems = found.into_iter().map(|diagnostic| {
            let path = &diagnostic.path;
            let index = indices
                .entry(path.clone())
                .or_insert_with_key(|path| self.index(path));
            let site = if !is_same(path) {
                Err(Unplaced::Text)
            } else {
                let site = index.as_ref().and_then(|index| index.find(&diagnostic));
                site.ok_or(Unplaced::Item).and_then(|site| match &site {
                    Site::Value(param) if self.param_place(param).is_none() => Err(Unplaced::Param),
                    _ => Ok(site),
                })
            };
            Problem { diagnostic, site }
        });
        let mut problems: Vec<Problem> = problems.collect();
        problems.sort_by_key(|problem| problem.diagnostic.severity);
        problems
    }

    /// Returns the items of the file at a project path; `None` for a file without.
    fn index(&self, path: &str) -> Option<Index<'_>> {
        let project = self.project();
        let own = [project.top()].into_iter();
        let own = own.chain(project.graphs().map(|(_, file)| file));
        let libraries = project.libraries().iter();
        let foreign = libraries.flat_map(|library| library.graphs().map(|(_, file)| file));
        if let Some(file) = own.chain(foreign).find(|file| file.path() == path) {
            return Some(Index::of_graph(file));
        }
        if let Some(file) = project.hardware().filter(|file| file.path() == path) {
            return Some(Index::of_hardware(file));
        }
        let mut variables = project.variables().iter();
        let file = variables.find(|file| file.path() == path)?;
        Some(Index::of_variables(file))
    }
}
