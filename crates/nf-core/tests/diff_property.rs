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

//! Semantic difference of the example files after random edits.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::projects::{model_text, sources};
use common::{Random, files, mutate, read_model};
use nf_core::diff::{self, GraphVersion};
use nf_core::model::{
    Argument, ArgumentValue, At, Block, BlockKind, Graph, Hardware, Input, Items, Library,
    Manifest, MovedOutput, Name, Named, ParamKind, Point, Project, Real, ScheduleRole, Side,
    Source, SourceFile, Variables, WireReference,
};
use nf_core::netlist::Netlist;

/// Edited versions per file.
const RUNS: usize = 200;

fn graphs() -> Vec<Graph> {
    let paths = files("examples", "nfgraph");
    assert!(paths.len() >= 6);
    let read = |path| std::fs::read_to_string(path).expect("fixture is readable");
    paths
        .iter()
        .map(|path| read_model(&read(path), Graph::parse))
        .collect()
}

fn name(text: &str) -> Name {
    Name::new(text).expect("text is a name")
}

/// Edits one item of a list.
fn edit<T: Named + Clone>(items: &mut Items<T>, name: &str, edit: impl Fn(&mut T)) {
    let mut list = items.as_slice().to_vec();
    let item = list.iter_mut().find(|item| item.name() == name);
    edit(item.expect("item exists"));
    *items = Items::new(list).expect("names are unique");
}

/// Puts an output of a block on a side.
fn place_output(block: &mut Block, output: &str, side: Side) {
    retain(&mut block.moved_outputs, |moved| moved.name() != output);
    let mut outputs = block.moved_outputs.as_slice().to_vec();
    outputs.extend(MovedOutput::new(name(output).into(), side));
    block.moved_outputs = Items::new(outputs).expect("names are unique");
}

fn retain<T: Named + Clone>(items: &mut Items<T>, keep: impl Fn(&T) -> bool) {
    let list = items.iter().filter(|item| keep(item)).cloned().collect();
    *items = Items::new(list).expect("names are unique");
}

fn shuffle<T: Named + Clone>(items: &mut Items<T>, random: &mut Random) {
    let mut list = items.as_slice().to_vec();
    for end in (1..list.len()).rev() {
        list.swap(end, random.next(end + 1));
    }
    *items = Items::new(list).expect("names are unique");
}

/// Changes the order of every list whose order has no meaning.
fn shuffle_all(graph: &mut Graph, random: &mut Random) {
    shuffle(&mut graph.schedules, random);
    shuffle(&mut graph.params, random);
    shuffle(&mut graph.inports, random);
    shuffle(&mut graph.outports, random);
    let mut blocks = graph.blocks.as_slice().to_vec();
    for block in &mut blocks {
        shuffle(&mut block.arguments, random);
        shuffle(&mut block.inputs, random);
        shuffle(&mut block.moved_outputs, random);
    }
    graph.blocks = Items::new(blocks).expect("names are unique");
    shuffle(&mut graph.blocks, random);
}

/// Edit that no other edit of a run affects.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Schedule(String),
    Default(String),
    Param(String),
    Argument(String, String),
    Input(String, String),
    Outport(String),
    Block(String),
    Module(String),
    New(usize),
    Position(String),
    InputSide(String, String),
    OutputSide(String),
}

/// Returns every edit of the values of a graph.
fn targets(graph: &Graph) -> Vec<Target> {
    let mut targets: Vec<_> = (0..3).map(Target::New).collect();
    let own = |name: &str| name.to_owned();
    targets.extend(
        graph
            .schedules
            .iter()
            .map(|s| Target::Schedule(own(s.name()))),
    );
    for param in &graph.params {
        targets.push(Target::Default(own(param.name())));
        targets.push(Target::Param(own(param.name())));
    }
    targets.extend(
        graph
            .outports
            .iter()
            .map(|o| Target::Outport(own(o.name()))),
    );
    for block in &graph.blocks {
        let block_name = || own(block.name());
        targets.push(Target::Block(block_name()));
        targets.push(Target::Module(block_name()));
        targets.push(Target::Position(block_name()));
        targets.push(Target::OutputSide(block_name()));
        let wires = block.inputs.iter();
        let wires = wires.filter(|input| matches!(input.source, Source::Wire { .. }));
        targets.extend(wires.map(|i| Target::InputSide(block_name(), own(i.name()))));
        let arguments = block.arguments.iter();
        targets.extend(arguments.map(|a| Target::Argument(block_name(), own(a.name()))));
        let inputs = block.inputs.iter();
        targets.extend(inputs.map(|i| Target::Input(block_name(), own(i.name()))));
    }
    targets
}

impl Target {
    /// Returns the item whose removal takes the edit along.
    fn parent(&self) -> Option<Self> {
        match self {
            Self::Default(param) => Some(Self::Param(param.clone())),
            Self::Argument(block, _)
            | Self::Input(block, _)
            | Self::Module(block)
            | Self::OutputSide(block)
            | Self::Position(block) => Some(Self::Block(block.clone())),
            Self::InputSide(block, input) => Some(Self::Input(block.clone(), input.clone())),
            _ => None,
        }
    }

    /// Returns whether another edit of `targets` takes the edit along.
    fn is_covered(&self, targets: &BTreeSet<Self>) -> bool {
        self.parent()
            .is_some_and(|parent| targets.contains(&parent) || parent.is_covered(targets))
    }

    /// Edits the graph. Returns the start of the line that reports the edit.
    fn apply(&self, graph: &mut Graph) -> String {
        match self {
            Self::Schedule(name) => {
                let old = graph.schedules.get(name).expect("schedule exists").role;
                edit(&mut graph.schedules, name, |schedule| {
                    schedule.role = match old {
                        ScheduleRole::Definition { priority } => ScheduleRole::Definition {
                            priority: (priority.value ^ 1).into(),
                        },
                        ScheduleRole::Port => ScheduleRole::Definition { priority: 3.into() },
                    };
                });
                match old {
                    ScheduleRole::Definition { priority } => {
                        let old = priority.value;
                        format!("schedule {name} priority: {old} -> {}", old ^ 1)
                    }
                    ScheduleRole::Port => format!("schedule {name} priority: added 3"),
                }
            }
            Self::Default(name) => {
                edit(&mut graph.params, name, |param| match &mut param.kind {
                    ParamKind::Float(number) => {
                        number.default = Real::new(0.375).expect("value is finite").into();
                    }
                    ParamKind::Int(number) => number.default = 77.into(),
                    ParamKind::Bool { default } => default.value = !default.value,
                });
                format!("param {name} default: ")
            }
            Self::Param(name) => {
                retain(&mut graph.params, |param| param.name() != name);
                format!("param {name}: removed ")
            }
            Self::Argument(block, name) => {
                edit(&mut graph.blocks, block, |block| {
                    edit(&mut block.arguments, name, |argument: &mut Argument| {
                        argument.value = ArgumentValue::Text("edited".to_owned()).into();
                    });
                });
                format!("block {block} arg {name}: ")
            }
            Self::Input(block, name) => {
                edit(&mut graph.blocks, block, |block| {
                    edit(&mut block.inputs, name, |input: &mut Input| {
                        input.source = Source::Param(At::from(self::name("edited")));
                    });
                });
                format!("{block}.{name}: ")
            }
            Self::Outport(name) => {
                edit(&mut graph.outports, name, |port| {
                    port.from = Some(WireReference::Inport(self::name("edited")).into());
                });
                format!("outport {name}: ")
            }
            Self::Block(name) => {
                retain(&mut graph.blocks, |block| block.name() != name);
                format!("block {name}: removed ")
            }
            Self::Module(name) => {
                edit(&mut graph.blocks, name, |block| {
                    block.kind = BlockKind::Module(self::name("edited").into());
                });
                format!("block {name}")
            }
            Self::New(index) => {
                let mut blocks = graph.blocks.as_slice().to_vec();
                let mut block: Block = blocks.first().expect("graph has blocks").clone();
                block.name = self::name(&format!("new_{index}")).into();
                block.kind = BlockKind::Module(self::name("fresh").into());
                blocks.push(block);
                graph.blocks = Items::new(blocks).expect("names are unique");
                format!("block new_{index}: added fresh")
            }
            Self::Position(name) => {
                edit(&mut graph.blocks, name, |block| {
                    block.position = Point { x: -1, y: -2 };
                });
                format!("layout block {name} at: ")
            }
            Self::InputSide(block, name) => {
                edit(&mut graph.blocks, block, |block| {
                    edit(&mut block.inputs, name, |input: &mut Input| {
                        if let Source::Wire { side, .. } = &mut input.source {
                            *side = Side::Top;
                        }
                    });
                });
                format!("layout {block}.{name} side: ")
            }
            Self::OutputSide(name) => {
                edit(&mut graph.blocks, name, |block| {
                    place_output(block, "out", Side::Top);
                });
                format!("layout block {name} output out side: right -> top")
            }
        }
    }
}

fn lines(old: &Graph, new: &Graph) -> Vec<String> {
    let [old, new] = [old, new].map(|graph| GraphVersion::from(graph.clone()));
    let diff = diff::graph(Some(&old), Some(&new));
    let layout = diff.layout.iter().map(|change| format!("layout {change}"));
    let changes = diff.changes.iter().map(ToString::to_string);
    changes.chain(layout).collect()
}

#[test]
fn every_edit_gives_its_line_and_no_other() {
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let mut seen = BTreeSet::new();
    for graph in graphs() {
        for _ in 0..RUNS {
            // A block without bindings, so that another module is one change.
            let mut targets = targets(&graph);
            targets.retain(|target| match target {
                Target::Module(name) => match &graph.blocks.get(name).expect("block").kind {
                    BlockKind::Module(_) => true,
                    BlockKind::Graph { bindings, .. } => bindings.is_empty(),
                },
                _ => true,
            });
            let mut chosen = BTreeSet::new();
            for _ in 0..=random.next(8) {
                chosen.insert(targets[random.next(targets.len())].clone());
            }
            let removed = chosen.clone();
            chosen.retain(|target| !target.is_covered(&removed));

            let mut edited = graph.clone();
            // Additions copy a block, so they come before the edits of it.
            let is_new = |target: &&Target| matches!(target, Target::New(_));
            let order = chosen.iter().filter(is_new);
            let order = order.chain(chosen.iter().filter(|target| !is_new(target)));
            let expected: Vec<String> = order.map(|target| target.apply(&mut edited)).collect();
            shuffle_all(&mut edited, &mut random);

            let found = lines(&graph, &edited);
            assert_eq!(found.len(), expected.len(), "{expected:?}\n{found:#?}");
            for start in &expected {
                let is_reported = found.iter().any(|line| line.starts_with(start));
                assert!(is_reported, "{start}\n{found:#?}");
            }
            // The same items differ in the other direction.
            assert_eq!(lines(&edited, &graph).len(), expected.len());
            seen.extend(
                chosen
                    .iter()
                    .map(std::mem::discriminant)
                    .map(|d| format!("{d:?}")),
            );
        }
    }
    assert_eq!(seen.len(), 12, "kinds of edits");
}

#[test]
fn renames_of_any_blocks_are_found() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for graph in graphs() {
        for _ in 0..RUNS {
            let mut names: BTreeMap<&str, String> = BTreeMap::new();
            for block in &graph.blocks {
                if random.next(2) == 0 {
                    // The number changes the order of the names.
                    let new = format!("r{}_{}", random.next(9), block.name());
                    names.insert(block.name(), new);
                }
            }
            let renamed = |wire: &mut At<WireReference>| {
                if let WireReference::Output { block, .. } = &mut wire.value
                    && let Some(new) = names.get(block.as_str())
                {
                    *block = name(new);
                }
            };
            let mut edited = graph.clone();
            let mut blocks = edited.blocks.as_slice().to_vec();
            for block in &mut blocks {
                if let Some(new) = names.get(block.name()) {
                    block.name = name(new).into();
                }
                let mut inputs = block.inputs.as_slice().to_vec();
                for input in &mut inputs {
                    if let Source::Wire { from, side, .. } = &mut input.source {
                        renamed(from);
                        *side = Side::ALL[random.next(4)];
                    }
                }
                place_output(block, "out", Side::ALL[random.next(4)]);
                block.inputs = Items::new(inputs).expect("names are unique");
            }
            edited.blocks = Items::new(blocks).expect("names are unique");
            let mut outports = edited.outports.as_slice().to_vec();
            let wires = outports.iter_mut().filter_map(|port| port.from.as_mut());
            wires.for_each(renamed);
            edited.outports = Items::new(outports).expect("names are unique");
            shuffle_all(&mut edited, &mut random);

            let line = |(old, new): (&&str, &String)| format!("block {old}: renamed to {new}");
            let expected: BTreeSet<String> = names.iter().map(line).collect();
            let found = lines(&graph, &edited).into_iter();
            let (layout, found): (BTreeSet<String>, BTreeSet<String>) =
                found.partition(|line| line.starts_with("layout "));
            assert_eq!(found, expected);
            assert!(layout.iter().all(|line| line.contains(" side: ")));
        }
    }
}

/// Compares two files of one format, layout included.
fn all_lines(old: &SourceFile, new: &SourceFile) -> Vec<String> {
    fn text(changes: &[impl ToString]) -> Vec<String> {
        changes.iter().map(ToString::to_string).collect()
    }
    macro_rules! compare {
        ($format:ty, $compare:expr) => {{
            let read = |file| <$format>::parse(file).expect("file is valid");
            let (old, new) = (read(old), read(new));
            text(&$compare(Some(&old), Some(&new)))
        }};
    }
    match old.name.rsplit('.').next() {
        Some("nfgraph") => {
            let read = |file| Graph::parse(file).expect("file is valid");
            lines(&read(old), &read(new))
        }
        Some("nfvars") => {
            let read = |file| Variables::parse(file).expect("file is valid");
            text(&diff::variables(&[&read(old)], &[&read(new)]))
        }
        Some("nfhw") => compare!(Hardware, diff::hardware),
        Some("nflib") => compare!(Library, diff::library),
        Some("nfproj") => compare!(Project, diff::project),
        Some("nfman") => compare!(Manifest, diff::manifest),
        suffix => panic!("{suffix:?} is not compared"),
    }
}

/// Returns the words of the canonical text of a model, sorted: equal for two
/// models that differ in the order of items or in the spelling of numbers.
fn words(file: &SourceFile) -> Vec<String> {
    let text = model_text(file).expect("file is valid");
    let words = text.split([' ', '\n', '=']);
    let word = |word: &str| match word.parse::<f32>() {
        Ok(number) if word.starts_with(|c: char| c == '-' || c.is_ascii_digit()) => {
            number.to_string()
        }
        _ => word.to_owned(),
    };
    let mut words: Vec<_> = words.map(word).collect();
    words.sort();
    words
}

#[test]
fn a_file_without_a_reported_change_has_the_same_values() {
    let mut random = Random(0x1234_5678_9abc_def1);
    const PIECES: [&[u8]; 13] = [
        b"\n",
        b" ",
        b"1",
        b"7",
        b"x",
        b"_",
        b"// c\n",
        b"doc \"x\"\n",
        b"at 1 2\n",
        b"value a 1\n",
        b" side=top",
        b" side=left",
        b"output o side=right\n",
    ];
    let (mut changed, mut equal) = (0, 0);
    for source in sources() {
        // Formats without a comparison.
        if source.name.ends_with(".nfcat") || source.name.ends_with(".nfscen") {
            continue;
        }
        assert_eq!(all_lines(&source, &source), [""; 0]);
        for _ in 0..200 {
            let mut edited = source.clone();
            mutate(&mut edited.bytes, &PIECES, &mut random);
            if model_text(&edited).is_err() {
                continue;
            }
            let found = all_lines(&source, &edited);
            assert_eq!(all_lines(&edited, &source).len(), found.len());
            if found.is_empty() {
                equal += 1;
                let text = String::from_utf8_lossy(&edited.bytes);
                assert_eq!(words(&source), words(&edited), "{text}");
            } else {
                changed += 1;
                assert_ne!(model_text(&source), model_text(&edited));
            }
        }
    }
    assert!(
        changed > 500 && equal > 500,
        "{changed} changed, {equal} equal"
    );
}

/// Returns the length of the longest common subsequence.
fn common_length(old: &[usize], new: &[usize]) -> usize {
    let mut table = vec![vec![0; new.len() + 1]; old.len() + 1];
    for (i, a) in old.iter().enumerate() {
        for (j, b) in new.iter().enumerate() {
            table[i + 1][j + 1] = if a == b {
                table[i][j] + 1
            } else {
                table[i][j + 1].max(table[i + 1][j])
            };
        }
    }
    table[old.len()][new.len()]
}

#[test]
fn netlists_keep_as_many_lines_as_possible() {
    let mut random = Random(0x0dd0_beef_1234_5678);
    for _ in 0..2000 {
        let mut list = || -> Vec<usize> {
            let length = random.next(12);
            (0..length).map(|_| random.next(4)).collect()
        };
        let (old, new) = (list(), list());
        let netlist = |list: &[usize]| {
            let lines: String = list.iter().map(|line| format!("mod n{line} m\n")).collect();
            Netlist::parse(lines)
        };
        let (old_file, new_file) = (netlist(&old), netlist(&new));
        let changes = diff::netlist(Some(&old_file), Some(&new_file));
        let count = |edit: &str, line: usize| {
            let line = format!("line: {edit} mod n{line} m");
            changes.iter().filter(|c| c.to_string() == line).count()
        };
        let kept = common_length(&old, &new);
        assert_eq!(changes.len(), old.len() + new.len() - 2 * kept);
        for line in 0..4 {
            let number = |list: &[usize]| list.iter().filter(|other| **other == line).count();
            assert_eq!(
                number(&old) + count("added", line),
                number(&new) + count("removed", line)
            );
        }
    }
}
