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

//! The way from a problem to its item, and the marks of blocks with problems.

mod support;

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{Event, Key, Modifiers, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use nf_app::{GraphItem, Site, Workspace};
use nf_core::model::Name;
use nf_core::netlist::Directory;
use nfgui::{PanelKind, ViewCommand};
use support::common::{arming, flat};
use support::{Editor, PROJECT, Place, TOP};

const LOWPASS: &str = "lib/nf-wave/lowpass1.nfgraph";
const HARDWARE: &str = "bench.nfhw";
const VALUES: &str = "variables.nfvars";

/// Returns the text of the line with `part` in the panel Problems.
#[track_caller]
fn line(editor: &Editor, part: &str) -> String {
    let nodes = editor.harness.query_all_by_label_contains(part);
    let mut texts = nodes.filter_map(|node| {
        let node = node.accesskit_node();
        node.label().or_else(|| node.value())
    });
    let line = texts.find(|text| text.contains(": ["));
    line.unwrap_or_else(|| panic!("no problem has {part}"))
}

fn leads(editor: &Editor, part: &str) -> bool {
    let line = line(editor, part);
    let mut nodes = editor.harness.query_all_by_label(&line);
    nodes.any(|node| node.accesskit_node().role() == Role::Button)
}

/// Clicks the line with `part`.
#[track_caller]
fn follow(editor: &mut Editor, part: &str) {
    assert!(leads(editor, part), "{part} leads somewhere");
    editor.push(&line(editor, part));
}

/// Returns whether the pointer over the line with `part` shows a text.
fn tells(editor: &mut Editor, part: &str, text: &str) -> bool {
    let line = line(editor, part);
    editor.reveal(&line);
    let rect = editor.harness.get_by_label(&line).rect();
    editor.pointer(rect.left_center() + vec2(20.0, 0.0));
    editor.wait(1.0);
    editor.has_part(text)
}

fn is_in_view(editor: &Editor, item: &str) -> bool {
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    canvas.contains(editor.center(item))
}

/// Moves the graph out of the view.
fn leave(editor: &mut Editor) {
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    editor.pointer(canvas.center());
    editor.harness.event(Event::Zoom(8.0));
    editor.steps(5);
}

#[test]
fn a_problem_leads_to_its_block() {
    let place = Place::new();
    let argument = "schedule=fast frequency=1000";
    place.edit(TOP, argument, &format!("{argument} zz=3"));
    let mut editor = place.open();
    editor.select("gen");
    leave(&mut editor);
    assert!(!is_in_view(&editor, "fast_src"));
    let part = "Unknown argument zz of fast_src";
    assert!(tells(
        &mut editor,
        part,
        "Show block fast_src in system.nfgraph"
    ));
    follow(&mut editor, part);
    assert_eq!(editor.value("Name"), "fast_src");
    assert!(is_in_view(&editor, "fast_src"));

    // The graph opens when its tab is closed.
    editor.press("Close system");
    follow(&mut editor, part);
    assert_eq!(editor.value("Name"), "fast_src");
}

#[test]
fn a_key_opens_a_problem() {
    let place = Place::new();
    place.edit(TOP, "from=\"lp.out\"", "from=\"lp.none\"");
    let mut editor = place.open();
    let line = line(&editor, "Unknown");
    editor.harness.get_by_label(&line).focus();
    editor.steps(2);
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    // The wire of an unknown source is not drawn, so the block is selected.
    assert_eq!(editor.value("Name"), "filt");
}

#[test]
fn a_problem_of_an_input_leads_to_its_wire() {
    let place = Place::new();
    let stages = "output dir=\"/ext/nf\" { stage one; stage two { include gen; }; }";
    place.edit(PROJECT, "output dir=\"/ext/nf\"", stages);
    let mut editor = place.open();
    leave(&mut editor);
    follow(&mut editor, "system.nfgraph:29:5");
    assert!(editor.has("Wire"));
    assert_eq!(editor.value("Target"), "sine.in");
    // Both ends do not fit, so the target is there with the end of the wire.
    let target = editor.harness.get_by_label("sine").rect();
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    assert!(canvas.contains(target.left_center() - vec2(20.0, 0.0)));
    follow(&mut editor, "system.nfgraph:24:5");
    assert!(editor.has("Wire"));
    assert_eq!(editor.value("Target"), "lp.in");
}

#[test]
fn a_problem_of_a_list_opens_its_entry() {
    let place = Place::new();
    let slow = "schedule slow priority=2";
    place.edit(TOP, slow, &format!("{slow}\nschedule idle priority=3"));
    let mut editor = place.open();
    editor.select("gen");
    let close = ViewCommand::ClosePanel(PanelKind::Inspector);
    let closed = editor.harness.state_mut().view(close);
    closed.expect("panel is open");
    editor.settle();
    assert!(!editor.has("Priority of schedule idle"));
    follow(&mut editor, "Missing source of schedule idle");
    assert_eq!(editor.value("Priority of schedule idle"), "3");
}

/// The graph of a library shows its problems beside those of its instance.
#[test]
fn a_problem_in_a_library_shows_in_the_instance() {
    let place = Place::new();
    place.edit(LOWPASS, "default=10.0", "default=900.0");
    place.edit(LOWPASS, "from=\"rate.out\"", "from=\"rate.none\"");
    let mut editor = place.open();
    let inner = "Unknown source rate.none";
    let error = format!("error: {inner}");
    editor.pointer(editor.center("gen"));
    editor.wait(1.0);
    assert!(!editor.has_part(&error));
    editor.pointer(editor.center("lp"));
    editor.wait(1.0);
    assert!(editor.has_part(&format!("{error}, in {LOWPASS}")));

    follow(&mut editor, "Invalid value 900.0 of gain");
    assert!(editor.has("Close wave/lowpass1") && !editor.is_enabled("Graph above"));
    assert_eq!(editor.value("Default of param gain"), "900.0");

    // In the tab that shows the graph through the instance, it stays there.
    editor.press("Close wave/lowpass1");
    editor.double_click("lp");
    editor.settle();
    assert!(editor.is_enabled("Graph above"));
    follow(&mut editor, inner);
    assert!(editor.is_enabled("Graph above") && !editor.has("Close wave/lowpass1"));
    assert_eq!(editor.value("Name"), "int");
}

#[test]
fn a_problem_of_a_value_leads_to_its_param_as_the_panel_variables_does() {
    let place = Place::new();
    place.edit(VALUES, "10.0", "9999.0\nvalue \"no/x\" 1.0");
    let mut editor = place.open();
    follow(&mut editor, "Invalid value 9999.0 of lp/gain");
    let shown = |editor: &Editor| {
        let field = editor.harness.get_by_label("Value of lp/gain");
        assert!(editor.has("Instance of wave/lowpass1") && !editor.is_enabled("Graph above"));
        assert!(
            editor
                .harness
                .ctx
                .content_rect()
                .contains_rect(field.rect())
        );
        (editor.value("Name"), editor.value("Value of lp/gain"))
    };
    let expected = ("lp".to_owned(), "9999.0".to_owned());
    assert_eq!(shown(&editor), expected);
    editor.select("sine");
    let command = ViewCommand::ShowParam("lp/gain".to_owned());
    let other = editor.harness.state_mut().view(command);
    other.expect("param exists");
    editor.settle();
    assert_eq!(shown(&editor), expected);
    let part = "variables.nfvars:7:";
    assert!(!leads(&editor, part));
    assert!(tells(
        &mut editor,
        part,
        "The project does not have the param"
    ));
}

#[test]
fn a_problem_of_a_peripheral_leads_to_its_block_or_its_pins() {
    let place = Place::new();
    let mut lines = "instance=tim99_ch1".to_owned();
    for index in 0..30 {
        lines += &format!("\nperipheral spare_{index} instance=tim4_ch1");
    }
    lines += "\nperipheral spare_30 instance=tim98_ch1";
    place.edit(HARDWARE, "instance=tim4_ch1", &lines);
    let mut editor = place.open();
    follow(&mut editor, "Unknown instance tim99_ch1");
    assert_eq!(editor.value("Name"), "fast_src");
    assert!(!editor.has("Filter pins"));

    follow(&mut editor, "Unknown instance tim98_ch1");
    let is_marked = |tag: &str| {
        let label = format!("Unused {tag}");
        let line = editor.harness.query_all_by_label(&label);
        let states = line.map(|line| line.accesskit_node().toggled());
        states.collect::<Vec<_>>()
    };
    assert_eq!(is_marked("spare_30"), [Some(Toggled::True)]);
    assert_eq!(is_marked("spare_29"), [Some(Toggled::False)]);
}

#[test]
fn swapped_blocks_keep_their_problems() {
    const SLOW: &str = "block slow_src module=sch_decim {
    at 200 200
    arg schedule_in=fast schedule_out=slow decimation_factor=10 out_frequency=100
}
";
    let place = Place::new();
    place.edit(
        TOP,
        "schedule=slow every=10\n    input in from=\"gen",
        "schedule=slow zz=10\n    input in from=\"gen",
    );
    let mut editor = place.open();
    let part = "Unknown argument zz of sine";
    let before = line(&editor, part);
    // The press is for the old state, and the release for the new one. The block at the old
    // place of the problem is another one there.
    let start = editor.center(&before);
    editor.pointer(start);
    editor.button(start, true, Modifiers::NONE);
    place.edit(TOP, SLOW, "");
    place.edit(TOP, "block fast_src", &format!("{SLOW}block fast_src"));
    editor.signal();
    editor.button(start, false, Modifiers::NONE);
    editor.press("Reload");
    editor.settle();
    let after = line(&editor, part);
    assert_ne!(before, after, "the block is on another line");
    follow(&mut editor, part);
    assert_eq!(editor.value("Name"), "sine");
}

#[test]
fn a_problem_of_another_state_is_refused() {
    let place = Place::new();
    let mut editor = place.open();
    // Another reader of the same files has another state.
    let storage = Directory(place.project.path().to_owned());
    let mut workspace = Workspace::open(storage, PROJECT).expect("project opens");
    let commands =
        r#"[{"op": "move_block", "in": "system.nfgraph", "name": "sine", "at": [0, 900]}]"#;
    let commands: Vec<_> = serde_json::from_str(commands).expect("commands are valid");
    let user = nf_app::Origin::User;
    workspace
        .apply(user, "Move", &commands)
        .expect("block moves");
    let version = workspace.snapshot().expect("project loads").version();
    let site = Site::Graph {
        graph: TOP.to_owned(),
        item: GraphItem::Block(Name::new("sine").expect("name is valid")),
    };
    let command = ViewCommand::ShowSite { version, site };
    let refused = editor.harness.state_mut().view(command);
    let error = "[conflict error]: Changed project, item not shown";
    assert_eq!(refused, Err(error.to_owned()));
    editor.settle();
    assert!(!editor.has("Name"), "nothing is selected");
}

/// The last state that loaded has the items of the files that are the same.
#[test]
fn a_problem_in_a_file_that_does_not_load_leads_nowhere() {
    let place = Place::new();
    let mut editor = place.open();
    place.edit(
        TOP,
        "block sine module=print_f {",
        "block sine module=print_f { (",
    );
    editor.signal();
    editor.press("Reload");
    editor.settle();
    let part = "system.nfgraph:";
    assert!(editor.has("sine"), "the window shows the last state");
    assert!(!leads(&editor, part));
    let reason = "The window shows no state with this text of the file";
    assert!(tells(&mut editor, part, reason));

    // Without any state, the same holds.
    drop(editor);
    let mut editor = place.open();
    assert!(!leads(&editor, part));
    assert!(tells(&mut editor, part, reason));
}

#[test]
fn problems_are_counted_and_sorted() {
    let place = Place::new();
    place.edit(TOP, "from=\"lp.out\"", "from=\"lp.none\"");
    place.edit(TOP, "arg loop=fast", "arg loop=fast\n    show zz");
    let editor = place.open();
    assert!(editor.has("1 error, 0 warnings, 1 info"));
    let top = |part: &str| {
        let line = line(&editor, part);
        editor.harness.get_by_label(&line).rect().top()
    };
    // The info has the earlier line in the file.
    assert!(top("error: ") < top("info: "));
}

/// The mark is beside the block, and its text is under the pointer.
#[test]
fn a_mark_tells_the_problems_of_its_block() {
    let place = Place::new();
    place.edit(TOP, "from=\"lp.out\"", "from=\"lp.none\"");
    let mut editor = place.open();
    let headline = "error: Unknown";
    let block = editor.harness.get_by_label("filt").rect();
    let offset: Vec2 = vec2(12.0, -5.0);
    editor.pointer(block.right_top() + offset);
    editor.wait(1.0);
    let has = |editor: &Editor| {
        let mut found = editor.harness.query_all_by_label_contains(headline);
        found.any(|node| {
            let node = node.accesskit_node();
            let text = node.label().or_else(|| node.value()).unwrap_or_default();
            text.starts_with(headline)
        })
    };
    assert!(has(&editor));
    let other = editor.harness.get_by_label("sine").rect();
    editor.pointer(other.right_top() + offset);
    editor.wait(1.0);
    assert!(!has(&editor));
}

const ERROR: &str = "Does not build: 1 error";

/// The outport of the graph gets a value that its reader in the top graph does not take.
/// The wire in the graph and the one in the top graph have the error.
#[test]
fn an_error_in_another_graph_marks_the_wire_of_the_outport() {
    let part = r#"inport permit { at 0 0; }
outport same from="permit" { at 400 0; }
block source module=every { at 200 100; arg count=3; }
"#;
    let top = "block p graph=part { at 400 0; input permit from=\"gate.out\"; }
block m module=motor { at 600 0; arg schedule=fast; input armed from=\"p.same\"; }
";
    let files = arming::project(&format!("{}{top}", arming::GATE), &[("part", part)]);
    let place = Place::with(&files);
    let mut editor = place.start(Some(&place.path(flat::NAME)));
    assert!(editor.has_part("No problems"));
    editor.click("Project");
    editor.click("Graph part");
    editor.settle();
    let ends = (editor.center("source: high"), editor.center("same: same"));
    editor.drag_at(ends.0, ends.1);
    assert!(editor.has_part(ERROR));

    let error =
        "error: Expected arming for armed, found bool of p.same, expected arming_gate between";
    editor.click_at(ends.1 - vec2(12.0, 0.0));
    assert_eq!(editor.value("Target"), "outport same");
    assert!(editor.has(&format!("{error}, in top.nfgraph")));

    follow(&mut editor, "Expected arming for armed");
    assert_eq!(editor.value("Target"), "m.armed");
    assert!(editor.has(error));
    editor.undo();
    editor.settle();
    assert!(editor.has_part("No problems") && !editor.has(error));
}

#[test]
fn the_status_bar_has_the_errors_at_any_width() {
    let place = Place::new();
    place.edit(TOP, "from=\"lp.out\"", "from=\"lp.none\"");
    let mut editor = place.open();
    editor.apply(r#"[{"op":"add_note","in":"system.nfgraph","at":[0,900],"text":"Words"}]"#);
    editor.settle();
    let part = |editor: &Editor, name| editor.harness.get_by_label_contains(name).rect();
    for width in [1600.0, 720.0, 420.0, 300.0] {
        editor.harness.set_size(vec2(width, 440.0));
        editor.steps(3);
        let window = editor.harness.ctx.content_rect();
        let errors = part(&editor, ERROR);
        assert!(window.contains_rect(errors), "{width}: {errors:?}");
        for other in ["Unsaved changes", "Not connected"] {
            let other = part(&editor, other);
            assert!(other.left() < errors.left(), "{width}: {other:?}");
        }
    }
}

/// The numbers stay while the compiler runs, and do not give way to another text.
#[test]
fn the_status_bar_keeps_the_errors_during_a_check() {
    let place = Place::new();
    place.edit(TOP, "from=\"lp.out\"", "from=\"lp.none\"");
    let mut editor = place.open();
    editor.apply(r#"[{"op":"add_note","in":"system.nfgraph","at":[0,900],"text":"Words"}]"#);
    while editor.is_checking() {
        assert!(editor.has_part(ERROR));
        editor.steps(1);
    }
    assert!(editor.has_part(ERROR));
}

#[test]
fn a_project_that_does_not_load_does_not_build() {
    let place = Place::new();
    let mut editor = place.open();
    assert!(editor.has_part("No problems") && !editor.has_part("Does not build"));
    place.edit(TOP, "nodeflight-graph", "nodeflight-nothing");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert!(editor.has_part("Does not build"));
}

/// The warning of a module stays in the panel. The sign of the block tells it in the graph.
#[test]
fn a_dangerous_block_has_a_mark_for_other_problems_only() {
    let block = |name: &str, more: &str| {
        format!(
            "block {name} module=arming_always {{\n    at 440 200\n    arg schedule=slow{more}\n}}\n"
        )
    };
    let text = "warning: ";
    for (more, has_mark) in [("", false), (" zz=1", true)] {
        let place = Place::new();
        let nodes = place.read(TOP) + &block("permit", more);
        std::fs::write(place.path(TOP), nodes).expect("file is writable");
        let mut editor = place.open();
        editor.pointer(editor.center("permit"));
        editor.wait(1.0);

        let mut found = editor.harness.query_all_by_label_contains("permit: module");
        let label = found.next().and_then(|node| {
            let node = node.accesskit_node();
            node.label().or_else(|| node.value())
        });
        let label = label.expect("block has a text");
        assert_eq!(
            label.contains("error: Unknown argument zz"),
            has_mark,
            "{label}"
        );
        assert!(!label.contains(text), "{label}");
        drop(found);
        follow(&mut editor, "[module warning]: permit uses arming_always");
        assert_eq!(editor.value("Name"), "permit");
    }
}
