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

//! Stages that the blocks of a cut return to with a paste.

mod support;

use std::collections::BTreeSet;

use nf_app::command::Command;
use nf_app::{Basis, GraphCopy, Origin, RestoredCut, Snapshot, Workspace};
use nf_core::model::{Name, Point};
use support::common::nested;
use support::{Files, Memory, apply, flat, open, texts};

const TOP: &str = "top.nfgraph";
const OUT: &str = "out.nfgraph";
/// Project file with other stages, or none.
const NONE: &str = "";
const STAGES: &str = "stage main; stage wave { include gen add; }; stage view { include show; }";

const NODES: &str = r#"block time module=elapsed { at 0 0; arg s=fast; }
block gen module=sum { at 100 0; arg s=fast; input a from="time.t"; }
block add module=sum { at 200 0; arg s=fast; input a from="gen.out"; }
block show module=show { at 300 0; arg s=fast; input in from="add.out"; }
"#;

const START: [&str; 3] = ["main: clock divide time", "wave: add gen", "view: show"];

fn files(stages: &str) -> Files {
    nested::Nested {
        lists: "graph out \"out.nfgraph\"",
        stages,
        top: &format!("{}{NODES}", nested::SOURCES),
        files: &[(OUT, &format!("schedule fast\n{NODES}"))],
    }
    .files()
}

fn start(stages: &str) -> Memory {
    open(&files(stages), flat::NAME)
}

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

/// Returns each stage with its blocks, in the order of loading.
fn stages(workspace: &Memory) -> Vec<String> {
    let project = snapshot(workspace);
    let stages = project.stages().into_iter().map(|stage| {
        let blocks: Vec<&str> = stage.blocks.iter().map(|name| name.as_str()).collect();
        format!("{}: {}", stage.name, blocks.join(" "))
    });
    stages.collect()
}

/// Returns the name of the stage of a block.
fn stage(workspace: &Memory, block: &str) -> String {
    let project = snapshot(workspace);
    let mut stages = project.stages().into_iter();
    let stage = stages.find(|stage| stage.blocks.iter().any(|name| name.as_str() == block));
    stage.expect("block exists").name.to_string()
}

fn cut(workspace: &mut Memory, path: &str, blocks: &[&str]) -> String {
    let names = blocks.iter().copied().collect();
    let copying = snapshot(workspace).cut(path, &names, &BTreeSet::new());
    let text = copying.expect("blocks exist").copy.to_text();
    let commands = blocks.iter().map(|name| Command::RemoveBlock {
        graph: path.to_owned(),
        name: Name::new(name).expect("name is valid"),
    });
    let commands: Vec<Command> = commands.collect();
    let applied = workspace.apply(Origin::User, "Cut", &commands);
    applied.expect("batch applies");
    text
}

/// Pastes a text as one step. Returns the stages that stay away.
fn paste_to(workspace: &mut Memory, path: &str, text: &str) -> Vec<String> {
    let copy = GraphCopy::parse(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let paste = snapshot(workspace).paste(path, &copy, Point { x: 0, y: 0 });
    let paste = paste.expect("paste is possible");
    let restored = paste.cut.as_ref().map(|cut| workspace.restore_cut(cut));
    let RestoredCut {
        commands,
        revisions,
        stages,
        ..
    } = restored.unwrap_or_default();
    let commands: Vec<Command> = paste.commands.into_iter().chain(commands).collect();
    let mut basis = paste.revisions;
    basis.extend(revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &commands, Basis::Complete(&basis));
    applied.expect("batch applies");
    stages.iter().map(ToString::to_string).collect()
}

fn paste(workspace: &mut Memory, text: &str) -> Vec<String> {
    paste_to(workspace, TOP, text)
}

fn edit(workspace: &mut Memory, json: &str) {
    apply(workspace, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
}

fn undo(workspace: &mut Memory) {
    workspace.undo(Origin::User).expect("step exists");
}

/// Cuts `gen`, applies batches and pastes. Returns the stage of `gen` and the lost stages.
fn between(batches: &[&str]) -> (String, Vec<String>) {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["gen"]);
    for batch in batches {
        edit(&mut workspace, batch);
    }
    let lost = paste(&mut workspace, &text);
    (stage(&workspace, "gen"), lost)
}

#[test]
fn each_block_returns_to_its_stage_in_one_step() {
    let mut workspace = start(STAGES);
    assert_eq!(stages(&workspace), START);
    let text = cut(&mut workspace, TOP, &["time", "gen"]);
    // The text proves no stage, so it names none.
    assert!(!text.contains("stage") && !text.contains("wave"), "{text}");
    let after_cut = texts(&workspace);
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    for (block, expected) in [("time", "main"), ("gen", "wave"), ("add", "wave")] {
        assert_eq!(stage(&workspace, block), expected);
    }
    undo(&mut workspace);
    assert_eq!(texts(&workspace), after_cut);

    // Under another name.
    edit(
        &mut workspace,
        r#"{"op": "add_block", "in": "top.nfgraph", "name": "gen", "module": "elapsed", "at": [0, 400]}"#,
    );
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "gen_2"), "wave");
    assert_eq!(stage(&workspace, "gen"), "main");
}

/// Without a block outside the copy that reads it, the cut has no wires.
#[test]
fn a_cut_without_readers_has_its_stage() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["add"]);
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "add"), "wave");
    let mut workspace = start("stage main; stage wave { include gen show; }");
    let text = cut(&mut workspace, TOP, &["show"]);
    assert!(!text.contains("wire "));
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "show"), "wave");
}

#[test]
fn a_stage_that_goes_with_the_cut_is_named_once() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["gen", "add", "show"]);
    let lost = paste(&mut workspace, &text);
    assert_eq!(
        lost,
        ["view (removed since cut)", "wave (removed since cut)"]
    );
    assert_eq!(stages(&workspace), ["main: add clock divide gen show time"]);

    // One stage is gone, the other one is there.
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["gen", "show"]);
    assert_eq!(paste(&mut workspace, &text), ["view (removed since cut)"]);
    assert_eq!(stage(&workspace, "gen"), "wave");
    assert_eq!(stage(&workspace, "show"), "main");
}

#[test]
fn a_renamed_stage_is_the_same() {
    let rename = |from: &str, to: &str| {
        format!(r#"{{"op": "rename_stage", "name": "{from}", "to": "{to}"}}"#)
    };
    let away = rename("wave", "first");
    let further = rename("first", "second");
    let both = format!("{away},{further}");
    let swap = format!("{away},{}", rename("view", "wave"));
    for (batches, expected) in [
        (vec![&away[..]], "first"),
        (vec![&away, &further], "second"),
        (vec![&both], "second"),
        // Another stage has the name by now.
        (vec![&swap], "first"),
    ] {
        let (stage, lost) = between(&batches);
        assert_eq!(
            (stage.as_str(), lost),
            (expected, Vec::new()),
            "{batches:?}"
        );
    }
    let (_, lost) = between(&[
        &away,
        r#"{"op": "remove_stage", "name": "first", "into": "main"}"#,
    ]);
    assert_eq!(lost, ["first (removed since cut)"]);
}

#[test]
fn a_stage_made_again_under_the_name_is_another_one() {
    let remove = r#"{"op": "remove_stage", "name": "wave", "into": "main"}"#;
    let add = r#"{"op": "add_stage", "name": "wave", "blocks": ["add"]}"#;
    let empty = r#"{"op": "set_block_stage", "blocks": ["add"], "stage": "main"}"#;
    let gone = r#"{"op": "remove_block", "in": "top.nfgraph", "name": "add"}"#;
    let other = r#"{"op": "add_stage", "name": "wave", "blocks": ["time"]}"#;
    let rename = r#"{"op": "rename_stage", "name": "view", "to": "wave"}"#;
    let batches: [&[&str]; 6] = [
        &[remove, add],
        &[&format!("{remove},{add}")],
        &[&format!("{empty},{add}")],
        &[&format!("{gone},{other}")],
        &[remove, rename],
        &[&format!("{remove},{rename}")],
    ];
    for batch in batches {
        let (stage, lost) = between(batch);
        assert_eq!(stage, "main", "{batch:?}");
        assert_eq!(lost, ["wave (changed since cut)"], "{batch:?}");
    }
    let (stage, lost) = between(&[remove]);
    assert_eq!(stage, "main");
    assert_eq!(lost, ["wave (removed since cut)"]);
}

/// The one stage without a node has the name of the project.
#[test]
fn the_stage_of_the_project_is_followed() {
    let mut workspace = start(NONE);
    let text = cut(&mut workspace, TOP, &["gen"]);
    edit(
        &mut workspace,
        r#"{"op": "add_stage", "name": "late", "blocks": ["show"]}"#,
    );
    edit(
        &mut workspace,
        r#"{"op": "move_stage", "name": "late", "before": "flat"}"#,
    );
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "gen"), "flat");
    assert_eq!(stages(&workspace)[0], "late: show");

    // The name of the project comes back with the last node.
    let mut workspace = start("stage main; stage flat { include gen add; }");
    let text = cut(&mut workspace, TOP, &["gen"]);
    edit(
        &mut workspace,
        r#"{"op": "remove_stage", "name": "flat", "into": "main"},{"op": "remove_stage", "name": "main", "into": "flat"},{"op": "add_stage", "name": "early", "blocks": ["show"], "before": "flat"}"#,
    );
    assert_eq!(paste(&mut workspace, &text), ["flat (changed since cut)"]);
    assert_eq!(stage(&workspace, "gen"), "early");
}

#[test]
fn a_block_of_the_first_stage_returns_to_it_behind_another_one() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["time", "gen"]);
    edit(
        &mut workspace,
        r#"{"op": "move_stage", "name": "wave", "before": "main"}"#,
    );
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "time"), "main");
    assert_eq!(stage(&workspace, "gen"), "wave");
}

#[test]
fn a_step_that_was_taken_back_removes_no_stage() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["gen"]);
    edit(
        &mut workspace,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "add"}"#,
    );
    assert_eq!(paste(&mut workspace, &text), ["wave (removed since cut)"]);
    undo(&mut workspace);
    undo(&mut workspace);
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "gen"), "wave");
}

/// A stage takes any number of blocks, unlike an input its wire.
#[test]
fn a_second_paste_goes_to_the_stage_as_well() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["gen"]);
    for block in ["gen", "gen_2"] {
        assert_eq!(paste(&mut workspace, &text), [""; 0]);
        assert_eq!(stage(&workspace, block), "wave");
    }
}

#[test]
fn a_copy_and_another_graph_have_no_stage() {
    let mut workspace = start(STAGES);
    let blocks = BTreeSet::from(["gen"]);
    let copy = snapshot(&workspace).copy(TOP, &blocks, &BTreeSet::new());
    let copy = copy.expect("block exists").copy.to_text();
    let text = cut(&mut workspace, TOP, &["gen"]);
    assert_eq!(paste(&mut workspace, &copy), [""; 0]);
    assert_eq!(stage(&workspace, "gen"), "main");
    let before = stages(&workspace);
    assert_eq!(paste_to(&mut workspace, OUT, &text), [""; 0]);
    assert_eq!(stages(&workspace), before);

    // From a graph below the top graph, into itself and into the top graph.
    let text = cut(&mut workspace, OUT, &["add"]);
    assert_eq!(paste_to(&mut workspace, OUT, &text), [""; 0]);
    assert_eq!(stages(&workspace), before);
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(stage(&workspace, "add_2"), "main");
    // Also not when the cut is unknown.
    let text = cut(&mut workspace, OUT, &["show"]);
    undo(&mut workspace);
    assert_eq!(paste_to(&mut workspace, OUT, &text), [""; 0]);
}

#[test]
fn a_cut_that_is_not_in_the_history_has_no_stage() {
    let unknown = ["cut not in history"];
    // The cut was taken back, also when a later step begins with its graph.
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["gen"]);
    undo(&mut workspace);
    assert_eq!(paste(&mut workspace, &text), unknown);
    assert_eq!(stage(&workspace, "gen_2"), "main");
    undo(&mut workspace);
    edit(
        &mut workspace,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "show"}"#,
    );
    assert_eq!(paste(&mut workspace, &text), unknown);
    assert_eq!(stage(&workspace, "gen_2"), "main");

    // The program was started again.
    for (stages, expected) in [(STAGES, &unknown[..]), (NONE, &[])] {
        let mut first = start(stages);
        let text = cut(&mut first, TOP, &["gen"]);
        let mut saved = files(stages);
        let after = texts(&first).into_iter();
        saved.extend(after.map(|(path, text)| (path, text.into_bytes())));
        let mut second: Memory = Workspace::open(saved, flat::NAME).expect("project opens");
        assert_eq!(paste(&mut second, &text), expected);
        assert_eq!(
            second.snapshot().map(|p| p.stages().len()),
            Some(if stages == NONE { 1 } else { 3 })
        );
    }
}

/// The user can confirm a paste after the project has changed.
#[test]
fn a_paste_for_outdated_stages_is_refused() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["time"]);
    let copy = GraphCopy::parse(&text).expect("text is valid");
    let paste = snapshot(&workspace).paste(TOP, &copy, Point { x: 0, y: 0 });
    let mut paste = paste.expect("paste is possible");
    let restored = workspace.restore_cut(&paste.cut.expect("text is a cut"));
    // The block belongs to the first stage, which is another one after the move.
    let is_stage = |command: &Command| matches!(command, Command::SetBlockStage { .. });
    assert!(!restored.commands.iter().any(is_stage));
    paste.revisions.extend(restored.revisions);
    edit(
        &mut workspace,
        r#"{"op": "move_stage", "name": "wave", "before": "main"}"#,
    );
    let basis = Basis::Complete(&paste.revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &paste.commands, basis);
    let error = applied.expect_err("stages have changed").to_string();
    assert!(error.contains("[conflict error]"), "{error}");
}

/// The names in a text prove nothing, whoever has written it.
#[test]
fn a_text_cannot_claim_a_block_of_the_cut() {
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["time"]);
    let forged = text
        .replace("block time ", "block add ")
        .replace("time.t", "add.t");
    assert_ne!(forged, text);
    assert_eq!(paste(&mut workspace, &forged), ["cut not in history"]);
    assert_eq!(stage(&workspace, "add_2"), "main");
    // The graph of the cut has no such block.
    let mut workspace = start(STAGES);
    let text = cut(&mut workspace, TOP, &["time"]);
    let forged = text
        .replace("block time ", "block ghost ")
        .replace("time.t", "ghost.t");
    assert_eq!(paste(&mut workspace, &forged), ["cut not in history"]);
}
