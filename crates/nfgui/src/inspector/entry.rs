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

//! Texts of the fields, and the commands for a new text.

use nf_app::Snapshot;
use nf_app::command::{Command, Constant, Setting};
use nf_core::Shown;
use nf_core::catalog::{
    self, ArgumentKind, Bounds, DisplayUnit, EntryError, Measure, Module, ValueType,
};
use nf_core::model::{
    Argument, ArgumentValue, Block, BlockKind, Graph, HierarchicalName, Literal, Name, Named,
    NumericParam, ParamKind, ParamValue, QuantityText, Real, ScheduleRole, WireReference,
};
use nf_diagram::{Edit, ItemId, Picture};

#[cfg(test)]
mod tests;

/// Commands for a change, `None` when it has no effect, or the reason why there are
/// none.
pub(super) type Outcome = Result<Option<Edit>, String>;

/// Value that a text field shows and changes. It names its item, so a text goes to
/// the item that the field was opened for, whatever is selected by then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    GraphDoc,
    /// Name of a block, a port or a label, or text of a note. A tag has the name of its
    /// label.
    Item(ItemId),
    BlockDoc(String),
    LabelDoc(String),
    /// Argument of a block that is no wire.
    Argument {
        block: String,
        argument: String,
    },
    Schedule(String, SchedulePart),
    Param(String, ParamPart),
    InportQuantity(String),
    InportDoc(String),
    OutportDoc(String),
    /// Tag of a node of the hardware file.
    Peripheral(String),
    /// Value of a param of the project in the variables files.
    Value(HierarchicalName),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SchedulePart {
    Name,
    Priority,
    Doc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ParamPart {
    Name,
    Quantity,
    Default,
    Range,
    Doc,
}

pub(super) fn name(text: &str) -> Result<Name, String> {
    Name::new(text).ok_or_else(|| format!("[edit error]: Invalid name {}", Shown(text)))
}

/// Returns the text for the start of a wire. A tag is shown by the name of its label.
pub(super) fn source_text(graph: &Graph, from: &WireReference) -> String {
    match graph.label_of(from) {
        Some(label) => format!("label {}", label.name.value),
        None => from.to_string(),
    }
}

/// Returns the setting for a text whose absence is the empty text.
fn doc(text: &str) -> Setting<String> {
    if text.is_empty() {
        Setting::Clear
    } else {
        Setting::Set(text.to_owned())
    }
}

fn quantity(text: &str) -> Result<QuantityText, String> {
    let quantity = QuantityText::new(text);
    quantity.ok_or_else(|| format!("[quantity error]: Invalid quantity {}", Shown(text)))
}

/// Reads a whole number.
fn whole(of: &str, text: &str) -> Result<Literal, String> {
    let literal = Literal::parse(text.trim());
    let literal = literal.filter(|literal| literal.to_i32().is_some());
    let error = || {
        let found = Shown(text);
        format!("[type error]: Expected int for {of}, found {found}")
    };
    literal.ok_or_else(error)
}

/// Reads a whole number and checks its range. The compiler would report one outside,
/// in a file that is saved by then.
fn int(of: &str, text: &str, range: &Bounds<i32>) -> Result<Literal, String> {
    let literal = whole(of, text)?;
    match literal.to_i32() {
        Some(value) if range.contains(value) => Ok(literal),
        _ => Err(format!(
            "[range error]: Invalid value {literal} of {of}, range {range}"
        )),
    }
}

fn message(error: EntryError) -> String {
    error.to_string()
}

/// Returns whether an entry leaves the stored number as it is. The text of a chosen
/// unit does not tell how the file spells the number.
fn is_kept(measure: &Measure, present: &Literal, new: &Literal) -> bool {
    let bits = |literal: &Literal| literal.to_f32().map(f32::to_bits);
    DisplayUnit::fits(measure.quantity()) && bits(present) == bits(new)
}

/// Returns the range of a param in its unit; empty without one.
pub(super) fn range(kind: &ParamKind) -> String {
    fn text<T, Q>(param: &NumericParam<T, Q>, show: impl Fn(&T) -> String) -> Option<String> {
        let limits = param.limits.as_ref()?;
        let (min, max) = (show(&limits.min.value), show(&limits.max.value));
        Some(format!("{min} to {max}"))
    }
    let text = match kind {
        ParamKind::Float(param) => {
            let measure = param.quantity.measure();
            text(param, |limit| measure.text(limit.literal()))
        }
        ParamKind::Int(param) => text(param, ToString::to_string),
        ParamKind::Bool { .. } => None,
    };
    text.unwrap_or_default()
}

/// Returns the module type of a block, with a description in the catalog.
fn module<'a>(picture: &'a Picture, block: &Block) -> Option<&'a Module> {
    match &block.kind {
        BlockKind::Module(module) => {
            let modules = &picture.project().project().catalog().modules;
            modules.get(&module.value)
        }
        BlockKind::Graph { .. } => None,
    }
}

fn argument_kind<'a>(module: &'a Module, name: &str) -> Option<&'a ArgumentKind> {
    let mut arguments = module.arguments.iter();
    let argument = arguments.find(|own| own.name == name)?;
    Some(&argument.kind)
}

/// Returns the kind of an argument of a block whose module is known.
pub(super) fn kind_of<'a>(
    picture: &'a Picture,
    block: &Block,
    argument: &Argument,
) -> Option<&'a ArgumentKind> {
    argument_kind(module(picture, block)?, argument.name())
}

/// Returns the declaration of the param of the project with a hierarchical name.
pub(super) fn declaration<'a>(project: &'a Snapshot, name: &str) -> Option<&'a ParamKind> {
    let mut path = project.project().top().path();
    let (instance, param) = match name.rsplit_once('/') {
        Some((instance, param)) => (instance, param),
        None => ("", name),
    };
    for block in instance.split('/').filter(|name| !name.is_empty()) {
        path = project.target(path, block)?;
    }
    let (_, graph) = project.graph(path)?;
    graph.params.get(param).map(|param| &param.kind)
}

/// Returns the variables file that has the value of a param, else the last one.
pub(super) fn variables_file(picture: &Picture, param: &str) -> Option<String> {
    let project = picture.project();
    let present = project.value(param).map(|(file, _)| file);
    let last = || Some(project.project().variables().last()?.path());
    present.or_else(last).map(str::to_owned)
}

/// Returns the edit of the value of a param of the project; `None` removes it.
pub(super) fn set_value(
    picture: &Picture,
    param: &HierarchicalName,
    value: Option<Constant>,
) -> Outcome {
    let file = variables_file(picture, param);
    if file.is_none() {
        return Err("[edit error]: Missing variables file".to_owned());
    }
    let name = param.clone();
    let (label, command) = match value {
        Some(value) => {
            let label = format!("Set value of {param}");
            (label, Command::SetValue { file, name, value })
        }
        None => {
            let label = format!("Remove value of {param}");
            (label, Command::RemoveValue { file, name })
        }
    };
    let mut edit = picture.edit(label, vec![command]);
    edit.revisions = picture.project().value_revisions(param);
    Ok(Some(edit))
}

/// Returns the edit of an argument of a block; `None` removes it.
pub(super) fn set_argument(
    picture: &Picture,
    block: &str,
    argument: &str,
    value: Option<ArgumentValue>,
) -> Outcome {
    let graph = picture.path().to_owned();
    let (block, arg) = (name(block)?, name(argument)?);
    let label = format!("Set {argument} of {block}");
    let command = match value {
        Some(value) => Command::SetArg {
            graph,
            block,
            arg,
            value,
        },
        None => Command::ClearArg { graph, block, arg },
    };
    Ok(Some(picture.edit(label, vec![command])))
}

/// Returns the edit of an argument for the text of its field.
fn enter_argument(picture: &Picture, block: &str, argument: &str, text: &str) -> Outcome {
    if text.trim().is_empty() {
        return set_argument(picture, block, argument, None);
    }
    let content = picture.graph().and_then(|graph| graph.blocks.get(block));
    let module = content.and_then(|content| module(picture, content));
    let present = content.and_then(|content| content.arguments.get(argument));
    let kind = module.and_then(|module| argument_kind(module, argument));
    let (value, module) = match (kind, module) {
        (Some(ArgumentKind::Const(catalog::Constant::Float { numeric, .. })), Some(module)) => {
            let measure = &numeric.quantity;
            let read = measure.read(argument, text, &numeric.range);
            let new = read.map_err(message)?;
            if let Some(ArgumentValue::Number(present)) = present.map(|own| &own.value.value)
                && is_kept(measure, present, &new)
            {
                return Ok(None);
            }
            (new, module)
        }
        (Some(ArgumentKind::Const(catalog::Constant::Int { numeric, .. })), Some(module)) => {
            (int(argument, text, &numeric.range)?, module)
        }
        _ => {
            let value = ArgumentValue::Text(text.to_owned());
            return set_argument(picture, block, argument, Some(value));
        }
    };
    let edit = set_argument(picture, block, argument, Some(ArgumentValue::Number(value)))?;
    Ok(edit.map(|mut edit| {
        // The description gives the number its unit and its range.
        let file = module.location.path.to_string();
        if let Some(revision) = picture.project().revision(&file) {
            edit.revisions.insert(file, revision);
        }
        edit
    }))
}

/// Returns a change of a param that changes nothing yet.
fn param_change(picture: &Picture, param: &str) -> Result<Change, String> {
    Ok(Change {
        graph: picture.path().to_owned(),
        name: name(param)?,
        kind: None,
        quantity: Setting::Keep,
        unit: Setting::Keep,
        default: None,
        limits: [Setting::Keep, Setting::Keep],
        doc: Setting::Keep,
        index: None,
    })
}

/// Fields of [`Command::ChangeParam`].
struct Change {
    graph: String,
    name: Name,
    kind: Option<nf_app::command::ParamType>,
    quantity: Setting<QuantityText>,
    unit: Setting<DisplayUnit>,
    default: Option<Constant>,
    /// Least and greatest value.
    limits: [Setting<Literal>; 2],
    doc: Setting<String>,
    index: Option<usize>,
}

impl Change {
    fn command(self) -> Command {
        let [min, max] = self.limits;
        Command::ChangeParam {
            graph: self.graph,
            name: self.name,
            kind: self.kind,
            quantity: self.quantity,
            unit: self.unit,
            default: self.default,
            min,
            max,
            doc: self.doc,
            index: self.index,
        }
    }
}

/// Returns the edit that gives a param another type. Its numbers stay where the type
/// has them; the check of the file refuses the others.
pub(super) fn set_type(picture: &Picture, param: &str, to: ValueType) -> Outcome {
    use nf_app::command::ParamType;
    let graph = picture.graph().ok_or("[edit error]: Unknown graph")?;
    let present = graph.params.get(param).map(|param| &param.kind);
    let present = present.ok_or_else(|| format!("[edit error]: Unknown param {param}"))?;
    if present.value_type() == to {
        return Ok(None);
    }
    // A whole number has a spelling in both types.
    let converted = |number: &Literal| match (to, number.to_i32()) {
        (ValueType::Float, Some(_)) => Literal::parse(&format!("{number}.0")),
        #[allow(clippy::cast_possible_truncation)]
        (ValueType::Int, None) => {
            let whole = number
                .to_f32()
                .filter(|v| v.fract() == 0.0 && v.abs() < 1e9);
            whole.map(|value| Literal::from(value as i32))
        }
        _ => None,
    };
    let converted = |number: Literal| converted(&number).unwrap_or(number);
    let numbers: Option<(Literal, Option<[Literal; 2]>)> = match present {
        ParamKind::Float(param) => {
            let limits = param.limits.as_ref();
            let limits = limits.map(|l| [&l.min, &l.max].map(|l| l.value.literal().clone()));
            Some((param.default.value.literal().clone(), limits))
        }
        ParamKind::Int(param) => {
            let limits = param.limits.as_ref();
            let limits = limits.map(|l| [&l.min, &l.max].map(|l| Literal::from(l.value)));
            Some((param.default.value.into(), limits))
        }
        ParamKind::Bool { .. } => None,
    };
    let mut change = param_change(picture, param)?;
    if present.unit().is_some() {
        change.unit = Setting::Clear;
    }
    change.kind = Some(match to {
        ValueType::Float => ParamType::Float,
        ValueType::Int => ParamType::Int,
        ValueType::Bool => ParamType::Bool,
    });
    match (to, numbers) {
        (ValueType::Bool, _) => {
            change.quantity = Setting::Clear;
            change.default = Some(Constant::Bool(false));
            change.limits = [Setting::Clear, Setting::Clear];
        }
        (_, Some((default, limits))) => {
            change.default = Some(Constant::Number(converted(default)));
            if let Some(limits) = limits {
                change.limits = limits.map(|limit| Setting::Set(converted(limit)));
            }
        }
        (_, None) => {
            change.quantity = Setting::Set(quantity("1")?);
            change.default = Some(Constant::Number(converted(0.into())));
        }
    }
    let edit = picture.edit(format!("Set type of {param}"), vec![change.command()]);
    Ok(Some(edit))
}

/// Returns the edit that chooses the unit for the values of a param; `None` chooses
/// rad/s. The stored numbers stay.
pub(super) fn set_unit(picture: &Picture, param: &str, unit: Option<DisplayUnit>) -> Outcome {
    let mut change = param_change(picture, param)?;
    change.unit = unit.map_or(Setting::Clear, Setting::Set);
    let edit = picture.edit(format!("Set unit of {param}"), vec![change.command()]);
    Ok(Some(edit))
}

pub(super) fn set_default(picture: &Picture, param: &str, value: Constant) -> Outcome {
    let mut change = param_change(picture, param)?;
    change.default = Some(value);
    let edit = picture.edit(format!("Set default of {param}"), vec![change.command()]);
    Ok(Some(edit))
}

/// Returns the edit that puts a param at another place among the params.
pub(super) fn move_param(picture: &Picture, param: &str, index: usize) -> Result<Command, String> {
    let mut change = param_change(picture, param)?;
    change.index = Some(index);
    Ok(change.command())
}

impl Target {
    /// Returns the text in the state that a picture shows. An absent value is empty.
    pub(super) fn present(&self, picture: &Picture) -> String {
        let Some(graph) = picture.graph() else {
            return String::new();
        };
        self.find(graph, picture).unwrap_or_default()
    }

    fn find(&self, graph: &Graph, picture: &Picture) -> Option<String> {
        Some(match self {
            Self::GraphDoc => graph.doc.clone()?,
            Self::Item(ItemId::Note(index)) => graph.notes.get(*index)?.text.clone(),
            Self::Item(ItemId::Block(name) | ItemId::Inport(name) | ItemId::Outport(name)) => {
                name.to_string()
            }
            Self::Item(ItemId::Label(label) | ItemId::Tag { label, .. }) => label.to_string(),
            Self::LabelDoc(label) => graph.labels.get(label)?.doc.clone()?,
            Self::BlockDoc(block) => graph.blocks.get(block)?.doc.clone()?,
            Self::Argument { block, argument } => {
                let block = graph.blocks.get(block)?;
                let argument = block.arguments.get(argument)?;
                let value = &argument.value.value;
                let kind = kind_of(picture, block, argument);
                kind.map_or_else(|| value.to_string(), |kind| kind.text(value))
            }
            Self::Schedule(name, part) => {
                let schedule = graph.schedules.get(name)?;
                match (part, &schedule.role) {
                    (SchedulePart::Name, _) => name.clone(),
                    (SchedulePart::Priority, ScheduleRole::Definition { priority }) => {
                        priority.value.to_string()
                    }
                    (SchedulePart::Priority, ScheduleRole::Port) => return None,
                    (SchedulePart::Doc, _) => schedule.doc.clone()?,
                }
            }
            Self::Param(name, part) => {
                let param = graph.params.get(name)?;
                match part {
                    ParamPart::Name => name.clone(),
                    ParamPart::Quantity => param.kind.quantity()?.to_string(),
                    ParamPart::Default => param.kind.text(&param.kind.default_value()),
                    ParamPart::Range => range(&param.kind),
                    ParamPart::Doc => param.doc.clone()?,
                }
            }
            Self::InportQuantity(name) => {
                let quantity = graph.inports.get(name)?.quantity.as_ref()?;
                quantity.value.to_string()
            }
            Self::InportDoc(name) => graph.inports.get(name)?.doc.clone()?,
            Self::OutportDoc(name) => graph.outports.get(name)?.doc.clone()?,
            Self::Peripheral(tag) => {
                let file = picture.project().project().hardware()?;
                let item = file.content().peripherals.get(tag)?;
                item.name().to_owned()
            }
            Self::Value(name) => {
                let given = picture.project().value(name).map(|(_, value)| value);
                match (declaration(picture.project(), name), given) {
                    (Some(kind), Some(value)) => kind.text(value),
                    (Some(kind), None) => kind.text(&kind.default_value()),
                    (None, Some(value)) => value.to_string(),
                    (None, None) => return None,
                }
            }
        })
    }

    /// Returns the description of the change, for a message.
    pub(super) fn label(&self) -> String {
        match self {
            Self::GraphDoc => "Set description of graph".to_owned(),
            Self::Item(ItemId::Note(_)) => "Edit note".to_owned(),
            Self::Item(ItemId::Block(name) | ItemId::Inport(name) | ItemId::Outport(name)) => {
                format!("Rename {name}")
            }
            Self::Item(ItemId::Label(label) | ItemId::Tag { label, .. }) => {
                format!("Rename label {label}")
            }
            Self::LabelDoc(label) => format!("Set description of label {label}"),
            Self::Schedule(name, SchedulePart::Name) | Self::Param(name, ParamPart::Name) => {
                format!("Rename {name}")
            }
            Self::BlockDoc(name)
            | Self::InportDoc(name)
            | Self::OutportDoc(name)
            | Self::Schedule(name, SchedulePart::Doc)
            | Self::Param(name, ParamPart::Doc) => format!("Set description of {name}"),
            Self::Argument { block, argument } => format!("Set {argument} of {block}"),
            Self::Schedule(name, SchedulePart::Priority) => format!("Set priority of {name}"),
            Self::InportQuantity(name) | Self::Param(name, ParamPart::Quantity) => {
                format!("Set quantity of {name}")
            }
            Self::Param(name, ParamPart::Default) => format!("Set default of {name}"),
            Self::Param(name, ParamPart::Range) => format!("Set range of {name}"),
            Self::Peripheral(tag) => format!("Rename peripheral {tag}"),
            Self::Value(name) => format!("Set value of {name}"),
        }
    }

    /// Returns the edit that gives the value a new text in the state that a picture
    /// shows.
    pub(super) fn edit(&self, picture: &Picture, text: &str) -> Outcome {
        if text == self.present(picture) {
            return Ok(None);
        }
        let graph = picture.path().to_owned();
        let mut label = self.label();
        let command = match self {
            Self::Item(item) => return picture.rename(item, text).map_err(|r| r.to_string()),
            Self::LabelDoc(label) => return Ok(picture.describe_label(label, doc(text))),
            Self::Argument { block, argument } => {
                return enter_argument(picture, block, argument, text);
            }
            Self::Peripheral(tag) => {
                let command = Command::RenamePeripheral {
                    name: name(tag)?,
                    to: name(text)?,
                };
                let mut edit = picture.edit(format!("{label} to {text}"), vec![command]);
                edit.revisions
                    .extend(picture.project().hardware_revisions());
                return Ok(Some(edit));
            }
            Self::Value(param) => {
                let kind = declaration(picture.project(), param);
                let kind = kind.ok_or_else(|| format!("[edit error]: Unknown param {param}"))?;
                let given = picture.project().value(param).map(|(_, value)| value);
                let present = given.cloned().unwrap_or_else(|| kind.default_value());
                return match constant(param, kind, &present, text)? {
                    Some(value) => set_value(picture, param, Some(value)),
                    None => Ok(None),
                };
            }
            Self::GraphDoc => Command::SetGraphDoc {
                graph,
                doc: (!text.is_empty()).then(|| text.to_owned()),
            },
            Self::BlockDoc(block) => Command::SetBlockDoc {
                graph,
                name: name(block)?,
                doc: (!text.is_empty()).then(|| text.to_owned()),
            },
            Self::Schedule(schedule, SchedulePart::Name) => {
                label = format!("{label} to {text}");
                Command::RenameSchedule {
                    graph,
                    name: name(schedule)?,
                    to: name(text)?,
                }
            }
            Self::Schedule(schedule, part) => {
                let (priority, doc) = match part {
                    SchedulePart::Priority => {
                        let priority = int("priority", text, &PRIORITIES)?;
                        let priority = priority.to_i32().and_then(|p| u8::try_from(p).ok());
                        (priority, Setting::Keep)
                    }
                    SchedulePart::Name | SchedulePart::Doc => (None, doc(text)),
                };
                Command::ChangeSchedule {
                    graph,
                    name: name(schedule)?,
                    priority,
                    doc,
                    index: None,
                }
            }
            Self::Param(param, ParamPart::Name) => {
                label = format!("{label} to {text}");
                Command::RenameParam {
                    graph,
                    name: name(param)?,
                    to: name(text)?,
                }
            }
            Self::Param(param, part) => {
                let content = picture.graph().and_then(|graph| graph.params.get(param));
                let content =
                    content.ok_or_else(|| format!("[edit error]: Unknown param {param}"))?;
                let mut change = param_change(picture, param)?;
                match part {
                    ParamPart::Quantity => {
                        let quantity = quantity(text)?;
                        if content.kind.unit().is_some() && !DisplayUnit::fits(&quantity.quantity())
                        {
                            change.unit = Setting::Clear;
                        }
                        change.quantity = Setting::Set(quantity);
                    }
                    ParamPart::Default => {
                        let present = content.kind.default_value();
                        match constant(param, &content.kind, &present, text)? {
                            Some(value) => change.default = Some(value),
                            None => return Ok(None),
                        }
                    }
                    ParamPart::Range => match limits(&content.kind, text)? {
                        [Setting::Keep, Setting::Keep] => return Ok(None),
                        limits => change.limits = limits,
                    },
                    ParamPart::Name | ParamPart::Doc => change.doc = doc(text),
                }
                change.command()
            }
            Self::InportQuantity(port) => Command::ChangeInport {
                graph,
                name: name(port)?,
                quantity: if text.is_empty() {
                    Setting::Clear
                } else {
                    Setting::Set(quantity(text)?)
                },
                at: None,
                doc: Setting::Keep,
                index: None,
            },
            Self::InportDoc(port) => Command::ChangeInport {
                graph,
                name: name(port)?,
                quantity: Setting::Keep,
                at: None,
                doc: doc(text),
                index: None,
            },
            Self::OutportDoc(port) => Command::ChangeOutport {
                graph,
                name: name(port)?,
                from: Setting::Keep,
                at: None,
                doc: doc(text),
                index: None,
            },
        };
        Ok(Some(picture.edit(label, vec![command])))
    }
}

/// Priorities of the graph format.
const PRIORITIES: Bounds<i32> = Bounds {
    min: Some(0),
    max: Some(7),
};

/// Reads a value for a param; `None` for the present one.
pub(super) fn constant(
    of: &str,
    kind: &ParamKind,
    present: &ParamValue,
    text: &str,
) -> Result<Option<Constant>, String> {
    match kind {
        ParamKind::Float(param) => {
            let measure = param.quantity.measure();
            let new = measure.read(of, text, &param.bounds()).map_err(message)?;
            let is_kept = match present {
                ParamValue::Number(present) => is_kept(&measure, present.literal(), &new),
                ParamValue::Bool(_) => false,
            };
            Ok((!is_kept).then_some(Constant::Number(new)))
        }
        ParamKind::Int(param) => {
            let new = int(of, text, &param.bounds())?;
            Ok(Some(Constant::Number(new)))
        }
        ParamKind::Bool { .. } => match text {
            "true" => Ok(Some(Constant::Bool(true))),
            "false" => Ok(Some(Constant::Bool(false))),
            _ => {
                let found = Shown(text);
                Err(format!(
                    "[type error]: Expected bool for {of}, found {found}"
                ))
            }
        },
    }
}

/// Reads `<min> to <max>`; the empty text is the range of the type. A limit that
/// stays keeps its spelling in the file.
fn limits(kind: &ParamKind, text: &str) -> Result<[Setting<Literal>; 2], String> {
    if text.trim().is_empty() {
        return Ok([Setting::Clear, Setting::Clear]);
    }
    let Some((min, max)) = text.split_once(" to ") else {
        let found = Shown(text);
        return Err(format!(
            "[type error]: Expected <min> to <max> for range, found {found}"
        ));
    };
    let (new, is_empty) = match kind {
        ParamKind::Float(param) => {
            let measure = param.quantity.measure();
            let limits = measure.read_limits("range", [min, max]).map_err(message)?;
            let is_empty = limits[0].to_f32() > limits[1].to_f32();
            let set = |new: Literal, present: Option<&Real>| match present {
                Some(present) if is_kept(&measure, present.literal(), &new) => Setting::Keep,
                _ => Setting::Set(new),
            };
            let present = param.limits.as_ref();
            let [min, max] = limits;
            let limits = [
                set(min, present.map(|own| &own.min.value)),
                set(max, present.map(|own| &own.max.value)),
            ];
            (limits, is_empty)
        }
        ParamKind::Int(_) | ParamKind::Bool { .. } => {
            let limits = [whole("range", min)?, whole("range", max)?];
            let is_empty = limits[0].to_i32() > limits[1].to_i32();
            (limits.map(Setting::Set), is_empty)
        }
    };
    if is_empty {
        let found = Shown(text);
        return Err(format!(
            "[range error]: Invalid range {found}, min above max"
        ));
    }
    Ok(new)
}
