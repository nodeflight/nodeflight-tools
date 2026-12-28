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

//! Models of the files of the new project.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::{Direction, Export};
use nf_core::model::{
    Argument, ArgumentValue, At, Block, BlockKind, CatalogEntry, DevicePath, Graph, Hardware,
    HierarchicalName, Input, Items, Key, Limits, Name, Named, NumericParam, Orientation, Output,
    Param, ParamKind, Peripheral, Place, Point, Project, ProjectPath, QuantityText, Real, Schedule,
    ScheduleRole, Side, SlotAssignment, Source, Variables, WireReference,
};
use nf_core::netlist::{Instruction, Netlist, Range, VarValue};

use super::names::{self, Wanted};
use super::read::{BlockName, Content, Item, Value, board_tags};

/// Directory of the catalog in the project.
pub const CATALOG: &str = "catalog";
/// Path of the top graph.
pub const TOP: &str = "system.nfgraph";
const VARIABLES: &str = "variables.nfvars";
/// Directory of the netlist on the device.
const OUTPUT: &str = "/ext/nf";

/// Names in the project, one per item of [`Content`].
pub struct ItemNames {
    pub schedules: Vec<Name>,
    pub params: Vec<Name>,
    pub peripherals: Vec<Name>,
    pub blocks: Vec<Name>,
}

impl ItemNames {
    pub fn new(content: &Content<'_>, catalog: &Export) -> Self {
        // The compiler reports a name of the netlist that `/int` defines too.
        // A name that the import makes up does not cause that error.
        fn given<'a>(
            items: impl Iterator<Item = &'a Item<String>>,
            internal: BTreeSet<String>,
        ) -> Vec<Name> {
            let items: Vec<_> = items.map(|item| Wanted::Given(&item.value)).collect();
            names::assign(&items, BTreeSet::new(), internal)
        }
        let internal = Internal::new(catalog);
        let suggested: Vec<String> = content
            .blocks
            .iter()
            .map(|b| suggestion(b, content))
            .collect();
        let blocks = content.blocks.iter().zip(&suggested);
        let blocks: Vec<_> = blocks
            .map(|(block, suggested)| match &block.name {
                BlockName::Given(name) => Wanted::Given(&name.value),
                BlockName::None(_) => Wanted::Suggested(suggested),
            })
            .collect();
        let tags = content
            .peripherals
            .iter()
            .map(|p| Wanted::Given(&p.tag.value));
        let tags: Vec<_> = tags.collect();
        Self {
            schedules: given(
                content.schedules.iter().map(|s| &s.name),
                internal.schedules,
            ),
            params: given(content.params.iter().map(|p| &p.name), internal.params),
            // A tag of the project replaces the one of the board.
            peripherals: names::assign(&tags, board_tags(content), BTreeSet::new()),
            blocks: names::assign(&blocks, internal.blocks, BTreeSet::new()),
        }
    }

    /// Returns the items whose names differ from those of the netlist, with
    /// the kind of the node.
    pub fn changed<'a>(
        &'a self,
        content: &'a Content<'_>,
    ) -> impl Iterator<Item = (&'static str, &'a Item<String>, &'a Name)> {
        let schedules = content
            .schedules
            .iter()
            .map(|s| ("schedule", Some(&s.name)));
        let params = content.params.iter().map(|p| ("param", Some(&p.name)));
        let tags = content
            .peripherals
            .iter()
            .map(|p| ("peripheral", Some(&p.tag)));
        let blocks = content.blocks.iter().map(|block| match &block.name {
            BlockName::Given(name) => ("block", Some(name)),
            BlockName::None(_) => ("block", None),
        });
        let items = schedules
            .zip(&self.schedules)
            .chain(params.zip(&self.params))
            .chain(tags.zip(&self.peripherals))
            .chain(blocks.zip(&self.blocks));
        items.filter_map(|((kind, item), name)| {
            let item = item.filter(|item| item.value != name.as_str())?;
            Some((kind, item, name))
        })
    }
}

/// Returns a name for a block without one: `<schedule>_src` for the source of
/// a schedule, else the module.
fn suggestion(block: &super::read::Block<'_>, content: &Content<'_>) -> String {
    match block.schedules(Direction::Out).next() {
        Some(schedule) => format!("{}_src", content.schedules[schedule].name.value),
        None => block.module.name.clone(),
    }
}

/// Names that the load of `/int` defines.
#[derive(Default)]
struct Internal {
    schedules: BTreeSet<String>,
    params: BTreeSet<String>,
    blocks: BTreeSet<String>,
}

impl Internal {
    fn new(catalog: &Export) -> Self {
        let mut internal = Self::default();
        for (_, file) in catalog.loaded_netlists() {
            let netlist = Netlist::parse(file.bytes.clone());
            for line in netlist.statements() {
                let (names, name) = match line.instruction() {
                    Ok(Instruction::Sch { name, .. }) => (&mut internal.schedules, Some(name)),
                    Ok(Instruction::Var { name, .. }) => (&mut internal.params, Some(name)),
                    Ok(Instruction::Mod { name, .. }) => (&mut internal.blocks, name),
                    _ => continue,
                };
                names.extend(name.map(|name| name.value.clone()));
            }
        }
        internal
    }
}

/// Returns the project file.
pub fn project(name: &Name) -> Project {
    Project {
        name: name.clone().into(),
        doc: None,
        catalog: CatalogEntry {
            node: Place::default(),
            path: path(CATALOG),
        },
        top: path(TOP),
        hardware: Some(path(&hardware_path(name))),
        variables: vec![path(VARIABLES)],
        libraries: Items::default(),
        graphs: Items::default(),
        output: Output {
            directory: DevicePath::new(OUTPUT).expect("path is valid").into(),
            stages: Items::default(),
        },
        ai: None,
    }
}

fn path(text: &str) -> At<ProjectPath> {
    ProjectPath::new(text).expect("path is valid").into()
}

fn hardware_path(name: &Name) -> String {
    format!("{name}.nfhw")
}

/// Returns path and text of every file except those of the catalog.
pub fn texts(project_name: &Name, graph: &Graph, hardware: &Hardware) -> Vec<(String, String)> {
    // The declarations have the values.
    let variables = Variables {
        values: Items::default(),
    };
    vec![
        (project_path(project_name), project(project_name).to_text()),
        (TOP.to_owned(), graph.to_text()),
        (hardware_path(project_name), hardware.to_text()),
        (VARIABLES.to_owned(), variables.to_text()),
    ]
}

/// Returns the path of the project file.
pub fn project_path(name: &Name) -> String {
    format!("{name}.nfproj")
}

/// Returns the top graph without a layout. `quantities` holds the quantities
/// of the params by name; a param that it does not have gets `1`.
pub fn graph(
    content: &Content<'_>,
    names: &ItemNames,
    quantities: &BTreeMap<HierarchicalName, QuantityText>,
) -> Graph {
    let schedules = content.schedules.iter().zip(&names.schedules);
    let schedules = schedules.map(|(schedule, name)| Schedule {
        node: Place::default(),
        name: name.clone().into(),
        role: ScheduleRole::Definition {
            priority: schedule.priority.into(),
        },
        doc: None,
    });
    let params = content
        .params
        .iter()
        .zip(&names.params)
        .map(|(param, name)| {
            let quantity = quantities.get(name.as_str()).cloned();
            let quantity = quantity.or_else(|| QuantityText::new("1"));
            let quantity = quantity.expect("quantity is valid");
            Param {
                node: Place::default(),
                name: name.clone().into(),
                kind: match param.value {
                    VarValue::Float { value, range } => {
                        ParamKind::Float(numeric(quantity, value, range, |value| {
                            Real::new(value).expect("numbers of a netlist are finite")
                        }))
                    }
                    VarValue::Int { value, range } => {
                        ParamKind::Int(numeric(quantity, value, range, |value| value))
                    }
                    VarValue::Bool(value) => ParamKind::Bool {
                        default: value.into(),
                    },
                },
                doc: None,
            }
        });
    let blocks = content.blocks.iter().zip(&names.blocks);
    let mut blocks: Vec<_> = blocks
        .map(|(item, name)| block(item, name, names))
        .collect();
    blocks.sort_by(|a, b| a.name().cmp(b.name()));
    Graph {
        doc: None,
        schedules: unique(schedules.collect()),
        params: unique(params.collect()),
        inports: Items::default(),
        outports: Items::default(),
        labels: Items::default(),
        blocks: unique(blocks),
        notes: Vec::new(),
    }
}

fn numeric<T, U, Q: From<QuantityText>>(
    quantity: QuantityText,
    value: T,
    range: Option<Range<T>>,
    convert: impl Fn(T) -> U,
) -> NumericParam<U, Q> {
    NumericParam {
        quantity: quantity.into(),
        default: convert(value).into(),
        limits: range.map(|range| Limits {
            min: convert(range.min).into(),
            max: convert(range.max).into(),
        }),
    }
}

fn block(item: &super::read::Block<'_>, name: &Name, names: &ItemNames) -> Block {
    let mut arguments = Vec::new();
    let mut inputs = Vec::new();
    for (declaration, given) in item.arguments() {
        let text = |name: &str| Ok(ArgumentValue::Text(name.to_owned()));
        let value = match &given.value {
            Value::LeftOut => continue,
            Value::Schedule(index) => text(&names.schedules[*index]),
            Value::Board(tag) => text(tag),
            Value::Peripheral(index) => text(&names.peripherals[*index]),
            Value::Constant(value) => Ok(value.clone()),
            Value::Param(index) => Err(Source::Param(names.params[*index].clone().into())),
            Value::Output { block, output } => {
                let from = WireReference::Output {
                    block: names.blocks[*block].clone(),
                    output: declared(output),
                };
                Err(Source::Wire {
                    from: from.into(),
                    side: Side::INPUT,
                    via: Vec::new(),
                })
            }
        };
        match value {
            Ok(value) => arguments.push(Argument {
                name: Key::new(&declaration.name).expect("arguments have identifiers"),
                value: value.into(),
            }),
            Err(source) => inputs.push(Input {
                node: Place::default(),
                name: declared(&declaration.name).into(),
                source,
            }),
        }
    }
    Block {
        node: Place::default(),
        name: name.clone().into(),
        kind: BlockKind::Module(declared(&item.module.name).into()),
        arguments: unique(arguments),
        shown: Vec::new(),
        inputs: unique(inputs),
        moved_outputs: Items::default(),
        position: Point { x: 0, y: 0 },
        orientation: Orientation::default(),
        size: None,
        doc: None,
    }
}

/// Returns the hardware file.
pub fn hardware(content: &Content<'_>, names: &ItemNames, catalog: &Export) -> Hardware {
    let mut peripherals = Vec::new();
    for (item, name) in content.peripherals.iter().zip(&names.peripherals) {
        // The netlist has been checked with the catalog.
        let Some(instance) = catalog.hardware.instance(&item.instance) else {
            continue;
        };
        let slots = instance.slots().zip(&item.resources);
        let slots = slots.map(|((slot, _), resource)| SlotAssignment {
            slot: Key::new(&slot.name).expect("slots have identifiers"),
            resource: declared(resource).into(),
        });
        peripherals.push(Peripheral {
            node: Place::default(),
            name: name.clone().into(),
            instance: declared(&item.instance).into(),
            slots: unique(slots.filter(|slot| !slot.is_empty()).collect()),
        });
    }
    peripherals.sort_by(|a, b| a.name().cmp(b.name()));
    Hardware {
        doc: None,
        peripherals: unique(peripherals),
    }
}

/// Converts a name that the catalog declares.
fn declared(name: &str) -> Name {
    Name::new(name).expect("names of the catalog are identifiers")
}

fn unique<T: Named>(items: Vec<T>) -> Items<T> {
    Items::new(items).expect("names are unique")
}
