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

use nf_app::command::{Command, Constant, Setting};
use nf_core::Shown;
use nf_core::catalog::{self, ArgumentKind, Bounds, Number, ValueType};
use nf_core::model::{
    ArgumentValue, BlockKind, Graph, HierarchicalName, Literal, Name, NumericParam, ParamKind,
    ParamValue, QuantityText, ScheduleRole,
};
use nf_diagram::{Edit, ItemId, Picture};

/// Commands for a change, `None` when it has no effect, or the reason why there are
/// none.
pub(super) type Outcome = Result<Option<Edit>, String>;

/// Value that a text field shows and changes. It names its item, so a text goes to
/// the item that the field was opened for, whatever is selected by then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    GraphDoc,
    /// Name of a block or a port, or text of a note.
    Item(ItemId),
    BlockDoc(String),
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

fn name(text: &str) -> Result<Name, String> {
    Name::new(text).ok_or_else(|| format!("[edit error]: Invalid name {}", Shown(text)))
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

/// Reads a number of a type.
fn number(of: &str, text: &str, kind: ValueType) -> Result<Literal, String> {
    let literal = Literal::parse(text.trim()).filter(|literal| match kind {
        ValueType::Float => literal.to_f32().is_some(),
        ValueType::Int => literal.to_i32().is_some(),
        ValueType::Bool => false,
    });
    let error = || {
        let found = Shown(text);
        format!("[type error]: Expected {kind} for {of}, found {found}")
    };
    literal.ok_or_else(error)
}

/// Reads a number and checks its range. The compiler would report one outside, in
/// a file that is saved by then.
fn within<T: Number>(
    of: &str,
    text: &str,
    kind: ValueType,
    get: impl Fn(&Literal) -> Option<T>,
    range: &Bounds<T>,
) -> Result<Literal, String> {
    let literal = number(of, text, kind)?;
    match get(&literal) {
        Some(value) if range.contains(value) => Ok(literal),
        _ => Err(format!(
            "[range error]: Invalid value {literal} of {of}, range {range}"
        )),
    }
}

fn float(of: &str, text: &str, range: &Bounds<f32>) -> Result<Literal, String> {
    within(of, text, ValueType::Float, Literal::to_f32, range)
}

fn int(of: &str, text: &str, range: &Bounds<i32>) -> Result<Literal, String> {
    within(of, text, ValueType::Int, Literal::to_i32, range)
}

/// Returns the default of a param as the file has it.
pub(super) fn default(kind: &ParamKind) -> String {
    match kind {
        ParamKind::Float(param) => param.default.value.to_string(),
        ParamKind::Int(param) => param.default.value.to_string(),
        ParamKind::Bool { default } => default.value.to_string(),
    }
}

/// Returns the range of a param; empty without one.
pub(super) fn range(kind: &ParamKind) -> String {
    fn text<T>(param: &NumericParam<T>, show: impl Fn(&T) -> String) -> String {
        let limits = param.limits.as_ref();
        let text = limits.map(|l| format!("{} to {}", show(&l.min.value), show(&l.max.value)));
        text.unwrap_or_default()
    }
    match kind {
        ParamKind::Float(param) => text(param, ToString::to_string),
        ParamKind::Int(param) => text(param, ToString::to_string),
        ParamKind::Bool { .. } => String::new(),
    }
}

pub(super) fn quantity_of(kind: &ParamKind) -> Option<&QuantityText> {
    match kind {
        ParamKind::Float(param) => Some(&param.quantity.value),
        ParamKind::Int(param) => Some(&param.quantity.value),
        ParamKind::Bool { .. } => None,
    }
}

pub(super) fn type_of(kind: &ParamKind) -> ValueType {
    match kind {
        ParamKind::Float(_) => ValueType::Float,
        ParamKind::Int(_) => ValueType::Int,
        ParamKind::Bool { .. } => ValueType::Bool,
    }
}

pub(super) fn argument_text(value: &ArgumentValue) -> String {
    match value {
        ArgumentValue::Text(text) => text.clone(),
        ArgumentValue::Number(number) => number.to_string(),
        ArgumentValue::Bool(value) => value.to_string(),
    }
}

/// Returns the declaration of the param of the project with a hierarchical name.
fn declaration<'a>(picture: &'a Picture, name: &str) -> Option<&'a ParamKind> {
    let project = picture.project();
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

/// Returns a change of a param that changes nothing yet.
fn param_change(picture: &Picture, param: &str) -> Result<Change, String> {
    Ok(Change {
        graph: picture.path().to_owned(),
        name: name(param)?,
        kind: None,
        quantity: Setting::Keep,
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
    if type_of(present) == to {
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
            Self::BlockDoc(block) => graph.blocks.get(block)?.doc.clone()?,
            Self::Argument { block, argument } => {
                let argument = graph.blocks.get(block)?.arguments.get(argument)?;
                argument_text(&argument.value.value)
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
                    ParamPart::Quantity => quantity_of(&param.kind)?.to_string(),
                    ParamPart::Default => default(&param.kind),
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
            Self::Value(name) => match picture.project().value(name) {
                Some((_, ParamValue::Number(number))) => number.to_string(),
                Some((_, ParamValue::Bool(value))) => value.to_string(),
                None => default(declaration(picture, name)?),
            },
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
            Self::Argument { block, argument } => {
                let value = argument_value(picture, block, argument, text)?;
                return set_argument(picture, block, argument, value);
            }
            Self::Value(param) => {
                let kind = declaration(picture, param);
                let kind = kind.ok_or_else(|| format!("[edit error]: Unknown param {param}"))?;
                let value = constant(param, kind, text)?;
                return set_value(picture, param, Some(value));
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
                    ParamPart::Quantity => change.quantity = Setting::Set(quantity(text)?),
                    ParamPart::Default => {
                        change.default = Some(constant(param, &content.kind, text)?);
                    }
                    ParamPart::Range => change.limits = limits(type_of(&content.kind), text)?,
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
                from: None,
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

/// Reads a value for a param.
fn constant(of: &str, kind: &ParamKind, text: &str) -> Result<Constant, String> {
    match kind {
        ParamKind::Float(param) => float(of, text, &param.bounds()).map(Constant::Number),
        ParamKind::Int(param) => int(of, text, &param.bounds()).map(Constant::Number),
        ParamKind::Bool { .. } => match text {
            "true" => Ok(Constant::Bool(true)),
            "false" => Ok(Constant::Bool(false)),
            _ => {
                let found = Shown(text);
                Err(format!(
                    "[type error]: Expected bool for {of}, found {found}"
                ))
            }
        },
    }
}

/// Reads `<min> to <max>`; the empty text is the range of the type.
fn limits(kind: ValueType, text: &str) -> Result<[Setting<Literal>; 2], String> {
    if text.trim().is_empty() {
        return Ok([Setting::Clear, Setting::Clear]);
    }
    let Some((min, max)) = text.split_once(" to ") else {
        let found = Shown(text);
        return Err(format!(
            "[type error]: Expected <min> to <max> for range, found {found}"
        ));
    };
    let limits = [number("range", min, kind)?, number("range", max, kind)?];
    let is_empty = match (kind, limits.each_ref()) {
        (ValueType::Int, [min, max]) => min.to_i32() > max.to_i32(),
        (_, [min, max]) => min.to_f32() > max.to_f32(),
    };
    if is_empty {
        let found = Shown(text);
        return Err(format!(
            "[range error]: Invalid range {found}, min above max"
        ));
    }
    Ok(limits.map(Setting::Set))
}

/// Reads the text of an argument; `None` for one that is left out.
fn argument_value(
    picture: &Picture,
    block: &str,
    argument: &str,
    text: &str,
) -> Result<Option<ArgumentValue>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let block = picture.graph().and_then(|graph| graph.blocks.get(block));
    let module = block.and_then(|block| match &block.kind {
        BlockKind::Module(module) => {
            let modules = &picture.project().project().catalog().modules;
            modules.get(&module.value)
        }
        BlockKind::Graph { .. } => None,
    });
    let arguments = module.into_iter().flat_map(|module| &module.arguments);
    let mut kinds = arguments.filter(|own| own.name == argument);
    let value = match kinds.next().map(|argument| &argument.kind) {
        Some(ArgumentKind::Const(catalog::Constant::Float { numeric, .. })) => {
            ArgumentValue::Number(float(argument, text, &numeric.range)?)
        }
        Some(ArgumentKind::Const(catalog::Constant::Int { numeric, .. })) => {
            ArgumentValue::Number(int(argument, text, &numeric.range)?)
        }
        _ => ArgumentValue::Text(text.to_owned()),
    };
    Ok(Some(value))
}
