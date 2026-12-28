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

//! Tags that a copy has without their label. A paste adds them to the label of the
//! same name, which only the graph of the copy has.

use std::collections::BTreeMap;

use nf_core::Shown;
use nf_core::model::{Graph, Name, SourceFile, WireReference};
use nf_kdl::{Document, Node, Text, Value};

use crate::command::NewTag;
use crate::command::json::wire_reference;

/// Name of the node of a tag.
const NODE: &str = "tag";

/// Tags by label and name.
pub(super) type LoneTags = BTreeMap<(Name, Name), NewTag>;

/// Writes the nodes, each on a line of its own.
pub(super) fn to_text(tags: &LoneTags) -> String {
    let lines = tags.iter().map(|((label, name), tag)| {
        let orient = match tag.orient {
            orient if orient == Default::default() => String::new(),
            orient => format!(" orient={orient}"),
        };
        let at = tag.at;
        format!(
            "    {NODE} \"{label}.{name}\" {{ at {} {}{orient}; }}\n",
            at.x, at.y
        )
    });
    lines.collect()
}

/// Reads the tags among the nodes and returns the other nodes. The error is a headline.
pub(super) fn read(nodes: &[Node], content: &Graph) -> Result<(LoneTags, Vec<Node>), String> {
    let is_tag = |node: &&Node| node.name().value.to_string() == NODE;
    let (nodes, others): (Vec<&Node>, Vec<&Node>) = nodes.iter().partition(is_tag);
    let mut tags = LoneTags::new();
    for node in nodes {
        let name = node.args().next().map(|name| name.value.as_text());
        let name = name.ok_or("Missing name of tag")?;
        let name = name.ok_or("Expected text for name of tag")?;
        let Some(WireReference::Output { block, output }) = wire_reference(&name) else {
            return Err(format!("Invalid tag {}", Shown(&name)));
        };
        if content.labels.get(&block).is_some() {
            return Err(format!("Unexpected tag {name}, copied label"));
        }
        let tag = place(node, &output)?;
        if tags.insert((block, output), tag).is_some() {
            return Err(format!("Duplicate tag {name}"));
        }
    }
    Ok((tags, others.into_iter().cloned().collect()))
}

/// Reads the content of a node, which is the one of a tag in a graph file.
fn place(node: &Node, name: &Name) -> Result<NewTag, String> {
    let mut node = node.clone();
    node.remove_arg(0);
    node.push_arg(Value::Text(Text::quoted(name)));
    let mut document = Document::default();
    document.nodes_mut().push(node);
    let source = document.to_source();
    let file = SourceFile {
        name: "copy.nfgraph".to_owned(),
        bytes: format!("nodeflight-graph version=1\nlabel copy {{\nat 0 0\n{source}\n}}\n")
            .into_bytes(),
    };
    let graph = Graph::parse(&file).map_err(|errors| {
        let error = errors.into_iter().next();
        error.map_or(String::new(), |error| error.headline)
    })?;
    let mut tags = graph.labels.iter().flat_map(|label| &label.tags);
    let tag = tags.next().ok_or("Missing name of tag")?;
    Ok(NewTag {
        at: tag.position,
        orient: tag.orientation,
    })
}
