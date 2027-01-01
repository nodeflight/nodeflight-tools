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

//! Fields of a block.

use eframe::egui::{Label, RichText, Ui};
use egui_phosphor::regular as icon;
use nf_app::command::Command;
use nf_core::catalog::{self, ArgumentKind, Constant, Least, Operand, Presence};
use nf_core::compile::Transfer;
use nf_core::model::{
    ArgumentValue, Block, BlockKind, Graph, HierarchicalName, Name, Named, Param, Source,
    WireReference,
};
use nf_diagram::{ItemId, Picture, PortId, WireId};
use nf_layout::Caution;

use super::entry::{self, Outcome, Target};
use super::form::{Form, Hints, Shape, description, fact, section};
use super::shown::Mark;
use super::values::{self, below};
use super::{Sought, describe, peripheral, shown, stage, wire};

/// Text of a list without a value.
pub(super) const NONE: &str = "none";
/// Text for a param of an instance that no param of the graph gives.
const OWN: &str = "own value";

/// What a block instantiates.
enum Interface<'a> {
    Module(&'a catalog::Module),
    Graph(&'a Graph),
    /// The project does not have it, or the module is in no catalog.
    Unknown,
}

/// Shows the block `name` of the graph.
pub(super) fn show(form: &mut Form<'_>, ui: &mut Ui, name: &str) {
    let picture = form.picture.clone();
    let Some(block) = picture.graph().and_then(|graph| graph.blocks.get(name)) else {
        return;
    };
    let project = picture.project();
    let interface = match &block.kind {
        BlockKind::Module(module) => {
            ui.strong(format!("Module {}", module.value));
            let module = project.project().catalog().modules.get(&module.value);
            module.map_or(Interface::Unknown, Interface::Module)
        }
        BlockKind::Graph { reference, .. } => {
            ui.strong(format!("Instance of {}", reference.value));
            let target = project.target(picture.path(), name);
            let target = target.and_then(|path| project.graph(path));
            target.map_or(Interface::Unknown, |(_, graph)| Interface::Graph(graph))
        }
    };
    let caution = match &interface {
        Interface::Module(module) => Caution::of_module(module),
        Interface::Graph(_) => {
            let target = project.target(picture.path(), name);
            target.and_then(|path| project.caution(path)).cloned()
        }
        Interface::Unknown => None,
    };
    if let Some(caution) = caution {
        warning(ui, &caution);
    }
    match &interface {
        Interface::Module(module) => description(ui, &module.doc),
        Interface::Graph(graph) => description(ui, graph.doc.as_deref().unwrap_or_default()),
        Interface::Unknown => {
            ui.colored_label(ui.visuals().warn_fg_color, "Not known");
        }
    }
    let hints = |caption| Hints {
        caption,
        ..Hints::default()
    };
    let target = Target::Item(ItemId::Block(name.into()));
    form.text(ui, "Name", target, Shape::Line, hints("Name"));
    let target = Target::BlockDoc(name.to_owned());
    form.text(
        ui,
        "Description",
        target,
        Shape::Paragraph,
        hints("Description"),
    );
    stage::show(form, ui, [&ItemId::Block(name.into())]);

    arguments(form, ui, block, &interface);
    inputs(form, ui, block, &interface);
    outputs(ui, &interface, &picture);
    if let Interface::Graph(graph) = &interface {
        params(form, ui, block, graph);
    }
    shown::unknown(form, ui, block);
    computed(form, ui, block);
}

/// Shows what the user has to know about a block, with a sign for a dangerous one.
fn warning(ui: &mut Ui, caution: &Caution) {
    let color = ui.visuals().warn_fg_color;
    let text = if caution.is_dangerous {
        format!("{}  {}", icon::WARNING, caution.text)
    } else {
        caution.text.clone()
    };
    ui.add(Label::new(RichText::new(text).color(color)).wrap());
    ui.add_space(4.0);
}

fn arguments(form: &mut Form<'_>, ui: &mut Ui, block: &Block, interface: &Interface<'_>) {
    /// A schedule port of a graph is an argument as well.
    const PORT: ArgumentKind = ArgumentKind::Schedule {
        port: catalog::SchedulePort::In { any_stage: false },
        optional: false,
    };
    let known: Vec<(&str, &str, &ArgumentKind)> = match interface {
        Interface::Module(module) => {
            let arguments = module.arguments.iter();
            let arguments = arguments.filter(|a| !matches!(a.kind, ArgumentKind::Link { .. }));
            arguments
                .map(|a| (a.name.as_str(), a.doc.as_str(), &a.kind))
                .collect()
        }
        Interface::Graph(graph) => {
            let ports = graph.schedules.iter();
            ports
                .map(|port| (port.name(), port.doc.as_deref().unwrap_or_default(), &PORT))
                .collect()
        }
        Interface::Unknown => Vec::new(),
    };
    let given = block.arguments.iter().map(Named::name);
    let is_known = |name: &str| known.iter().any(|(own, ..)| *own == name);
    let unknown: Vec<&str> = given.filter(|name| !is_known(name)).collect();
    if known.is_empty() && unknown.is_empty() {
        return;
    }
    section(ui, "Arguments");
    for (name, doc, kind) in &known {
        argument(form, ui, block, name, doc, kind);
    }
    for name in unknown {
        let present = block.arguments.get(name);
        let present = present.map(|a| a.value.value.to_string());
        fact(
            ui,
            name,
            &format!("Argument {name}"),
            &present.unwrap_or_default(),
        );
        let button = format!("Remove argument {name}");
        // Without a known interface, it is not known to be superfluous.
        if !matches!(interface, Interface::Unknown) {
            form.button(ui, "Remove unknown argument", &button, true, |picture| {
                entry::set_argument(picture, block.name(), name, None)
            });
        }
    }
}

fn argument(
    form: &mut Form<'_>,
    ui: &mut Ui,
    block: &Block,
    name: &str,
    doc: &str,
    kind: &ArgumentKind,
) {
    let present = block
        .arguments
        .get(name)
        .map(|argument| &argument.value.value);
    let units = &form.picture.project().project().catalog().units;
    let unit = match kind.measure() {
        Some(measure) => Some(measure.symbol(units)),
        None => kind.quantity().map(|quantity| units.symbol_of(quantity)),
    };
    let unit = unit.unwrap_or_default();
    let hints = Hints {
        caption: name,
        unit: &unit,
        doc,
        details: describe::argument(kind),
        is_missing: present.is_none() && describe::is_required(kind),
        is_other: false,
        // A port of a graph can have the name of a param.
        mark: match kind {
            ArgumentKind::Schedule { .. } => None,
            _ => Mark::of(form.picture, block, name),
        },
    };
    let label = format!("Argument {name}");
    if matches!(kind, ArgumentKind::Peripheral { .. }) && form.is_top_graph() {
        return peripheral::argument(form, ui, block, name, hints);
    }
    let tags = |picture: &Picture| match kind {
        ArgumentKind::Schedule { .. } => {
            let graph = picture.graph()?;
            Some(
                graph
                    .schedules
                    .iter()
                    .map(|s| s.name().to_owned())
                    .collect(),
            )
        }
        ArgumentKind::Const(Constant::Bool { .. }) => {
            Some(vec!["false".to_owned(), "true".to_owned()])
        }
        // Only the top graph has hardware blocks.
        ArgumentKind::Peripheral { .. }
        | ArgumentKind::Const(_)
        | ArgumentKind::Text { .. }
        | ArgumentKind::Instance { .. }
        | ArgumentKind::Link { .. } => None,
    };
    // Whether there is a list does not need the list.
    let is_list = matches!(
        kind,
        ArgumentKind::Schedule { .. } | ArgumentKind::Const(Constant::Bool { .. })
    );
    if !is_list {
        let target = Target::Argument {
            block: block.name().to_owned(),
            argument: name.to_owned(),
        };
        return form.text(ui, &label, target, Shape::Line, hints);
    }
    let shown = present.map_or_else(|| NONE.to_owned(), ToString::to_string);
    let is_bool = matches!(kind, ArgumentKind::Const(_));
    form.choice(
        ui,
        &label,
        &shown,
        hints,
        |picture| {
            let value = |text: String| match is_bool {
                true => ArgumentValue::Bool(text == "true"),
                false => ArgumentValue::Text(text),
            };
            let tags = tags(picture).unwrap_or_default().into_iter();
            let values = tags.map(|text| (text.clone(), Some(value(text))));
            std::iter::once((NONE.to_owned(), None))
                .chain(values)
                .collect()
        },
        |picture, value| entry::set_argument(picture, block.name(), name, value),
    );
}

/// Input of an interface.
struct Port<'a> {
    name: &'a str,
    doc: &'a str,
    details: String,
    is_required: bool,
    /// The name stands for the input in `show`, not for a param of the graph.
    can_show: bool,
}

fn inputs(form: &mut Form<'_>, ui: &mut Ui, block: &Block, interface: &Interface<'_>) {
    let ports: Vec<Port<'_>> = match interface {
        Interface::Module(module) => {
            let present = module.operands(block.input_names());
            let present: Vec<Operand<'_>> = present.filter(Operand::is_input).collect();
            let has_list = present
                .iter()
                .any(|own| own.argument.kind.least().is_some());
            let free = module.free_input(block.input_names());
            let free = free.zip(module.list());
            let free = free.map(|(name, argument)| Operand { name, argument });
            let ports = present.into_iter().chain(free);
            let ports = ports.map(|Operand { name, argument }| Port {
                name,
                doc: &argument.doc,
                details: describe::argument(&argument.kind),
                is_required: match argument.kind.presence() {
                    Presence::Required => true,
                    Presence::Optional => false,
                    Presence::List(least) => least == Least::One && !has_list,
                },
                can_show: true,
            });
            ports.collect()
        }
        Interface::Graph(graph) => {
            let ports = graph.inports.iter().map(|port| Port {
                name: port.name(),
                doc: port.doc.as_deref().unwrap_or_default(),
                details: port
                    .quantity
                    .as_ref()
                    .map_or_else(String::new, |q| q.value.to_string()),
                is_required: true,
                can_show: graph.params.get(port.name()).is_none(),
            });
            ports.collect()
        }
        Interface::Unknown => Vec::new(),
    };
    let given = block.inputs.iter().map(Named::name);
    let unknown = given.filter(|name| !ports.iter().any(|port| port.name == *name));
    let unknown: Vec<Port<'_>> = unknown
        .map(|name| Port {
            name,
            doc: "",
            details: "Not known".to_owned(),
            is_required: false,
            can_show: false,
        })
        .collect();
    if ports.is_empty() && unknown.is_empty() {
        return;
    }
    section(ui, "Inputs");
    for port in ports.iter().chain(&unknown) {
        input(form, ui, block, port);
    }
}

/// Source that the user can choose for an input.
enum Feed {
    Present,
    None,
    Wire(WireReference),
    Param(String),
}

fn input(form: &mut Form<'_>, ui: &mut Ui, block: &Block, port: &Port<'_>) {
    let source = block.inputs.get(port.name).map(|input| &input.source);
    let shown = match source {
        Some(Source::Wire { from, .. }) => {
            let graph = form.picture.graph();
            let from = graph.map(|graph| entry::source_text(graph, &from.value));
            format!("wire {}", from.unwrap_or_default())
        }
        Some(Source::Param(param)) => format!("param {}", param.value),
        Some(Source::Open) | None => NONE.to_owned(),
    };
    let hints = Hints {
        caption: port.name,
        unit: "",
        doc: port.doc,
        details: port.details.clone(),
        is_missing: match source {
            Some(source) => *source == Source::Open,
            None => port.is_required,
        },
        is_other: false,
        mark: match port.can_show {
            true => Mark::of(form.picture, block, port.name),
            false => None,
        },
    };
    let is_wire = matches!(source, Some(Source::Wire { .. }));
    form.choice(
        ui,
        &format!("Input {}", port.name),
        &shown,
        hints,
        |picture| {
            let mut feeds = vec![(NONE.to_owned(), Feed::None)];
            if is_wire {
                feeds.push((shown.clone(), Feed::Present));
            }
            let params = picture.graph().into_iter().flat_map(|graph| &graph.params);
            // A permit and a vector come from a module, so their inputs get no param.
            let kind = picture
                .project()
                .input_type(picture.path(), block.name(), port.name);
            let params = params
                .filter(|param| kind.is_none_or(|kind| kind == param.kind.value_type().into()));
            feeds.extend(params.map(|param| {
                let name = param.name().to_owned();
                (format!("param {name}"), Feed::Param(name))
            }));
            let wires = picture.input_sources(block.name(), port.name).into_iter();
            let wires = wires.map(|from| (format!("wire {from}"), Feed::Wire(from)));
            feeds.extend(wires.filter(|(text, _)| *text != shown));
            feeds
        },
        |picture, feed| {
            let param = match feed {
                Feed::Present => return Ok(None),
                Feed::Wire(from) => {
                    return Ok(picture.feed_input(block.name(), port.name, &from));
                }
                Feed::None => None,
                Feed::Param(param) => Some(param),
            };
            Ok(picture.bind_input(block.name(), port.name, param.as_deref()))
        },
    );
    if let Some(quantity) = quantity(form, block, port.name) {
        fact(
            ui,
            "Quantity",
            &format!("Quantity of {}", port.name),
            &quantity,
        );
    }
    if is_wire {
        let input = PortId::Input(port.name.into());
        let wire = WireId::new(ItemId::Block(block.name().into()), input);
        if let Some(range) = form.picture.range(&wire) {
            let label = format!("Values of {}", port.name);
            fact(ui, "Values", &label, &range.to_string());
        }
        wire::marks(ui, form.picture, &wire);
    }
}

/// Returns the quantity that the compiler finds for an input, when no two of the
/// shown instances differ in it.
fn quantity(form: &Form<'_>, block: &Block, input: &str) -> Option<String> {
    let computed = form.computed?;
    let mut found = form.scopes.iter().filter_map(|scope| {
        let name = HierarchicalName::new(&below(scope, block.name()))?;
        let quantity = computed.quantities.get(&(name, input.to_owned()))?;
        Some(quantity.to_string())
    });
    let first = found.next()?;
    found.all(|other| other == first).then_some(first)
}

fn outputs(ui: &mut Ui, interface: &Interface<'_>, picture: &Picture) {
    let outputs: Vec<(&str, &str, String)> = match interface {
        Interface::Module(module) => {
            let outputs = module.outputs.iter();
            outputs
                .map(|o| (o.name.as_str(), o.doc.as_str(), describe::signal(&o.signal)))
                .collect()
        }
        Interface::Graph(graph) => {
            let outputs = graph.outports.iter();
            outputs
                .map(|o| {
                    (
                        o.name(),
                        o.doc.as_deref().unwrap_or_default(),
                        String::new(),
                    )
                })
                .collect()
        }
        Interface::Unknown => return,
    };
    if outputs.is_empty() || picture.graph().is_none() {
        return;
    }
    section(ui, "Outputs");
    for (name, doc, details) in outputs {
        fact(
            ui,
            name,
            &format!("Output {name}"),
            if details.is_empty() { doc } else { &details },
        );
    }
}

/// Shows the params of an instance: what binds them, or their values.
fn params(form: &mut Form<'_>, ui: &mut Ui, block: &Block, graph: &Graph) {
    let BlockKind::Graph { bindings, .. } = &block.kind else {
        return;
    };
    let unknown = bindings.iter().map(Named::name);
    let unknown: Vec<&str> = unknown
        .filter(|name| graph.params.get(name).is_none())
        .collect();
    if graph.params.is_empty() && unknown.is_empty() {
        return;
    }
    section(ui, "Params");
    for param in &graph.params {
        binding(form, ui, block, param.name(), Some(param));
    }
    for name in unknown {
        binding(form, ui, block, name, None);
    }
}

fn binding(form: &mut Form<'_>, ui: &mut Ui, block: &Block, name: &str, param: Option<&Param>) {
    let BlockKind::Graph { bindings, .. } = &block.kind else {
        return;
    };
    let from = bindings.get(name).map(|binding| &binding.from.value);
    let shown = from.map_or_else(|| OWN.to_owned(), |from| format!("param {from}"));
    let kind = param.map(|param| param.kind.value_type());
    let doc = param
        .and_then(|param| param.doc.as_deref())
        .unwrap_or_default();
    let hints = Hints {
        caption: name,
        unit: "",
        doc,
        details: match param {
            Some(param) => param_text(param),
            None => "Not known".to_owned(),
        },
        is_missing: false,
        is_other: false,
        mark: param.and_then(|_| Mark::of(form.picture, block, name)),
    };
    form.reveal(ui, &Sought::Binding(name.to_owned()));
    form.choice(
        ui,
        &format!("Param {name}"),
        &shown,
        hints,
        |picture| {
            let params = picture.graph().into_iter().flat_map(|graph| &graph.params);
            let params = params.filter(|param| kind == Some(param.kind.value_type()));
            let params = params.map(|param| {
                let name = param.name.value.clone();
                (format!("param {name}"), Some(name))
            });
            std::iter::once((OWN.to_owned(), None))
                .chain(params)
                .collect()
        },
        |picture, from| bind(picture, block.name(), name, from),
    );
    if let Some(param) = param {
        values::show(form, ui, block.name(), name, &param.kind);
    }
}

fn bind(picture: &Picture, block: &str, param: &str, from: Option<Name>) -> Outcome {
    let names = Name::new(block).zip(Name::new(param));
    let (name, inner) = names.ok_or("[edit error]: Invalid name")?;
    let Some(from) = from else {
        return Ok(Some(picture.unbind(&name, &inner)));
    };
    let label = format!("Bind {block}/{param} to {from}");
    let command = Command::BindParam {
        graph: picture.path().to_owned(),
        block: name,
        param: inner,
        from,
    };
    Ok(Some(picture.edit(label, vec![command])))
}

/// Returns type, quantity, range and default of a param.
pub(super) fn param_text(param: &Param) -> String {
    let kind = param.kind.value_type().to_string();
    let quantity = param.kind.quantity().map(|own| match param.kind.unit() {
        Some(unit) => format!("{own} ({unit})"),
        None => own.to_string(),
    });
    let range = Some(entry::range(&param.kind)).filter(|range| !range.is_empty());
    let default = format!("default {}", param.kind.text(&param.kind.default_value()));
    let parts = [
        Some(kind),
        quantity.filter(|q| q != "1"),
        range,
        Some(default),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Shows where the shown instances of the block run.
fn computed(form: &Form<'_>, ui: &mut Ui, block: &Block) {
    let Some(computed) = form.computed else {
        return;
    };
    let places = form.scopes.iter().filter_map(|scope| {
        let name = below(scope, block.name());
        let placement = computed.places.get(name.as_str())?;
        let rate = computed.rates.get(placement.schedule.as_str());
        let rate = rate.map_or_else(String::new, |rate| format!(" at {rate} Hz"));
        let text = format!("place {} on {}{rate}", placement.place, placement.schedule);
        Some((name, text))
    });
    let places: Vec<(String, String)> = places.collect();
    if places.is_empty() {
        return;
    }
    section(ui, "Execution");
    for (name, text) in places {
        let caption = if form.scopes.len() > 1 {
            name.as_str()
        } else {
            "Runs"
        };
        fact(ui, caption, &format!("Execution of {name}"), &text);
    }
}

/// Returns whether an input reads a value of an earlier run or of another schedule.
pub(super) fn is_direct(form: &Form<'_>, block: &str, input: &str) -> Option<bool> {
    let computed = form
        .computed
        .filter(|computed| !computed.places.is_empty())?;
    let mut transfers = computed.transfers.iter();
    Some(!transfers.any(|((name, own), transfer)| {
        let (Transfer::Delay | Transfer::Rate { .. }) = transfer;
        own == input
            && form
                .scopes
                .iter()
                .any(|scope| below(scope, block) == name.as_str())
    }))
}
