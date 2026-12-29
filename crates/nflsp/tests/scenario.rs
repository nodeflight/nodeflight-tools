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

//! Scenarios in the language server.

mod common;

use common::{cursor, edit, opened, scenarios, shown, snapshot, text};
use nf_core::diagnostic::Severity;
use nflsp::language::complete::complete;
use nflsp::language::diagnostics::check;
use nflsp::language::edit::{apply, format};
use nflsp::language::hover::hover;
use nflsp::language::navigate::{definition, references};
use nflsp::language::rename::rename;
use nflsp::language::storage::Memory;

const LOOP: &str = "/w/scenarios/loop.nfscen";
const GRAPH: &str = "/w/scenarios/loop.nfgraph";
const STEP: &str = "/w/step.nfscen";

/// Returns the findings of the workspace with a file open that has a part
/// replaced.
fn findings(memory: &Memory, path: &str, from: &str, to: &str) -> Vec<String> {
    let (state, _) = opened(memory, path, from, to);
    let mut lines = Vec::new();
    for (path, findings) in check(&state) {
        let document = state.document(&path).expect("file exists");
        for finding in findings {
            assert_eq!(finding.severity, Severity::Error);
            let word = document.slice(finding.span);
            lines.push(format!(
                "{path} {word}: [{}]: {}",
                finding.code, finding.headline
            ));
        }
    }
    lines
}

fn defined(memory: &Memory, path: &str, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    let places = definition(&state, path, cursor(memory, path, pattern));
    shown(&state, &places)
}

fn labels(memory: &Memory, path: &str, from: &str, to: &str) -> Vec<String> {
    let (state, cursor) = opened(memory, path, from, to);
    let mut labels: Vec<_> = complete(&state, path, cursor)
        .into_iter()
        .map(|i| i.label)
        .collect();
    labels.sort();
    labels
}

#[test]
fn findings_are_those_of_the_check() {
    let memory = scenarios();
    assert_eq!(findings(&memory, LOOP, "record", "record"), [""; 0]);
    assert_eq!(findings(&memory, STEP, "record", "record"), [""; 0]);
    assert_eq!(findings(&memory, GRAPH, "schedule", "schedule"), [""; 0]);
    let cases: [(&str, &str, &str, &[&str]); 7] = [
        (
            LOOP,
            "priority=4",
            "priority=4 { pause after=0.5 until=0.2; }",
            &[
                "/w/scenarios/loop.nfscen until=0.2: [range error]: Invalid value 0.2 of until, expected above after 0.5",
            ],
        ),
        (
            LOOP,
            "priority=4",
            "priority=4 { pause after=0.1 until=0.3; pause after=0.2 until=0.4; }",
            &[
                "/w/scenarios/loop.nfscen pause: [range error]: Invalid pause 0.2 to 0.4 of loop, overlaps 0.1 to 0.3",
            ],
        ),
        (
            LOOP,
            "at=0.1 ",
            "",
            &["/w/scenarios/loop.nfscen step: [schema error]: Missing property at"],
        ),
        (
            LOOP,
            "\"y\"",
            "\"z\"",
            &["/w/scenarios/loop.nfscen \"z\": [reference error]: Unknown signal z"],
        ),
        (
            LOOP,
            "after=0.6",
            "after=6",
            &[
                "/w/scenarios/loop.nfscen after=6: [range error]: Invalid value 6 of after, expected below duration 1.0",
            ],
        ),
        (
            LOOP,
            "../loop-sim",
            "../no",
            &["/w/scenarios/loop.nfscen \"../no.nfproj\": [io error]: Cannot read ../no.nfproj"],
        ),
        // An open graph shows what it breaks in its scenario.
        (
            GRAPH,
            "inport setpoint",
            "inport other",
            &[
                "/w/scenarios/loop.nfgraph from=\"setpoint\": [reference error]: Unknown source setpoint",
                "/w/scenarios/loop.nfscen nodeflight-scenario: [scenario error]: Missing stimulus other",
                "/w/scenarios/loop.nfscen \"setpoint\": [reference error]: Unknown signal setpoint",
            ],
        ),
    ];
    for (path, from, to, expected) in cases {
        assert_eq!(
            findings(&memory, path, from, to),
            expected,
            "{from} => {to}"
        );
    }
}

#[test]
fn names_lead_to_their_definitions() {
    let memory = scenarios();
    for (path, pattern, expected) in [
        (LOOP, "../loop|-sim.nfproj", "/w/loop-sim.nfproj:1:1"),
        (LOOP, "\"loop.nfgr|aph", "/w/scenarios/loop.nfgraph:1:1"),
        (LOOP, "test \"loop_|test", "/w/scenarios/loop.nfgraph:1:1"),
        (
            LOOP,
            "schedule lo|op",
            "/w/scenarios/loop.nfgraph:5:10 loop",
        ),
        (LOOP, "\"ct|rl/ki", "/w/scenarios/loop.nfgraph:14:7 ctrl"),
        (LOOP, "ctrl/k|i", "/w/pi.nfgraph:9:7 ki"),
        (
            LOOP,
            "stimulus \"set|point",
            "/w/scenarios/loop.nfgraph:7:8 setpoint",
        ),
        (LOOP, "check \"|y", "/w/scenarios/loop.nfgraph:10:9 y"),
        (
            LOOP,
            "record \"ct|rl.u",
            "/w/scenarios/loop.nfgraph:14:7 ctrl",
        ),
        (LOOP, "record \"ctrl.|u", "/w/pi.nfgraph:16:9 u"),
        // The signal is the name that a block of the simulation has.
        (
            STEP,
            "stimulus \"set|point",
            "/w/system.nfgraph:44:7 setpoint",
        ),
        // A graph of a scenario uses those of the project.
        (GRAPH, "graph=\"p|i", "/w/pi.nfgraph:1:1"),
        (
            GRAPH,
            "module=su|b_f",
            "/w/catalog/modules/arithmetic.nfmod",
        ),
    ] {
        let found = defined(&memory, path, pattern);
        assert!(
            found.len() == 1 && found[0].starts_with(expected),
            "{pattern}: {found:?}"
        );
    }
    let mut memory = memory;
    edit(
        &mut memory,
        LOOP,
        "record \"ctrl.u\"",
        "cut plant\nrecord \"ctrl/sum.out\"",
    );
    for (pattern, expected) in [
        ("cut pl|ant", "/w/scenarios/loop.nfgraph:25:7 plant"),
        ("ctrl/s|um.out", "/w/pi.nfgraph:38:7 sum"),
        ("sum.o|ut", "/w/catalog/modules/arithmetic.nfmod"),
    ] {
        let found = defined(&memory, LOOP, pattern);
        assert!(
            found.len() == 1 && found[0].starts_with(expected),
            "{pattern}: {found:?}"
        );
    }
}

#[test]
fn hovers_describe_signals_and_params() {
    let memory = scenarios();
    let state = snapshot(&memory);
    for (pattern, parts) in [
        ("ctrl/k|p", ["**param** `kp`", "Proportional gain."]),
        ("record \"ctrl.|u", ["**outport** `u`", "Command."]),
        ("stimulus \"set|point", ["**inport** `setpoint`", ""]),
        (
            "test \"loop|",
            ["**file** `loop.nfgraph`", "PI loop around"],
        ),
    ] {
        let found = hover(&state, LOOP, cursor(&memory, LOOP, pattern));
        let found = found
            .unwrap_or_else(|| panic!("no hover at {pattern}"))
            .text;
        for part in parts {
            assert!(found.contains(part), "{pattern}: {part} in {found}");
        }
    }
}

#[test]
fn completion_offers_nodes_properties_and_names() {
    let memory = scenarios();
    let record = "record \"ctrl.u\"";
    for (to, expected) in [
        (
            "|",
            &[
                "check", "cut", "graph", "param", "record", "schedule", "stimulus",
            ][..],
        ),
        (
            "stimulus x { |",
            &[
                "chirp", "constant", "playback", "ramp", "sine", "step", "switch",
            ],
        ),
        ("stimulus x { constant 1; |", &[]),
        ("stimulus x { ramp at=0 |", &["from", "to", "until"]),
        (
            "check x { |",
            &["changes", "holds", "overshoot", "range", "settle"],
        ),
        (
            "check x { range min=0; |",
            &["changes", "holds", "overshoot", "range", "settle"],
        ),
        ("check x { range |", &["after", "max", "min", "until"]),
        ("stimulus x { switch 0.1 |", &["from"]),
        ("check x { holds #true |", &["after", "until"]),
        ("check x { changes 0.1 |", &["from", "within"]),
        ("schedule |", &["loop", "plant"]),
        ("schedule loop |", &["frequency", "override", "priority"]),
        ("schedule loop { |", &["pause"]),
        ("schedule loop { pause after=0 until=0.1; |", &["pause"]),
        ("schedule loop { pause |", &["after", "until"]),
        ("schedule loop { pause after=0 |", &["until"]),
        ("cut |", &["ctrl", "err", "plant"]),
        (
            "test |",
            &["loop_test", "pi", "wave/lowpass1", "wave/sine_gen"],
        ),
        (
            "graph x |",
            &[
                "../lib/nf-wave/lowpass1.nfgraph",
                "../lib/nf-wave/sine_gen.nfgraph",
                "../pi.nfgraph",
                "../system.nfgraph",
                "loop.nfgraph",
            ],
        ),
        ("project |", &["../loop-sim.nfproj"]),
        ("param |", &["ctrl/ki", "ctrl/kp", "plant/gain"]),
        ("param \"ctrl/kp\" |", &["1.0"]),
        ("stimulus |", &["setpoint"]),
        ("cut ctrl\nstimulus |", &["ctrl.u", "setpoint"]),
        ("record |", &["ctrl.u", "err.out", "plant.out", "y"]),
        ("check |", &["ctrl.u", "err.out", "plant.out", "y"]),
    ] {
        assert_eq!(labels(&memory, LOOP, record, to), expected, "{to}");
    }
    let found = labels(&memory, STEP, "record", "stimulus |\nrecord");
    assert_eq!(found, ["setpoint"]);
}

#[test]
fn a_bool_input_module_is_like_the_one_of_floats() {
    let mut memory = scenarios();
    edit(
        &mut memory,
        "/w/system.nfgraph",
        "module=sim_in_f",
        "module=sim_in_b",
    );
    let (state, _) = opened(&memory, STEP, "duration 1.0", "duration 1.0");
    let found = check(&state);
    let found = found.iter().find(|(path, _)| *path == STEP);
    let (_, found) = found.expect("scenario has findings");
    let headlines: Vec<_> = found.iter().map(|f| f.headline.as_str()).collect();
    assert_eq!(
        headlines,
        ["Expected bool for setpoint, found float of step"]
    );
    let labels = labels(&memory, STEP, "record", "stimulus |\nrecord");
    assert_eq!(labels, ["setpoint"]);
    let pattern = "stimulus \"set|point";
    let found = defined(&memory, STEP, pattern);
    assert!(
        found.len() == 1 && found[0].starts_with("/w/system.nfgraph:44:7 setpoint"),
        "{found:?}"
    );
    let hovered = hover(&state, STEP, cursor(&memory, STEP, pattern)).expect("signal has a hover");
    assert!(hovered.text.contains("sim_in_b"), "{}", hovered.text);
}

#[test]
fn a_scenario_is_formatted() {
    let memory = scenarios();
    let expected = text(&memory, LOOP);
    let (state, _) = opened(
        &memory,
        LOOP,
        "step at=0.1 to=1.0",
        "step to=1.0   from=0 at=1e-1",
    );
    let document = state.document(LOOP).expect("file is open");
    let edits = format(&document);
    assert_eq!(apply(document.text(), &edits), expected);
}

#[test]
fn a_rename_changes_the_names_in_scenarios() {
    let memory = scenarios();
    let state = snapshot(&memory);
    let pi = "/w/pi.nfgraph";
    let renamed = rename(&state, pi, cursor(&memory, pi, "param k|i"), "gain_i");
    let renamed = renamed.unwrap_or_else(|refusal| panic!("{refusal:?}"));
    let edits = renamed.edits.get(LOOP).expect("scenario has the name");
    let changed = apply(&text(&memory, LOOP), edits);
    assert!(changed.contains("param \"ctrl/gain_i\" 20.0"), "{changed}");
    let used = references(&state, GRAPH, cursor(&memory, GRAPH, "block ct|rl"), true);
    let used = shown(&state, &used);
    let of_scenario = used.iter().filter(|place| place.starts_with(LOOP));
    assert_eq!(of_scenario.count(), 4, "{used:?}");
}

/// Renames the item of `path` at `pattern`. Returns the changed files and the
/// warnings.
fn renamed(memory: &Memory, path: &str, pattern: &str, new: &str) -> (Vec<String>, Vec<String>) {
    let state = snapshot(memory);
    let renamed = rename(&state, path, cursor(memory, path, pattern), new);
    let renamed = renamed.unwrap_or_else(|refusal| panic!("{pattern}: {refusal}"));
    let warnings = renamed.warnings.iter().map(ToString::to_string);
    (renamed.edits.into_keys().collect(), warnings.collect())
}

const PI: &str = "/w/pi.nfgraph";

/// A part of a scenario with a syntax error can be read, but none of it changes.
#[test]
fn a_rename_names_the_scenarios_with_a_syntax_error() {
    let warning = |file: &str| {
        vec![format!(
            "[rename warning]: Syntax error in scenario {file}, not renamed"
        )]
    };
    let relative = warning("scenarios/loop.nfscen");
    let mut memory = scenarios();
    let (files, warnings) = renamed(&memory, PI, "param k|i", "gain_i");
    assert!(files.iter().any(|file| file == LOOP), "{files:?}");
    assert_eq!(warnings, [""; 0]);

    edit(&mut memory, LOOP, "duration 1.0", "duration (s)1.0");
    for (path, pattern) in [
        (PI, "param k|i"),
        (PI, "outport u|"),
        (GRAPH, "block ct|rl"),
        (GRAPH, "schedule pl|ant"),
        (GRAPH, "inport set|point"),
    ] {
        let (files, warnings) = renamed(&memory, path, pattern, "zz_new");
        assert!(
            files.iter().any(|file| file == path),
            "{pattern}: {files:?}"
        );
        assert!(
            !files.iter().any(|file| file == LOOP),
            "{pattern}: {files:?}"
        );
        assert_eq!(warnings, relative, "{pattern}");
    }
    // The scenario has no such word: `err` is a part of others only.
    edit(
        &mut memory,
        LOOP,
        "record \"ctrl.u\"",
        "record \"ctrl.u\" // errors my_err err2",
    );
    assert_eq!(renamed(&memory, GRAPH, "block er|r", "zz_new").1, [""; 0]);

    // Other files cannot use the name of a label.
    let mut labelled = memory.clone();
    let label = "label y from=\"plant.out\" { at 9 9; tag now { at 9 19; }; }\nblock ctrl";
    edit(&mut labelled, GRAPH, "block ctrl", label);
    assert_eq!(renamed(&labelled, GRAPH, "label y|", "zz_new").1, [""; 0]);
    assert_eq!(
        renamed(&labelled, GRAPH, "outport y|", "zz_new").1,
        relative
    );

    // The project is not known.
    let mut unknown = memory.clone();
    edit(
        &mut unknown,
        LOOP,
        "project \"../loop-sim.nfproj\"",
        "project (p)\"../loop-sim.nfproj",
    );
    assert_eq!(
        renamed(&unknown, PI, "param k|i", "zz_new").1,
        warning("loop.nfscen")
    );
    let mut bytes = memory[LOOP].clone();
    bytes.push(0xff);
    let mut binary = memory.clone();
    binary.insert(LOOP.to_owned(), bytes);
    assert_eq!(
        renamed(&binary, PI, "param k|i", "zz_new").1,
        warning("loop.nfscen")
    );
    // It is another one.
    edit(&mut memory, LOOP, "../loop-sim.nfproj", "../other.nfproj");
    assert_eq!(renamed(&memory, PI, "param k|i", "zz_new").1, [""; 0]);
}
