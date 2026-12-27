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

//! Translation of what the user does on a canvas into commands.

use egui_flowgraph::geom::{Point, RouteChange, Vec2};
use nf_app::command::{Command, Setting};
use nf_core::model::{self, Name};

use crate::picture::{ItemId, Picture, PortId, WireId};

/// Commands of one action of the user, which are one step of the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    /// Description of the step.
    pub label: String,
    pub commands: Vec<Command>,
}

/// Translates the end of a drag of `items` in the picture of the graph at the
/// project path `graph`.
///
/// Every item gets the same whole movement, so that their distances stay.
/// `routes` are the wires whose bends change. `None` when an item is not in the
/// picture, or when nothing moves by a whole unit.
pub(crate) fn move_items(
    graph: &str,
    picture: &Picture,
    items: &[ItemId],
    offset: Vec2,
    routes: &[RouteChange<WireId>],
) -> Option<Edit> {
    let offset = whole(Point::new(offset.x, offset.y));
    if offset == (model::Point { x: 0, y: 0 }) {
        return None;
    }
    let mut commands = Vec::with_capacity(items.len() + routes.len());
    for id in items {
        let block = picture.block(id)?;
        let at = model::Point {
            x: block.position.x.saturating_add(offset.x),
            y: block.position.y.saturating_add(offset.y),
        };
        commands.push(place(graph, id, &block.name, at)?);
    }
    for route in routes {
        // The file has no bends for the wire of an outport.
        let (ItemId::Block(block), PortId::Input(input)) = (&route.wire.block, &route.wire.port)
        else {
            continue;
        };
        commands.push(Command::SetVia {
            graph: graph.to_owned(),
            block: Name::new(block)?,
            input: Name::new(input)?,
            via: route.bends.iter().copied().map(whole).collect(),
        });
    }
    let label = match items {
        [ItemId::Note(_)] => "Move note".to_owned(),
        [ItemId::Block(name) | ItemId::Inport(name) | ItemId::Outport(name)] => {
            format!("Move {name}")
        }
        items => format!("Move {} items", items.len()),
    };
    Some(Edit { label, commands })
}

/// Returns the command that puts an item to `at`. A note has no name, so the
/// command names its text.
fn place(graph: &str, id: &ItemId, name: &str, at: model::Point) -> Option<Command> {
    let graph = graph.to_owned();
    Some(match id {
        ItemId::Note(note) => Command::ChangeNote {
            graph,
            note: *note,
            expect: name.to_owned(),
            text: None,
            at: Some(at),
        },
        ItemId::Block(name) => Command::MoveBlock {
            graph,
            name: Name::new(name)?,
            at,
        },
        ItemId::Inport(name) => Command::ChangeInport {
            graph,
            name: Name::new(name)?,
            quantity: Setting::Keep,
            at: Some(at),
            doc: Setting::Keep,
            index: None,
        },
        ItemId::Outport(name) => Command::ChangeOutport {
            graph,
            name: Name::new(name)?,
            from: None,
            at: Some(at),
            doc: Setting::Keep,
            index: None,
        },
    })
}

/// Rounds to whole units, halves up, so that a movement by a whole distance does
/// not change what a coordinate rounds to.
fn whole(point: Point) -> model::Point {
    let round = |value: f32| (value + 0.5).floor() as i32;
    model::Point {
        x: round(point.x),
        y: round(point.y),
    }
}

#[cfg(test)]
mod tests {
    use nf_app::command::from_json;
    use nf_core::model::{Graph, SourceFile};
    use nf_layout::{Annotations, GraphDiagram, Interface};

    use super::*;

    fn picture() -> Picture {
        let text = r#"nodeflight-graph version=1
inport u { at 0 0; }
outport y from="b.out" { at 300 5; }
block a module=gain { at 100 0; input in from="u"; }
block b module=gain { at 200 -20; input in from="a.out" { via 150 7; via 150 9; }; }
note "One" { at 0 90; }
note "Two" { at 7 95; }
"#;
        let file = SourceFile {
            name: "a.nfgraph".to_owned(),
            bytes: text.as_bytes().to_vec(),
        };
        let graph = Graph::parse(&file).unwrap_or_else(|errors| panic!("{errors:?}"));
        let diagram = GraphDiagram::new(&graph, |_| Interface::Unknown(&graph));
        Picture::new(&diagram, &Annotations::default())
    }

    fn block(name: &str) -> ItemId {
        ItemId::Block(name.into())
    }

    fn moved(items: &[ItemId], x: f32, y: f32, routes: &[RouteChange<WireId>]) -> Option<Edit> {
        move_items("g", &picture(), items, Vec2::new(x, y), routes)
    }

    #[test]
    fn a_move_places_every_kind_of_item_in_one_batch() {
        let items = [
            ItemId::Note(1),
            ItemId::Inport("u".into()),
            block("b"),
            ItemId::Outport("y".into()),
        ];
        let route = RouteChange {
            wire: WireId::new(block("b"), PortId::Input("in".into())),
            bends: vec![Point::new(160.4, 2.5), Point::new(160.5, -2.5)],
        };
        let edit = moved(&items, 10.0, -5.0, &[route]).expect("items are in the picture");
        assert_eq!(edit.label, "Move 4 items");
        let expected = r#"[
            {"op": "change_note", "in": "g", "note": 1, "expect": "Two", "at": [17, 90]},
            {"op": "change_inport", "in": "g", "name": "u", "at": [10, -5]},
            {"op": "move_block", "in": "g", "name": "b", "at": [210, -25]},
            {"op": "change_outport", "in": "g", "name": "y", "at": [310, 0]},
            {"op": "set_via", "in": "g", "block": "b", "input": "in", "via": [[160, 3], [161, -2]]}
        ]"#;
        assert_eq!(edit.commands, from_json(expected).expect("text is valid"));
    }

    /// Snapping to the middle of a block gives halves.
    #[test]
    fn items_keep_their_distances() {
        let edit = moved(&[block("a"), block("b")], 2.5, -2.5, &[]);
        let expected = r#"[
            {"op": "move_block", "in": "g", "name": "a", "at": [103, -2]},
            {"op": "move_block", "in": "g", "name": "b", "at": [203, -22]}
        ]"#;
        let commands = edit.expect("items are in the picture").commands;
        assert_eq!(commands, from_json(expected).expect("text is valid"));
    }

    #[test]
    fn labels_name_a_single_item() {
        let label = |item: ItemId| moved(&[item], 1.0, 0.0, &[]).map(|edit| edit.label);
        assert_eq!(label(block("a")).as_deref(), Some("Move a"));
        assert_eq!(label(ItemId::Note(0)).as_deref(), Some("Move note"));
    }

    #[test]
    fn a_move_without_effect_or_of_an_unknown_item_is_no_edit() {
        assert_eq!(moved(&[block("a")], 0.4, -0.5, &[]), None);
        assert_eq!(moved(&[block("a"), block("none")], 10.0, 0.0, &[]), None);
        assert_eq!(moved(&[ItemId::Note(2)], 10.0, 0.0, &[]), None);
    }
}
