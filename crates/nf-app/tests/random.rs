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

//! Random commands on projects.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use nf_app::Origin;
use nf_app::command::{Command, from_json, to_json};
use nf_core::format::{FileKind, Format};
use nf_core::model::{BlockKind, Graph, Source, SourceFile, canonical};
use support::common::Random;
use support::shape::shape;
use support::{Files, Memory, open, texts};

/// Source of random commands as JSON.
struct Generator<'a> {
    random: &'a mut Random,
    workspace: &'a Memory,
}

/// Number of the kinds of commands.
const KINDS: usize = 64;
/// Kinds of commands that keep the function.
const NEUTRAL: [usize; 14] = [3, 5, 6, 8, 9, 25, 28, 29, 40, 41, 56, 60, 62, 63];

const NAMES: [&str; 6] = ["a", "b", "k", "in", "x_1", "fast"];

impl Generator<'_> {
    fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        let index = self.random.next(items.len().max(1));
        items.get(index).cloned()
    }

    fn is(&mut self, percent: usize) -> bool {
        self.random.next(100) < percent
    }

    fn quoted(text: &str) -> String {
        format!("{text:?}")
    }

    /// Returns one of `names`, or sometimes any name.
    fn name(&mut self, names: &[String]) -> String {
        let any = || NAMES.map(str::to_owned).to_vec();
        let names = if names.is_empty() || self.is(5) {
            any()
        } else {
            names.to_vec()
        };
        Self::quoted(&self.pick(&names).unwrap_or_default())
    }

    fn new_name(&mut self) -> String {
        let name = self.pick(&NAMES).unwrap_or_default();
        if self.is(30) {
            return Self::quoted(name);
        }
        format!("\"{name}_{}\"", self.random.next(1000))
    }

    fn point(&mut self) -> String {
        format!("[{}, {}]", self.random.next(900), self.random.next(900))
    }

    fn number(&mut self) -> String {
        let numbers = ["0", "1", "2.5", "-3", "1e3", "7", "true"];
        self.pick(&numbers).unwrap_or_default().to_owned()
    }

    /// Returns the fields that name a note, sometimes with another text.
    fn note(&mut self, graph: &Graph, index: usize) -> String {
        let text = graph.notes.get(index).map_or("", |note| &note.text);
        let text = if self.is(10) { "Other" } else { text };
        format!("\"note\": {index}, \"expect\": {}", Self::quoted(text))
    }

    fn side(&mut self) -> String {
        let sides = ["left", "right", "top", "bottom"];
        Self::quoted(self.pick(&sides).unwrap_or_default())
    }

    /// Returns the fields of a command of the `kind`, a number below [`KINDS`];
    /// `None` for one that makes no sense for the project.
    fn command(&mut self, kind: usize) -> Option<String> {
        let project = self.workspace.loaded()?;
        let content = project.project().content();
        let mut graphs: Vec<(String, &Graph)> =
            vec![(project.top().path().to_owned(), project.top().content())];
        for (name, file) in project.graphs() {
            // Both ways to name a graph.
            let target = if self.is(50) {
                name.to_string()
            } else {
                file.path().to_owned()
            };
            graphs.push((target, file.content()));
        }
        let (target, graph) = self.pick(&graphs)?;
        let into = format!("\"in\": {target:?}");
        fn names<'n, T: nf_core::model::Named + 'n>(
            items: impl IntoIterator<Item = &'n T>,
        ) -> Vec<String> {
            items
                .into_iter()
                .map(|item| item.name().to_owned())
                .collect()
        }
        let blocks = names(&graph.blocks);
        let params = names(&graph.params);
        let block = graph.blocks.get(&self.pick(&blocks).unwrap_or_default());
        let name = self.name(&blocks);
        let block_name = block.map_or(name.clone(), |b| Self::quoted(&b.name.value));
        let (mut inputs, mut outputs, mut arguments, mut inner) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        match block.map(|block| &block.kind) {
            Some(BlockKind::Module(module)) => {
                let module = project.catalog().modules.get(&module.value)?;
                for argument in &module.arguments {
                    let is_link =
                        matches!(argument.kind, nf_core::catalog::ArgumentKind::Link { .. });
                    let list = if is_link { &mut inputs } else { &mut arguments };
                    list.push(argument.name.clone());
                }
                outputs.extend(module.outputs.iter().map(|output| output.name.clone()));
            }
            Some(BlockKind::Graph { reference, .. }) => {
                let own = project.graph(reference.value.to_string().as_str());
                if let Some(graph) = own.map(|file| file.content()) {
                    inputs = names(&graph.inports);
                    outputs = names(&graph.outports);
                    arguments = names(&graph.schedules);
                    inner = names(&graph.params);
                }
            }
            None => {}
        }
        let mut wires: Vec<String> = graph
            .inports
            .iter()
            .map(|p| p.name.value.to_string())
            .collect();
        for block in &graph.blocks {
            if let BlockKind::Module(module) = &block.kind {
                let module = project.catalog().modules.get(&module.value)?;
                let outputs = module.outputs.iter();
                wires.extend(outputs.map(|o| format!("{}.{}", block.name.value, o.name)));
            }
        }
        let labels = names(&graph.labels);
        let label = self.pick(&labels).unwrap_or_default();
        let label = graph.labels.get(&label);
        let tags = label.map(|label| names(&label.tags)).unwrap_or_default();
        let (tag, label) = (
            self.name(&tags),
            label.map_or_else(|| self.name(&[]), |label| Self::quoted(&label.name.value)),
        );
        for label in &graph.labels {
            let tags = label.tags.iter();
            wires.extend(tags.map(|tag| format!("{}.{}", label.name.value, tag.name.value)));
        }
        let mut readers: Vec<(String, String)> = Vec::new();
        for block in &graph.blocks {
            for input in &block.inputs {
                if let Source::Wire { from, .. } = &input.source {
                    let reader = format!("{}.{}", block.name.value, input.name.value);
                    readers.push((reader, from.value.to_string()));
                }
            }
        }
        for port in &graph.outports {
            let from = port.from.as_ref().map(|from| from.value.to_string());
            readers.extend(from.map(|from| (port.name.value.to_string(), from)));
        }
        let schedules = names(&graph.schedules);
        let (inports, outports) = (names(&graph.inports), names(&graph.outports));
        let (at, to) = (self.point(), self.new_name());
        let input = self.name(&inputs);
        let output = self.name(&outputs);
        let param = self.name(&params);
        let wire = self.name(&wires);
        let schedule = self.name(&schedules);
        let index = self.random.next(4);
        Some(match kind {
            0 => {
                let modules: Vec<_> = project.catalog().modules.iter().collect();
                let module = &self.pick(&modules)?.name;
                format!(
                    "\"op\": \"add_block\", {into}, \"name\": {to}, \"module\": {module:?}, \"at\": {at}"
                )
            }
            1 => {
                let graph = self.pick(
                    &content
                        .graphs
                        .iter()
                        .map(|g| g.name.value.to_string())
                        .collect::<Vec<_>>(),
                )?;
                format!(
                    "\"op\": \"add_block\", {into}, \"name\": {to}, \"graph\": {graph:?}, \"at\": {at}, \"orient\": \"down\""
                )
            }
            2 => format!("\"op\": \"remove_block\", {into}, \"name\": {name}"),
            3 | 4 => format!("\"op\": \"move_block\", {into}, \"name\": {name}, \"at\": {at}"),
            5 => {
                let is_fixed =
                    block.is_some_and(|block| project.catalog().symbol_of(block).is_some());
                let is_default = self.is(30) || is_fixed;
                let size = if is_default { "null" } else { "[150, 60]" };
                format!("\"op\": \"resize_block\", {into}, \"name\": {name}, \"size\": {size}")
            }
            6 => {
                let orient = self.pick(&["left", "right", "up", "down"])?;
                format!(
                    "\"op\": \"orient_block\", {into}, \"name\": {name}, \"orient\": {orient:?}"
                )
            }
            7 => {
                let doc = if self.is(30) {
                    "null"
                } else {
                    "\"Text with \\\"quotes\\\"\""
                };
                format!("\"op\": \"set_block_doc\", {into}, \"name\": {name}, \"doc\": {doc}")
            }
            8..=10 => format!("\"op\": \"rename_block\", {into}, \"name\": {name}, \"to\": {to}"),
            11 | 12 => format!(
                "\"op\": \"connect\", {into}, \"block\": {block_name}, \"input\": {input}, \"from\": {wire}"
            ),
            13 => format!(
                "\"op\": \"bind_input\", {into}, \"block\": {block_name}, \"input\": {input}, \"param\": {param}"
            ),
            14 => format!(
                "\"op\": \"disconnect\", {into}, \"block\": {block_name}, \"input\": {input}"
            ),
            15 => format!(
                "\"op\": \"set_via\", {into}, \"block\": {block_name}, \"input\": {input}, \"via\": [{at}, [1, 2]]"
            ),
            16 => {
                let side = self.side();
                format!(
                    "\"op\": \"set_input_side\", {into}, \"block\": {block_name}, \"input\": {input}, \"side\": {side}"
                )
            }
            17 => {
                let side = self.side();
                format!(
                    "\"op\": \"set_output_side\", {into}, \"block\": {block_name}, \"output\": {output}, \"side\": {side}"
                )
            }
            18 => {
                let (arg, value) = (self.name(&arguments), self.number());
                format!(
                    "\"op\": \"set_arg\", {into}, \"block\": {block_name}, \"arg\": {arg}, \"value\": {value}"
                )
            }
            19 => {
                let arg = self.name(&arguments);
                format!("\"op\": \"clear_arg\", {into}, \"block\": {block_name}, \"arg\": {arg}")
            }
            20 => {
                let inner = self.name(&inner);
                format!(
                    "\"op\": \"bind_param\", {into}, \"block\": {block_name}, \"param\": {inner}, \"from\": {param}"
                )
            }
            21 => {
                let inner = self.name(&inner);
                format!(
                    "\"op\": \"unbind_param\", {into}, \"block\": {block_name}, \"param\": {inner}"
                )
            }
            22 => format!(
                "\"op\": \"add_param\", {into}, \"name\": {to}, \"type\": \"float\", \"quantity\": \"1\", \"default\": 0.5, \"min\": 0, \"max\": 1"
            ),
            23 => {
                let default = self.number();
                format!(
                    "\"op\": \"change_param\", {into}, \"name\": {param}, \"default\": {default}, \"min\": null, \"max\": null, \"index\": {index}"
                )
            }
            24 => format!("\"op\": \"remove_param\", {into}, \"name\": {param}"),
            25 | 26 => format!("\"op\": \"rename_param\", {into}, \"name\": {param}, \"to\": {to}"),
            27 => {
                format!("\"op\": \"rename_schedule\", {into}, \"name\": {schedule}, \"to\": {to}")
            }
            28 => {
                let port = self.name(&inports);
                format!("\"op\": \"rename_inport\", {into}, \"name\": {port}, \"to\": {to}")
            }
            29 => {
                let port = self.name(&outports);
                format!("\"op\": \"rename_outport\", {into}, \"name\": {port}, \"to\": {to}")
            }
            30 => format!(
                "\"op\": \"add_inport\", {into}, \"name\": {to}, \"at\": {at}, \"doc\": \"New\""
            ),
            31 => format!(
                "\"op\": \"add_outport\", {into}, \"name\": {to}, \"from\": {wire}, \"at\": {at}"
            ),
            32 => {
                let port = self.name(&outports);
                let wire = if self.is(20) { "null" } else { &wire };
                format!(
                    "\"op\": \"change_outport\", {into}, \"name\": {port}, \"from\": {wire}, \"index\": {index}"
                )
            }
            33 => {
                let port = self.name(&inports);
                format!("\"op\": \"remove_inport\", {into}, \"name\": {port}")
            }
            34 => {
                let port = self.name(&outports);
                format!("\"op\": \"remove_outport\", {into}, \"name\": {port}")
            }
            35 => format!(
                "\"op\": \"add_note\", {into}, \"text\": \"Note\\nof two lines\", \"at\": {at}"
            ),
            36 => {
                let note = self.note(graph, index);
                format!("\"op\": \"remove_note\", {into}, {note}")
            }
            37 => {
                let values: Vec<_> = project
                    .variables()
                    .iter()
                    .flat_map(|file| names(&file.content().values))
                    .chain(params)
                    .collect();
                let (value, number) = (self.name(&values), self.number());
                if self.is(30) {
                    format!("\"op\": \"remove_value\", \"name\": {value}")
                } else {
                    format!("\"op\": \"set_value\", \"name\": {value}, \"value\": {number}")
                }
            }
            38 => {
                let tags = project
                    .hardware()
                    .map(|file| names(&file.content().peripherals));
                let tag = self.name(&tags.unwrap_or_default());
                format!("\"op\": \"rename_peripheral\", \"name\": {tag}, \"to\": {to}")
            }
            39 => format!("\"op\": \"set_graph_doc\", {into}, \"doc\": \"Text\""),
            42 => {
                let priority = self.random.next(8);
                format!(
                    "\"op\": \"add_schedule\", {into}, \"name\": {to}, \"priority\": {priority}"
                )
            }
            43 => format!("\"op\": \"add_schedule\", {into}, \"name\": {to}, \"doc\": \"New\""),
            44 => format!("\"op\": \"remove_schedule\", {into}, \"name\": {schedule}"),
            45 => format!(
                "\"op\": \"change_schedule\", {into}, \"name\": {schedule}, \"doc\": \"Changed\", \"index\": {index}"
            ),
            46 => {
                let port = self.name(&inports);
                format!(
                    "\"op\": \"change_inport\", {into}, \"name\": {port}, \"at\": {at}, \"quantity\": null"
                )
            }
            47 => {
                let note = self.note(graph, index);
                format!(
                    "\"op\": \"change_note\", {into}, {note}, \"text\": \"Changed\", \"at\": {at}"
                )
            }
            48 => format!(
                "\"op\": \"add_peripheral\", \"name\": {to}, \"instance\": \"uart3\", \"slot\": {{\"pin_tx\": \"pin_d08\"}}"
            ),
            49 => {
                let tags = project
                    .hardware()
                    .map(|file| names(&file.content().peripherals));
                let tag = self.name(&tags.unwrap_or_default());
                if self.is(50) {
                    format!("\"op\": \"remove_peripheral\", \"name\": {tag}")
                } else {
                    format!(
                        "\"op\": \"change_peripheral\", \"name\": {tag}, \"slot\": {{\"pin_tx\": \"pin_d08\"}}"
                    )
                }
            }
            50 => {
                let graph = format!("g{}", self.random.next(10_000));
                format!("\"op\": \"add_graph\", \"name\": {graph:?}")
            }
            51 | 52 => {
                let (names, is_shown) = ([&arguments[..], &inputs, &inner].concat(), !self.is(30));
                let shown = self.name(&names);
                format!(
                    "\"op\": \"set_shown\", {into}, \"block\": {block_name}, \"name\": {shown}, \"shown\": {is_shown}"
                )
            }
            53 | 54 => {
                let source = if self.is(80) {
                    format!(", \"from\": {wire}, \"via\": [{at}]")
                } else {
                    String::new()
                };
                format!(
                    "\"op\": \"add_label\", {into}, \"name\": {to}{source}, \"at\": {at}, \"tag\": {{\"a\": {{\"at\": {at}}}}}"
                )
            }
            55 => {
                let change = match index {
                    0 => format!("\"from\": {wire}"),
                    1 => "\"from\": null".to_owned(),
                    2 => "\"doc\": \"New\"".to_owned(),
                    _ => format!("\"at\": {at}, \"via\": [{at}]"),
                };
                format!("\"op\": \"change_label\", {into}, \"name\": {label}, {change}")
            }
            56 => format!("\"op\": \"rename_label\", {into}, \"name\": {label}, \"to\": {to}"),
            57 => format!("\"op\": \"remove_label\", {into}, \"name\": {label}"),
            58 | 59 => {
                let (reader, _) = self.pick(&readers)?;
                format!(
                    "\"op\": \"add_tag\", {into}, \"label\": {label}, \"reader\": [{}]",
                    Self::quoted(&reader)
                )
            }
            60 => format!(
                "\"op\": \"change_tag\", {into}, \"label\": {label}, \"name\": {tag}, \"at\": {at}, \"orient\": \"left\""
            ),
            61 => format!("\"op\": \"remove_tag\", {into}, \"label\": {label}, \"name\": {tag}"),
            62 => {
                let (reader, from) = self.pick(&readers)?;
                let reader = if self.is(50) {
                    format!(", \"reader\": [{}]", Self::quoted(&reader))
                } else {
                    String::new()
                };
                let from = Self::quoted(&from);
                format!(
                    "\"op\": \"wires_to_label\", {into}, \"from\": {from}, \"name\": {to}{reader}"
                )
            }
            63 => format!("\"op\": \"label_to_wires\", {into}, \"name\": {label}"),
            _ => {
                let mut chosen: BTreeSet<String> = BTreeSet::new();
                for _ in 0..=self.random.next(4) {
                    chosen.extend(self.pick(&blocks));
                }
                let chosen: Vec<String> = chosen.iter().map(|b| Self::quoted(b)).collect();
                let graph = format!("g{}", self.random.next(10_000));
                format!(
                    "\"op\": \"create_subsystem\", {into}, \"blocks\": [{}], \"name\": {to}, \"graph\": {graph:?}",
                    chosen.join(", ")
                )
            }
        })
    }
}

fn is_canonical(path: &str, text: &str) -> bool {
    let format = match FileKind::of_path(path) {
        Some(FileKind::Kdl(format)) => format,
        _ => return false,
    };
    let own = [
        Format::Project,
        Format::Graph,
        Format::Hardware,
        Format::Variables,
    ];
    let file = SourceFile {
        name: path.to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    own.contains(&format) && canonical(&file, format).is_ok_and(|canonical| canonical == text)
}

/// Returns the comments of the files, sorted.
fn comments(texts: &BTreeMap<String, String>) -> Vec<&str> {
    let own = texts.iter().filter(|(path, _)| !path.contains("catalog/"));
    let lines = own.flat_map(|(_, text)| text.lines());
    let mut comments: Vec<_> = lines
        .filter_map(|l| l.split_once("// ").map(|(_, c)| c))
        .collect();
    comments.sort_unstable();
    comments
}

/// Commands after which every comment is still there, and the netlist is the
/// same apart from names.
fn keeps_function(command: &Command) -> bool {
    matches!(
        command,
        Command::RenameBlock { .. }
            | Command::RenameParam { .. }
            | Command::RenameInport { .. }
            | Command::RenameOutport { .. }
            | Command::RenameLabel { .. }
            | Command::ChangeTag { .. }
            | Command::WiresToLabel { .. }
            | Command::LabelToWires { .. }
            | Command::MoveBlock { .. }
            | Command::ResizeBlock { .. }
            | Command::OrientBlock { .. }
            | Command::SetInputSide { .. }
            | Command::SetOutputSide { .. }
            | Command::SetShown { .. }
            | Command::SetBlockDoc { .. }
            | Command::SetGraphDoc { .. }
            | Command::AddNote { .. }
            | Command::AddGraph { .. }
            | Command::CreateSubsystem { .. }
    )
}

/// First state of the generator, which a failed run prints.
struct Seed(u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("seed {:#x}", self.0);
        }
    }
}

fn projects() -> impl Iterator<Item = (&'static str, Files)> {
    support::all().into_iter().chain(support::labelled())
}

#[test]
fn undo_and_redo_restore_every_byte() {
    let mut applied: BTreeMap<String, usize> = BTreeMap::new();
    let mut compared = 0;
    for (seed, (name, files)) in projects().enumerate() {
        for run in 0..RUNS {
            let start = Seed(0x9e37_79b9 + (seed * 1000 + run) as u64);
            let mut random = Random(start.0);
            let mut workspace = open(&files, name);
            assert!(
                workspace.compile().is_ok(),
                "{name}: {:?}",
                workspace.diagnostics()
            );
            let mut states = vec![texts(&workspace)];
            for _ in 0..STEPS {
                let kind = random.next(KINDS);
                let mut generator = Generator {
                    random: &mut random,
                    workspace: &workspace,
                };
                let Some(fields) = generator.command(kind) else {
                    continue;
                };
                let json = format!("[{{{fields}}}]");
                let batch = from_json(&json).unwrap_or_else(|error| panic!("{error}: {json}"));
                let again = to_json(&batch).expect("commands have a JSON form");
                assert_eq!(from_json(&again).as_ref(), Ok(&batch), "{json}");

                let before = states.last().expect("there is a state").clone();
                let function = workspace.compile().ok();
                let result = workspace.apply(Origin::User, "Step", &batch);
                let after = texts(&workspace);
                let Ok(result) = result else {
                    assert_eq!(after, before, "{json}");
                    continue;
                };
                *applied.entry(op(&json)).or_default() += 1;
                let changed = after
                    .iter()
                    .filter(|(path, text)| before.get(*path) != Some(text));
                let changed: Vec<_> = changed.map(|(path, _)| path.clone()).collect();
                let reported: Vec<_> = result.files.iter().map(ToString::to_string).collect();
                assert_eq!(changed, reported, "{json}");
                for path in &changed {
                    let was = before.get(path).is_none_or(|text| is_canonical(path, text));
                    assert!(
                        !was || is_canonical(path, &after[path]),
                        "{json}\n{}",
                        after[path]
                    );
                }
                if keeps_function(&batch[0]) {
                    assert_eq!(comments(&after), comments(&before), "{json}");
                    if let Some(function) = function {
                        let compiled = workspace.compile();
                        let compiled =
                            compiled.unwrap_or_else(|errors| panic!("{json}: {errors:?}"));
                        assert_eq!(shape(&compiled), shape(&function), "{json}");
                        compared += 1;
                    }
                }
                if !changed.is_empty() {
                    states.push(after);
                }
            }
            for state in states.iter().rev().skip(1) {
                workspace.undo(Origin::User).expect("step can be undone");
                assert_eq!(texts(&workspace), *state);
            }
            assert!(workspace.undo(Origin::User).is_err());
            assert_eq!(workspace.unsaved().count(), 0);
            for state in states.iter().skip(1) {
                workspace.redo(Origin::User).expect("step can be redone");
                assert_eq!(texts(&workspace), *state);
            }
            assert!(workspace.redo(Origin::User).is_err());
        }
    }
    assert!(compared > 10, "{compared} comparisons");
    assert!(applied.len() > 30, "{applied:#?}");
}

/// Renames, moves and subsystems of subsystems, each compared with the first
/// state.
#[test]
fn neutral_commands_keep_the_netlist() {
    let mut applied: BTreeMap<String, usize> = BTreeMap::new();
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    for (seed, (name, files)) in projects().enumerate() {
        for run in 0..2 * RUNS {
            let start = Seed(0x51_7cc1 + (seed * 1000 + run) as u64);
            let mut random = Random(start.0);
            let mut workspace = open(&files, name);
            let first = shape(&workspace.compile().expect("project compiles"));
            for _ in 0..STEPS / 2 {
                let kind = NEUTRAL[random.next(NEUTRAL.len())];
                let mut generator = Generator {
                    random: &mut random,
                    workspace: &workspace,
                };
                let Some(fields) = generator.command(kind) else {
                    continue;
                };
                let json = format!("[{{{fields}}}]");
                let batch = from_json(&json).unwrap_or_else(|error| panic!("{error}: {json}"));
                if let Err(error) = workspace.apply(Origin::User, "Step", &batch) {
                    *refused.entry(format!("{error} {json}")).or_default() += 1;
                    continue;
                }
                *applied.entry(op(&json)).or_default() += 1;
                let compiled = workspace.compile();
                let compiled = compiled.unwrap_or_else(|errors| panic!("{json}: {errors:?}"));
                // The shape has the names of peripherals.
                {
                    assert_eq!(shape(&compiled), first, "{json}");
                }
            }
        }
    }
    assert!(
        applied.len() == 12 && applied.values().all(|count| *count > 5),
        "{applied:#?}"
    );
    let reasons = [
        "Unknown ",
        "Duplicate ",
        "hardware block",
        "names label",
        "missing source",
        "size fixed by symbol",
        "source of schedule",
        "blocks of several stages",
        "Invalid hierarchical name",
        "expected at most 64 bytes",
        "Expected at most 64 bytes",
        "changed delay of feedback loop",
    ];
    for error in refused.keys() {
        assert!(
            reasons.iter().any(|reason| error.contains(reason)),
            "{error}"
        );
    }
}

const RUNS: usize = 2;
const STEPS: usize = 60;

fn op(json: &str) -> String {
    let op = json.split('"').nth(3);
    op.unwrap_or_default().to_owned()
}
