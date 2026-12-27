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

//! Scenarios: nodes, rules, canonical form, loading and resolution.

mod common;

use std::fs;

use common::descriptions::{Case, file, lines, replace};
use common::projects::{Files, edit, texts};
use nf_core::compile::compile;
use nf_core::compile::scenario::{
    InputOrigin, OutputOrigin, ScheduleFrequency, SchedulePriority, resolve,
};
use nf_core::format::Format;
use nf_core::model::{
    Limit, LimitBounds, LoadedScenario, Real, Scenario, SourceFile, Waveform, canonical, check,
};

/// Control loop by itself.
const LOOP: &str = r#"nodeflight-scenario version=1
doc "The loop settles within 2 % in 0.5 s, with an overshoot below 10 %."

project "../loop.nfproj"
catalog "../sim-catalog"
graph loop_test "loop.nfgraph"
test loop_test
duration 1.0

schedule loop frequency=1000 priority=4
param "ctrl/kp" 2.0

stimulus "setpoint" {
    step at=0.1 from=0.0 to=1.0
}
record "ctrl.u"

check "y" {
    settle to=1.0 tolerance=0.02 after=0.6
    overshoot from=0.0 to=1.0 max=0.1 after=0.1
}
check "ctrl.u" {
    range min=-10.0 max=10.0
}
"#;

/// Whole project without its sensor, servo and timer.
const CUT: &str = r#"nodeflight-scenario version=1

project "../quad.nfproj"
catalog "../sim-catalog"
cut imu servo_1 fast_src
duration 5.0

schedule fast frequency=8000

stimulus "imu.gyro_x" {
    playback "../flights/hover.nfrec" channel="imu.gyro_x" start=0.0
}
stimulus "imu.gyro_y" {
    constant 0.0
}

check "rate/roll.u" {
    range min=-1.0 max=1.0 after=0.5
}
"#;

fn errors(text: &str) -> Vec<String> {
    lines(
        "s.nfscen",
        &check(&file("s.nfscen", text), Format::Scenario),
    )
}

fn check_cases(base: &str, cases: &[Case<'_>]) {
    assert_eq!(errors(base), [""; 0]);
    for (from, to, expected) in cases {
        let found = errors(&replace(base, from, to));
        assert_eq!(found, *expected, "{from} => {to}");
    }
}

fn formatted(text: &str) -> String {
    canonical(&file("s.nfscen", text), Format::Scenario).expect("file is valid")
}

#[test]
fn a_loop_by_itself_is_read() {
    let scenario = Scenario::parse(&file("s.nfscen", LOOP)).expect("file is valid");
    assert_eq!(scenario.project.value.as_str(), "../loop.nfproj");
    let test = scenario.test.as_ref().map(|test| test.value.to_string());
    assert_eq!(test.as_deref(), Some("loop_test"));
    assert!((scenario.duration.value.exact() - 1.0).abs() < f64::EPSILON);
    let stimulus = scenario.stimuli.get("setpoint").expect("signal is listed");
    let Waveform::Step { at, from, to } = &stimulus.waveform else {
        panic!("{stimulus:?}");
    };
    // The nearest binary64 value, not the one of binary32.
    assert_eq!(at.value.exact().to_bits(), 0.1_f64.to_bits());
    assert_eq!(
        [from, to].map(|v| v.value.get().to_bits()),
        [0, 0x3f80_0000]
    );
    let limits = &scenario.checks.get("y").expect("signal is listed").limits;
    assert!(matches!(
        limits[..],
        [Limit::Settle { .. }, Limit::Overshoot { .. }]
    ));
    let limits = &scenario
        .checks
        .get("ctrl.u")
        .expect("signal is listed")
        .limits;
    let [
        Limit::Range {
            bounds,
            after,
            until: None,
        },
    ] = &limits[..]
    else {
        panic!("{limits:?}");
    };
    assert!(matches!(bounds, LimitBounds::Both { .. }));
    assert_eq!(after.value, Real::from(0));
}

#[test]
fn a_whole_project_is_read() {
    let scenario = Scenario::parse(&file("s.nfscen", CUT)).expect("file is valid");
    assert!(scenario.test.is_none());
    let cut: Vec<_> = scenario
        .cut
        .iter()
        .map(|name| name.value.as_str())
        .collect();
    assert_eq!(cut, ["fast_src", "imu", "servo_1"]);
    let stimulus = scenario
        .stimuli
        .get("imu.gyro_x")
        .expect("signal is listed");
    assert!(
        matches!(&stimulus.waveform, Waveform::Playback { channel, .. }
        if channel.value.as_str() == "imu.gyro_x")
    );
}

#[test]
fn the_canonical_form_leaves_out_defaults() {
    let expected = LOOP
        .replace("test loop_test", "test \"loop_test\"")
        .replace("at=0.1 from=0.0 to", "at=0.1 to");
    assert_eq!(formatted(LOOP), expected);
    assert_eq!(formatted(&expected), expected);
    let expected = CUT
        .replace("cut imu servo_1 fast_src", "cut fast_src imu servo_1")
        .replace(" start=0.0", "");
    assert_eq!(formatted(CUT), expected);
    assert_eq!(formatted(&expected), expected);
}

#[test]
fn the_canonical_form_sorts_and_keeps_comments() {
    let source = r#"nodeflight-scenario version=1
// The checked signal
check y { overshoot after=0 max=0 to=1 from=-0.0; range until=1 max=2 after=0; settle after=0 tolerance=0 to=1; } // end
record b a // both
record "c/d.e"
stimulus z { sine offset=0 amplitude=1 frequency=1e-1; }
stimulus x { chirp to=2 from=1 amplitude=1 offset=-0.0; }
stimulus w { ramp to=0 from=0x0 until=1 at=0; }
param z #true
param "a/b" 1
// Port
schedule s override=#false priority=1
schedule r override=#true priority=0 frequency=5
duration 0x2
cut z y
test lib/g
graph h "h.nfgraph"
graph g "../g.nfgraph"
catalog c
project "p.nfproj"
doc x
"#
    .replace("lib/g", "\"lib/g\"");
    let expected = r#"nodeflight-scenario version=1
doc "x"

project "p.nfproj"
catalog "c"
graph g "../g.nfgraph"
graph h "h.nfgraph"
test "lib/g"
cut y z
duration 2

// Port
schedule s priority=1
schedule r frequency=5 priority=0 override=#true
param "a/b" 1
param z #true

stimulus "z" {
    sine frequency=0.1 amplitude=1
}
stimulus "x" {
    chirp from=1 to=2 amplitude=1 offset=-0.0
}
stimulus "w" {
    ramp at=0 until=1 to=0
}
record "b" "a" // both
record "c/d.e"

// The checked signal
check "y" {
    range max=2 until=1
    settle to=1 tolerance=0 after=0
    overshoot from=-0.0 to=1 max=0 after=0
} // end
"#;
    let text = formatted(&source);
    assert_eq!(text, expected);
    assert_eq!(formatted(&text), text);
    let read = |text: &str| Scenario::parse(&file("s.nfscen", text)).expect("file is valid");
    assert_eq!(read(&source), read(&text));
    // Two records make one list of signals.
    let model = read(&text).to_text();
    assert!(model.contains("record \"b\" \"a\" \"c/d.e\"\n"), "{model}");
    assert_eq!(read(&model), read(&text));
}

#[test]
fn nodes_and_properties_follow_the_table() {
    check_cases(
        LOOP,
        &[
            (
                "project \"../loop.nfproj\"\n",
                "",
                &["1:1: [schema error]: Missing node project"],
            ),
            (
                "catalog \"../sim-catalog\"\n",
                "",
                &["1:1: [schema error]: Missing node catalog"],
            ),
            (
                "duration 1.0\n",
                "",
                &["1:1: [schema error]: Missing node duration"],
            ),
            (
                "test loop_test",
                "test a\ntest b",
                &["8:1: [schema error]: Duplicate node test"],
            ),
            (
                "test loop_test",
                "cut a\ncut b",
                &["8:1: [schema error]: Duplicate node cut"],
            ),
            (
                "test loop_test",
                "assert y",
                &["7:1: [schema error]: Unknown node assert"],
            ),
            (
                "test loop_test",
                "test a.b",
                &["7:6: [schema error]: Invalid graph reference a.b"],
            ),
            (
                "test loop_test",
                "cut",
                &["7:1: [schema error]: Expected 1 or more arguments, found 0"],
            ),
            (
                "graph loop_test",
                "graph a \"a.nfgraph\"\ngraph a",
                &["7:1: [name error]: Duplicate graph a"],
            ),
            (
                " priority=4",
                " rate=4",
                &["10:30: [schema error]: Unknown property rate"],
            ),
            (
                " frequency=1000 priority=4",
                "",
                &["10:1: [schema error]: Expected at least one of frequency, priority"],
            ),
            (
                " frequency=1000 priority=4",
                " override=#true",
                &["10:1: [schema error]: Expected at least one of frequency, priority"],
            ),
            (
                "=4\n",
                "=4 override=1\n",
                &["10:41: [schema error]: Invalid bool 1"],
            ),
            (
                "=4\n",
                "=8\n",
                &["10:30: [range error]: Invalid value 8 of priority, range 0 to 7"],
            ),
            (
                "1000",
                "0",
                &["10:15: [range error]: Invalid value 0 of frequency, range 1 to 1000000"],
            ),
            (
                "1000",
                "1000001",
                &["10:15: [range error]: Invalid value 1000001 of frequency, range 1 to 1000000"],
            ),
            ("1000", "1.5", &["10:15: [schema error]: Invalid int 1.5"]),
            (
                "param \"ctrl/kp\" 2.0",
                "schedule loop priority=1",
                &["11:1: [name error]: Duplicate schedule loop"],
            ),
            (
                "2.0",
                "2.0\nparam \"ctrl/kp\" 3",
                &["12:1: [name error]: Duplicate param ctrl/kp"],
            ),
            (
                "\"setpoint\"",
                "\"a/b\"",
                &["13:10: [schema error]: Invalid signal a/b"],
            ),
            (
                "\"setpoint\"",
                "\"a.b.c\"",
                &["13:10: [schema error]: Invalid signal a.b.c"],
            ),
            (
                "record",
                "stimulus setpoint { constant 1; }\nrecord",
                &["16:1: [name error]: Duplicate stimulus setpoint"],
            ),
            (
                "check \"y\"",
                "check \"ctrl.u\"",
                &["22:1: [name error]: Duplicate check ctrl.u"],
            ),
            (
                "    step at=0.1 from=0.0 to=1.0\n",
                "",
                &[
                    "13:1: [schema error]: Expected one of constant, step, ramp, sine, chirp, playback",
                ],
            ),
            (
                "to=1.0\n}\nrecord",
                "to=1.0\n    constant 1\n}\nrecord",
                &[
                    "13:1: [schema error]: Expected one of constant, step, ramp, sine, chirp, playback",
                ],
            ),
            (
                "to=1.0\n}\nrecord",
                "to=1.0\n    step at=0 to=1\n}\nrecord",
                &["15:5: [schema error]: Duplicate node step"],
            ),
            (
                "    step at=0.1 from=0.0 to=1.0\n",
                "    stop\n",
                &["14:5: [schema error]: Unknown node stop"],
            ),
            (
                "at=0.1 from",
                "from",
                &["14:5: [schema error]: Missing property at"],
            ),
            (
                "from=0.0 to=1.0\n}",
                "from=0.0\n}",
                &["14:5: [schema error]: Missing property to"],
            ),
            (
                "from=0.0 to=1.0\n}",
                "from=x to=1e39\n}",
                &[
                    "14:17: [schema error]: Invalid float x",
                    "14:24: [schema error]: Invalid float 1e39",
                ],
            ),
            (
                "    range min=-10.0 max=10.0\n",
                "",
                &["22:1: [schema error]: Expected at least one of range, settle, overshoot"],
            ),
            (
                "min=-10.0 max=10.0",
                "",
                &["23:5: [schema error]: Expected at least one of min, max"],
            ),
            (
                "min=-10.0 max=10.0",
                "after=0.5",
                &["23:5: [schema error]: Expected at least one of min, max"],
            ),
            (
                " after=0.6",
                "",
                &["19:5: [schema error]: Missing property after"],
            ),
            (
                "max=0.1 after=0.1",
                "max=0.1",
                &["20:5: [schema error]: Missing property after"],
            ),
        ],
    );
    check_cases(
        CUT,
        &[
            (
                " channel=\"imu.gyro_x\"",
                "",
                &["11:5: [schema error]: Missing property channel"],
            ),
            (
                "channel=\"imu.gyro_x\"",
                "channel=\"\"",
                &["11:39: [schema error]: Invalid channel name \"\""],
            ),
            (
                "start=0.0",
                "start=0 speed=2",
                &["11:68: [schema error]: Unknown property speed"],
            ),
        ],
    );
}

#[test]
fn numbers_have_ranges() {
    check_cases(
        LOOP,
        &[
            (
                "duration 1.0",
                "duration 0",
                &[
                    "8:10: [range error]: Invalid value 0 of duration, range 0.000001 to 18446744073709",
                ],
            ),
            (
                "duration 1.0",
                "duration 2e13",
                &[
                    "8:10: [range error]: Invalid value 2e13 of duration, range 0.000001 to 18446744073709",
                ],
            ),
            (
                "at=0.1",
                "at=-0.1",
                &["14:10: [range error]: Invalid value -0.1 of at, range 0 to inf"],
            ),
            (
                "tolerance=0.02",
                "tolerance=-1",
                &["19:19: [range error]: Invalid value -1 of tolerance, range 0 to inf"],
            ),
            (
                "max=0.1",
                "max=-0.1",
                &["20:31: [range error]: Invalid value -0.1 of max, range 0 to inf"],
            ),
            ("tolerance=0.02", "tolerance=0", &[]),
            ("max=0.1", "max=0", &[]),
            (
                "step at=0.1 from=0.0 to=1.0",
                "sine frequency=0.0 amplitude=1",
                &["14:10: [range error]: Invalid value 0.0 of frequency, range 0.000000001 to inf"],
            ),
            (
                "step at=0.1 from=0.0 to=1.0",
                "sine frequency=0.000000001 amplitude=1",
                &[],
            ),
            (
                "step at=0.1 from=0.0 to=1.0",
                "sine frequency=0.0000000009 amplitude=1",
                &[
                    "14:10: [range error]: Invalid value 0.0000000009 of frequency, range 0.000000001 to inf",
                ],
            ),
            (
                "step at=0.1 from=0.0 to=1.0",
                "chirp from=-1 to=0 amplitude=1",
                &[
                    "14:11: [range error]: Invalid value -1 of from, range 0.000000001 to inf",
                    "14:19: [range error]: Invalid value 0 of to, range 0.000000001 to inf",
                ],
            ),
            (
                "step at=0.1 from=0.0 to=1.0",
                "sine frequency=1 amplitude=2e38 offset=-2e38",
                &[
                    "14:22: [range error]: Invalid amplitude 200000000000000000000000000000000000000.0 at offset -200000000000000000000000000000000000000.0, expected finite float",
                ],
            ),
            (
                "step at=0.1 from=0.0 to=1.0",
                "chirp from=1 to=1 amplitude=-1",
                &[],
            ),
        ],
    );
}

#[test]
fn times_lie_within_the_duration() {
    check_cases(
        LOOP,
        &[
            (
                "at=0.1",
                "at=1.0",
                &["14:10: [range error]: Invalid value 1.0 of at, expected below duration 1.0"],
            ),
            ("at=0.1", "at=0.999", &[]),
            (
                "after=0.6",
                "after=1",
                &["19:34: [range error]: Invalid value 1 of after, expected below duration 1.0"],
            ),
            (
                "max=0.1 after=0.1",
                "max=0.1 after=2",
                &["20:39: [range error]: Invalid value 2 of after, expected below duration 1.0"],
            ),
            (
                "max=10.0",
                "max=10.0 after=1",
                &["23:30: [range error]: Invalid value 1 of after, expected below duration 1.0"],
            ),
            ("max=10.0", "max=10.0 until=1", &[]),
            (
                "max=10.0",
                "max=10.0 until=0",
                &["23:30: [range error]: Invalid value 0 of until, expected above after 0"],
            ),
            (
                "max=10.0",
                "max=10.0 after=0.5 until=0.5",
                &["23:40: [range error]: Invalid value 0.5 of until, expected above after 0.5"],
            ),
            (
                "max=10.0",
                "max=10.0 until=1.5",
                &[
                    "23:30: [range error]: Invalid value 1.5 of until, expected at most duration 1.0",
                ],
            ),
            (
                "step at=0.1 from=0.0",
                "ramp at=0.2 until=0.1",
                &["14:17: [range error]: Invalid value 0.1 of until, expected above at 0.2"],
            ),
            (
                "step at=0.1 from=0.0",
                "ramp at=0.2 until=1.1",
                &[
                    "14:17: [range error]: Invalid value 1.1 of until, expected at most duration 1.0",
                ],
            ),
            ("step at=0.1 from=0.0", "ramp at=0 until=1", &[]),
        ],
    );
    check_cases(
        CUT,
        &[(
            "start=0.0",
            "start=5",
            &["11:60: [range error]: Invalid value 5 of start, expected below duration 5.0"],
        )],
    );
}

#[test]
fn rules_across_the_nodes_of_a_file() {
    check_cases(
        LOOP,
        &[
            (
                "min=-10.0",
                "min=10.5",
                &["23:11: [range error]: Invalid range 10.5 to 10.0 of ctrl.u"],
            ),
            ("min=-10.0", "min=10.0", &[]),
            (
                "overshoot from=0.0",
                "overshoot from=1",
                &["20:22: [range error]: Invalid value 1.0 of to, equal to from"],
            ),
            (
                "record \"ctrl.u\"",
                "record \"ctrl.u\" ctrl.u",
                &["16:17: [name error]: Duplicate record ctrl.u"],
            ),
            (
                "record \"ctrl.u\"",
                "record \"ctrl.u\"\nrecord a \"ctrl.u\"",
                &["17:10: [name error]: Duplicate record ctrl.u"],
            ),
            (
                "test loop_test",
                "cut a b a",
                &["7:9: [name error]: Duplicate cut a"],
            ),
            (
                "../loop.nfproj",
                "../loop.nfgraph",
                &["4:9: [path error]: Expected suffix .nfproj, found ../loop.nfgraph"],
            ),
            (
                "loop.nfgraph",
                "loop.nfproj",
                &["6:17: [path error]: Expected suffix .nfgraph, found loop.nfproj"],
            ),
            (
                "test loop_test",
                "graph b \"loop.nfgraph\"",
                &["7:9: [path error]: Duplicate file loop.nfgraph"],
            ),
        ],
    );
    check_cases(
        CUT,
        &[(
            "hover.nfrec",
            "hover.csv",
            &["11:14: [path error]: Expected suffix .nfrec, found ../flights/hover.csv"],
        )],
    );
}

/// Adds the files of a fixture directory below `target`.
fn add(files: &mut Files, source: &str, target: &str) {
    let mut pending = vec![(common::root().join(source), target.to_owned())];
    while let Some((directory, prefix)) = pending.pop() {
        for entry in fs::read_dir(directory).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            let name = path.file_name().and_then(|name| name.to_str());
            let name = format!("{prefix}/{}", name.expect("fixture has a name"));
            if path.is_dir() {
                pending.push((path, name));
            } else {
                files.insert(name, fs::read(&path).expect("fixture is readable"));
            }
        }
    }
}

/// Returns the project `loop-sim` in `..`, with library and catalog in their
/// places.
fn loop_files() -> Files {
    let mut files = Files::new();
    add(&mut files, "examples/loop-sim", "..");
    // The scenario is in the directory that the paths are relative to.
    for name in ["loop.nfgraph", "loop.nfscen"] {
        let bytes = files.remove(&format!("../scenarios/{name}"));
        files.insert(name.to_owned(), bytes.expect("fixture exists"));
    }
    add(&mut files, "examples/nf-wave", "../lib/nf-wave");
    add(&mut files, "sim/catalog", "../catalog");
    files
}

/// Returns the project `bench` in `..`, with the catalog of the simulation.
fn bench_files() -> Files {
    let mut files = Files::new();
    add(&mut files, "examples/bench", "..");
    let scenario = files.remove("../scenarios/lowpass.nfscen");
    files.insert(
        "lowpass.nfscen".to_owned(),
        scenario.expect("fixture exists"),
    );
    add(&mut files, "sim/catalog", "../../../sim/catalog");
    // The catalog of the board plays no part.
    files.retain(|path, _| !path.starts_with("../catalog/"));
    files
}

fn load(files: &Files, name: &str) -> Result<LoadedScenario, Vec<String>> {
    let scenario = SourceFile {
        name: name.to_owned(),
        bytes: files[name].clone(),
    };
    LoadedScenario::load(scenario, files).map_err(|errors| texts(&errors))
}

/// Returns the errors of a scenario.
fn findings(files: &Files, name: &str) -> Vec<String> {
    match load(files, name) {
        Ok(loaded) => resolve(&loaded).err().map_or(Vec::new(), |e| texts(&e)),
        Err(errors) => errors,
    }
}

/// Replacement in a file, and the errors of the scenario after it.
type Change<'a> = (&'a str, &'a str, &'a str, &'a [&'a str]);

fn check_changes(files: &Files, name: &str, cases: &[Change<'_>]) {
    assert_eq!(findings(files, name), [""; 0]);
    for (path, from, to, expected) in cases {
        let mut files = files.clone();
        edit(&mut files, path, from, to);
        let found: Vec<_> = findings(&files, name)
            .iter()
            .map(|line| line.replacen(" error: ", " ", 1))
            .collect();
        assert_eq!(found, *expected, "{path}: {from} => {to}");
    }
}

#[test]
fn a_loop_resolves() {
    let loaded = load(&loop_files(), "loop.nfscen").expect("scenario loads");
    let paths: Vec<_> = loaded
        .project()
        .inputs()
        .map(|file| file.name.as_str())
        .collect();
    for path in [
        "../loop-sim.nfproj",
        "../lib/nf-wave/lowpass1.nfgraph",
        "loop.nfgraph",
        "loop.nfscen",
    ] {
        assert!(paths.contains(&path), "{path}: {paths:?}");
    }
    let resolved = resolve(&loaded).expect("scenario is valid");
    assert_eq!(resolved.graph.path(), "loop.nfgraph");
    assert!(resolved.cut.is_empty());
    let [input] = &resolved.inputs[..] else {
        panic!("{:?}", resolved.inputs);
    };
    assert_eq!(input.origin, InputOrigin::Inport);
    assert_eq!(input.stimulus.signal.value.as_str(), "setpoint");
    // `ctrl.u` is checked and recorded, and is there once.
    let outputs = resolved.outputs.iter();
    let outputs: Vec<_> = outputs
        .map(|o| (o.signal.as_str(), o.origin, o.check.is_some()))
        .collect();
    assert_eq!(
        outputs,
        [
            ("y", OutputOrigin::Outport, true),
            ("ctrl.u", OutputOrigin::Block, true)
        ]
    );
    let [schedule] = &resolved.schedules[..] else {
        panic!("{:?}", resolved.schedules);
    };
    assert_eq!(schedule.frequency, ScheduleFrequency::Scenario(1000));
    assert_eq!(schedule.priority, SchedulePriority::Scenario(4));
    assert_eq!(resolved.params.len(), 3);
}

#[test]
fn a_project_without_two_blocks_resolves() {
    let loaded = load(&bench_files(), "lowpass.nfscen").expect("scenario loads");
    let resolved = resolve(&loaded).expect("scenario is valid");
    assert_eq!(resolved.graph.path(), "../system.nfgraph");
    let cut: Vec<_> = resolved.cut.iter().map(|b| b.name.value.as_str()).collect();
    assert_eq!(cut, ["fast_src", "gen"]);
    assert_eq!(resolved.inputs[0].origin, InputOrigin::CutBlock);
    let schedules: Vec<_> = resolved
        .schedules
        .iter()
        .map(|s| (s.name, s.frequency, s.priority))
        .collect();
    assert_eq!(
        schedules,
        [
            (
                "fast",
                ScheduleFrequency::Scenario(1000),
                SchedulePriority::Project(4)
            ),
            (
                "slow",
                ScheduleFrequency::Project,
                SchedulePriority::Project(2)
            ),
        ]
    );
}

#[test]
fn a_graph_with_modules_of_the_simulation_resolves() {
    let mut files = Files::new();
    add(&mut files, "examples/loop-sim", "p");
    add(&mut files, "examples/nf-wave", "p/lib/nf-wave");
    add(&mut files, "sim/catalog", "p/catalog");
    let mut files: Files = files
        .into_iter()
        .map(|(path, bytes)| (path.replacen("p/", "", 1), bytes))
        .collect();
    let loaded = load(&files, "step.nfscen").expect("scenario loads");
    let resolved = resolve(&loaded).expect("scenario is valid");
    assert_eq!(resolved.graph.path(), "system.nfgraph");
    assert_eq!(resolved.inputs[0].origin, InputOrigin::Module);
    assert_eq!(resolved.schedules[0].frequency, ScheduleFrequency::Project);

    edit(
        &mut files,
        "step.nfscen",
        "record",
        "schedule loop frequency=500 priority=1 override=#true\nrecord",
    );
    let loaded = load(&files, "step.nfscen").expect("scenario loads");
    let resolved = resolve(&loaded).expect("scenario is valid");
    assert_eq!(
        resolved.schedules[0].frequency,
        ScheduleFrequency::Override(500)
    );
    let expected = SchedulePriority::Override {
        scenario: 1,
        project: 4,
    };
    assert_eq!(resolved.schedules[0].priority, expected);

    let system = "system.nfgraph";
    check_changes(
        &files,
        "step.nfscen",
        &[
            (
                "step.nfscen",
                " override=#true",
                "",
                &[
                    "step.nfscen:12:15: [scenario error]: Duplicate frequency of schedule loop, expected override=#true",
                    "step.nfscen:12:29: [scenario error]: Duplicate priority of schedule loop, expected override=#true",
                ],
            ),
            (
                system,
                "name=setpoint",
                "name=other",
                &[
                    "step.nfscen:2:1: [scenario error]: Missing stimulus other",
                    "step.nfscen:9:10: [reference error]: Unknown signal setpoint",
                ],
            ),
            (
                system,
                "name=setpoint",
                "name=\"a b\"",
                &[
                    "step.nfscen:9:10: [reference error]: Unknown signal setpoint",
                    "system.nfgraph:46:23: [schema error]: Invalid signal a b",
                ],
            ),
            (
                system,
                "block setpoint",
                "block again module=sim_in {\n    at 0 0\n    arg schedule=loop name=setpoint\n}\nblock setpoint",
                &["system.nfgraph:50:23: [name error]: Duplicate signal setpoint"],
            ),
        ],
    );
}

#[test]
fn files_of_a_scenario_are_loaded() {
    let scenario = "loop.nfscen";
    check_changes(
        &loop_files(),
        scenario,
        &[
            (
                scenario,
                "../loop-sim.nfproj",
                "loop-sim.nfproj",
                &["loop.nfscen:5:9: [io error]: Cannot read loop-sim.nfproj"],
            ),
            (
                scenario,
                "../catalog",
                "../no",
                &["loop.nfscen:6:9: [io error]: Cannot read ../no"],
            ),
            (
                scenario,
                "\"loop.nfgraph\"",
                "\"no.nfgraph\"",
                &["loop.nfscen:7:17: [io error]: Cannot read no.nfgraph"],
            ),
            (
                scenario,
                "graph loop_test",
                "graph pi",
                &["loop.nfscen:7:7: [name error]: Duplicate graph pi, also ../loop-sim.nfproj"],
            ),
            (
                scenario,
                "step at=0.1 to=1.0",
                "playback \"../a.nfrec\" channel=x",
                &["loop.nfscen:17:14: [io error]: Cannot read ../a.nfrec"],
            ),
            (
                "../loop-sim.nfproj",
                "pi.nfgraph",
                "no.nfgraph",
                &["../loop-sim.nfproj:12:10: [io error]: Cannot read ../no.nfgraph"],
            ),
            (
                "../loop-sim.nfproj",
                "lib/nf-wave",
                "lib/no",
                &["../loop-sim.nfproj:11:14: [io error]: Cannot read ../lib/no"],
            ),
            (
                "../loop-sim.nfproj",
                "top \"system.nfgraph\"",
                "top \"system.nfhw\"",
                &[
                    "../loop-sim.nfproj:8:5: [path error]: Expected suffix .nfgraph, found system.nfhw",
                ],
            ),
            (
                "loop.nfgraph",
                "schedule loop",
                "schedule loop loop",
                &["loop.nfgraph:5:1: [schema error]: Expected 1 arguments, found 2"],
            ),
            (
                "loop.nfgraph",
                "\"ctrl.u\"",
                "\"no.u\"",
                &["loop.nfgraph:27:14: [reference error]: Unknown source no.u"],
            ),
            // The catalog and the access of the project play no part.
            (
                "../loop-sim.nfproj",
                "catalog \"catalog\"",
                "catalog \"no\"",
                &[],
            ),
            (
                "../loop-sim.nfproj",
                "output dir=\"/ext/nf\"",
                "output dir=\"/ext/nf\"\nai default=off { level no read; }",
                &[],
            ),
        ],
    );
    let mut files = loop_files();
    files.insert("../a.nfrec".to_owned(), Vec::new());
    edit(
        &mut files,
        scenario,
        "step at=0.1 to=1.0",
        "playback \"../a.nfrec\" channel=x",
    );
    assert_eq!(findings(&files, scenario), [""; 0]);
}

#[test]
fn a_project_can_be_below_the_scenario() {
    let mut files: Files = loop_files()
        .into_iter()
        .map(|(path, bytes)| (path.replacen("../", "a/b/", 1), bytes))
        .collect();
    for (from, to) in [
        ("\"../loop", "\"a/b/loop"),
        ("\"../catalog", "\"a/b/catalog"),
    ] {
        edit(&mut files, "loop.nfscen", from, to);
    }
    assert_eq!(findings(&files, "loop.nfscen"), [""; 0]);
    // The library is in the directory of the scenario itself.
    for name in ["lowpass1.nfgraph", "sine_gen.nfgraph", "wave.nflib"] {
        let bytes = files.remove(&format!("a/b/lib/nf-wave/{name}"));
        files.insert(name.to_owned(), bytes.expect("file exists"));
    }
    edit(&mut files, "a/b/loop-sim.nfproj", "lib/nf-wave", "../..");
    assert_eq!(findings(&files, "loop.nfscen"), [""; 0]);
    files.remove("wave.nflib");
    assert_eq!(
        findings(&files, "loop.nfscen"),
        [
            "a/b/loop-sim.nfproj:11:14: error: [library error]: Expected one .nflib file in ., found 0"
        ]
    );
}

#[test]
fn names_of_a_loop_are_checked() {
    let scenario = "loop.nfscen";
    let graph = "loop.nfgraph";
    check_changes(
        &loop_files(),
        scenario,
        &[
            (
                scenario,
                "test \"loop_test\"",
                "test \"no\"",
                &["loop.nfscen:8:6: [reference error]: Unknown graph no"],
            ),
            (
                scenario,
                "test \"loop_test\"",
                "test \"wave/no\"",
                &["loop.nfscen:8:6: [reference error]: Unknown graph wave/no"],
            ),
            (
                scenario,
                "stimulus \"setpoint\"",
                "stimulus \"sp\"",
                &[
                    "loop.nfscen:2:1: [scenario error]: Missing stimulus setpoint",
                    "loop.nfscen:16:10: [reference error]: Unknown signal sp",
                ],
            ),
            (
                scenario,
                "schedule loop frequency=1000 priority=4\n",
                "",
                &[
                    "loop.nfscen:2:1: [scenario error]: Missing frequency of schedule loop",
                    "loop.nfscen:2:1: [scenario error]: Missing priority of schedule loop",
                ],
            ),
            (
                scenario,
                " priority=4",
                "",
                &["loop.nfscen:11:10: [scenario error]: Missing priority of schedule loop"],
            ),
            (
                scenario,
                "frequency=1000 ",
                "",
                &["loop.nfscen:11:10: [scenario error]: Missing frequency of schedule loop"],
            ),
            (
                scenario,
                "param \"ctrl/ki\"",
                "schedule fast priority=1\nparam \"ctrl/ki\"",
                &["loop.nfscen:12:10: [reference error]: Unknown schedule fast"],
            ),
            (
                scenario,
                "ctrl/ki",
                "ctrl/kd",
                &["loop.nfscen:12:7: [reference error]: Unknown parameter ctrl/kd"],
            ),
            (
                scenario,
                "ctrl/ki",
                "no/ki",
                &["loop.nfscen:12:7: [reference error]: Unknown parameter no/ki"],
            ),
            (
                scenario,
                "ctrl/ki",
                "ki",
                &["loop.nfscen:12:7: [reference error]: Unknown parameter ki"],
            ),
            (
                scenario,
                "20.0",
                "-1",
                &["loop.nfscen:12:17: [range error]: Invalid value -1 of ctrl/ki, range 0 to 1000"],
            ),
            (
                scenario,
                "20.0",
                "#true",
                &["loop.nfscen:12:17: [type error]: Expected float for ctrl/ki, found #true"],
            ),
            // A param that follows one of the graph has its value there.
            (
                graph,
                "    input e from",
                "    param ki from=k\n    input e from",
                &[
                    "loop.nfgraph:16:14: [reference error]: Unknown parameter k",
                    "loop.nfscen:12:7: [reference error]: Unknown parameter ctrl/ki",
                ],
            ),
            (
                scenario,
                "record \"ctrl.u\"",
                "record \"ctrl.no\"",
                &["loop.nfscen:19:8: [reference error]: Unknown signal ctrl.no"],
            ),
            (
                scenario,
                "record \"ctrl.u\"",
                "record \"ctrl/sum.out\" \"plant/int.out\" \"err.out\" \"setpoint\"",
                &[],
            ),
            (
                scenario,
                "record \"ctrl.u\"",
                "record \"ctrl/no.out\"",
                &["loop.nfscen:19:8: [reference error]: Unknown signal ctrl/no.out"],
            ),
            (
                scenario,
                "record \"ctrl.u\"",
                "record \"err/a.out\"",
                &["loop.nfscen:19:8: [reference error]: Unknown signal err/a.out"],
            ),
            (
                scenario,
                "check \"y\"",
                "check \"z\"",
                &["loop.nfscen:21:7: [reference error]: Unknown signal z"],
            ),
            (
                graph,
                "module=sub_f",
                "module=mpu_9",
                &["loop.nfgraph:18:11: [reference error]: Unknown module mpu_9 of block err"],
            ),
            (
                "../pi.nfgraph",
                "module=int_f",
                "module=no_f",
                &["../pi.nfgraph:21:9: [reference error]: Unknown module no_f of block ctrl/i"],
            ),
            (
                "../pi.nfgraph",
                "module=int_f",
                "graph=loop_test",
                &["loop.nfgraph:13:12: [graph error]: Recursive graph pi"],
            ),
        ],
    );
}

#[test]
fn names_of_a_cut_project_are_checked() {
    let scenario = "lowpass.nfscen";
    let cut = "cut fast_src gen";
    check_changes(
        &bench_files(),
        scenario,
        &[
            (
                scenario,
                cut,
                "cut fast_src gen no",
                &["lowpass.nfscen:7:18: [reference error]: Unknown block no"],
            ),
            (
                scenario,
                cut,
                "cut gen",
                &[
                    "lowpass.nfscen:10:15: [scenario error]: Duplicate frequency of schedule fast, expected override=#true",
                ],
            ),
            (
                scenario,
                cut,
                "cut fast_src gen slow_src",
                &["lowpass.nfscen:2:1: [scenario error]: Missing frequency of schedule slow"],
            ),
            (
                scenario,
                cut,
                "cut fast_src",
                &["lowpass.nfscen:13:10: [reference error]: Unknown signal gen.out"],
            ),
            (
                scenario,
                cut,
                "cut fast_src gen tf",
                &["lowpass.nfscen:2:1: [scenario error]: Missing stimulus tf.out"],
            ),
            (
                scenario,
                "stimulus",
                "stimulus \"gen_sin.out\" { constant 0; }\nstimulus",
                &["lowpass.nfscen:13:10: [reference error]: Unknown signal gen_sin.out"],
            ),
            // Nothing reads the output of a block that is left out as well.
            (
                scenario,
                "cut fast_src gen\nduration 1.0",
                "cut fast_src gen filt\nduration 1.0",
                &[],
            ),
            (
                scenario,
                "lp_gain",
                "lp_no",
                &["lowpass.nfscen:11:7: [reference error]: Unknown parameter lp_no"],
            ),
            (
                "../system.nfgraph",
                "input in_1 from=\"gen.out\"",
                "input in_1 from=\"gen.no\"",
                &["../system.nfgraph:69:16: [reference error]: Unknown source gen.no"],
            ),
            // The catalog lacks the module, which matters only while it runs.
            (
                "../system.nfgraph",
                "gen module=add_f",
                "gen module=no_f",
                &[],
            ),
            (
                "../system.nfgraph",
                "fast_src module=sch_timer",
                "fast_src module=no_f",
                &[],
            ),
        ],
    );
}

#[test]
fn signals_are_floats() {
    let graph = "loop.nfgraph";
    let mut files = loop_files();
    edit(
        &mut files,
        graph,
        "block ctrl",
        "inport armed {\n    at 0 0\n}\nblock rx module=fport {\n    at 0 0\n}
block link module=nfcp {\n    at 0 0\n    input prohibit_write from=armed\n}\nblock ctrl",
    );
    edit(
        &mut files,
        "loop.nfscen",
        "record \"ctrl.u\"",
        "stimulus armed { constant 1; }\nrecord \"ctrl.u\" \"rx.failsafe\" armed",
    );
    assert_eq!(
        findings(&files, "loop.nfscen"),
        [
            "loop.nfscen:19:10: error: [type error]: Expected float for armed, found bool",
            "loop.nfscen:20:17: error: [type error]: Expected float for rx.failsafe, found bool",
        ]
    );
    // The type of an output whose module the catalog lacks is the one of its
    // reader.
    edit(&mut files, graph, "inport armed {\n    at 0 0\n}\n", "");
    edit(&mut files, graph, "from=armed", "from=\"rx.any\"");
    edit(&mut files, graph, "module=fport", "module=no_port");
    edit(&mut files, "loop.nfscen", "duration", "cut rx\nduration");
    edit(
        &mut files,
        "loop.nfscen",
        "stimulus armed",
        "stimulus \"rx.any\"",
    );
    edit(&mut files, "loop.nfscen", " \"rx.failsafe\" armed", "");
    assert_eq!(
        findings(&files, "loop.nfscen"),
        ["loop.nfscen:20:10: error: [type error]: Expected float for rx.any, found bool"]
    );
}

#[test]
fn the_project_of_a_scenario_compiles_as_on_its_own() {
    let mut files = common::projects::project("bench-lib");
    let own = common::projects::load(&files, "bench-lib.nfproj").expect("project loads");
    let own = compile(&own).expect("project compiles");
    files = files
        .into_iter()
        .map(|(path, bytes)| (format!("../{path}"), bytes))
        .collect();
    let scenario = "nodeflight-scenario version=1
project \"../bench-lib.nfproj\"
catalog \"../catalog\"
duration 1
";
    files.insert("s.nfscen".to_owned(), scenario.into());
    let loaded = load(&files, "s.nfscen").expect("scenario loads");
    let compiled = compile(loaded.project()).expect("project compiles");
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).expect("output is UTF-8");
    for (own, file) in own.files.iter().zip(&compiled.files) {
        assert_eq!(own.name, file.name);
        // The manifest lists the inputs, one of which is the scenario.
        if !own.name.ends_with(".nfman") {
            assert_eq!(text(&own.bytes), text(&file.bytes).replace("../", ""));
        }
    }
}

/// Runs of damaged text per scenario.
const RUNS: usize = 400;

#[test]
fn damaged_scenarios_resolve_or_have_errors() {
    const PIECES: [&[u8]; 14] = [
        b"\n",
        b"\"",
        b"{",
        b"}",
        b"cut ctrl\n",
        b"test pi\n",
        b"test \"wave/lowpass1\"\n",
        b".",
        b"/",
        b"out",
        b"1",
        b"record \"plant.out\"\n",
        b"setpoint",
        b" override=#true",
    ];
    let mut random = common::Random(0x9e37_79b9_7f4a_7c15);
    let mut counts = [0; 2];
    for (files, name) in [
        (loop_files(), "loop.nfscen"),
        (bench_files(), "lowpass.nfscen"),
    ] {
        let graph = if name == "loop.nfscen" {
            "loop.nfgraph"
        } else {
            "../system.nfgraph"
        };
        for run in 0..RUNS {
            let mut files = files.clone();
            let path = if run % 2 == 0 { name } else { graph };
            let bytes = files.get_mut(path).expect("file exists");
            common::mutate(bytes, &PIECES, &mut random);
            counts[usize::from(findings(&files, name).is_empty())] += 1;
        }
    }
    assert!(counts.iter().all(|count| *count > 20), "{counts:?}");
}
