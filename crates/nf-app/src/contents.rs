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

//! What the blocks of a graph instantiate, for a loaded project and for the files of
//! one that does not load.

use std::collections::BTreeMap;

use nf_core::catalog::symbol::Symbol;
use nf_core::catalog::{LinkType, Module};
use nf_core::model::{Block, Graph};
use nf_layout::{Caution, GraphDiagram, Interface};

use crate::shown::{Project, Scope, ScopeValues};
use crate::{flagged, types};

/// Blocks to name in the caution of a graph.
const NAMED: usize = 4;

/// Modules and graphs by the blocks that instantiate them.
pub(crate) trait Contents {
    /// Returns what `block` of the graph at `path` instantiates; `None` when it is not
    /// known.
    fn content(&self, path: &str, block: &Block) -> Option<Content<'_>>;
}

/// What a block instantiates.
#[derive(Clone, Copy)]
pub(crate) enum Content<'a> {
    /// Module, and the symbol of the block, if any.
    Module(&'a Module, Option<&'a Symbol>),
    /// Graph with its project path.
    Graph(&'a str, &'a Graph),
}

impl<'a> From<Content<'a>> for Interface<'a> {
    fn from(content: Content<'a>) -> Self {
        match content {
            Content::Module(module, symbol) => Self::Module(module, symbol),
            Content::Graph(_, graph) => Self::Graph(graph),
        }
    }
}

/// Returns what a user has to know about the blocks in a graph, those in its instances
/// included.
pub(crate) fn caution(contents: &dyn Contents, path: &str, graph: &Graph) -> Option<Caution> {
    let found = flagged::find(contents, path, graph);
    let cautions = found.iter().filter_map(|block| {
        let Caution { is_dangerous, text } = Caution::of_module(block.module)?;
        let names: Vec<&str> = block.path.iter().map(|name| name.as_str()).collect();
        let text = format!("{} ({}): {text}", names.join("/"), block.module.name);
        Some(Caution { is_dangerous, text })
    });
    let mut cautions: Vec<Caution> = cautions.collect();
    // The dangerous ones come first, since the list can be longer than the text.
    cautions.sort_by_key(|own| !own.is_dangerous);
    let is_dangerous = cautions.first()?.is_dangerous;
    let mut lines: Vec<String> = cautions.into_iter().map(|own| own.text).collect();
    let others = lines.len().saturating_sub(NAMED);
    if others > 0 {
        lines.truncate(NAMED);
        lines.push(format!("and {others} more"));
    }
    Some(Caution {
        is_dangerous,
        text: lines.join("\n"),
    })
}

/// Returns the diagram of a graph, as if the file at `path` had this content. A block
/// whose module or graph is not known has the ports that the graph shows. `scope` decides
/// on the values of the params.
pub(crate) fn diagram<'a, P: Project>(
    contents: &'a P,
    path: &str,
    graph: &'a Graph,
    scope: Scope<'_>,
    caution_of: impl Fn(&'a str, &'a Graph) -> Option<Caution>,
) -> GraphDiagram<'a> {
    let diagram = GraphDiagram::new(graph, |block| {
        let content = contents.content(path, block);
        content.map_or(Interface::Unknown(graph), Into::into)
    });
    let has_values = graph.blocks.iter().any(|block| !block.shown.is_empty());
    let diagram = match has_values {
        true => diagram.with_values(&ScopeValues::new(contents, scope)),
        false => diagram,
    };
    diagram.marked(
        |block| match contents.content(path, block)? {
            Content::Module(module, _) => Caution::of_module(module),
            Content::Graph(path, graph) => caution_of(path, graph),
        },
        |source| types::of_source(contents, path, graph, source) == Some(LinkType::Arming),
    )
}

/// Cautions of the graphs of a project by their paths. A graph without one is missing.
pub(crate) fn cautions<'a>(
    contents: &dyn Contents,
    graphs: impl IntoIterator<Item = (&'a str, &'a Graph)>,
) -> BTreeMap<String, Caution> {
    let found = graphs.into_iter().filter_map(|(path, graph)| {
        let caution = caution(contents, path, graph)?;
        Some((path.to_owned(), caution))
    });
    found.collect()
}
