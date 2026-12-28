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

//! Graphs of the examples, built from an empty graph with the mouse and the keyboard.

mod support;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use nf_core::model::{
    ArgumentValue, Block, BlockKind, Graph, NumericParam, ParamKind, Point, ScheduleRole, Source,
    SourceFile,
};
use support::common::projects::{model_text, project};
use support::{Editor, Place, TOP};

const EMPTY: &str = "nodeflight-graph version=1\n";

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile {
        name: path.to_owned(),
        bytes: text.as_bytes().to_vec(),
    }
}

fn parsed(path: &str, text: &str) -> Graph {
    Graph::parse(&file(path, text)).expect("graph is valid")
}

/// Relation between the graph and the window, which stays while the view does.
struct Map {
    origin: Pos2,
    scale: f32,
}

impl Map {
    /// Finds the relation with the places of two items that the file has.
    fn new(editor: &mut Editor, place: &Place, path: &str) -> Self {
        editor.save();
        let graph = parsed(path, &place.read(path));
        let blocks = graph.blocks.iter();
        let mut corners: Vec<(Pos2, Pos2)> = blocks
            .map(|block| (position(block.position), corner(editor, &block.name.value)))
            .collect();
        corners.sort_by(|a, b| (a.0.x + a.0.y).total_cmp(&(b.0.x + b.0.y)));
        let (first, last) = (corners[0], corners[corners.len() - 1]);
        let scale = (last.1 - first.1).length() / (last.0 - first.0).length();
        let origin = first.1 - first.0.to_vec2() * scale;
        Self { origin, scale }
    }

    fn on_window(&self, place: Point) -> Pos2 {
        self.origin + position(place).to_vec2() * self.scale
    }
}

fn position(place: Point) -> Pos2 {
    pos2(place.x as f32, place.y as f32)
}

fn corner(editor: &Editor, item: &str) -> Pos2 {
    editor.harness.get_by_label(item).rect().min
}

/// Changes the value of a field or a list, unless it is there already.
fn fill(editor: &mut Editor, name: &str, value: &str) {
    if editor.value(name) == value {
        return;
    }
    let node = editor.harness.get_by_label(name);
    if node.accesskit_node().role() == Role::ComboBox {
        editor.pick(name, value);
    } else {
        editor.enter(name, value);
    }
    assert_eq!(editor.value(name), value, "{name}");
}

/// Adds an item to a list of the graph and gives it a name.
fn add(editor: &mut Editor, kind: &str, name: &str) {
    editor.push(&format!("Add {kind}"));
    rename(editor, kind, kind, name);
}

fn rename(editor: &mut Editor, kind: &str, from: &str, name: &str) {
    if from != name {
        editor.enter(&format!("Name of {kind} {from}"), name);
    }
}

fn describe(editor: &mut Editor, kind: &str, name: &str, doc: Option<&String>) {
    if let Some(doc) = doc {
        fill(editor, &format!("Description of {kind} {name}"), doc);
    }
}

fn settings(editor: &mut Editor, graph: &Graph) {
    if let Some(doc) = &graph.doc {
        fill(editor, "Description", doc);
    }
    for schedule in &graph.schedules {
        let name: &str = &schedule.name.value;
        add(editor, "schedule", name);
        if let ScheduleRole::Definition { priority } = &schedule.role {
            let field = format!("Priority of schedule {name}");
            fill(editor, &field, &priority.value.to_string());
        }
        describe(editor, "schedule", name, schedule.doc.as_ref());
        editor.push(&format!("Schedule {name}"));
    }
    for param in &graph.params {
        let name: &str = &param.name.value;
        fn texts<T: ToString>(param: &NumericParam<T>) -> [String; 3] {
            let range = param.limits.as_ref().map(|limits| {
                let (min, max) = (&limits.min.value, &limits.max.value);
                format!("{} to {}", min.to_string(), max.to_string())
            });
            [
                param.quantity.value.to_string(),
                param.default.value.to_string(),
                range.unwrap_or_default(),
            ]
        }
        let ParamKind::Float(numbers) = &param.kind else {
            panic!("example has only numbers");
        };
        // The variables file of an example has a value for some.
        if editor.has("Add param of value") {
            editor.reveal("Add param of value");
            editor.click("Add param of value");
        }
        if editor.has(name) {
            editor.press(name);
            editor.settle();
        } else {
            editor.key(Modifiers::NONE, Key::Escape);
            add(editor, "param", name);
        }
        let [quantity, default, range] = texts(numbers);
        fill(editor, &format!("Quantity of param {name}"), &quantity);
        fill(editor, &format!("Default of param {name}"), &default);
        fill(editor, &format!("Range of param {name}"), &range);
        describe(editor, "param", name, param.doc.as_ref());
        editor.push(&format!("Param {name}"));
    }
}

fn blocks(editor: &mut Editor, graph: &Graph, empty: Pos2) {
    editor.menu(empty);
    editor.press("Add block from catalog");
    for block in &graph.blocks {
        let name: &str = &block.name.value;
        let BlockKind::Module(module) = &block.kind else {
            panic!("example has only modules");
        };
        let module = &module.value;
        editor.click("Search catalog");
        editor.write(module);
        editor.double_click(&format!("Block {module}"));
        // The new block is selected.
        fill(editor, "Name", name);
        arguments(editor, block);
    }
}

fn arguments(editor: &mut Editor, block: &Block) {
    for argument in &block.arguments {
        let name = &argument.name;
        let value = match &argument.value.value {
            ArgumentValue::Text(text) => text.clone(),
            ArgumentValue::Number(number) => number.to_string(),
            ArgumentValue::Bool(value) => value.to_string(),
        };
        fill(editor, &format!("Argument {name}"), &value);
    }
}

fn places(graph: &Graph) -> Vec<(String, Point)> {
    let blocks = graph.blocks.iter();
    blocks
        .map(|block| (block.name.value.to_string(), block.position))
        .collect()
}

/// Drags the items to their places.
fn arrange(editor: &mut Editor, map: &Map, places: &[(String, Point)]) {
    let is_on_grid = |place: &Point| place.x % 10 == 0 && place.y % 10 == 0;
    // The grid takes the rest of the way.
    let tolerance = |place: &Point| {
        if is_on_grid(place) {
            2.0
        } else {
            map.scale / 2.0
        }
    };
    // A block can lie on another one until that one is moved. Near its place, it can
    // stay in line with a neighbour in place of the grid.
    for round in 0..3 {
        for (name, place) in places {
            let offset = map.on_window(*place) - corner(editor, name);
            if offset.length() <= tolerance(place) {
                continue;
            }
            if round < 2 && is_on_grid(place) {
                editor.drag(name, offset);
            } else {
                let start = editor.center(name);
                drag_freely(editor, start, start + offset);
            }
        }
    }
    for (name, place) in places {
        let offset = map.on_window(*place) - corner(editor, name);
        assert!(offset.length() <= tolerance(place), "{name} {offset}");
    }
}

/// Wires the inputs. A port that its symbol puts on another side than the example goes
/// to the side of the example.
fn wires(editor: &mut Editor, place: &Place, path: &str, graph: &Graph) {
    for block in &graph.blocks {
        let name: &str = &block.name.value;
        for content in &block.inputs {
            let input: &str = &content.name.value;
            match &content.source {
                Source::Param(param) => {
                    editor.select(name);
                    editor.pick(&format!("Input {input}"), &format!("param {}", param.value));
                }
                Source::Wire { from, side, .. } => {
                    let from = from.value.to_string();
                    let start = match from.split_once('.') {
                        Some((block, output)) => format!("{block}: {output}"),
                        None => format!("{from}: {from}"),
                    };
                    let end = format!("{name}: {input}");
                    editor.drag_at(editor.center(&start), editor.center(&end));
                    editor.save();
                    let built = parsed(path, &place.read(path));
                    let block = built.blocks.get(name).expect("block is built");
                    let present = block.inputs.get(input).map(|input| &input.source);
                    if !matches!(present, Some(Source::Wire { side: own, .. }) if own == side) {
                        editor.choose(editor.center(&end), &format!("Port on side {side}"));
                    }
                }
            }
        }
    }
}

/// Moves a part of a wire from one place of the graph to another.
fn bend(editor: &mut Editor, map: &Map, from: (i32, i32), to: (i32, i32)) {
    let place = |(x, y)| map.on_window(Point { x, y });
    drag_freely(editor, place(from), place(to));
}

/// Drags without the grid and without the alignment to other items.
fn drag_freely(editor: &mut Editor, start: Pos2, end: Pos2) {
    let mut send = |event| {
        editor.harness.event_modifiers(event, Modifiers::ALT);
        editor.harness.step();
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::ALT,
    };
    send(Event::PointerMoved(start));
    send(button(start, true));
    // A short way alone is a click.
    for place in [start + vec2(0.0, 12.0), start.lerp(end, 0.5), end] {
        send(Event::PointerMoved(place));
    }
    send(button(end, false));
    editor.settle();
}

/// Checks the built graph, that every edit has an undo, and that these give the empty
/// graph back.
fn check(editor: &mut Editor, place: &Place, path: &str, example: &str) {
    editor.save();
    let model = |text: &str| model_text(&file(path, text)).expect("graph is valid");
    let built = place.read(path);
    // The comments of the example are not in the model.
    assert_eq!(built, model(example));
    while editor.is_enabled("Undo") {
        editor.press("Undo");
        editor.settle();
    }
    editor.save();
    assert_eq!(place.read(path), EMPTY);
}

fn view(editor: &mut Editor, size: Vec2) {
    editor.harness.set_size(size);
    editor.settle();
}

#[test]
fn the_top_graph_of_bench_is_built() {
    let mut files = project("bench");
    let example = String::from_utf8(files[TOP].clone()).expect("graph is a text");
    // The port of the symbol is not where the bends of the example end.
    let example = example.replace("via 680 100", "via 680 86");
    files.insert(TOP.to_owned(), EMPTY.as_bytes().to_vec());
    let place = Place::with(&files);
    let mut editor = place.start(Some(&place.path("bench.nfproj")));
    view(&mut editor, vec2(2200.0, 1100.0));
    let graph = parsed(TOP, &example);

    settings(&mut editor, &graph);
    let empty = editor.center("Fit") + vec2(-300.0, -300.0);
    blocks(&mut editor, &graph, empty);
    editor.click("Fit");
    editor.settle();
    // The blocks lie in the middle, and their places have to be on the window.
    let mut map = Map::new(&mut editor, &place, TOP);
    while map.scale > 0.4 {
        editor.click("Zoom out");
        editor.settle();
        map = Map::new(&mut editor, &place, TOP);
    }
    arrange(&mut editor, &map, &places(&graph));
    editor.click("Fit");
    editor.settle();
    let map = Map::new(&mut editor, &place, TOP);
    wires(&mut editor, &place, TOP, &graph);
    editor.click_at(map.on_window(Point { x: 500, y: 500 }));
    let [note] = graph.notes.as_slice() else {
        panic!("example has one note");
    };
    editor.push("Add note");
    editor.enter("Text of note", &note.text);
    editor.save();
    // The name of a note on the window is its text, which is smaller than the note.
    let present = parsed(TOP, &place.read(TOP)).notes[0].position;
    let offset = map.on_window(note.position) - map.on_window(present);
    let start = editor.center(&note.text);
    drag_freely(&mut editor, start, start + offset);
    // The feedback runs around the blocks at the smallest distance by itself.
    bend(&mut editor, &map, (950, 126), (950, 150));
    bend(&mut editor, &map, (1116, 125), (1200, 125));
    bend(&mut editor, &map, (704, 130), (680, 130));
    check(&mut editor, &place, TOP, &example);
}

#[test]
fn lowpass1_is_built() {
    const PATH: &str = "mine.nfgraph";
    let place = Place::new();
    // The port of the symbol is not where the bends of the example end.
    let example = place.read("lib/nf-wave/lowpass1.nfgraph");
    let example = example.replace("via 160 130", "via 120 130");
    let list = format!("graph mine \"{PATH}\"\nlibrary wave path");
    place.edit(support::PROJECT, "library wave path", &list);
    std::fs::write(place.path(PATH), EMPTY).expect("directory is writable");
    let mut editor = place.open();
    view(&mut editor, vec2(2200.0, 1100.0));
    editor.click("Graph mine");
    editor.settle();
    let graph = parsed(PATH, &example);

    settings(&mut editor, &graph);
    for port in &graph.inports {
        let name: &str = &port.name.value;
        editor.push("Add inport");
        rename(&mut editor, "inport", "in", name);
        let quantity = port
            .quantity
            .as_ref()
            .map(|quantity| quantity.value.to_string());
        let field = format!("Quantity of inport {name}");
        fill(&mut editor, &field, &quantity.unwrap_or_default());
        describe(&mut editor, "inport", name, port.doc.as_ref());
    }
    let empty = editor.center("Fit") + vec2(-300.0, -300.0);
    blocks(&mut editor, &graph, empty);
    editor.click_at(empty);
    for port in &graph.outports {
        let name: &str = &port.name.value;
        editor.pick("Add outport", &port.from.value.to_string());
        rename(&mut editor, "outport", "out", name);
        describe(&mut editor, "outport", name, port.doc.as_ref());
    }
    editor.click("Fit");
    editor.settle();
    let map = Map::new(&mut editor, &place, PATH);
    let mut places = places(&graph);
    let inports = graph
        .inports
        .iter()
        .map(|port| (port.name.value.to_string(), port.position));
    places.extend(inports);
    let outports = graph
        .outports
        .iter()
        .map(|port| (port.name.value.to_string(), port.position));
    places.extend(outports);
    arrange(&mut editor, &map, &places);
    wires(&mut editor, &place, PATH, &graph);
    // The feedback leaves at 496 and runs back at 106 by itself.
    bend(&mut editor, &map, (370, 106), (370, 130));
    bend(&mut editor, &map, (496, 100), (580, 100));
    check(&mut editor, &place, PATH, &example);
}
