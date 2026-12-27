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

//! Values of the params by hierarchical name.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::model::{self, Binding, BlockKind, Graph, HierarchicalName, Named, ProjectPath};
use serde::Serialize;

use super::graph::ParamKind;
use super::sources::Sources;
use super::{Query, shown};
use crate::command::json::Scalar;
use crate::revision::Revisions;
use crate::storage::Storage;

/// Blocks to follow at most, the limit of the compiler. Without one, a graph
/// that holds two instances of the next one, and so on, has no bound.
const MAX_BLOCKS: usize = 10_000;

/// Params of the netlist.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Params {
    /// Sorted by name; `None` when the top graph is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<Vec<ParamValue>>,
    /// Names of instances whose graph is not known, so that their params are
    /// missing here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    /// Revisions of the variables files, and of the graphs that the names of
    /// the params lead through.
    #[serde(skip_serializing_if = "Revisions::is_empty")]
    pub revision: Revisions,
}

/// Param with the value that applies.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamValue {
    #[serde(serialize_with = "shown")]
    pub name: HierarchicalName,
    #[serde(flatten)]
    pub kind: ParamKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// `None` when a variables file that is not known can have another one.
    #[serde(flatten)]
    pub value: Option<Origin>,
}

/// Value of a param with the place that gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Origin {
    /// `value` node of a variables file, as the file has it.
    File {
        value: Scalar,
        #[serde(rename = "in", serialize_with = "shown")]
        path: ProjectPath,
    },
    Default {
        value: Scalar,
    },
}

/// Values of one variables file by name.
type Values<'a> = BTreeMap<&'a str, &'a model::ParamValue>;

fn values(content: &Option<model::Variables>) -> Option<Values<'_>> {
    let values = content.as_ref()?.values.iter();
    Some(values.map(|v| (v.name(), &v.value.value)).collect())
}

/// Way through the instances, along the files that the viewer knows.
struct Walk<'a> {
    sources: &'a Sources,
    /// Variables files, the one that applies last first.
    variables: Vec<(&'a ProjectPath, Option<Values<'a>>)>,
    /// Graphs from the top graph to the present one.
    trail: Vec<&'a ProjectPath>,
    blocks: usize,
    params: BTreeMap<HierarchicalName, ParamValue>,
    unknown: Vec<String>,
    /// Every graph so far.
    graphs: BTreeSet<&'a ProjectPath>,
}

impl<S: Storage> Query<'_, '_, S> {
    /// Returns the params of the netlist with their values.
    pub fn params(&self) -> Params {
        let sources = &self.sources;
        let top = sources.top();
        let Some((path, graph)) = top.and_then(|path| Some((path, sources.graph(path)?))) else {
            return Params::default();
        };
        let variables = sources.variables.iter().rev();
        let mut walk = Walk {
            sources,
            variables: variables
                .map(|(path, content)| (path, values(content)))
                .collect(),
            trail: Vec::new(),
            blocks: 0,
            params: BTreeMap::new(),
            unknown: Vec::new(),
            graphs: BTreeSet::new(),
        };
        walk.graph(None, path, graph, &BTreeSet::new());
        walk.unknown.sort();
        let variables = sources.variables.iter().map(|(path, _)| path);
        let revision = sources.revisions(walk.graphs.into_iter().chain(variables));
        Params {
            param: Some(walk.params.into_values().collect()),
            unknown: walk.unknown,
            revision,
        }
    }
}

impl<'a> Walk<'a> {
    /// Adds the params of an instance and of those in it. `bound` has the names
    /// of the params that follow one of the graph that holds the instance.
    fn graph(
        &mut self,
        instance: Option<&HierarchicalName>,
        path: &'a ProjectPath,
        graph: &'a Graph,
        bound: &BTreeSet<&str>,
    ) {
        let name = |item: &str| match instance {
            Some(instance) => format!("{instance}/{item}"),
            None => item.to_owned(),
        };
        for param in &graph.params {
            // A name that is too long is an error.
            let full = HierarchicalName::new(&name(param.name()));
            let Some(full) = full.filter(|_| !bound.contains(param.name())) else {
                continue;
            };
            let kind = ParamKind::new(&param.kind);
            let param = ParamValue {
                value: self.value(&full, &kind),
                name: full.clone(),
                kind,
                doc: param.doc.clone(),
            };
            self.params.insert(full, param);
        }
        self.trail.push(path);
        self.graphs.insert(path);
        self.blocks += graph.blocks.len();
        for block in &graph.blocks {
            let BlockKind::Graph {
                reference,
                bindings,
            } = &block.kind
            else {
                continue;
            };
            let full = name(block.name());
            let target = self.sources.target(path, &reference.value);
            // The compiler refuses a recursive graph.
            let target = target.filter(|(path, graph)| {
                let is_new = !self.trail.contains(path);
                is_new && self.blocks + graph.blocks.len() <= MAX_BLOCKS
            });
            match (HierarchicalName::new(&full), target) {
                (Some(instance), Some((path, graph))) => {
                    let bound = bindings.iter().map(Binding::name).collect();
                    self.graph(Some(&instance), path, graph, &bound);
                }
                _ => self.unknown.push(full),
            }
        }
        self.trail.pop();
    }

    /// Returns the value that applies: that of the last file with one, else the
    /// default.
    fn value(&self, name: &str, kind: &ParamKind) -> Option<Origin> {
        for (path, values) in &self.variables {
            if let Some(value) = values.as_ref()?.get(name) {
                return Some(Origin::File {
                    value: match value {
                        model::ParamValue::Number(number) => number.literal().into(),
                        model::ParamValue::Bool(value) => Scalar::Bool(*value),
                    },
                    path: (*path).clone(),
                });
            }
        }
        Some(Origin::Default {
            value: kind.default(),
        })
    }
}
