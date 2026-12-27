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

//! Values of the variables files on their way through a copy.
//!
//! A value belongs to a param of one instance, by its hierarchical name. A copy has
//! names from its blocks on, so that the values follow the blocks into any graph. A
//! value that cannot follow is reported by name, since the param falls back to its
//! default.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::Shown;
use nf_core::model::{
    Block, BlockKind, Graph, HierarchicalName, Name, Named, Param, ParamKind, ParamValue,
    QuantityText, SourceFile, Variables,
};
use nf_kdl::{Document, Node};

use super::{Pasting, read_params};
use crate::command::{Command, Constant, ParamType};
use crate::revision::Revisions;
use crate::snapshot::{GraphOwner, Snapshot, target};

/// Name of the node of a value.
const NODE: &str = "value";
/// Limit of the blocks that the search for the instances of a graph visits. Graphs that
/// instantiate each other twice have an exponential number.
const MAX_BLOCKS: usize = 100_000;

/// Values of a [`super::GraphCopy`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Values {
    /// Values of the params of the graph that the copy declares.
    params: BTreeMap<Name, ParamValue>,
    /// Values in the copied instances, by the names from the block on.
    inner: BTreeMap<HierarchicalName, InnerValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InnerValue {
    value: ParamValue,
    /// Declaration of the param. `None` when the project of the copy has no such param.
    kind: Option<Kind>,
}

/// Type and quantity of a param. A value fits a param with the same ones.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Float(QuantityText),
    Int(QuantityText),
    Bool,
}

/// Value that a [`super::Paste`] or an [`Unbinding`](crate::Unbinding) leaves out. The
/// param has its default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsetValue {
    /// Name of the param, from the graph on that takes a copy.
    pub name: String,
    pub value: String,
    pub reason: UnsetReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsetReason {
    Unknown,
    /// The param follows one of the graph that holds the instance.
    Bound,
    Kind,
    Range,
    /// The hierarchical name is too long.
    Name,
    NoInstance,
    NoFile,
}

impl fmt::Display for UnsetReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown param",
            Self::Bound => "bound param",
            Self::Kind => "other type or quantity",
            Self::Range => "outside limits",
            Self::Name => "name too long",
            Self::NoInstance => "graph without instance",
            Self::NoFile => "no variables file",
        })
    }
}

/// Param of the graph that the copied blocks share, with another value than in the
/// copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptValue {
    /// Name of the param in the project.
    pub name: String,
    pub present: String,
    pub copied: String,
}

/// Param that a name leads to.
enum Site<'a> {
    Param(&'a Param),
    Bound,
    Unknown,
}

/// What a paste does with the values.
#[derive(Default)]
pub(super) struct Pasted {
    pub(super) commands: Vec<Command>,
    pub(super) unset: Vec<UnsetValue>,
    pub(super) kept: Vec<KeptValue>,
    /// Revisions of the files that the values depend on.
    pub(super) revisions: Revisions,
}

impl Kind {
    fn of(kind: &ParamKind) -> Self {
        match kind {
            ParamKind::Float(param) => Self::Float(param.quantity.value.clone()),
            ParamKind::Int(param) => Self::Int(param.quantity.value.clone()),
            ParamKind::Bool { .. } => Self::Bool,
        }
    }
}

impl fmt::Display for Kind {
    /// Writes the properties of the node.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Float(quantity) => write!(f, "type=float quantity=\"{quantity}\""),
            Self::Int(quantity) => write!(f, "type=int quantity=\"{quantity}\""),
            Self::Bool => f.write_str("type=bool"),
        }
    }
}

impl Values {
    /// Writes the nodes, each on a line of its own.
    pub(super) fn to_text(&self) -> String {
        let params = self.params.iter();
        let params = params.map(|(name, value)| format!("    {NODE} \"{name}\" {}\n", node(value)));
        let inner = self.inner.iter().map(|(name, inner)| {
            let value = node(&inner.value);
            match &inner.kind {
                Some(kind) => format!("    {NODE} \"{name}\" {value} {kind}\n"),
                None => format!("    {NODE} \"{name}\" {value}\n"),
            }
        });
        params.chain(inner).collect()
    }

    /// Reads the nodes that belong to `content`. The error is a headline.
    pub(super) fn read(nodes: &[Node], content: &Graph) -> Result<Self, String> {
        let mut kinds = Vec::with_capacity(nodes.len());
        let mut plain = Document::default();
        for node in nodes {
            let name = &node.name().value;
            if name.to_string() != NODE {
                let name = name.to_string();
                return Err(format!("Unknown node {}", Shown(&name)));
            }
            let mut node = node.clone();
            kinds.push(read_kind(&mut node)?);
            plain.nodes_mut().push(node);
        }
        // The rest of a node is the one of a variables file.
        let text = format!("nodeflight-vars version=1\n{}", plain.to_source());
        let file = SourceFile {
            name: "copy.nfvars".to_owned(),
            bytes: text.into_bytes(),
        };
        let variables = Variables::parse(&file).map_err(|errors| {
            let error = errors.into_iter().next();
            error.map_or(String::new(), |error| error.headline)
        })?;
        let mut values = Self::default();
        for (entry, kind) in variables.values.iter().zip(kinds) {
            let (name, value) = (&entry.name.value, entry.value.value.clone());
            let Some((block, _)) = name.split_once('/') else {
                let Some(param) = content.params.get(name) else {
                    return Err(format!("Unknown param {name} of value"));
                };
                if kind.is_some() {
                    return Err(format!("Unexpected type of value {name}"));
                }
                values.params.insert(param.name.value.clone(), value);
                continue;
            };
            let block = content.blocks.get(block);
            if !block.is_some_and(|block| matches!(block.kind, BlockKind::Graph { .. })) {
                return Err(format!("Unknown instance of value {name}"));
            }
            let inner = InnerValue { value, kind };
            values.inner.insert(name.clone(), inner);
        }
        Ok(values)
    }
}

/// Takes the type and the quantity of a value out of its node.
fn read_kind(node: &mut Node) -> Result<Option<Kind>, String> {
    let mut text = |key: &str| match node.remove_prop(key) {
        None => Ok(None),
        Some(value) => match value.as_text() {
            Some(text) => Ok(Some(text.into_owned())),
            None => Err(format!("Expected text for property {key}")),
        },
    };
    let (kind, quantity) = (text("type")?, text("quantity")?);
    let quantity = match quantity {
        None => None,
        Some(text) => {
            let error = || format!("Invalid quantity {}", Shown(&text));
            Some(QuantityText::new(&text).ok_or_else(error)?)
        }
    };
    let Some(kind) = kind else {
        return match quantity {
            Some(_) => Err("Unexpected property quantity".to_owned()),
            None => Ok(None),
        };
    };
    match (ParamType::parse(&kind), quantity) {
        (Some(ParamType::Float), Some(quantity)) => Ok(Some(Kind::Float(quantity))),
        (Some(ParamType::Int), Some(quantity)) => Ok(Some(Kind::Int(quantity))),
        (Some(ParamType::Bool), None) => Ok(Some(Kind::Bool)),
        (Some(ParamType::Bool), Some(_)) => Err("Unexpected property quantity".to_owned()),
        (Some(_), None) => Err("Missing property quantity".to_owned()),
        (None, _) => Err(format!("Unknown type {}", Shown(&kind))),
    }
}

/// Returns a value as a file has it.
fn node(value: &ParamValue) -> String {
    match value {
        ParamValue::Number(number) => number.to_string(),
        ParamValue::Bool(value) => format!("#{value}"),
    }
}

/// Returns a value for a message.
pub(crate) fn shown(value: &ParamValue) -> String {
    match value {
        ParamValue::Number(number) => number.to_string(),
        ParamValue::Bool(value) => value.to_string(),
    }
}

pub(crate) fn default(kind: &ParamKind) -> ParamValue {
    match kind {
        ParamKind::Float(param) => ParamValue::Number(param.default.value.clone()),
        ParamKind::Int(param) => ParamValue::Number(param.default.value.into()),
        ParamKind::Bool { default } => ParamValue::Bool(default.value),
    }
}

/// Compares two values as the firmware gets them, whatever their spelling.
pub(crate) fn is_equal(a: &ParamValue, b: &ParamValue) -> bool {
    match (a, b) {
        (ParamValue::Number(a), ParamValue::Number(b)) => {
            match (a.literal().to_i32(), b.literal().to_i32()) {
                // Not every integer has a binary32 value of its own.
                (Some(a), Some(b)) => a == b,
                _ => a.get() == b.get(),
            }
        }
        (ParamValue::Bool(a), ParamValue::Bool(b)) => a == b,
        _ => false,
    }
}

/// Returns why a param does not take a value; `None` when it does.
pub(crate) fn misfit(kind: &ParamKind, value: &ParamValue) -> Option<UnsetReason> {
    let is_within = match (kind, value) {
        (ParamKind::Float(param), ParamValue::Number(value)) => {
            param.bounds().contains(value.get())
        }
        (ParamKind::Int(param), ParamValue::Number(value)) => {
            let Some(value) = value.literal().to_i32() else {
                return Some(UnsetReason::Kind);
            };
            // The firmware does not read the smallest `int32_t`.
            value != i32::MIN && param.bounds().contains(value)
        }
        (ParamKind::Bool { .. }, ParamValue::Bool(_)) => true,
        _ => return Some(UnsetReason::Kind),
    };
    (!is_within).then_some(UnsetReason::Range)
}

impl Snapshot {
    /// Returns the values that the variables files give to params in `blocks` of the
    /// graph at `path` and to its `params`, and the names of those that differ between
    /// the instances of the graph.
    pub(super) fn copied_values(
        &self,
        path: &str,
        blocks: &[Block],
        params: &[Param],
    ) -> (Values, Vec<HierarchicalName>) {
        let instances = self.instances(path);
        let mut values = Values::default();
        let mut omitted = Vec::new();
        for param in params {
            let name = param.name();
            let found = instances.iter().map(|instance| {
                let source = self.project_param(instance.trim_end_matches('/'), name)?;
                let is_given = self.value(&source).is_some();
                Some((
                    self.effective(&source)?,
                    is_given || !is_own(instance, &source, name),
                ))
            });
            // A recursive or an unknown graph has no params in the netlist.
            let found: Vec<(ParamValue, bool)> = found.flatten().collect();
            let Some((first, _)) = found.first() else {
                continue;
            };
            if found.iter().any(|(value, _)| !is_equal(value, first)) {
                omitted.push(param.name.value.clone().into());
                continue;
            }
            let given = found.iter().find(|(_, is_given)| *is_given);
            if let Some((value, _)) = given {
                values
                    .params
                    .insert(param.name.value.clone(), value.clone());
            }
        }

        for name in self.inner_names(&instances, blocks) {
            let mut segments = name.split('/');
            let block = segments.next();
            let block = blocks.iter().find(|own| Some(own.name()) == block);
            let rest: Vec<&str> = segments.collect();
            let site = block.map(|block| self.site(path, block, &rest, &mut BTreeSet::new()));
            let declared = match site {
                Some(Site::Param(param)) => Some(&param.kind),
                _ => None,
            };
            let given = instances.iter().map(|instance| {
                let value = self.value(&format!("{instance}{name}"));
                value.map(|(_, value)| value.clone())
            });
            let given: Vec<Option<ParamValue>> = given.collect();
            let effective = given.iter().map(|value| {
                let value = value.clone();
                value.or_else(|| declared.map(default))
            });
            let effective: Vec<Option<ParamValue>> = effective.collect();
            let is_same = effective.windows(2).all(|pair| match (&pair[0], &pair[1]) {
                (Some(a), Some(b)) => is_equal(a, b),
                (None, None) => true,
                _ => false,
            });
            match given.into_iter().flatten().next() {
                Some(value) if is_same => {
                    let kind = declared.map(Kind::of);
                    values.inner.insert(name, InnerValue { value, kind });
                }
                Some(_) => omitted.push(name),
                None => {}
            }
        }
        (values, omitted)
    }

    /// Returns the revisions of the files that give the graph at `path` its values: the
    /// variables files, and the graphs that decide on its instances.
    pub(crate) fn value_sources(&self, path: &str) -> Revisions {
        let files = self.project().variables().iter().map(|file| file.path());
        let mut paths: BTreeSet<&str> = files.collect();
        if path != self.project().top().path() {
            let graphs = self.graphs().into_iter();
            paths.extend(graphs.map(|file| file.path));
        }
        self.revisions_of(paths)
    }

    fn revisions_of<'p>(&self, paths: impl IntoIterator<Item = &'p str>) -> Revisions {
        let revision = |path: &str| Some((path.to_owned(), self.revision(path)?));
        paths.into_iter().filter_map(revision).collect()
    }

    /// Returns the names from `blocks` on of the values in the instances of their graph.
    fn inner_names(&self, instances: &[String], blocks: &[Block]) -> BTreeSet<HierarchicalName> {
        let is_instance = |block: &&Block| matches!(block.kind, BlockKind::Graph { .. });
        let blocks = blocks.iter().filter(is_instance).map(Named::name);
        let blocks: BTreeSet<&str> = blocks.collect();
        if blocks.is_empty() {
            return BTreeSet::new();
        }
        let files = self.project().variables().iter();
        let values = files.flat_map(|file| &file.content().values);
        let names = values.flat_map(|value| {
            instances.iter().filter_map(|instance| {
                let name = value.name().strip_prefix(instance.as_str())?;
                let (block, _) = name.split_once('/')?;
                blocks
                    .contains(block)
                    .then(|| HierarchicalName::new(name))?
            })
        });
        names.collect()
    }

    /// Returns the value of a param of the project that applies.
    pub(crate) fn effective(&self, name: &str) -> Option<ParamValue> {
        let value = self.value(name).map(|(_, value)| value.clone());
        value.or_else(|| self.default_of(name))
    }

    /// Returns the command that sets a param of the project.
    pub(crate) fn set(&self, name: &str, value: &ParamValue) -> Result<Command, UnsetReason> {
        // No command adds a variables file.
        if self.project().variables().is_empty() {
            return Err(UnsetReason::NoFile);
        }
        Ok(Command::SetValue {
            file: None,
            name: HierarchicalName::new(name).ok_or(UnsetReason::Name)?,
            value: match value {
                ParamValue::Number(number) => Constant::Number(number.literal().clone()),
                ParamValue::Bool(value) => Constant::Bool(*value),
            },
        })
    }

    /// Returns the default of a param of the project.
    fn default_of(&self, name: &str) -> Option<ParamValue> {
        let top = self.project().top();
        let segments: Vec<&str> = name.split('/').collect();
        let param = match segments.as_slice() {
            [param] => top.content().params.get(param)?,
            [block, rest @ ..] => {
                let block = top.content().blocks.get(block)?;
                match self.site(top.path(), block, rest, &mut BTreeSet::new()) {
                    Site::Param(param) => param,
                    Site::Bound | Site::Unknown => return None,
                }
            }
            [] => return None,
        };
        Some(default(&param.kind))
    }

    /// Finds the param that `rest` names from `block` of the graph at `path` on. The
    /// graphs on the way go to `graphs`.
    fn site<'a>(
        &'a self,
        path: &str,
        block: &Block,
        rest: &[&str],
        graphs: &mut BTreeSet<&'a str>,
    ) -> Site<'a> {
        let Some((holder, _)) = self.graph(path) else {
            return Site::Unknown;
        };
        let mut owner = holder.owner;
        let mut kind = &block.kind;
        let mut rest = rest.iter();
        loop {
            let BlockKind::Graph {
                reference,
                bindings,
            } = kind
            else {
                return Site::Unknown;
            };
            let found = target(self.project(), owner, &reference.value);
            let (Some((file, graph)), Some(name)) = (found, rest.next()) else {
                return Site::Unknown;
            };
            graphs.insert(file.path);
            if rest.len() == 0 {
                return match graph.params.get(name) {
                    Some(_) if bindings.get(name).is_some() => Site::Bound,
                    Some(param) => Site::Param(param),
                    None => Site::Unknown,
                };
            }
            let Some(next) = graph.blocks.get(name) else {
                return Site::Unknown;
            };
            (owner, kind) = (file.owner, &next.kind);
        }
    }

    /// Returns the instances of the graph at `path`, as the start of the names in them:
    /// empty for the top graph, else with a `/` at the end.
    pub(crate) fn instances(&self, path: &str) -> Vec<String> {
        let top = self.project().top();
        if path == top.path() {
            return vec![String::new()];
        }
        let mut found = Vec::new();
        let mut blocks = 0;
        // Each entry has the graphs that lead to it, which a valid project does not
        // instantiate again.
        let mut open = vec![(
            String::new(),
            GraphOwner::Top,
            top.content(),
            vec![top.path()],
        )];
        while let Some((prefix, owner, graph, trail)) = open.pop() {
            blocks += graph.blocks.len();
            if blocks > MAX_BLOCKS {
                break;
            }
            for block in &graph.blocks {
                let BlockKind::Graph { reference, .. } = &block.kind else {
                    continue;
                };
                let Some((file, inner)) = target(self.project(), owner, &reference.value) else {
                    continue;
                };
                if trail.contains(&file.path) {
                    continue;
                }
                let prefix = format!("{prefix}{}/", block.name());
                if file.path == path {
                    found.push(prefix);
                    continue;
                }
                let trail = trail.iter().copied().chain([file.path]).collect();
                open.push((prefix, file.owner, inner, trail));
            }
        }
        found.sort_unstable();
        found
    }
}

/// Returns whether `source` is the param `name` of the instance itself.
fn is_own(instance: &str, source: &str, name: &str) -> bool {
    source.strip_prefix(instance) == Some(name)
}

impl Pasting<'_> {
    /// Returns the commands that give the new blocks and params the values of the copy,
    /// and what the user has to know about the others.
    pub(super) fn values(&self, values: &Values, added: &[super::PastedParam]) -> Pasted {
        let read: BTreeSet<&str> = self.copy.blocks.iter().flat_map(read_params).collect();
        let mut pasted = Pasted::default();
        if values.inner.is_empty() && read.is_empty() {
            return pasted;
        }
        let mut graphs = BTreeSet::new();
        let instances = self.project.instances(self.path);
        for param in added {
            let value = values.params.get(&param.original);
            let declared = self.copy.params.get(&param.original);
            if let (Some(value), Some(declared)) = (value, declared) {
                let result = match misfit(&declared.kind, value) {
                    Some(reason) => Err(reason),
                    None => self.set(&instances, &param.name, value),
                };
                pasted.add(&param.name, value, result);
            }
        }
        for declared in &self.copy.params {
            let is_added = added.iter().any(|p| p.original == declared.name.value);
            let given = values.params.get(&declared.name.value);
            let name = self.params.get(declared.name());
            if let Some(name) = name.filter(|_| !is_added) {
                self.compare(&instances, name, declared, given, &mut pasted);
            }
        }
        for (name, inner) in &values.inner {
            let mut segments = name.split('/');
            let block = segments.next().and_then(|b| self.copy.blocks.get(b));
            let Some(block) = block else { continue };
            let rest: Vec<&str> = segments.collect();
            let new = self.blocks.get(block.name()).unwrap_or(&block.name.value);
            let new = format!("{new}/{}", rest.join("/"));
            let site = self.project.site(self.path, block, &rest, &mut graphs);
            let result = match site {
                Site::Unknown => Err(UnsetReason::Unknown),
                Site::Bound => Err(UnsetReason::Bound),
                Site::Param(param) if inner.kind != Some(Kind::of(&param.kind)) => {
                    Err(UnsetReason::Kind)
                }
                Site::Param(param) => match misfit(&param.kind, &inner.value) {
                    Some(reason) => Err(reason),
                    None => self.set(&instances, &new, &inner.value),
                },
            };
            pasted.add(&new, &inner.value, result);
        }
        pasted.revisions = self.project.value_sources(self.path);
        let graphs = self.project.revisions_of(graphs);
        pasted.revisions.extend(graphs);
        pasted
    }

    /// Returns the commands that set a param in each instance of the graph. `name`
    /// begins in the graph.
    fn set(
        &self,
        instances: &[String],
        name: &str,
        value: &ParamValue,
    ) -> Result<Vec<Command>, UnsetReason> {
        if self.project.project().variables().is_empty() {
            return Err(UnsetReason::NoFile);
        }
        if instances.is_empty() {
            return Err(UnsetReason::NoInstance);
        }
        let set = |instance| self.project.set(&format!("{instance}{name}"), value);
        instances.iter().map(set).collect()
    }

    /// Compares the value of a param that the graph has with the one in the copy.
    fn compare(
        &self,
        instances: &[String],
        name: &Name,
        declared: &Param,
        given: Option<&ParamValue>,
        pasted: &mut Pasted,
    ) {
        // Without a value, the instances of the graph can have different ones.
        if self.is_same && given.is_none() {
            return;
        }
        let default = default(&declared.kind);
        let copied = given.unwrap_or(&default);
        if instances.is_empty() && !is_equal(copied, &default) {
            pasted.add(name, copied, Err(UnsetReason::NoInstance));
        }
        for instance in instances {
            let instance = instance.trim_end_matches('/');
            let Some(source) = self.project.project_param(instance, name) else {
                continue;
            };
            let present = self.project.effective(&source);
            let Some(present) = present.filter(|present| !is_equal(present, copied)) else {
                continue;
            };
            let kept = KeptValue {
                name: source.to_string(),
                present: shown(&present),
                copied: shown(copied),
            };
            if !pasted.kept.contains(&kept) {
                pasted.kept.push(kept);
            }
        }
    }
}

impl Pasted {
    fn add(&mut self, name: &str, value: &ParamValue, result: Result<Vec<Command>, UnsetReason>) {
        match result {
            Ok(commands) => self.commands.extend(commands),
            Err(reason) => self.unset.push(UnsetValue {
                name: name.to_owned(),
                value: shown(value),
                reason,
            }),
        }
    }
}
