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

//! Seeded random projects with nested graphs, against a flat project that the
//! test flattens itself, and against mutated files.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use common::Random;
use common::flat::{NAME, build};
use common::labels::{Tags, with_labels};
use common::nested::Nested;
use common::projects::{Files, load, texts};
use nf_core::compile::{Compiled, compile, computed, execution_order, param_quantities};
use nf_core::diagnostic::Diagnostic;

const SCHEDULES: [&str; 3] = ["fast", "slow", "ext"];
/// Names whose order differs from the one of the paths that start with them.
const BLOCKS: [&str; 7] = ["m", "m1", "n", "n0", "n_b", "nn", "o"];
const PARAMS: [&str; 4] = ["p", "p0", "pp", "q"];
const INPUTS: [&str; 3] = ["a", "b", "c"];

struct Graph {
    schedules: usize,
    params: Vec<Param>,
    inports: usize,
    outports: Vec<Source>,
    /// Sorted by name.
    blocks: Vec<Block>,
}

struct Param {
    name: &'static str,
    default: usize,
}

struct Block {
    name: &'static str,
    kind: Kind,
}

enum Kind {
    /// Module `sum`: each input may be left out.
    Sum {
        schedule: usize,
        inputs: [Option<Source>; 3],
    },
    /// Module `gain`.
    Gain {
        schedule: usize,
        inputs: [Source; 2],
    },
    /// Module `every`, without schedule and wires.
    Every { count: usize },
    Instance {
        graph: usize,
        schedules: Vec<usize>,
        /// Param of the instance, param of this graph.
        bindings: BTreeMap<usize, usize>,
        inputs: Vec<Source>,
    },
}

#[derive(Clone, Copy)]
enum Source {
    Param(usize),
    Inport(usize),
    /// Output `out` of a block of a module.
    Output(usize),
    Outport(usize, usize),
}

/// Graph 0 is the top graph; a graph instantiates later ones only.
struct Model {
    graphs: Vec<Graph>,
    /// Stage of each block of the top graph, and the number of stages.
    stages: (Vec<usize>, usize),
    /// Whether the graphs other than the top graph are those of a library.
    has_library: bool,
}

fn pick<const N: usize>(names: [&'static str; N], random: &mut Random) -> Vec<&'static str> {
    names.into_iter().filter(|_| random.next(2) == 0).collect()
}

impl Model {
    fn new(random: &mut Random) -> Self {
        let count = 1 + random.next(5);
        let mut graphs: Vec<Graph> = Vec::new();
        for index in (0..count).rev() {
            // `graphs` holds the later graphs, the last one first.
            let graph = Graph::new(index == 0, &graphs, count, random);
            graphs.push(graph);
        }
        graphs.reverse();
        let stages = 1 + random.next(3);
        let blocks = graphs[0].blocks.iter();
        let stages = (blocks.map(|_| random.next(stages)).collect(), stages);
        Self {
            graphs,
            stages,
            has_library: random.next(2) == 0,
        }
    }
}

impl Graph {
    fn new(is_top: bool, later: &[Graph], count: usize, random: &mut Random) -> Self {
        let params = pick(PARAMS, random).into_iter().map(|name| Param {
            name,
            default: random.next(10),
        });
        let mut graph = Graph {
            schedules: SCHEDULES.len(),
            params: params.collect(),
            inports: 0,
            outports: Vec::new(),
            blocks: Vec::new(),
        };
        if !is_top {
            graph.schedules = random.next(4);
            graph.inports = random.next(4);
        }
        // Outputs of the blocks, before their inputs are chosen.
        let mut kinds = Vec::new();
        let mut sources: Vec<Source> = (0..graph.params.len()).map(Source::Param).collect();
        sources.extend((0..graph.inports).map(Source::Inport));
        for name in pick(BLOCKS, random) {
            let index = kinds.len();
            let instantiated = random.next(later.len() + 1);
            let kind = match later.get(instantiated) {
                Some(target) if target.schedules == 0 || graph.schedules > 0 => {
                    let ports = 0..target.outports.len();
                    sources.extend(ports.map(|port| Source::Outport(index, port)));
                    Some(instantiated)
                }
                _ => {
                    if graph.schedules > 0 {
                        sources.push(Source::Output(index));
                    }
                    None
                }
            };
            kinds.push((name, kind));
        }
        for (name, kind) in kinds {
            let kind = match kind {
                Some(target) => {
                    graph.instance(&later[target], count - 1 - target, &sources, random)
                }
                None => graph.module(&sources, random),
            };
            if let Some(kind) = kind {
                graph.blocks.push(Block { name, kind });
            } else {
                // Without a source for its inputs, the block is a constant,
                // which no source refers to: there is none.
                let kind = Kind::Every { count: 1 };
                graph.blocks.push(Block { name, kind });
            }
        }
        if !is_top && !sources.is_empty() {
            let count = random.next(4);
            graph.outports = (0..count)
                .map(|_| sources[random.next(sources.len())])
                .filter(|source| !matches!(source, Source::Param(_)))
                .collect();
        }
        graph
    }

    /// Returns `None` if the graph has nothing that the inputs can read.
    fn instance(
        &self,
        target: &Graph,
        graph: usize,
        sources: &[Source],
        random: &mut Random,
    ) -> Option<Kind> {
        if target.inports > 0 && sources.is_empty() {
            return None;
        }
        let mut bindings = BTreeMap::new();
        for inner in 0..target.params.len() {
            if !self.params.is_empty() && random.next(2) == 0 {
                bindings.insert(inner, random.next(self.params.len()));
            }
        }
        Some(Kind::Instance {
            graph,
            schedules: (0..target.schedules)
                .map(|_| random.next(self.schedules))
                .collect(),
            bindings,
            inputs: (0..target.inports)
                .map(|_| sources[random.next(sources.len())])
                .collect(),
        })
    }

    fn module(&self, sources: &[Source], random: &mut Random) -> Option<Kind> {
        if self.schedules == 0 {
            let count = 1 + random.next(10);
            return Some(Kind::Every { count });
        }
        let schedule = random.next(self.schedules);
        let mut source = || sources[random.next(sources.len())];
        // The block itself is a source.
        let inputs = [source(), source(), source()];
        Some(if random.next(4) == 0 {
            let inputs = [inputs[0], inputs[1]];
            Kind::Gain { schedule, inputs }
        } else {
            let inputs = inputs.map(|source| (random.next(3) > 0).then_some(source));
            Kind::Sum { schedule, inputs }
        })
    }

    fn reference(&self, name: &str, source: Source) -> String {
        match source {
            Source::Param(index) => {
                format!("input {name} param={};", self.params[index].name)
            }
            source => format!("input {name} from=\"{}\";", self.wire(source)),
        }
    }

    fn wire(&self, source: Source) -> String {
        match source {
            Source::Param(_) => unreachable!("a param is no wire"),
            Source::Inport(index) => format!("i{index}"),
            Source::Output(block) => format!("{}.out", self.blocks[block].name),
            Source::Outport(block, port) => format!("{}.o{port}", self.blocks[block].name),
        }
    }

    fn text(&self, model: &Model, is_top: bool, random: &mut Random) -> String {
        let mut text = String::new();
        let schedule = |index: usize| {
            if is_top {
                SCHEDULES[index].to_owned()
            } else {
                format!("s{index}")
            }
        };
        for index in 0..self.schedules {
            let name = schedule(index);
            let priority = if is_top { " priority=1" } else { "" };
            writeln!(text, "schedule {name}{priority}").unwrap();
        }
        for Param { name, default } in &self.params {
            writeln!(
                text,
                "param {name} type=float quantity=\"1\" default={default}"
            )
            .unwrap();
        }
        for index in 0..self.inports {
            let quantity = ["", " quantity=\"1\"", " quantity=\"x\""][random.next(3)];
            writeln!(text, "inport i{index}{quantity} {{ at 0 0; }}").unwrap();
        }
        for (index, source) in self.outports.iter().enumerate() {
            let from = self.wire(*source);
            writeln!(text, "outport o{index} from=\"{from}\" {{ at 0 0; }}").unwrap();
        }
        if is_top {
            text.push_str(DRIVERS);
        }
        for Block { name, kind } in &self.blocks {
            match kind {
                Kind::Sum {
                    schedule: s,
                    inputs,
                } => {
                    let s = schedule(*s);
                    write!(text, "block {name} module=sum {{ at 0 0; arg s={s};").unwrap();
                    for (input, source) in INPUTS.iter().zip(inputs) {
                        if let Some(source) = source {
                            write!(text, " {}", self.reference(input, *source)).unwrap();
                        }
                    }
                }
                Kind::Gain {
                    schedule: s,
                    inputs,
                } => {
                    let s = schedule(*s);
                    write!(text, "block {name} module=gain {{ at 0 0; arg s={s};").unwrap();
                    for (input, source) in ["in", "k"].iter().zip(inputs) {
                        write!(text, " {}", self.reference(input, *source)).unwrap();
                    }
                }
                Kind::Every { count } => {
                    write!(
                        text,
                        "block {name} module=every {{ at 0 0; arg count={count};"
                    )
                    .unwrap();
                }
                Kind::Instance {
                    graph,
                    schedules,
                    bindings,
                    inputs,
                } => {
                    let library = if is_top && model.has_library {
                        "lib/"
                    } else {
                        ""
                    };
                    write!(text, "block {name} graph=\"{library}g{graph}\" {{ at 0 0;").unwrap();
                    if !schedules.is_empty() {
                        text.push_str(" arg");
                        for (port, given) in schedules.iter().enumerate() {
                            write!(text, " s{port}={}", schedule(*given)).unwrap();
                        }
                        text.push(';');
                    }
                    let target = &model.graphs[*graph];
                    for (inner, outer) in bindings {
                        let inner = target.params[*inner].name;
                        let outer = self.params[*outer].name;
                        write!(text, " param {inner} from={outer};").unwrap();
                    }
                    for (index, source) in inputs.iter().enumerate() {
                        let input = self.reference(&format!("i{index}"), *source);
                        write!(text, " {input}").unwrap();
                    }
                }
            }
            text.push_str(" }\n");
        }
        text
    }
}

/// Sources of the schedules, blocks of the first stage.
const DRIVERS: &str = "block drive_a module=clock { at 0 0; arg s=fast f=1000; }
block drive_b module=divide { at 0 0; arg in=fast out=slow f=100; }
block drive_c module=trigger { at 0 0; arg p=ser s=ext; }
";

const HARDWARE: &str = "peripheral ser instance=uart2 pin_tx=pin_a02\n";

/// Returns the files of a project with stages by the names of their blocks.
/// `library` is the directory of the library that has the graphs.
fn project(
    top: &str,
    graphs: &[(String, String)],
    library: Option<&str>,
    stages: &[Vec<String>],
    values: &str,
) -> Files {
    let lists = graphs
        .iter()
        .map(|(name, _)| format!("graph {name} \"{name}.nfgraph\"\n"));
    let lists: String = lists.collect();
    let index = format!("name lib\nversion \"1.2.0\"\n{lists}");
    let list = |(index, blocks): (usize, &Vec<String>)| match index {
        0 => "stage t0\n".to_owned(),
        index => format!("stage t{index} {{ include {}; }}\n", blocks.join(" ")),
    };
    let stages: String = stages.iter().enumerate().map(list).collect();
    let directory = library.map_or(String::new(), |library| format!("{library}/"));
    let paths = graphs
        .iter()
        .map(|(name, _)| format!("{directory}{name}.nfgraph"));
    let paths: Vec<_> = paths.collect();
    let texts = graphs.iter().map(|(_, text)| text.as_str());
    let mut files: Vec<_> = paths.iter().map(String::as_str).zip(texts).collect();
    files.extend([("flat.nfhw", HARDWARE), ("b.nfvars", values)]);
    let index_path = format!("{directory}l.nflib");
    let lists = if let Some(library) = library {
        files.push((&index_path, &index));
        format!("library lib path=\"{library}\" version=\"1.1\"")
    } else {
        lists
    };
    let nested = Nested {
        lists: &format!("hardware \"flat.nfhw\"\n{lists}"),
        stages: &stages,
        top,
        files: &files,
    };
    nested.files()
}

/// Instance on the way from the top graph: its block in the graph above.
struct Level<'a> {
    graph: &'a Graph,
    index: usize,
    /// `None` for the top graph.
    block: Option<&'a Block>,
}

/// Item of the flat project.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum End {
    Param(String),
    Block(String),
}

struct FlatBlock {
    /// Module with its arguments.
    module: String,
    inputs: Vec<(&'static str, End)>,
    stage: usize,
}

/// Flat form of a model, by hierarchical name.
#[derive(Default)]
struct Flat {
    /// Default of each param.
    params: BTreeMap<String, usize>,
    blocks: BTreeMap<String, FlatBlock>,
    /// Text of the origin annotation.
    origins: BTreeMap<String, String>,
    has_loop: bool,
}

/// Returns the name of an item in the instance that `path` leads to.
fn name(path: &[Level<'_>], item: &str) -> String {
    let blocks = path.iter().filter_map(|level| level.block);
    let names = blocks.map(|block| block.name).chain([item]);
    names.collect::<Vec<_>>().join("/")
}

/// Follows a source by the definition of the format, one step at a time.
/// Returns `None` after more steps than a wire without a loop has.
fn follow(model: &Model, path: &[Level<'_>], source: Source, steps: usize) -> Option<End> {
    let steps = steps.checked_sub(1)?;
    let (last, above) = path.split_last().expect("path has the top graph");
    match source {
        Source::Output(block) => Some(End::Block(name(path, last.graph.blocks[block].name))),
        Source::Param(index) => Some(End::Param(param(path, index))),
        Source::Inport(index) => {
            let Some(Block {
                kind: Kind::Instance { inputs, .. },
                ..
            }) = last.block
            else {
                unreachable!("an instance has the inport")
            };
            follow(model, above, inputs[index], steps)
        }
        Source::Outport(block, port) => {
            let mut below: Vec<_> = path.iter().map(|level| Level { ..*level }).collect();
            let level = enter(model, last.graph, block).expect("an instance has the outport");
            let source = level.graph.outports[port];
            below.push(level);
            follow(model, &below, source, steps)
        }
    }
}

fn enter<'a>(model: &'a Model, graph: &'a Graph, block: usize) -> Option<Level<'a>> {
    let block = &graph.blocks[block];
    let Kind::Instance { graph: index, .. } = block.kind else {
        return None;
    };
    Some(Level {
        graph: &model.graphs[index],
        index,
        block: Some(block),
    })
}

/// Returns the name of the unbound param that a param stands for.
fn param(path: &[Level<'_>], index: usize) -> String {
    let (last, above) = path.split_last().expect("path has the top graph");
    if let Some(Block {
        kind: Kind::Instance { bindings, .. },
        ..
    }) = last.block
        && let Some(outer) = bindings.get(&index)
    {
        return param(above, *outer);
    }
    name(path, last.graph.params[index].name)
}

fn schedule(path: &[Level<'_>], index: usize) -> &'static str {
    let (last, above) = path.split_last().expect("path has the top graph");
    match last.block {
        Some(Block {
            kind: Kind::Instance { schedules, .. },
            ..
        }) => schedule(above, schedules[index]),
        _ => SCHEDULES[index],
    }
}

impl Flat {
    fn new(model: &Model) -> Self {
        let mut flat = Self::default();
        let top = Level {
            graph: &model.graphs[0],
            index: 0,
            block: None,
        };
        flat.add(model, &mut vec![top], 0);
        flat
    }

    fn add<'a>(&mut self, model: &'a Model, path: &mut Vec<Level<'a>>, stage: usize) {
        let last = path.last().expect("path has the top graph");
        let (graph, index) = (last.graph, last.index);
        for (index, item) in graph.params.iter().enumerate() {
            let name = name(path, item.name);
            if param(path, index) == name {
                self.params.insert(name, item.default);
            }
        }
        let file = match index {
            0 => "top.nfgraph".to_owned(),
            index if model.has_library => format!("nf-lib/g{index}.nfgraph"),
            index => format!("g{index}.nfgraph"),
        };
        for (index, block) in graph.blocks.iter().enumerate() {
            let stage = if path.len() == 1 {
                model.stages.0[index]
            } else {
                stage
            };
            let mut read = |source| {
                let end = follow(model, path, source, 1000);
                self.has_loop |= end.is_none();
                end
            };
            let run_by = |module: &str, index| format!("{module} s={}", schedule(path, index));
            let (module, inputs) = match &block.kind {
                Kind::Sum { schedule, inputs } => {
                    let inputs = INPUTS.into_iter().zip(inputs);
                    let inputs = inputs.filter_map(|(name, source)| Some((name, (*source)?)));
                    let inputs = inputs.filter_map(|(name, source)| Some((name, read(source)?)));
                    (run_by("sum", *schedule), inputs.collect())
                }
                Kind::Gain { schedule, inputs } => {
                    let inputs = ["in", "k"].into_iter().zip(inputs);
                    let inputs = inputs.filter_map(|(name, source)| Some((name, read(*source)?)));
                    (run_by("gain", *schedule), inputs.collect())
                }
                Kind::Every { count } => (format!("every count={count}"), Vec::new()),
                Kind::Instance { inputs, .. } => {
                    for source in inputs {
                        read(*source);
                    }
                    path.extend(enter(model, graph, index));
                    self.add(model, path, stage);
                    path.pop();
                    continue;
                }
            };
            let instance = path.iter().filter_map(|level| level.block);
            let instance: Vec<_> = instance.map(|block| block.name).collect();
            let instance = match &instance[..] {
                [] => String::new(),
                names => format!(" instance={}", names.join("/")),
            };
            let name = name(path, block.name);
            let origin = format!("{file} block={}{instance}", block.name);
            self.origins.insert(name.clone(), origin);
            let block = FlatBlock {
                module,
                inputs,
                stage,
            };
            self.blocks.insert(name, block);
        }
    }

    /// Returns a name without `/` for each hierarchical name, in the same
    /// order.
    fn renamed(&self) -> BTreeMap<String, String> {
        let drivers = ["drive_a", "drive_b", "drive_c"].map(str::to_owned);
        let names: BTreeSet<_> = self.blocks.keys().cloned().chain(drivers).collect();
        let names = names.into_iter().enumerate();
        let names = names.map(|(index, name)| (name, format!("b{index:04}")));
        // Params are never named as blocks: `PARAMS` and `BLOCKS` differ.
        let params = self.params.keys().enumerate();
        let params = params.map(|(index, name)| (name.clone(), format!("p{index:04}")));
        names.chain(params).collect()
    }

    fn files(&self, renamed: &BTreeMap<String, String>, stages: usize, values: &str) -> Files {
        let mut top = String::new();
        for name in SCHEDULES {
            writeln!(top, "schedule {name} priority=1").unwrap();
        }
        for (name, default) in &self.params {
            let name = &renamed[name];
            writeln!(
                top,
                "param {name} type=float quantity=\"1\" default={default}"
            )
            .unwrap();
        }
        let mut included = vec![Vec::new(); stages];
        let mut blocks: BTreeMap<_, _> = DRIVERS
            .lines()
            .map(|line| {
                let old = line.split(' ').nth(1).expect("line has a name");
                (renamed[old].clone(), line.replacen(old, &renamed[old], 1))
            })
            .collect();
        for (name, block) in &self.blocks {
            let name = &renamed[name];
            let (module, arguments) = block
                .module
                .split_once(' ')
                .expect("module has an argument");
            let mut line = format!("block {name} module={module} {{ at 0 0; arg {arguments};");
            for (input, end) in &block.inputs {
                match end {
                    End::Param(end) => write!(line, " input {input} param={};", renamed[end]),
                    End::Block(end) => {
                        write!(line, " input {input} from=\"{}.out\";", renamed[end])
                    }
                }
                .unwrap();
            }
            blocks.insert(name.clone(), format!("{line} }}"));
            included[block.stage].push(name.clone());
        }
        for line in blocks.values() {
            writeln!(top, "{line}").unwrap();
        }
        project(&top, &[], None, &included, values)
    }
}

/// Replaces the hierarchical names in a text.
fn rename(text: &str, renamed: &BTreeMap<String, String>) -> String {
    let words = text.split(' ').map(|word| {
        let start = usize::from(word.starts_with('@'));
        let end = word[start..].find('.').map_or(word.len(), |at| start + at);
        match renamed.get(&word[start..end]) {
            Some(name) => format!("{}{name}{}", &word[..start], &word[end..]),
            None => word.to_owned(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Returns the message of a diagnostic without its position.
fn message(line: &str) -> &str {
    let at = ["error: ", "warning: ", "info: "]
        .iter()
        .find_map(|severity| line.find(severity))
        .expect("line has a severity");
    &line[at..]
}

struct Case {
    model: Model,
    flat: Flat,
    /// Names of the blocks per stage with a block.
    stages: Vec<Vec<String>>,
    texts: Vec<(String, String)>,
    top: String,
}

impl Case {
    fn new(random: &mut Random) -> Self {
        let mut model = Model::new(random);
        // A stage without a block is no valid stage.
        let used: BTreeSet<_> = model.stages.0.iter().copied().filter(|s| *s > 0).collect();
        for stage in &mut model.stages.0 {
            *stage = used
                .iter()
                .position(|used| used == stage)
                .map_or(0, |at| at + 1);
        }
        model.stages.1 = used.len() + 1;
        let mut stages = vec![Vec::new(); model.stages.1];
        for (block, stage) in model.graphs[0].blocks.iter().zip(&model.stages.0) {
            stages[*stage].push(block.name.to_owned());
        }
        let top = model.graphs[0].text(&model, true, random);
        // The compiler also checks graphs that no instance uses.
        let mut used = BTreeSet::from([0]);
        for (index, graph) in model.graphs.iter().enumerate() {
            if used.contains(&index) {
                used.extend(graph.blocks.iter().filter_map(|block| match block.kind {
                    Kind::Instance { graph, .. } => Some(graph),
                    _ => None,
                }));
            }
        }
        let used = used.into_iter().skip(1);
        let texts = used.map(|index| {
            let text = model.graphs[index].text(&model, false, random);
            (format!("g{index}"), text)
        });
        let texts = texts.collect();
        let flat = Flat::new(&model);
        Self {
            model,
            flat,
            stages,
            texts,
            top,
        }
    }

    fn files(&self, values: &str) -> Files {
        let library = self.model.has_library.then_some("libraries/nf-lib");
        project(&self.top, &self.texts, library, &self.stages, values)
    }
}

#[test]
fn nested_projects_equal_flat_ones() {
    let mut random = Random(0x6e65_7374);
    let (mut compiled, mut looped, mut failed, mut feedbacks, mut deepest) = (0, 0, 0, 0, 0);
    for round in 0..300 {
        let case = Case::new(&mut random);
        let renamed = case.flat.renamed();
        let mut values = String::new();
        let mut flat_values = String::new();
        for name in case.flat.params.keys() {
            if random.next(3) == 0 {
                let value = random.next(100);
                writeln!(values, "value \"{name}\" {value}").unwrap();
                writeln!(flat_values, "value {} {value}", renamed[name]).unwrap();
            }
        }
        let files = case.files(&values);
        let show = || format!("round {round}\n{}\n{:#?}", case.top, case.texts);
        let nested = build(&files);
        check_labels(&files, &nested, &show);
        if case.flat.has_loop {
            looped += 1;
            let errors = nested
                .err()
                .map(|errors| texts(&errors))
                .unwrap_or_default();
            let is_loop = |line: &String| line.contains("error: [graph error]: Recursive wire ");
            assert!(errors.iter().any(is_loop), "{errors:#?}\n{}", show());
            continue;
        }
        let stages = case.model.stages.1;
        let used: BTreeSet<_> = case.flat.blocks.values().map(|block| block.stage).collect();
        if (1..stages).any(|stage| !used.contains(&stage)) {
            // The flat project has no block to include in the stage.
            continue;
        }
        let flat_files = case.flat.files(&renamed, stages, &flat_values);
        let flat = build(&flat_files);
        let (nested, flat) = match (nested, flat) {
            (Ok(nested), Ok(flat)) => (nested, flat),
            (Err(nested), Err(flat)) => {
                failed += 1;
                // Only the order of the stages is wrong.
                for error in texts(&nested).iter().chain(&texts(&flat)) {
                    let is_order = error.contains("[stage error]: Invalid read of ");
                    assert!(is_order, "{error}\n{}", show());
                }
                continue;
            }
            (nested, flat) => panic!(
                "nested {:#?}\nflat {:#?}\n{}",
                nested.err().map(|errors| texts(&errors)),
                flat.err().map(|errors| texts(&errors)),
                show()
            ),
        };
        compiled += 1;
        assert_eq!(nested.files.len(), flat.files.len());
        for (nested, flat) in nested.files.iter().zip(&flat.files) {
            assert_eq!(nested.name, flat.name);
            if !nested.name.ends_with(".nfnet") {
                continue;
            }
            let lines = |bytes: &[u8]| -> Vec<String> {
                let text = String::from_utf8(bytes.to_vec()).expect("output is ASCII");
                let lines = text.lines().filter(|line| !line.starts_with("#@ origin"));
                lines.map(str::to_owned).collect()
            };
            let found = lines(&nested.bytes);
            let found: Vec<_> = found.iter().map(|line| rename(line, &renamed)).collect();
            feedbacks += found.iter().filter(|line| line.starts_with("#@ f")).count();
            assert_eq!(found, lines(&flat.bytes), "{}", show());
            check_origins(&case.flat, &nested.bytes);
        }
        let messages = |lines: Vec<String>| {
            let messages = lines.iter().map(|line| rename(message(line), &renamed));
            let mut messages: Vec<_> = messages.collect();
            messages.sort();
            messages
        };
        assert_eq!(
            messages(texts(&nested.diagnostics)),
            messages(texts(&flat.diagnostics)),
            "{}",
            show()
        );
        let places = |files: &Files| {
            let project = load(files, NAME).expect("project loads");
            let places = computed(&project).places.into_iter();
            places
                .map(|(name, place)| (rename(&name, &renamed), place.place))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(places(&files), places(&flat_files), "{}", show());
        let depths = case.flat.blocks.keys().map(|name| name.split('/').count());
        deepest = deepest.max(depths.max().unwrap_or(0));
    }
    // The generator covers every outcome.
    assert!(
        compiled > 150 && looped > 10 && failed > 20,
        "{compiled} {looped} {failed}"
    );
    assert!(feedbacks > 100 && deepest > 3, "{feedbacks} {deepest}");
}

/// Checks that a project with labels in place of its wires gives the result `direct` of
/// the direct wires.
fn check_labels(
    files: &Files,
    direct: &Result<Compiled, Vec<Diagnostic>>,
    show: &dyn Fn() -> String,
) {
    let messages = |found: &[Diagnostic]| {
        let mut found: Vec<_> = texts(found)
            .iter()
            .map(|line| message(line).to_owned())
            .collect();
        found.sort();
        found
    };
    let values = |files: &Files| computed(&load(files, NAME).expect("project loads"));
    for tags in [Tags::PerReader, Tags::Shared] {
        let (files_with_labels, _) = with_labels(files, tags);
        match (direct, &build(&files_with_labels)) {
            (Ok(direct), Ok(found)) => {
                let netlists = |compiled: &Compiled| {
                    let files = compiled.files.iter().cloned();
                    let netlists = files.filter(|file| file.name.ends_with(".nfnet"));
                    netlists.collect::<Vec<_>>()
                };
                assert_eq!(netlists(found), netlists(direct), "{}", show());
                let (found, direct) = (&found.diagnostics, &direct.diagnostics);
                assert_eq!(messages(found), messages(direct), "{}", show());
            }
            (Err(direct), Err(found)) => {
                assert_eq!(messages(found), messages(direct), "{}", show());
            }
            (direct, found) => panic!("{direct:#?}\n{found:#?}\n{}", show()),
        }
        assert_eq!(values(&files_with_labels), values(files), "{}", show());
    }
}

/// Checks the annotation above each block.
fn check_origins(flat: &Flat, bytes: &[u8]) {
    let text = std::str::from_utf8(bytes).expect("output is ASCII");
    let mut origin = "";
    for line in text.lines() {
        if let Some(found) = line.strip_prefix("#@ origin ") {
            origin = found;
        }
        let words: Vec<_> = line.split(' ').collect();
        if words[0] == "mod"
            && let Some(expected) = flat.origins.get(words[1])
        {
            assert_eq!(origin, expected);
        }
    }
}

#[test]
fn mutated_projects_do_not_panic() {
    let mut random = Random(0x6d75_7465);
    let (mut loaded, mut compiled) = (0, 0);
    for _ in 0..80 {
        let case = Case::new(&mut random);
        let names = case.flat.params.keys();
        let values = names.map(|name| format!("value \"{name}\" 1\n"));
        let files = case.files(&values.collect::<String>());
        let files = match random.next(2) {
            0 => files,
            _ => with_labels(&files, Tags::PerReader).0,
        };
        let paths = files.keys().filter(|path| !path.starts_with("catalog/"));
        let paths: Vec<_> = paths.cloned().collect();
        let words: Vec<String> = paths
            .iter()
            .flat_map(|path| {
                let text = String::from_utf8_lossy(&files[path]).into_owned();
                text.split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        for _ in 0..20 {
            let mut files = files.clone();
            for _ in 0..=random.next(3) {
                let path = &paths[random.next(paths.len())];
                let bytes = files.get_mut(path).expect("file exists");
                if random.next(8) == 0 {
                    common::mutate(bytes, &[b"/", b" ", b"{", b"\"", b"\n"], &mut random);
                    continue;
                }
                let text = String::from_utf8_lossy(bytes).into_owned();
                if text.is_empty() {
                    continue;
                }
                let mut parts: Vec<_> = text.split_inclusive([' ', '\n']).collect();
                let at = random.next(parts.len());
                let word = &words[random.next(words.len())];
                let part = parts[at];
                let end = part.trim_end().len();
                // A word takes the place of one of the same kind, so that many
                // files stay readable.
                let kind = |word: &str| word.split_once('=').map(|(name, _)| name.to_owned());
                let new = format!("{word}{}", &part[end..]);
                if kind(part) == kind(word) || random.next(4) == 0 {
                    parts[at] = &new;
                }
                *bytes = parts.concat().into_bytes();
            }
            let Ok(project) = load(&files, NAME) else {
                continue;
            };
            loaded += 1;
            compiled += usize::from(compile(&project).is_ok());
            computed(&project);
            execution_order(&project);
            param_quantities(&project);
        }
    }
    assert!(loaded > 250 && compiled > 100, "{loaded} {compiled}");
    assert!(loaded > compiled + 80, "{loaded} {compiled}");
}
