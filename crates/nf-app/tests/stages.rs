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

//! Commands for the stages of the netlist.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use nf_app::command::{BlocksOfStage, Command, RemovedStage, from_json, to_json};
use nf_app::{Basis, Origin, Revisions};
use nf_core::format::Format;
use nf_core::model::{SourceFile, canonical};
use support::common::Random;
use support::{
    Files, Memory, apply, commands, flat, levels, open, open_for_ai, projects, text, texts,
};

const SERVO: &str = "servo-wave.nfproj";
const HIDDEN: &str = "[access error]: Cannot apply command, hidden file involved";

/// Stages in the order of loading, each with its blocks. Works without the code
/// under test, from the rules of the file format.
type Stages = Vec<(String, BTreeSet<String>)>;

fn stages(workspace: &Memory) -> Stages {
    let project = workspace.loaded().expect("project loads");
    let content = project.project().content();
    let blocks = project.top().content().blocks.iter();
    let mut rest: BTreeSet<String> = blocks.map(|b| b.name.value.to_string()).collect();
    let mut found: Stages = Vec::new();
    for stage in &content.output.stages {
        let include = stage.include.iter().flat_map(|include| &include.blocks);
        let include: BTreeSet<String> = include.map(|block| block.value.to_string()).collect();
        rest.retain(|block| !include.contains(block));
        found.push((stage.name.value.to_string(), include));
    }
    if found.is_empty() {
        found.push((content.name.value.to_string(), BTreeSet::new()));
    }
    found[0].1 = rest;
    found
}

fn shown(stages: &Stages) -> Vec<String> {
    let lines = stages.iter().map(|(name, blocks)| {
        let blocks: Vec<&str> = blocks.iter().map(String::as_str).collect();
        format!("{name}: {}", blocks.join(" "))
    });
    lines.collect()
}

fn servo() -> Memory {
    open(&projects::servo_wave(), SERVO)
}

/// Returns the `output` node with its comments, the part of the file that the
/// commands change.
fn output(workspace: &Memory, name: &str) -> String {
    let text = text(workspace, name);
    let start = text.find("\noutput").expect("project has an output") + 1;
    let end = text[start..].find("\n}\n").map(|at| start + at + 3);
    let line = text[start..].find('\n').map(|at| start + at + 1);
    let is_block = text[start..]
        .lines()
        .next()
        .is_some_and(|l| l.ends_with('{'));
    let end = if is_block { end } else { line };
    text[start..end.unwrap_or(text.len())].to_owned()
}

/// Applies a command, checks the result, and that undo and redo restore the
/// bytes.
#[track_caller]
fn assert_stages(workspace: &mut Memory, json: &str, expected: &[&str]) {
    let before = texts(workspace);
    apply(workspace, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
    let after = texts(workspace);
    assert_eq!(shown(&stages(workspace)), expected, "{json}");
    if after != before {
        workspace.undo(Origin::User).expect("step can be undone");
        assert_eq!(texts(workspace), before, "{json}");
        workspace.redo(Origin::User).expect("step can be redone");
        assert_eq!(texts(workspace), after, "{json}");
    }
}

#[track_caller]
fn assert_error(workspace: &mut Memory, json: &str, expected: &str) {
    let before = texts(workspace);
    let error = apply(workspace, Origin::User, json).expect_err(json);
    assert_eq!(error, expected, "{json}");
    assert_eq!(texts(workspace), before, "{json}");
}

#[test]
fn each_command_keeps_the_stage_of_the_other_blocks() {
    let mut w = servo();
    assert_stages(
        &mut w,
        r#"{"op": "add_stage", "name": "view", "blocks": ["servo_2"], "before": "wave"}"#,
        &[
            "sensors: accel_map decim motion",
            "view: servo_2",
            "wave: gen servo_1",
        ],
    );
    let expected = "output dir=\"/ext/nf\" {
    stage sensors
    stage view {
        include servo_2
    }
    stage wave {
        include gen servo_1
    }
}
";
    assert_eq!(output(&w, SERVO), expected);
    assert_stages(
        &mut w,
        r#"{"op": "move_stage", "name": "view", "before": null}"#,
        &[
            "sensors: accel_map decim motion",
            "wave: gen servo_1",
            "view: servo_2",
        ],
    );
    assert_stages(
        &mut w,
        r#"{"op": "rename_stage", "name": "view", "to": "Display"}"#,
        &[
            "sensors: accel_map decim motion",
            "wave: gen servo_1",
            "Display: servo_2",
        ],
    );
    // Another case of its own name is free.
    assert_stages(
        &mut w,
        r#"{"op": "rename_stage", "name": "Display", "to": "display"}"#,
        &[
            "sensors: accel_map decim motion",
            "wave: gen servo_1",
            "display: servo_2",
        ],
    );
    assert_stages(
        &mut w,
        r#"{"op": "set_block_stage", "blocks": ["accel_map", "servo_1"], "stage": "display"}"#,
        &[
            "sensors: decim motion",
            "wave: gen",
            "display: accel_map servo_1 servo_2",
        ],
    );
    assert_stages(
        &mut w,
        r#"{"op": "remove_stage", "name": "display", "into": "sensors"}"#,
        &[
            "sensors: accel_map decim motion servo_1 servo_2",
            "wave: gen",
        ],
    );
}

#[test]
fn another_first_stage_gives_the_former_one_an_include() {
    let mut w = servo();
    assert_stages(
        &mut w,
        r#"{"op": "move_stage", "name": "wave", "before": "sensors"}"#,
        &[
            "wave: gen servo_1",
            "sensors: accel_map decim motion servo_2",
        ],
    );
    let expected = "output dir=\"/ext/nf\" {
    stage wave
    stage sensors {
        include accel_map decim motion servo_2
    }
}
";
    assert_eq!(output(&w, SERVO), expected);
    // There and back gives the first text.
    assert_stages(
        &mut w,
        r#"{"op": "move_stage", "name": "wave", "before": null}"#,
        &[
            "sensors: accel_map decim motion servo_2",
            "wave: gen servo_1",
        ],
    );
    assert_eq!(text(&w, SERVO), text(&servo(), SERVO));
    assert_stages(
        &mut w,
        r#"{"op": "add_stage", "name": "clock", "blocks": ["decim", "gen"], "before": "sensors"}"#,
        &[
            "clock: decim gen",
            "sensors: accel_map motion servo_2",
            "wave: servo_1",
        ],
    );
    // The next stage takes the blocks of the first one.
    assert_stages(
        &mut w,
        r#"{"op": "remove_stage", "name": "clock", "into": "sensors"}"#,
        &[
            "sensors: accel_map decim gen motion servo_2",
            "wave: servo_1",
        ],
    );
    // Without blocks, a new first stage takes the blocks that come later.
    assert_stages(
        &mut w,
        r#"{"op": "add_stage", "name": "base", "before": "sensors"}"#,
        &[
            "base: ",
            "sensors: accel_map decim gen motion servo_2",
            "wave: servo_1",
        ],
    );
    assert_stages(
        &mut w,
        r#"{"op": "add_block", "in": "system.nfgraph", "name": "new", "module": "sch_decim", "at": [0, 0]}"#,
        &[
            "base: new",
            "sensors: accel_map decim gen motion servo_2",
            "wave: servo_1",
        ],
    );
}

#[test]
fn a_stage_goes_with_its_last_block() {
    let mut w = servo();
    assert_stages(
        &mut w,
        r#"{"op": "set_block_stage", "blocks": ["gen", "servo_1"], "stage": "sensors"}"#,
        &["sensors: accel_map decim gen motion servo_1 servo_2"],
    );
    let mut w = servo();
    assert_stages(
        &mut w,
        r#"{"op": "add_stage", "name": "other", "blocks": ["gen", "servo_1"], "before": "wave"}"#,
        &[
            "sensors: accel_map decim motion servo_2",
            "other: gen servo_1",
        ],
    );
    // The first stage stays without blocks, but not in another place.
    let all = r#"["accel_map", "decim", "motion", "servo_2"]"#;
    assert_stages(
        &mut w,
        &format!(r#"{{"op": "set_block_stage", "blocks": {all}, "stage": "other"}}"#),
        &[
            "sensors: ",
            "other: accel_map decim gen motion servo_1 servo_2",
        ],
    );
    let missing = "[edit error]: Missing block in stage sensors";
    for json in [
        r#"{"op": "move_stage", "name": "sensors", "before": null}"#,
        r#"{"op": "move_stage", "name": "other", "before": "sensors"}"#,
        r#"{"op": "add_stage", "name": "new", "blocks": ["gen"], "before": "sensors"}"#,
    ] {
        assert_error(&mut w, json, missing);
    }
    // A new first stage with every block of the former one.
    assert_stages(
        &mut servo(),
        &format!(r#"{{"op": "add_stage", "name": "new", "blocks": {all}, "before": "sensors"}}"#),
        &["new: accel_map decim motion servo_2", "wave: gen servo_1"],
    );
}

#[test]
fn the_stage_without_a_node_is_like_any_other() {
    let bench = || open(&projects::project("bench"), "bench.nfproj");
    let mut w = bench();
    let first = text(&w, "bench.nfproj");
    let [(name, blocks)] = &stages(&w)[..] else {
        panic!("project has one stage");
    };
    let name = name.clone();
    let shown = |blocks: &BTreeSet<String>, without: &str| {
        let blocks = blocks.iter().filter(|block| *block != without);
        blocks.cloned().collect::<Vec<_>>().join(" ")
    };
    let (all, others) = (shown(blocks, ""), shown(blocks, "lp"));

    // Commands without effect add no node.
    for json in [
        format!(r#"{{"op": "rename_stage", "name": "{name}", "to": "{name}"}}"#),
        format!(r#"{{"op": "move_stage", "name": "{name}", "before": null}}"#),
        format!(r#"{{"op": "move_stage", "name": "{name}", "before": "{name}"}}"#),
        format!(r#"{{"op": "set_block_stage", "blocks": ["lp"], "stage": "{name}"}}"#),
    ] {
        assert_stages(&mut w, &json, &[&format!("{name}: {all}")]);
        assert_eq!(text(&w, "bench.nfproj"), first, "{json}");
    }
    assert_error(
        &mut w,
        &format!(r#"{{"op": "remove_stage", "name": "{name}"}}"#),
        &format!("[edit error]: Cannot remove stage {name}, only stage"),
    );
    assert_error(
        &mut w,
        &format!(
            r#"{{"op": "add_stage", "name": "{}", "blocks": ["lp"]}}"#,
            name.to_uppercase()
        ),
        &format!("[edit error]: Duplicate stage {}", name.to_uppercase()),
    );

    assert_stages(
        &mut w,
        r#"{"op": "add_stage", "name": "low", "blocks": ["lp"]}"#,
        &[&format!("{name}: {others}"), "low: lp"],
    );
    let netlists = |w: &Memory| -> BTreeMap<String, Vec<u8>> {
        // The manifest has the digest of the project file.
        let files = w.compile().expect("project compiles").files.into_iter();
        let files = files.filter(|file| file.name.ends_with(".nfnet"));
        files.map(|file| (file.name, file.bytes)).collect()
    };
    let compiled = netlists(&bench());
    // The one node that stays means the same as none, and goes with a removal.
    assert_stages(
        &mut w,
        &format!(r#"{{"op": "remove_stage", "name": "low", "into": "{name}"}}"#),
        &[&format!("{name}: {all}")],
    );
    assert_eq!(
        output(&w, "bench.nfproj"),
        format!("output dir=\"/ext/nf\" {{\n    stage {name}\n}}\n")
    );
    assert_eq!(netlists(&w), compiled);
    assert_stages(
        &mut w,
        &format!(r#"{{"op": "remove_stage", "name": "{name}"}}"#),
        &[&format!("{name}: {all}")],
    );
    assert_eq!(text(&w, "bench.nfproj"), first);

    // A rename leaves the name of the project.
    assert_stages(
        &mut w,
        &format!(r#"{{"op": "rename_stage", "name": "{name}", "to": "other"}}"#),
        &[&format!("other: {all}")],
    );
    assert!(text(&w, "bench.nfproj").contains(&format!("\nname {name}\n")));
    assert_stages(
        &mut bench(),
        &format!(r#"{{"op": "add_stage", "name": "low", "blocks": ["lp"], "before": "{name}"}}"#),
        &["low: lp", &format!("{name}: {others}")],
    );
}

#[test]
fn a_command_that_breaks_a_rule_is_refused() {
    for (json, expected) in [
        (
            r#""op": "add_stage", "name": "a""#,
            "Missing block in stage a",
        ),
        (
            r#""op": "add_stage", "name": "a", "before": "wave""#,
            "Missing block in stage a",
        ),
        (
            r#""op": "add_stage", "name": "WAVE", "blocks": ["motion"]"#,
            "Duplicate stage WAVE",
        ),
        (
            r#""op": "add_stage", "name": "a", "blocks": ["none"]"#,
            "Unknown block none",
        ),
        (
            r#""op": "add_stage", "name": "a", "blocks": ["gen", "gen"]"#,
            "Duplicate block gen in blocks",
        ),
        (
            r#""op": "add_stage", "name": "a", "blocks": ["gen"], "before": "Wave""#,
            "Unknown stage Wave",
        ),
        (
            r#""op": "add_stage", "name": "Main", "blocks": ["gen"]"#,
            "Invalid change of servo-wave.nfproj, Invalid stage name Main",
        ),
        (
            r#""op": "add_stage", "name": "a2345678901234567890123456789012", "blocks": ["gen"]"#,
            "Invalid change of servo-wave.nfproj, Invalid stage name a2345678901234567890123456789012",
        ),
        (r#""op": "remove_stage", "name": "a""#, "Unknown stage a"),
        // The project has nodes, so its name is no stage.
        (
            r#""op": "remove_stage", "name": "servo_wave""#,
            "Unknown stage servo_wave",
        ),
        (
            r#""op": "move_stage", "name": "a", "before": null"#,
            "Unknown stage a",
        ),
        (
            r#""op": "move_stage", "name": "wave", "before": "a""#,
            "Unknown stage a",
        ),
        (
            r#""op": "rename_stage", "name": "a", "to": "b""#,
            "Unknown stage a",
        ),
        (
            r#""op": "rename_stage", "name": "wave", "to": "Sensors""#,
            "Duplicate stage Sensors",
        ),
        (
            r#""op": "rename_stage", "name": "wave", "to": "vars""#,
            "Invalid change of servo-wave.nfproj, Invalid stage name vars",
        ),
        (
            r#""op": "set_block_stage", "blocks": [], "stage": "wave""#,
            "Missing block in blocks",
        ),
        (
            r#""op": "set_block_stage", "blocks": ["gen", "none"], "stage": "wave""#,
            "Unknown block none",
        ),
        (
            r#""op": "set_block_stage", "blocks": ["gen", "gen"], "stage": "wave""#,
            "Duplicate block gen in blocks",
        ),
        (
            r#""op": "set_block_stage", "blocks": ["gen"], "stage": "a""#,
            "Unknown stage a",
        ),
    ] {
        let expected = format!("[edit error]: {expected}");
        assert_error(&mut servo(), &format!("{{{json}}}"), &expected);
    }
    let error = from_json(r#"[{"op": "move_stage", "name": "a"}]"#).expect_err("field is missing");
    let headline = error.headline();
    assert!(headline.starts_with("Missing field `before`"), "{headline}");
}

#[test]
fn a_project_has_at_most_13_stages() {
    let mut w = servo();
    let blocks = (0..12).map(|index| {
        format!(
            r#"{{"op": "add_block", "in": "system.nfgraph", "name": "b{index}", "module": "sch_decim", "at": [0, 0]}},
               {{"op": "add_stage", "name": "s{index}", "blocks": ["b{index}"]}}"#
        )
    });
    let blocks: Vec<String> = blocks.collect();
    let batch = |count: usize| commands(&format!("[{}]", blocks[..count].join(", ")));
    let error = w.apply(Origin::User, "Test", &batch(12));
    let expected = "[edit error]: Invalid change of servo-wave.nfproj, Expected at most 13 stages, found 14, command 23";
    assert_eq!(
        error.map_err(|e| e.to_string()).err().as_deref(),
        Some(expected)
    );
    let applied = w.apply(Origin::User, "Test", &batch(11));
    applied.expect("13 stages are valid");
    assert_eq!(stages(&w).len(), 13);
}

/// A project with errors in its stages can be mended.
#[test]
fn a_file_with_wrong_stages_can_be_mended() {
    let with = |stages: &str| {
        let mut files = levels();
        let old = "stage first; stage second { include view; }";
        projects::edit(&mut files, flat::NAME, old, stages);
        let w = open(&files, flat::NAME);
        assert!(w.compile().is_err(), "{stages}");
        w
    };
    // The first stage has the blocks that it names, too.
    let mut w = with("stage first { include solo; }; stage second { include view; }");
    let json = r#"{"op": "move_stage", "name": "second", "before": "first"}"#;
    apply(&mut w, Origin::User, json).expect("command applies");
    let expected = ["second: view", "first: clock divide one solo sum two"];
    assert_eq!(shown(&stages(&w)), expected);
    // `view` reads a later stage now, but the nodes are right.
    let errors = w.diagnostics();
    assert!(!errors.iter().any(|d| d.headline.contains("include")));

    let mut w = with("stage first { include solo; }; stage second { include view; }");
    let json = r#"{"op": "set_block_stage", "blocks": ["solo"], "stage": "second"}"#;
    apply(&mut w, Origin::User, json).expect("command applies");
    let line = "stage first; stage second { include view solo; }\n";
    assert!(
        text(&w, flat::NAME).contains(line),
        "{}",
        text(&w, flat::NAME)
    );

    // A stage without blocks stays until a command is about it.
    let mut w = with("stage first; stage second { include view; }; stage main");
    let json = r#"{"op": "set_block_stage", "blocks": ["view"], "stage": "first"}"#;
    apply(&mut w, Origin::User, json).expect("command applies");
    let names: Vec<_> = stages(&w).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["first", "main"]);
    let json = r#"{"op": "set_block_stage", "blocks": ["view"], "stage": "main"}"#;
    apply(&mut w, Origin::User, json).expect("command applies");
    let json = r#"{"op": "rename_stage", "name": "main", "to": "last"}"#;
    apply(&mut w, Origin::User, json).expect("command applies");
    assert!(w.compile().is_ok(), "{:?}", w.diagnostics());
}

/// A name that a stage of the board has is an error of the compiler. A rename
/// is refused, as other renames that end a netlist.
#[test]
fn a_name_of_the_board_is_no_new_name() {
    let mut w = servo();
    let compiled = w.compile().expect("project compiles");
    assert!(compiled.files.iter().any(|file| file.name == "wave.nfnet"));
    let defaults = text_of(&projects::servo_wave(), "catalog/int/defaults.nfnet");
    let begin = defaults.lines().find(|line| line.starts_with("begin "));
    let name = begin.and_then(|line| line.split(' ').nth(1));
    let name = name.expect("defaults have a stage");
    assert_error(
        &mut w,
        &format!(r#"{{"op": "rename_stage", "name": "wave", "to": "{name}"}}"#),
        &format!("[edit error]: Cannot rename stage wave, Duplicate stage {name}"),
    );
    let add = format!(r#"{{"op": "add_stage", "name": "{name}", "blocks": ["gen"]}}"#);
    apply(&mut w, Origin::User, &add).expect("compiler reports the name");
    assert!(w.compile().is_err());
}

fn text_of(files: &Files, path: &str) -> String {
    String::from_utf8(files[path].clone()).expect("file is UTF-8")
}

const COMMENTED: &str = "output dir=\"/ext/nf\" {
    // Sensors
    stage sensors // first
    // Wave
    stage wave { // open
        // Both
        include gen servo_1 // pair
    }
    // End
}
";

#[test]
fn comments_stay_with_their_stage() {
    let mut files = projects::servo_wave();
    let old = text_of(&files, SERVO);
    let start = old.find("\noutput").expect("project has an output") + 1;
    let new = format!("{}{COMMENTED}", &old[..start]);
    files.insert(SERVO.to_owned(), new.into_bytes());
    let mut w = open(&files, SERVO);
    assert_stages(
        &mut w,
        r#"{"op": "move_stage", "name": "wave", "before": "sensors"}"#,
        &[
            "wave: gen servo_1",
            "sensors: accel_map decim motion servo_2",
        ],
    );
    let expected = "output dir=\"/ext/nf\" {
    // Wave
    // Both
    // pair
    stage wave { // open
    }
    // Sensors
    stage sensors {
        include accel_map decim motion servo_2
    } // first
    // End
}
";
    assert_eq!(output(&w, SERVO), expected);
    assert_stages(
        &mut w,
        r#"{"op": "rename_stage", "name": "sensors", "to": "base"}"#,
        &["wave: gen servo_1", "base: accel_map decim motion servo_2"],
    );
    assert!(output(&w, SERVO).contains("    // Sensors\n    stage base {\n"));
}

/// A file with several stages in a line, which is not canonical.
#[test]
fn a_file_that_is_not_canonical_keeps_its_layout() {
    let mut w = open(&levels(), flat::NAME);
    assert_stages(
        &mut w,
        r#"{"op": "set_block_stage", "blocks": ["solo"], "stage": "second"}"#,
        &["first: clock divide one sum two", "second: solo view"],
    );
    let stage = "stage first; stage second { include view solo; }\n";
    assert!(text(&w, flat::NAME).contains(stage));
    assert_stages(
        &mut w,
        r#"{"op": "move_stage", "name": "first", "before": null}"#,
        &["second: solo view", "first: clock divide one sum two"],
    );
}

#[test]
fn a_batch_adds_a_block_to_a_stage_in_one_step() {
    let mut w = servo();
    let before = texts(&w);
    let add = r#"{"op": "add_block", "in": "system.nfgraph", "name": "slow", "module": "sch_decim", "at": [0, 0],
        "arg": {"schedule_in": "pid", "schedule_out": "log", "decimation_factor": 4, "out_frequency": 1000}}"#;
    let batch = commands(&format!(
        r#"[{{"op": "add_schedule", "in": "system.nfgraph", "name": "log", "priority": 1}},
            {add},
            {{"op": "add_stage", "name": "log", "blocks": ["slow"]}},
            {{"op": "rename_block", "in": "system.nfgraph", "name": "slow", "to": "divide"}},
            {{"op": "rename_stage", "name": "log", "to": "trace"}},
            {{"op": "set_block_stage", "blocks": ["servo_2"], "stage": "trace"}}]"#
    ));
    w.apply(Origin::User, "Test", &batch)
        .expect("batch applies");
    let expected = [
        "sensors: accel_map decim motion",
        "wave: gen servo_1",
        "trace: divide servo_2",
    ];
    assert_eq!(shown(&stages(&w)), expected);
    assert!(w.compile().is_ok(), "{:?}", w.diagnostics());
    assert_eq!(w.undo_steps().count(), 1);
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(texts(&w), before);

    // The block comes after the command that names it.
    let batch = commands(&format!(
        r#"[{{"op": "set_block_stage", "blocks": ["slow"], "stage": "wave"}}, {add}]"#
    ));
    let error = w.apply(Origin::User, "Test", &batch).expect_err("no block");
    let expected = "[edit error]: Unknown block slow, command 0";
    assert_eq!(error.to_string(), expected);
    assert_eq!(texts(&w), before);
}

/// Returns the names of the blocks in the `mod` lines of each stage file.
fn compiled(workspace: &Memory) -> BTreeMap<String, BTreeSet<String>> {
    let compiled = workspace.compile();
    let compiled = compiled.unwrap_or_else(|errors| panic!("{errors:?}"));
    let files = compiled.files.iter().filter(|f| f.name.ends_with(".nfnet"));
    let files = files.filter(|f| !["main.nfnet", "vars.nfnet"].contains(&f.name.as_str()));
    let stages = files.map(|file| {
        let text = String::from_utf8_lossy(&file.bytes).into_owned();
        let lines = text.lines().filter_map(|line| line.strip_prefix("mod "));
        // The instance of a graph stands for its blocks.
        let blocks = lines.filter_map(|line| line.split([' ', '/']).next());
        let blocks = blocks.map(str::to_owned).collect();
        (file.name.trim_end_matches(".nfnet").to_owned(), blocks)
    });
    stages.collect()
}

fn loaded_files(workspace: &Memory) -> Vec<String> {
    let compiled = workspace.compile().expect("project compiles");
    let main = compiled.files.iter().find(|f| f.name == "main.nfnet");
    let text = String::from_utf8_lossy(&main.expect("netlist has main").bytes).into_owned();
    let paths = text
        .lines()
        .filter_map(|line| line.strip_prefix("inc /ext/nf/"));
    paths.map(str::to_owned).collect()
}

#[test]
fn the_netlist_has_the_stages() {
    let mut w = servo();
    let assert_compiled = |w: &Memory| {
        let expected: BTreeMap<_, _> = stages(w).into_iter().collect();
        assert_eq!(compiled(w), expected);
        let names = stages(w)
            .into_iter()
            .map(|(name, _)| format!("{name}.nfnet"));
        let expected: Vec<_> = ["vars.nfnet".to_owned()].into_iter().chain(names).collect();
        assert_eq!(loaded_files(w), expected);
    };
    assert_compiled(&w);
    for json in [
        r#"{"op": "add_stage", "name": "view", "blocks": ["accel_map", "servo_2"], "before": "wave"}"#,
        r#"{"op": "move_stage", "name": "wave", "before": "view"}"#,
        r#"{"op": "rename_stage", "name": "sensors", "to": "base"}"#,
        r#"{"op": "add_stage", "name": "source", "blocks": ["motion"], "before": "base"}"#,
        r#"{"op": "set_block_stage", "blocks": ["accel_map"], "stage": "source"}"#,
        r#"{"op": "remove_stage", "name": "source", "into": "base"}"#,
        r#"{"op": "remove_stage", "name": "wave", "into": "base"}"#,
    ] {
        apply(&mut w, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
        assert_compiled(&w);
    }
    // The order of the graph is a matter of the compiler.
    let json = r#"{"op": "move_stage", "name": "view", "before": "base"}"#;
    apply(&mut w, Origin::User, json).expect("command applies");
    let errors = w.compile().expect_err("view reads a later stage");
    assert!(errors.iter().any(|e| e.code == "stage error"), "{errors:?}");
}

fn ai(level: &str) -> Memory {
    let ai = format!("ai default=edit {{ level {level}; }}");
    open_for_ai(&projects::servo_wave(), SERVO, &ai)
}

/// Commands that all apply for the user, with whether they need the blocks of
/// the top graph.
const EACH: [(&str, bool); 8] = [
    (
        r#"{"op": "add_stage", "name": "a", "blocks": ["motion"]}"#,
        true,
    ),
    (
        r#"{"op": "add_stage", "name": "a", "before": "sensors"}"#,
        true,
    ),
    (
        r#"{"op": "move_stage", "name": "wave", "before": "sensors"}"#,
        true,
    ),
    (
        r#"{"op": "set_block_stage", "blocks": ["gen"], "stage": "sensors"}"#,
        true,
    ),
    (
        r#"{"op": "remove_stage", "name": "wave", "into": "sensors"}"#,
        false,
    ),
    (
        r#"{"op": "remove_stage", "name": "sensors", "into": "wave"}"#,
        true,
    ),
    (
        r#"{"op": "remove_stage", "name": "wave", "delete": ["gen", "servo_1"]}"#,
        true,
    ),
    (
        r#"{"op": "rename_stage", "name": "wave", "to": "a"}"#,
        false,
    ),
];

#[test]
fn an_ai_client_needs_the_access_to_the_project_file() {
    // Neither error tells whether the name exists.
    let unknown = [
        r#"{"op": "remove_stage", "name": "none"}"#,
        r#"{"op": "set_block_stage", "blocks": ["none"], "stage": "none"}"#,
    ];
    let read = "[access error]: Cannot change servo-wave.nfproj, level read";
    let each = EACH.map(|(json, _)| json);
    for json in each.into_iter().chain(unknown) {
        let mut w = ai("\"servo-wave.nfproj\" off");
        let before = texts(&w);
        assert_eq!(
            apply(&mut w, Origin::Ai, json).err().as_deref(),
            Some(HIDDEN),
            "{json}"
        );
        assert_eq!(texts(&w), before, "{json}");
    }
    for json in each {
        let mut w = ai("\"servo-wave.nfproj\" read");
        assert_eq!(
            apply(&mut w, Origin::Ai, json).err().as_deref(),
            Some(read),
            "{json}"
        );
        // The graph itself does not change, unless its blocks go.
        let mut w = ai("\"system.nfgraph\" read");
        let result = apply(&mut w, Origin::Ai, json);
        let graph = "[access error]: Cannot change system.nfgraph, level read";
        let expected = json.contains("delete").then_some(graph);
        assert_eq!(result.err().as_deref(), expected, "{json}");
        assert!(text(&w, SERVO).contains("\nai default=edit {"));
    }
}

/// The names of the blocks of a hidden graph reach neither an error nor the
/// project file.
#[test]
fn a_hidden_top_graph_keeps_its_blocks() {
    let unknown = (
        r#"{"op": "set_block_stage", "blocks": ["none"], "stage": "wave"}"#,
        true,
    );
    let empty = (
        r#"{"op": "remove_stage", "name": "wave", "delete": []}"#,
        true,
    );
    for (json, needs_blocks) in EACH.into_iter().chain([unknown, empty]) {
        let mut w = ai("\"system.nfgraph\" off");
        let result = apply(&mut w, Origin::Ai, json);
        let expected = needs_blocks.then_some(HIDDEN);
        assert_eq!(result.err().as_deref(), expected, "{json}");
        assert!(!text(&w, SERVO).contains("motion"), "{json}");
    }
}

#[test]
fn a_command_goes_with_the_revisions_of_what_it_names() {
    let edit = "ai default=edit";
    let open = |files: &Files| open_for_ai(files, SERVO, edit);
    let files = projects::servo_wave();
    let revisions = |w: &Memory, paths: &[&str]| -> Revisions {
        let view = w.view(Origin::Ai).expect("access is on");
        let paths = paths.iter().map(|path| {
            let revision = view.revision(path).expect("file is visible");
            ((*path).to_owned(), revision)
        });
        paths.collect()
    };
    let run = |w: &mut Memory, json: &str, revisions: &Revisions| {
        let batch = commands(&format!("[{json}]"));
        let applied = w.apply_from(Origin::Ai, "Test", &batch, Basis::Complete(revisions));
        applied.map(drop).map_err(|error| error.to_string())
    };
    let both = [SERVO, "system.nfgraph"];
    for (json, _) in EACH {
        let names_blocks = ["blocks", "into", "delete"]
            .iter()
            .any(|w| json.contains(w));
        let needed = if names_blocks { &both[..] } else { &both[..1] };
        for path in needed {
            let mut w = open(&files);
            let mut given = revisions(&w, needed);
            given.remove(*path);
            let expected = format!("[edit error]: Missing revision of {path}");
            assert_eq!(run(&mut w, json, &given), Err(expected), "{json}");

            // The file has changed since the client read it.
            let mut changed = files.clone();
            let text = changed.get_mut(*path).expect("file exists");
            let end = text.windows(4).position(|w| w == b"\nai ");
            let at = end.map_or(text.len(), |at| at + 1);
            text.splice(at..at, *b"// Changed\n");
            let old = revisions(&open(&files), needed);
            let mut w = open(&changed);
            let expected = format!("[conflict error]: Changed file {path}, read it again");
            assert_eq!(run(&mut w, json, &old), Err(expected), "{json}");
        }
        let mut w = open(&files);
        let given = revisions(&w, needed);
        assert_eq!(run(&mut w, json, &given), Ok(()), "{json}");
        // The same answer does not serve twice.
        let expected = format!("[conflict error]: Changed file {SERVO}, read it again");
        assert_eq!(run(&mut w, json, &given), Err(expected), "{json}");
    }
}

#[test]
fn a_stage_with_blocks_is_not_removed_without_a_choice() {
    for (json, expected) in [
        (
            r#""name": "wave""#,
            "Missing target for blocks of stage wave",
        ),
        (
            r#""name": "sensors""#,
            "Missing target for blocks of stage sensors",
        ),
        (r#""name": "wave", "into": "none""#, "Unknown stage none"),
        (
            r#""name": "wave", "into": "wave""#,
            "Cannot merge stage wave into itself",
        ),
        // A block that another client has put into the stage since.
        (
            r#""name": "wave", "delete": ["gen"]"#,
            "Missing block servo_1 in delete, in stage wave",
        ),
        (
            r#""name": "wave", "delete": []"#,
            "Missing block gen in delete, in stage wave",
        ),
        (
            r#""name": "wave", "delete": ["gen", "servo_1", "motion"]"#,
            "Unexpected block motion in delete, not in stage wave",
        ),
        (
            r#""name": "wave", "delete": ["gen", "gen"]"#,
            "Duplicate block gen in delete",
        ),
        (
            r#""name": "wave", "delete": ["none"]"#,
            "Unknown block none",
        ),
    ] {
        let json = format!(r#"{{"op": "remove_stage", {json}}}"#);
        assert_error(&mut servo(), &json, &format!("[edit error]: {expected}"));
        // The rule is the same for an AI client.
        let mut w = ai("\"servo-wave.nfproj\" edit");
        let error = apply(&mut w, Origin::Ai, &json).expect_err(&json);
        assert_eq!(error, format!("[edit error]: {expected}"));
    }
    let both = r#"[{"op": "remove_stage", "name": "a", "into": "b", "delete": []}]"#;
    let error = from_json(both).expect_err("fields exclude each other");
    let headline = error.headline();
    assert!(
        headline.starts_with("Unexpected delete beside into"),
        "{headline}"
    );
}

#[test]
fn a_stage_without_blocks_needs_no_choice() {
    for choice in ["", r#", "into": "sensors""#, r#", "delete": []"#] {
        let mut w = servo();
        assert_stages(
            &mut w,
            r#"{"op": "add_stage", "name": "base", "before": "sensors"}"#,
            &[
                "base: ",
                "sensors: accel_map decim motion servo_2",
                "wave: gen servo_1",
            ],
        );
        assert_stages(
            &mut w,
            &format!(r#"{{"op": "remove_stage", "name": "base"{choice}}}"#),
            &[
                "sensors: accel_map decim motion servo_2",
                "wave: gen servo_1",
            ],
        );
        assert_eq!(text(&w, SERVO), text(&servo(), SERVO));
    }
}

#[test]
fn blocks_of_a_removed_stage_go_like_single_ones() {
    let mut w = servo();
    let json = r#"{"op": "remove_stage", "name": "sensors", "delete": ["servo_2", "motion", "decim", "accel_map"]}"#;
    assert_stages(&mut w, json, &["wave: gen servo_1"]);
    let mut single = servo();
    for block in ["servo_2", "motion", "decim", "accel_map"] {
        let json =
            format!(r#"{{"op": "remove_block", "in": "system.nfgraph", "name": "{block}"}}"#);
        apply(&mut single, Origin::User, &json).expect("block can go");
    }
    assert_eq!(text(&w, "system.nfgraph"), text(&single, "system.nfgraph"));
    assert_eq!(
        output(&w, SERVO),
        "output dir=\"/ext/nf\" {\n    stage wave\n}\n"
    );

    // Values and wires go too, in one step.
    let mut w = open(&levels(), flat::NAME);
    let first = texts(&w);
    let batch = commands(
        r#"[{"op": "add_stage", "name": "third", "blocks": ["solo", "one"]},
            {"op": "remove_stage", "name": "third", "delete": ["one", "solo"]}]"#,
    );
    w.apply(Origin::User, "Test", &batch)
        .expect("batch applies");
    assert_eq!(text(&w, "a.nfvars").matches("value ").count(), 0);
    assert!(!text(&w, "top.nfgraph").contains("solo"));
    assert_eq!(w.undo_steps().count(), 1);
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(texts(&w), first);

    // A block that an outport reads stays, and all others with it.
    let mut files = levels();
    let port = "outport end from=\"view.x\" { at 0 0; }\nblock one ";
    projects::edit(&mut files, "top.nfgraph", "block one ", port);
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "remove_stage", "name": "second", "delete": ["view"]}"#,
        "[edit error]: Cannot remove block view, read by outport end",
    );
}

/// The blocks of a single node stay in the netlist under the name of the project,
/// which the client has to name when the stage has another one.
#[test]
fn the_last_node_leaves_the_stage_of_the_project() {
    let all = "accel_map decim gen motion servo_1 servo_2";
    let single = || {
        let mut w = servo();
        let json = r#"{"op": "remove_stage", "name": "wave", "into": "sensors"}"#;
        assert_stages(&mut w, json, &[&format!("sensors: {all}")]);
        w
    };
    assert_error(
        &mut single(),
        r#"{"op": "remove_stage", "name": "sensors"}"#,
        "[edit error]: Missing target for blocks of stage sensors",
    );
    assert_error(
        &mut single(),
        r#"{"op": "remove_stage", "name": "sensors", "into": "sensors"}"#,
        "[edit error]: Unknown stage sensors",
    );
    let mut w = single();
    assert_stages(
        &mut w,
        r#"{"op": "remove_stage", "name": "sensors", "into": "servo_wave"}"#,
        &[&format!("servo_wave: {all}")],
    );
    assert_eq!(output(&w, SERVO), "output dir=\"/ext/nf\"\n");
    let list = format!("{:?}", all.split(' ').collect::<Vec<_>>());
    assert_stages(
        &mut single(),
        &format!(r#"{{"op": "remove_stage", "name": "sensors", "delete": {list}}}"#),
        &["servo_wave: "],
    );
}

/// The blocks of a stage move together, so each read of an earlier or the same stage
/// stays one when the stage joins its neighbour.
#[test]
fn a_merge_into_a_neighbour_keeps_a_netlist() {
    let mut merged = 0;
    for (seed, (name, files)) in support::all().into_iter().enumerate() {
        let mut random = Random(0x3e_26e1 + seed as u64);
        let mut w = open(&files, name);
        for step in 0..20 {
            let present = stages(&w);
            let blocks: Vec<&String> = present.iter().flat_map(|(_, blocks)| blocks).collect();
            let block = blocks[random.next(blocks.len())];
            let json = if random.next(2) == 0 {
                let before = &present[random.next(present.len())].0;
                format!(
                    r#"{{"op": "add_stage", "name": "s{step}", "blocks": ["{block}"], "before": "{before}"}}"#
                )
            } else {
                format!(r#"{{"op": "add_stage", "name": "s{step}", "blocks": ["{block}"]}}"#)
            };
            if apply(&mut w, Origin::User, &json).is_err() {
                continue;
            }
            if w.compile().is_err() {
                w.undo(Origin::User).expect("step can be undone");
                continue;
            }
            let present = stages(&w);
            for (index, (removed, blocks)) in present.iter().enumerate() {
                let next = present.get(index + 1);
                let previous = index.checked_sub(1).map(|index| &present[index]);
                for (into, _) in previous.into_iter().chain(next) {
                    let json = format!(
                        r#"{{"op": "remove_stage", "name": "{removed}", "into": "{into}"}}"#
                    );
                    apply(&mut w, Origin::User, &json).expect("stages are neighbours");
                    let result = w.compile();
                    assert!(result.is_ok(), "{name} {json} {present:?}\n{result:?}");
                    let after = stages(&w);
                    let target = after.iter().find(|(name, _)| name == into);
                    assert!(target.is_some_and(|(_, all)| all.is_superset(blocks)));
                    merged += 1;
                    w.undo(Origin::User).expect("step can be undone");
                }
            }
        }
    }
    assert!(merged > 50, "{merged} merges");
}

#[test]
fn a_merge_further_away_can_read_a_later_stage() {
    let mut w = servo();
    for json in [
        r#"{"op": "remove_stage", "name": "wave", "into": "sensors"}"#,
        r#"{"op": "add_stage", "name": "out", "blocks": ["servo_2"]}"#,
        r#"{"op": "add_stage", "name": "map", "blocks": ["accel_map"], "before": "out"}"#,
    ] {
        apply(&mut w, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
        assert!(w.compile().is_ok(), "{json}");
    }
    for (json, expected) in [
        (
            r#"{"op": "remove_stage", "name": "out", "into": "sensors"}"#,
            "Invalid read of accel_map.out in stage sensors, defined in later stage map",
        ),
        (
            r#"{"op": "remove_stage", "name": "sensors", "into": "out"}"#,
            "Invalid read of motion.accel_z in stage map, defined in later stage out",
        ),
    ] {
        apply(&mut w, Origin::User, json).expect("any stage is accepted");
        let errors = w.compile().expect_err("read of a later stage");
        assert!(errors.iter().any(|e| e.headline == expected), "{errors:?}");
        w.undo(Origin::User).expect("step can be undone");
    }
}

/// A client learns from the state and from a preview which choices apply.
#[test]
fn a_preview_tells_whether_a_choice_applies() {
    let is_possible = |w: &Memory, json: &str| {
        let project = w.snapshot().expect("project loads");
        let path = project.project().top().path().to_owned();
        let graph = project.preview(&path, &commands(&format!("[{json}]")));
        graph.map(|graph| graph.blocks.iter().count())
    };
    let w = servo();
    for (json, expected) in [
        (
            r#"{"op": "remove_stage", "name": "wave", "into": "sensors"}"#,
            Some(6),
        ),
        (
            r#"{"op": "remove_stage", "name": "wave", "delete": ["gen", "servo_1"]}"#,
            Some(4),
        ),
        (r#"{"op": "remove_stage", "name": "wave"}"#, None),
    ] {
        assert_eq!(is_possible(&w, json), expected, "{json}");
        let project = w.snapshot().expect("project loads");
        let refusal = project.refusal(&commands(&format!("[{json}]")));
        let reason = "[edit error]: Missing target for blocks of stage wave";
        let expected = expected.is_none().then(|| reason.to_owned());
        assert_eq!(refusal.map(|error| error.to_string()), expected, "{json}");
    }
}

/// A project with errors shows the blocks that the commands find in each stage.
#[test]
fn a_snapshot_lists_the_stages_of_the_commands() {
    let listed = |w: &Memory| -> Vec<String> {
        let project = w.snapshot().expect("project loads");
        let stages = project.stages().into_iter().map(|stage| {
            let mut blocks: Vec<&str> = stage.blocks.iter().map(|b| b.as_str()).collect();
            blocks.sort_unstable();
            format!("{}: {}", stage.name, blocks.join(" "))
        });
        stages.collect()
    };
    for (name, files) in support::all() {
        let w = open(&files, name);
        assert_eq!(listed(&w), shown(&stages(&w)), "{name}");
    }
    let with = |stages: &str| {
        let mut files = levels();
        let old = "stage first; stage second { include view; }";
        projects::edit(&mut files, flat::NAME, old, stages);
        listed(&open(&files, flat::NAME))
    };
    assert_eq!(
        with(
            "stage first { include solo view; }; stage second { include none view; }; stage third"
        ),
        [
            "first: clock divide one solo sum two view",
            "second: view",
            "third: "
        ]
    );
}

/// Stages after a command, without the code under test; `None` when it does not
/// apply. `project` is the name of the project when the file has `stage` nodes.
fn model(present: &Stages, project: Option<&str>, command: &Command) -> Option<Stages> {
    let mut stages = present.clone();
    let at = |stages: &Stages, name: &str| stages.iter().position(|(n, _)| n == name);
    let is_taken = |name: &str, except: &str| {
        let mut names = present.iter().map(|(n, _)| n).filter(|n| *n != except);
        names.any(|n| n.eq_ignore_ascii_case(name))
    };
    let first = present[0].clone();
    match command {
        Command::AddStage {
            name,
            blocks,
            before,
        } => {
            let place = match before {
                Some(before) => at(&stages, before)?,
                None => stages.len(),
            };
            if is_taken(name, "") || (place > 0 && blocks.is_empty()) {
                return None;
            }
            if place == 0 && first.1.is_empty() {
                return None;
            }
            for (_, present) in &mut stages {
                present.retain(|block| !blocks.iter().any(|b| **b == **block));
            }
            let blocks = blocks.iter().map(ToString::to_string).collect();
            stages.insert(place, (name.to_string(), blocks));
        }
        Command::RemoveStage(RemovedStage { name, blocks }) => {
            let project = project?;
            let (_, content) = stages.remove(at(&stages, name)?);
            if stages.is_empty() {
                stages.push((project.to_owned(), BTreeSet::new()));
            }
            let target = match blocks {
                None if content.is_empty() => None,
                // Only the node goes.
                None if present.len() == 1 && **name == *project => Some(0),
                None => return None,
                Some(BlocksOfStage::Merge(into)) => Some(at(&stages, into)?),
                Some(BlocksOfStage::Delete(blocks)) => {
                    let blocks: BTreeSet<_> = blocks.iter().map(ToString::to_string).collect();
                    if blocks != content {
                        return None;
                    }
                    None
                }
            };
            if let Some(target) = target {
                stages[target].1.extend(content);
            }
        }
        Command::MoveStage { name, before } => {
            let from = at(&stages, name)?;
            if let Some(before) = before {
                at(&stages, before)?;
            }
            if before.as_ref() != Some(name) {
                let moved = stages.remove(from);
                let place = before.as_ref().and_then(|before| at(&stages, before));
                stages.insert(place.unwrap_or(stages.len()), moved);
            }
            if stages[0].0 != first.0 && first.1.is_empty() {
                return None;
            }
        }
        Command::RenameStage { name, to } => {
            let place = at(&stages, name)?;
            if is_taken(to, name) {
                return None;
            }
            stages[place].0 = to.to_string();
        }
        Command::SetBlockStage { blocks, stage } => {
            let place = at(&stages, stage)?;
            for (_, present) in &mut stages {
                present.retain(|block| !blocks.iter().any(|b| **b == **block));
            }
            stages[place]
                .1
                .extend(blocks.iter().map(ToString::to_string));
        }
        _ => panic!("command is about no stage"),
    }
    let mut index = 0;
    stages.retain(|(_, blocks)| {
        index += 1;
        index == 1 || !blocks.is_empty()
    });
    Some(stages)
}

fn random_command(random: &mut Random, stages: &Stages, project: &str) -> String {
    const NAMES: [&str; 6] = ["a", "b", "c", "A", "sensors", "first"];
    let name = |random: &mut Random| {
        if random.next(20) == 0 {
            return "none".to_owned();
        }
        stages[random.next(stages.len())].0.clone()
    };
    let new = |random: &mut Random| NAMES[random.next(NAMES.len())];
    let all: Vec<&String> = stages.iter().flat_map(|(_, blocks)| blocks).collect();
    let blocks = |random: &mut Random, least: usize| {
        let mut chosen = BTreeSet::new();
        for _ in 0..least + random.next(4) {
            chosen.insert(all[random.next(all.len())]);
        }
        format!("{:?}", chosen.into_iter().collect::<Vec<_>>())
    };
    match random.next(6) {
        0 | 1 => {
            let before = match random.next(3) {
                0 => String::new(),
                _ => format!(", \"before\": {:?}", name(random)),
            };
            let (name, blocks) = (new(random), blocks(random, 0));
            format!(r#"{{"op": "add_stage", "name": "{name}", "blocks": {blocks}{before}}}"#)
        }
        2 => {
            let removed = name(random);
            let choice = match random.next(8) {
                0 => String::new(),
                1 => {
                    let mut content = stages.iter().filter(|(name, _)| *name == removed);
                    let blocks = content.next().map(|(_, blocks)| blocks.clone());
                    let mut blocks = blocks.unwrap_or_default();
                    if random.next(3) == 0 {
                        blocks.pop_first();
                    }
                    // The other commands need blocks.
                    let is_all = blocks.len() == all.len();
                    let blocks = if is_all { BTreeSet::new() } else { blocks };
                    format!(", \"delete\": {blocks:?}")
                }
                2 => format!(", \"into\": {project:?}"),
                _ => format!(", \"into\": {:?}", name(random)),
            };
            // A set has the braces of an object.
            let choice = choice.replace('{', "[").replace('}', "]");
            format!(r#"{{"op": "remove_stage", "name": "{removed}"{choice}}}"#)
        }
        3 => {
            let before = match random.next(3) {
                0 => "null".to_owned(),
                _ => format!("{:?}", name(random)),
            };
            let name = name(random);
            format!(r#"{{"op": "move_stage", "name": "{name}", "before": {before}}}"#)
        }
        4 => {
            let (name, to) = (name(random), new(random));
            format!(r#"{{"op": "rename_stage", "name": "{name}", "to": "{to}"}}"#)
        }
        _ => {
            let (stage, blocks) = (name(random), blocks(random, 1));
            format!(r#"{{"op": "set_block_stage", "blocks": {blocks}, "stage": "{stage}"}}"#)
        }
    }
}

#[test]
fn random_commands_follow_the_model() {
    let (mut applied, mut refused) = (BTreeMap::new(), 0);
    for (seed, (name, files)) in support::all().into_iter().enumerate() {
        for run in 0..3 {
            let seed = 0x5a17_9e01 + (seed * 100 + run) as u64;
            let mut random = Random(seed);
            let mut w = open(&files, name);
            let is_canonical = |text: &str| {
                let file = SourceFile {
                    name: name.to_owned(),
                    bytes: text.as_bytes().to_vec(),
                };
                canonical(&file, Format::Project).is_ok_and(|canonical| canonical == text)
            };
            let was_canonical = is_canonical(&text(&w, name));
            let mut states = vec![texts(&w)];
            for step in 0..25 {
                let present = stages(&w);
                let project = w.loaded().expect("project loads").project().content();
                let has_node = !project.output.stages.is_empty();
                let project = project.name.value.to_string();
                let json = random_command(&mut random, &present, &project);
                let batch = commands(&format!("[{json}]"));
                let again = to_json(&batch).expect("commands have a JSON form");
                assert_eq!(from_json(&again).as_ref(), Ok(&batch), "{json}");
                let project = has_node.then_some(project.as_str());
                let expected = model(&present, project, &batch[0]);
                let result = w.apply(Origin::User, "Step", &batch);
                let after = texts(&w);
                match (result, expected) {
                    (Ok(_), Some(expected)) => {
                        assert_eq!(stages(&w), expected, "seed {seed:#x} {json}");
                        let op = json.split('"').nth(3).unwrap_or_default().to_owned();
                        *applied.entry(op).or_insert(0) += 1;
                    }
                    (Err(_), None) => {
                        assert_eq!(Some(&after), states.last(), "seed {seed:#x} {json}");
                        refused += 1;
                    }
                    (result, expected) => {
                        panic!("seed {seed:#x} {json}\n{present:?}\n{result:?}\n{expected:?}")
                    }
                }
                assert!(!was_canonical || is_canonical(&after[name]), "{json}");
                if step % 5 == 0 {
                    // The texts alone give the same project.
                    let mut stored = files.clone();
                    let own = after
                        .iter()
                        .map(|(p, t)| (p.clone(), t.clone().into_bytes()));
                    stored.extend(own);
                    assert_eq!(stages(&open(&stored, name)), stages(&w), "{json}");
                }
                if states.last() != Some(&after) {
                    states.push(after);
                }
            }
            for state in states.iter().rev().skip(1) {
                w.undo(Origin::User).expect("step can be undone");
                assert_eq!(texts(&w), *state, "seed {seed:#x}");
            }
            assert!(w.undo(Origin::User).is_err());
            for state in states.iter().skip(1) {
                w.redo(Origin::User).expect("step can be redone");
                assert_eq!(texts(&w), *state, "seed {seed:#x}");
            }
        }
    }
    assert!(
        applied.len() == 5 && applied.values().all(|count| *count > 10),
        "{applied:?}"
    );
    assert!(refused > 20, "{refused}");
}
