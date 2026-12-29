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

//! Values that a drawing shows, for a loaded project and for the files of one that does
//! not load.

use nf_core::catalog::{Factor, Quantity, Units};
use nf_core::model::{BlockKind, Graph, Named, Param, ParamValue};
use nf_layout::{ParamState, Values};

use crate::contents::{Content, Contents};
use crate::copy::values::is_equal;

/// Limit of the blocks that the search for the instances of a graph visits. Graphs that
/// instantiate each other twice have an exponential number.
const MAX_BLOCKS: usize = 100_000;

/// Instances of a graph whose values a drawing shows: those at the same place in every
/// instance of the graph `root`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope<'a> {
    /// Project path of the graph.
    pub root: &'a str,
    /// Names of the blocks from there on, joined by `/`. Empty for the graph itself.
    pub instance: &'a str,
}

/// Value of a param in the variables files.
pub(crate) enum Given<'a> {
    Value(&'a ParamValue),
    Missing,
    /// A file that can have the value is not known.
    Unknown,
}

/// Contents of the graphs together with the values of the project.
pub(crate) trait Project: Contents {
    /// Returns the top graph with its path.
    fn top(&self) -> Option<(&str, &Graph)>;
    fn units(&self) -> Option<&Units>;
    /// Returns the value that the variables files give a param by its name in the
    /// project.
    fn given(&self, name: &str) -> Given<'_>;
}

/// Param of the project that a param of an instance stands for.
pub(crate) struct Origin<'a> {
    /// Hierarchical name.
    pub(crate) name: String,
    /// Graph that declares it.
    graph: &'a Graph,
}

/// Returns the instances of the graph at `path`, as the start of the names in them:
/// empty for the top graph, else with a `/` at the end.
pub(crate) fn instances<P: Project + ?Sized>(project: &P, path: &str) -> Vec<String> {
    let Some((top, graph)) = project.top() else {
        return Vec::new();
    };
    if path == top {
        return vec![String::new()];
    }
    let mut found = Vec::new();
    let mut blocks = 0;
    // Each entry has the graphs that lead to it, which a valid project does not
    // instantiate again.
    let mut open = vec![(String::new(), graph, vec![top])];
    while let Some((prefix, graph, trail)) = open.pop() {
        blocks += graph.blocks.len();
        if blocks > MAX_BLOCKS {
            break;
        }
        let holder = trail.last().copied().unwrap_or(top);
        for block in &graph.blocks {
            if !matches!(block.kind, BlockKind::Graph { .. }) {
                continue;
            }
            let Some(Content::Graph(file, inner)) = project.content(holder, block) else {
                continue;
            };
            if trail.contains(&file) {
                continue;
            }
            let prefix = format!("{prefix}{}/", block.name());
            if file == path {
                found.push(prefix);
                continue;
            }
            let trail = trail.iter().copied().chain([file]).collect();
            open.push((prefix, inner, trail));
        }
    }
    found.sort_unstable();
    found
}

/// Follows the bindings of `param` of an instance to the param of the project. `instance`
/// has the names of the blocks from the top graph down, joined by `/`, and is empty for
/// the top graph. `None` when a block is no instance.
pub(crate) fn origin<'a, P: Project + ?Sized>(
    project: &'a P,
    instance: &str,
    param: &str,
) -> Option<Origin<'a>> {
    let (mut path, mut graph) = project.top()?;
    // Each block with the graph that holds it.
    let mut blocks = Vec::new();
    for name in instance.split('/').filter(|name| !name.is_empty()) {
        let block = graph.blocks.get(name)?;
        blocks.push((graph, block));
        let Content::Graph(inner, content) = project.content(path, block)? else {
            return None;
        };
        (path, graph) = (inner, content);
    }
    let mut param = param;
    while let Some((holder, block)) = blocks.last()
        && let BlockKind::Graph { bindings, .. } = &block.kind
        && let Some(binding) = bindings.get(param)
    {
        param = &binding.from.value;
        graph = holder;
        blocks.pop();
    }
    let names = blocks.iter().map(|(_, block)| block.name()).chain([param]);
    let name = names.collect::<Vec<_>>().join("/");
    Some(Origin { name, graph })
}

/// Values of the params of a graph in the instances of a [`Scope`].
pub(crate) struct ScopeValues<'a, P: ?Sized> {
    project: &'a P,
    /// Names of the instances, without a `/` at the end.
    instances: Vec<String>,
}

impl<'a, P: Project + ?Sized> ScopeValues<'a, P> {
    pub(crate) fn new(project: &'a P, scope: Scope<'_>) -> Self {
        let instances = instances(project, scope.root).into_iter();
        let instances = instances.map(|root| {
            let name = format!("{root}{}", scope.instance);
            name.trim_end_matches('/').to_owned()
        });
        Self {
            project,
            instances: instances.collect(),
        }
    }

    /// Returns the value that the instances have in common, each with its name for the
    /// variables files and its default.
    fn common(
        &self,
        own: &Param,
        params: impl Iterator<Item = (String, ParamValue)>,
    ) -> ParamState {
        let mut common: Option<ParamState> = None;
        for (name, default) in params {
            let state = match self.project.given(&name) {
                Given::Value(value) => ParamState::Given(value.clone()),
                Given::Missing => ParamState::Default(default),
                Given::Unknown => return ParamState::Unknown,
            };
            common = Some(match common {
                None => state,
                Some(first) => match joined(first, state) {
                    Some(state) => state,
                    None => return ParamState::Several,
                },
            });
        }
        common.unwrap_or_else(|| ParamState::Default(own.kind.default_value()))
    }
}

/// Returns the state of two instances with the same value. The value of a file wins over
/// an equal default. `None` when the values differ.
fn joined(a: ParamState, b: ParamState) -> Option<ParamState> {
    match (a, b) {
        (ParamState::Given(a), ParamState::Given(b) | ParamState::Default(b))
        | (ParamState::Default(b), ParamState::Given(a)) => {
            is_equal(&a, &b).then_some(ParamState::Given(a))
        }
        (ParamState::Default(a), ParamState::Default(b)) => {
            is_equal(&a, &b).then_some(ParamState::Default(a))
        }
        _ => None,
    }
}

impl<P: Project + ?Sized> Values for ScopeValues<'_, P> {
    fn unit(&self, quantity: &Quantity) -> String {
        // The wires of the block decide on a variable, which would read as a factor.
        let mut factors = quantity.powers();
        if factors.any(|(factor, _)| matches!(factor, Factor::Variable(_))) {
            return String::new();
        }
        let units = self.project.units();
        units.map_or_else(String::new, |units| units.symbol_of(quantity))
    }

    fn param(&self, param: &Param) -> ParamState {
        let origins = self.instances.iter().filter_map(|instance| {
            let origin = origin(self.project, instance, param.name())?;
            let name = origin.name.rsplit('/').next()?;
            let default = origin.graph.params.get(name)?.kind.default_value();
            Some((origin.name, default))
        });
        self.common(param, origins)
    }

    fn inner(&self, block: &str, param: &Param) -> ParamState {
        let default = param.kind.default_value();
        let names = self.instances.iter().map(|instance| {
            let name = match instance.as_str() {
                "" => format!("{block}/{}", param.name()),
                instance => format!("{instance}/{block}/{}", param.name()),
            };
            (name, default.clone())
        });
        self.common(param, names)
    }
}
