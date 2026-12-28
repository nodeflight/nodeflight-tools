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

//! Params of the netlist with their values, as a table that a user searches and sorts.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use nf_core::catalog::ValueType;
use nf_core::model::{BlockKind, Graph, HierarchicalName, Named, ParamKind, ParamValue};

use crate::pins::natural;
use crate::snapshot::Snapshot;

/// Limit of the blocks that the table visits, the one of the compiler. Graphs that
/// instantiate each other twice have an exponential number.
const MAX_BLOCKS: usize = 10_000;

/// Name that has a value, or can get one, in the variables files.
#[derive(Debug, Clone, PartialEq)]
pub enum Variable {
    Param(Box<TunableParam>),
    Stray(StrayValue),
}

/// Param of the netlist. One that is bound to another param is none.
#[derive(Debug, Clone, PartialEq)]
pub struct TunableParam {
    pub name: HierarchicalName,
    pub kind: ParamKind,
    pub doc: String,
    /// `None` when the default applies.
    pub given: Option<GivenValue>,
}

/// Value of a variables file. The last file with a value applies.
#[derive(Debug, Clone, PartialEq)]
pub struct GivenValue {
    pub value: ParamValue,
    /// Project path of the file.
    pub file: String,
}

/// Value of a variables file that no param of the netlist takes. The compiler warns
/// about it, except for [`StrayReason::Unknown`].
#[derive(Debug, Clone, PartialEq)]
pub struct StrayValue {
    pub name: HierarchicalName,
    pub given: GivenValue,
    pub reason: StrayReason,
}

/// Reason why no param takes a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrayReason {
    /// No graph has the param.
    Missing,
    /// The param follows this one.
    Bound(HierarchicalName),
    /// The graph of an instance in the name is not known, so the param can exist.
    Unknown,
}

/// Where the graphs declare a param of the netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamPlace<'a> {
    /// The top graph has the param.
    Top { param: &'a str },
    /// The graph of an instance has it.
    Instance {
        /// Instances from the top graph to the graph with `block`, each with the project
        /// path of its graph.
        outer: Vec<(&'a str, &'a str)>,
        block: &'a str,
        param: &'a str,
    },
}

/// Column of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableColumn {
    Name,
    Value,
    Default,
    /// Type and range.
    Type,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// Order of the params in the table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VariableOrder {
    /// Params of a graph in their order, then those of its instances by the name of the
    /// block.
    #[default]
    Graph,
    Column(VariableColumn, SortDirection),
}

/// What the user wants to see of the table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VariableFilter {
    /// Words that a name or its description has.
    pub search: String,
    /// Leaves out the params that have their default.
    pub changed_only: bool,
    pub order: VariableOrder,
}

/// Params of the netlist and stray values of a [`Snapshot`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VariableTable {
    /// Stray values by name, then the params in the order of the graph.
    variables: Vec<Variable>,
}

impl VariableColumn {
    pub const ALL: [Self; 5] = [
        Self::Name,
        Self::Value,
        Self::Default,
        Self::Type,
        Self::File,
    ];
}

impl VariableOrder {
    /// Returns the order after a click on the header of a column: ascending, descending,
    /// then the one of the graph.
    pub fn clicked(self, column: VariableColumn) -> Self {
        match self {
            Self::Column(own, SortDirection::Ascending) if own == column => {
                Self::Column(column, SortDirection::Descending)
            }
            Self::Column(own, SortDirection::Descending) if own == column => Self::Graph,
            _ => Self::Column(column, SortDirection::Ascending),
        }
    }
}

impl TunableParam {
    /// Returns the value that applies.
    pub fn value(&self) -> ParamValue {
        let given = self.given.as_ref().map(|given| given.value.clone());
        given.unwrap_or_else(|| self.kind.default_value())
    }
}

impl Variable {
    pub fn name(&self) -> &HierarchicalName {
        match self {
            Self::Param(param) => &param.name,
            Self::Stray(stray) => &stray.name,
        }
    }

    /// Returns the value in a variables file, if there is one.
    pub fn given(&self) -> Option<&GivenValue> {
        match self {
            Self::Param(param) => param.given.as_ref(),
            Self::Stray(stray) => Some(&stray.given),
        }
    }

    fn doc(&self) -> &str {
        match self {
            Self::Param(param) => &param.doc,
            Self::Stray(_) => "",
        }
    }

    fn key(&self, column: VariableColumn) -> Key<'_> {
        match (column, self) {
            (VariableColumn::Name, _) => Key::Text(self.name()),
            (VariableColumn::File, _) => match self.given() {
                None => Key::Nothing,
                Some(given) => Key::Text(&given.file),
            },
            (VariableColumn::Value, Self::Param(param)) => shown(&param.kind, &param.value()),
            (VariableColumn::Value, Self::Stray(stray)) => match &stray.given.value {
                ParamValue::Number(number) => Key::number(&number.to_string()),
                ParamValue::Bool(value) => Key::Bool(*value),
            },
            (VariableColumn::Default, Self::Param(param)) => {
                shown(&param.kind, &param.kind.default_value())
            }
            (VariableColumn::Type, Self::Param(param)) => {
                let kind = match param.kind.value_type() {
                    ValueType::Float => 0,
                    ValueType::Int => 1,
                    ValueType::Bool => 2,
                };
                Key::Type(kind, limits(&param.kind))
            }
            (VariableColumn::Default | VariableColumn::Type, Self::Stray(_)) => Key::Nothing,
        }
    }
}

/// Content of a cell for a comparison. The cells of a column have the order of the
/// variants first.
#[derive(Debug, Clone, Copy)]
enum Key<'a> {
    Nothing,
    /// Number in the unit that the user sees.
    Number(f64),
    Bool(bool),
    Text(&'a str),
    /// Rank of the type, and the limits.
    Type(u8, Option<[f64; 2]>),
}

impl Key<'_> {
    fn number(text: &str) -> Self {
        text.parse().map_or(Key::Nothing, Key::Number)
    }

    fn rank(self) -> u8 {
        match self {
            Self::Nothing => 0,
            Self::Number(_) => 1,
            Self::Bool(_) => 2,
            Self::Text(_) => 3,
            Self::Type(..) => 4,
        }
    }

    fn compare(self, other: Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(&b),
            (Self::Bool(a), Self::Bool(b)) => a.cmp(&b),
            (Self::Text(a), Self::Text(b)) => natural(a, b),
            (Self::Type(a, a_limits), Self::Type(b, b_limits)) => {
                a.cmp(&b).then_with(|| match (a_limits, b_limits) {
                    (Some([a_min, a_max]), Some([b_min, b_max])) => {
                        a_min.total_cmp(&b_min).then(a_max.total_cmp(&b_max))
                    }
                    (a, b) => a.is_some().cmp(&b.is_some()),
                })
            }
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

fn shown(kind: &ParamKind, value: &ParamValue) -> Key<'static> {
    match value {
        ParamValue::Number(_) => Key::number(&kind.text(value)),
        ParamValue::Bool(value) => Key::Bool(*value),
    }
}

/// Returns the limits of a declaration in its unit.
fn limits(kind: &ParamKind) -> Option<[f64; 2]> {
    match kind {
        ParamKind::Float(param) => {
            let limits = param.limits.as_ref()?;
            let measure = param.quantity.measure();
            let number = |text: String| text.parse().unwrap_or(f64::NAN);
            Some(
                [&limits.min, &limits.max].map(|limit| number(measure.text(limit.value.literal()))),
            )
        }
        ParamKind::Int(param) => {
            let limits = param.limits.as_ref()?;
            Some([&limits.min, &limits.max].map(|limit| f64::from(limit.value)))
        }
        ParamKind::Bool { .. } => None,
    }
}

impl VariableTable {
    /// Returns the variable at a place that [`select`](Self::select) gives.
    pub fn get(&self, index: usize) -> Option<&Variable> {
        self.variables.get(index)
    }

    /// Returns the places of the variables that a filter leaves, in its order. Stray
    /// values come first in every order. Equal cells keep the order of the graph.
    pub fn select(&self, filter: &VariableFilter) -> Vec<usize> {
        let words = filter.search.split_whitespace().map(str::to_lowercase);
        let words: Vec<String> = words.collect();
        let is_match = |variable: &Variable| {
            let text = format!("{} {}", variable.name(), variable.doc()).to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        let found = self.variables.iter().enumerate();
        let found = found.filter(|(_, variable)| {
            (!filter.changed_only || variable.given().is_some()) && is_match(variable)
        });
        let VariableOrder::Column(column, direction) = filter.order else {
            return found.map(|(index, _)| index).collect();
        };
        let keyed = found.map(|(index, variable)| {
            let is_param = matches!(variable, Variable::Param(_));
            (is_param, variable.key(column), index)
        });
        let mut keyed: Vec<(bool, Key<'_>, usize)> = keyed.collect();
        keyed.sort_by(|(a_param, a, _), (b_param, b, _)| {
            let order = a.compare(*b);
            let order = match direction {
                SortDirection::Ascending => order,
                SortDirection::Descending => order.reverse(),
            };
            a_param.cmp(b_param).then(order)
        });
        keyed.into_iter().map(|(_, _, index)| index).collect()
    }
}

/// Way through the instances of a project.
struct Walk<'a> {
    project: &'a Snapshot,
    /// Values that no param has taken yet.
    values: BTreeMap<&'a str, GivenValue>,
    /// Graphs from the top graph to the present one.
    trail: Vec<&'a str>,
    blocks: usize,
    params: Vec<Variable>,
    /// Instances whose params are not known, with a `/` at the end.
    unknown: Vec<String>,
}

impl<'a> Walk<'a> {
    /// Adds the params of an instance and of those in it. `prefix` is the start of the
    /// names in it, and `is_bound` tells which params follow one of the graph around it.
    fn graph(
        &mut self,
        prefix: &str,
        path: &'a str,
        graph: &'a Graph,
        is_bound: &dyn Fn(&str) -> bool,
    ) {
        for param in &graph.params {
            // A name that is too long is an error.
            let name = HierarchicalName::new(&format!("{prefix}{}", param.name()));
            let Some(name) = name.filter(|_| !is_bound(param.name())) else {
                continue;
            };
            self.params.push(Variable::Param(Box::new(TunableParam {
                given: self.values.remove(name.as_str()),
                name,
                kind: param.kind.clone(),
                doc: param.doc.clone().unwrap_or_default(),
            })));
        }
        self.trail.push(path);
        self.blocks += graph.blocks.len();
        for block in &graph.blocks {
            let BlockKind::Graph { bindings, .. } = &block.kind else {
                continue;
            };
            let prefix = format!("{prefix}{}/", block.name());
            let target = self.project.target(path, block.name());
            let target = target.and_then(|path| Some((path, self.project.graph(path)?.1)));
            // The compiler refuses a recursive graph.
            let target = target.filter(|(path, graph)| {
                !self.trail.contains(path) && self.blocks + graph.blocks.len() <= MAX_BLOCKS
            });
            match target {
                Some((path, graph)) => {
                    let is_bound = |param: &str| bindings.get(param).is_some();
                    self.graph(&prefix, path, graph, &is_bound);
                }
                None => self.unknown.push(prefix),
            }
        }
        self.trail.pop();
    }
}

impl Snapshot {
    /// Finds a param by its hierarchical name; `None` when no graph has it.
    pub fn param_place<'a>(&'a self, name: &'a str) -> Option<ParamPlace<'a>> {
        let has = |path: &str, param: &str| {
            let graph = self.graph(path).map(|(_, graph)| graph);
            graph.is_some_and(|graph| graph.params.get(param).is_some())
        };
        let Some((instance, param)) = name.rsplit_once('/') else {
            let is_there = has(self.project().top().path(), name);
            return is_there.then_some(ParamPlace::Top { param: name });
        };
        let mut outer = self.instances_to(instance)?;
        let (block, path) = outer.pop()?;
        has(path, param).then_some(ParamPlace::Instance {
            outer,
            block,
            param,
        })
    }

    /// Returns the params of the netlist with their values, and the values that none of
    /// them takes.
    pub fn variables(&self) -> VariableTable {
        let mut values = BTreeMap::new();
        for file in self.project().variables() {
            for value in &file.content().values {
                let given = GivenValue {
                    value: value.value.value.clone(),
                    file: file.path().to_owned(),
                };
                values.insert(value.name(), given);
            }
        }
        let mut walk = Walk {
            project: self,
            values,
            trail: Vec::new(),
            blocks: 0,
            params: Vec::new(),
            unknown: Vec::new(),
        };
        let top = self.project().top();
        walk.graph("", top.path(), top.content(), &|_| false);
        let Walk {
            values,
            params,
            unknown,
            ..
        } = walk;
        let strays = values.into_iter().filter_map(|(name, given)| {
            let name = HierarchicalName::new(name)?;
            let reason = if unknown.iter().any(|start| name.starts_with(start.as_str())) {
                StrayReason::Unknown
            } else {
                let (instance, param) = name.rsplit_once('/').unwrap_or(("", name.as_str()));
                let origin = self.project_param(instance, param);
                match origin.filter(|origin| *origin != name) {
                    Some(origin) => StrayReason::Bound(origin),
                    None => StrayReason::Missing,
                }
            };
            Some(Variable::Stray(StrayValue {
                name,
                given,
                reason,
            }))
        });
        VariableTable {
            variables: strays.chain(params).collect(),
        }
    }
}
