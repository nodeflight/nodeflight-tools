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

use common::descriptions::{Case, file, lines, replace};
use common::projects::{Files, edit, texts};
use common::scenarios::{add, bench_files, load, loop_files};
use nf_core::catalog::LinkType;
use nf_core::compile::bench::build;
use nf_core::compile::compile;
use nf_core::compile::scenario::{
    InputOrigin, InputValues, NeededType, OutputOrigin, ScenarioInput, ScheduleFrequency,
    SchedulePriority, SignalLimits, SignalType, ValueSource, block_support, needs, resolve,
};
use nf_core::format::Format;
use nf_core::model::{
    BoolLimit, BoolWaveform, FloatLimit, FloatWaveform, Limit, LimitBounds, Real, RecordedChannel,
    Scenario, Waveform, canonical, check,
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
    let Waveform::Float(FloatWaveform::Step { at, from, to }) = &stimulus.waveform else {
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
        [
            Limit::Float(FloatLimit::Settle { .. }),
            Limit::Float(FloatLimit::Overshoot { .. })
        ]
    ));
    let limits = &scenario
        .checks
        .get("ctrl.u")
        .expect("signal is listed")
        .limits;
    let [
        Limit::Float(FloatLimit::Range {
            bounds,
            after,
            until: None,
        }),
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
        matches!(&stimulus.waveform, Waveform::Playback(RecordedChannel { channel, .. })
        if channel.value.as_str() == "imu.gyro_x")
    );
}

/// Scenario of bools alone.
const BOOLS: &str = r#"nodeflight-scenario version=1

project "p.nfproj"
catalog "c"
duration 1

stimulus "arm" {
    switch 0.2 0.6 0.8 from=#false
}
stimulus "run_criteria" {
    constant #true
}

check "armed" {
    holds #false after=0.1 until=0.2
    holds #true after=0.9
    changes 0.2 0.4 0.8 from=#false within=0.0
}
"#;

#[test]
fn bools_are_read() {
    let scenario = Scenario::parse(&file("s.nfscen", BOOLS)).expect("file is valid");
    let waveform = |signal: &str| {
        let stimulus = scenario.stimuli.get(signal).expect("signal is listed");
        stimulus.waveform.clone()
    };
    let Waveform::Bool(BoolWaveform::Switch { from, times }) = waveform("arm") else {
        panic!("{:?}", waveform("arm"));
    };
    let times: Vec<_> = times.iter().map(|time| time.value.exact()).collect();
    assert_eq!((from.value, times), (false, vec![0.2, 0.6, 0.8]));
    assert!(matches!(
        waveform("run_criteria"),
        Waveform::Bool(BoolWaveform::Constant(value)) if value.value
    ));
    let limits = &scenario
        .checks
        .get("armed")
        .expect("signal is listed")
        .limits;
    let [
        Limit::Bool(BoolLimit::Holds { until: Some(_), .. }),
        Limit::Bool(BoolLimit::Holds { until: None, .. }),
        Limit::Bool(BoolLimit::Changes { times, .. }),
    ] = &limits[..]
    else {
        panic!("{limits:?}");
    };
    assert_eq!(times.len(), 3);
    let shown = |limit: &Limit| match limit {
        Limit::Float(limit) => limit.to_string(),
        Limit::Bool(limit) => limit.to_string(),
    };
    let shown: Vec<_> = limits.iter().map(shown).collect();
    assert_eq!(
        shown,
        [
            "holds #false after=0.1 until=0.2",
            "holds #true after=0.9",
            "changes 0.2 0.4 0.8 from=#false within=0.0",
        ]
    );
    assert_eq!(formatted(BOOLS), BOOLS);
    let again = Scenario::parse(&file("s.nfscen", &scenario.to_text()));
    assert_eq!(again.expect("text is valid"), scenario);
    let source = BOOLS
        .replace("0.2 0.6 0.8 from=#false", "from=#false 2e-1 0.6 0.8")
        .replace("#true after=0.9", "until=1 #true after=0.0")
        .replace(
            "from=#false within=0.0\n",
            "within=0.0 from=#false\n    range min=0\n",
        );
    let expected = BOOLS
        .replace("#true after=0.9", "#true until=1")
        .replace("    holds #false", "    range min=0\n    holds #false");
    assert_eq!(formatted(&source), expected);
}

#[test]
fn nodes_of_bools_follow_the_table() {
    let missing =
        |place: &str, key: &str| format!("{place}: [schema error]: Missing property {key}");
    let from = missing("8:5", "from");
    let within = missing("17:5", "within");
    let from_of_check = missing("17:5", "from");
    check_cases(
        BOOLS,
        &[
            ("0.8 from=#false", "0.8", &[&from]),
            (" within=0.0", "", &[&within]),
            ("0.8 from=#false within", "0.8 within", &[&from_of_check]),
            (
                "switch 0.2 0.6 0.8",
                "switch",
                &["8:5: [schema error]: Expected 1 or more arguments, found 0"],
            ),
            (
                "changes 0.2 0.4 0.8",
                "changes",
                &["17:5: [schema error]: Expected 1 or more arguments, found 0"],
            ),
            (
                "holds #false",
                "holds",
                &["15:5: [schema error]: Expected 1 arguments, found 0"],
            ),
            (
                "holds #false",
                "holds 0",
                &["15:11: [schema error]: Invalid bool 0"],
            ),
            (
                "constant #true",
                "constant off",
                &["11:14: [schema error]: Invalid float or bool off"],
            ),
            (
                "0.8 from=#false",
                "0.8 from=0",
                &["8:24: [schema error]: Invalid bool 0"],
            ),
            (
                "0.2 0.6",
                "0.2 #true",
                &["8:16: [schema error]: Invalid float #true"],
            ),
            (
                "0.2 0.6",
                "-0.2 0.6",
                &["8:12: [range error]: Invalid value -0.2 of switch, range 0 to inf"],
            ),
            (
                "within=0.0",
                "within=-1",
                &["17:37: [range error]: Invalid value -1 of within, range 0 to inf"],
            ),
            // Times have a sample after them, and an order.
            (
                "0.6 0.8",
                "0.6 1",
                &["8:20: [range error]: Invalid value 1 of switch, expected below duration 1"],
            ),
            (
                "0.6 0.8",
                "0.8 0.6",
                &["8:20: [range error]: Invalid value 0.6 of switch, expected above 0.8"],
            ),
            (
                "0.4 0.8 from",
                "0.4 0.4 from",
                &["17:21: [range error]: Invalid value 0.4 of changes, expected above 0.4"],
            ),
            (
                "0.4 0.8 from",
                "0.4 1.5 from",
                &["17:21: [range error]: Invalid value 1.5 of changes, expected below duration 1"],
            ),
            ("0.2 0.6", "0 0.6", &[]),
            (
                "until=0.2",
                "until=0.1",
                &["15:28: [range error]: Invalid value 0.1 of until, expected above after 0.1"],
            ),
            (
                "after=0.9",
                "after=1",
                &["16:17: [range error]: Invalid value 1 of after, expected below duration 1"],
            ),
        ],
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
                &["10:1: [schema error]: Expected at least one of frequency, priority, pause"],
            ),
            (
                " frequency=1000 priority=4",
                " override=#true",
                &["10:1: [schema error]: Expected at least one of frequency, priority, pause"],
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
                    "13:1: [schema error]: Expected one of constant, step, ramp, sine, chirp, switch, playback",
                ],
            ),
            (
                "to=1.0\n}\nrecord",
                "to=1.0\n    constant 1\n}\nrecord",
                &[
                    "13:1: [schema error]: Expected one of constant, step, ramp, sine, chirp, switch, playback",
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
                &[
                    "22:1: [schema error]: Expected at least one of range, settle, overshoot, holds, changes",
                ],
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

/// Returns [`LOOP`] with nodes in its schedule.
fn paused(pauses: &str) -> String {
    replace(
        LOOP,
        "priority=4\n",
        &format!("priority=4 {{\n{pauses}\n}}\n"),
    )
}

#[test]
fn pauses_are_read_in_the_order_of_time() {
    let text = paused(
        "pause until=0.8 after=0.5; pause after=0.0 until=1e-6; pause after=0.10 until=0.5;",
    );
    assert_eq!(errors(&text), [""; 0]);
    let scenario = Scenario::parse(&file("s.nfscen", &text)).expect("file is valid");
    let schedule = scenario.schedules.get("loop").expect("schedule is listed");
    let pauses = schedule.pauses.iter().map(|pause| pause.time());
    let pauses: Vec<_> = pauses.map(|time| time.expect("pause is valid")).collect();
    let expected = [(0, 1), (100_000, 500_000), (500_000, 800_000)];
    assert_eq!(
        pauses
            .iter()
            .map(|pause| (pause.after_us(), pause.until_us()))
            .collect::<Vec<_>>(),
        expected
    );
    let model = scenario.to_text();
    assert_eq!(
        Scenario::parse(&file("s.nfscen", &model)).as_ref(),
        Ok(&scenario)
    );

    // A schedule can have pauses alone.
    let text = replace(
        &paused("pause after=0 until=1;"),
        "frequency=1000 priority=4",
        "",
    );
    assert_eq!(errors(&text), [""; 0]);
    let scenario = Scenario::parse(&file("s.nfscen", &text)).expect("file is valid");
    let schedule = scenario.schedules.get("loop").expect("schedule is listed");
    assert_eq!((schedule.rates, schedule.pauses.len()), (None, 1));
}

#[test]
fn the_canonical_form_sorts_pauses_by_time() {
    // The bytes of the numbers have another order.
    let text = paused(
        "// Second\npause until=20.5 after=10 // both\npause after=2.5 until=3\n// First\npause after=0x0 until=5e-1\n// End",
    );
    let text = replace(&text, "duration 1.0", "duration 100.0");
    let expected = "priority=4 {
    // First
    pause after=0 until=0.5
    pause after=2.5 until=3
    // Second
    pause after=10 until=20.5 // both
    // End
}
";
    let found = formatted(&text);
    assert!(found.contains(expected), "{found}");
    assert_eq!(formatted(&found), found);
}

#[test]
fn pauses_have_rules() {
    let check = |pauses: &str, expected: &[&str]| {
        assert_eq!(errors(&paused(pauses)), expected, "{pauses}");
    };
    check("pause after=0 until=1", &[]);
    check("pause after=0.2 until=0.3; pause after=0.1 until=0.2", &[]);
    check("pause after=0.000001 until=0.999999", &[]);
    check(
        "pause after=0.5 until=0.5",
        &["11:17: [range error]: Invalid value 0.5 of until, expected above after 0.5"],
    );
    check(
        "pause after=0.5 until=0.4",
        &["11:17: [range error]: Invalid value 0.4 of until, expected above after 0.5"],
    );
    check(
        "pause after=1 until=2",
        &[
            "11:7: [range error]: Invalid value 1 of after, expected below duration 1.0",
            "11:15: [range error]: Invalid value 2 of until, expected at most duration 1.0",
        ],
    );
    check(
        "pause after=0.1234567 until=0.5000005",
        &[
            "11:7: [range error]: Invalid value 0.1234567 of after, expected whole microseconds",
            "11:23: [range error]: Invalid value 0.5000005 of until, expected whole microseconds",
        ],
    );
    check(
        "pause after=-0.1 until=2147.483648",
        &[
            "11:7: [range error]: Invalid value -0.1 of after, range 0 to 2147.483647",
            "11:18: [range error]: Invalid value 2147.483648 of until, range 0 to 2147.483647",
        ],
    );
    check(
        "pause after=0.4 until=0.8; pause after=0.1 until=0.400001",
        &["11:1: [range error]: Invalid pause 0.4 to 0.8 of loop, overlaps 0.1 to 0.400001"],
    );
    check(
        "pause after=0.5",
        &["11:1: [schema error]: Missing property until"],
    );
    check(
        "pause until=0.5",
        &["11:1: [schema error]: Missing property after"],
    );
    check(
        "pause 0.1 after=0.5 until=0.6",
        &["11:1: [schema error]: Expected 0 arguments, found 1"],
    );
    check(
        "puase after=0.5 until=0.6",
        &["11:1: [schema error]: Unknown node puase"],
    );
    // A misspelled pause is one mistake of a schedule without a rate, too.
    let text = replace(&paused("puase;"), "frequency=1000 priority=4", "");
    assert_eq!(errors(&text), ["11:1: [schema error]: Unknown node puase"]);
    let text = replace(
        &paused("pause after=1 until=2000;"),
        "duration 1.0",
        "duration 3000",
    );
    assert_eq!(errors(&text), [""; 0]);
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
    assert_eq!(input.signal.value.as_str(), "setpoint");
    // `ctrl.u` is checked and recorded, and is there once.
    let outputs = resolved.outputs.iter();
    let outputs: Vec<_> = outputs
        .map(|o| (o.signal.as_str(), o.origin, !o.limits.is_empty()))
        .collect();
    assert_eq!(
        outputs,
        [
            ("y", OutputOrigin::Outport, true),
            ("ctrl.u", OutputOrigin::Block, true)
        ]
    );
    let schedules = resolved.schedules.iter();
    let schedules: Vec<_> = schedules
        .map(|s| (s.name, s.frequency, s.priority))
        .collect();
    let rate = ScheduleFrequency::Scenario(1000);
    assert_eq!(
        schedules,
        [
            ("loop", rate, SchedulePriority::Scenario(4)),
            ("plant", rate, SchedulePriority::Scenario(3)),
        ]
    );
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
                "block again module=sim_in_f {\n    at 0 0\n    arg schedule=loop name=setpoint\n}\nblock setpoint",
                &["system.nfgraph:50:23: [name error]: Duplicate signal setpoint"],
            ),
        ],
    );
}

/// Removes the nodes `name` with their children from a scenario.
fn without(files: &mut Files, file: &str, name: &str) {
    let text = String::from_utf8(files[file].clone()).expect("fixture is text");
    let mut is_inside = false;
    let kept = text.lines().filter(|line| {
        let is_start = line.split(' ').next() == Some(name);
        let is_dropped = is_inside || is_start;
        is_inside = is_dropped && !line.ends_with('}') && (is_inside || line.ends_with('{'));
        !is_dropped
    });
    let kept: Vec<_> = kept.collect();
    files.insert(file.to_owned(), kept.join("\n").into_bytes());
}

#[test]
fn a_scenario_needs_the_inputs_that_it_has() {
    let cases = [
        (loop_files(), "loop.nfscen"),
        (bench_files(), "lowpass.nfscen"),
        (bool_files(), "loop.nfscen"),
    ];
    for (mut files, name) in cases {
        let whole = load(&files, name).expect("scenario loads");
        let whole = resolve(&whole).expect("scenario is valid");
        without(&mut files, name, "stimulus");
        let bare = load(&files, name).expect("scenario loads");
        assert!(resolve(&bare).is_err());
        let needs = needs(&bare).expect("graph is known");
        let needed = needs.inputs.iter();
        let needed: Vec<_> = needed
            .map(|input| (&input.signal, input.origin, input.signal_type))
            .collect();
        let given = whole.inputs.iter();
        let given: Vec<_> = given
            .map(|input| {
                let signal_type = NeededType::Known(input.values.signal_type());
                (&input.signal.value, input.origin, signal_type)
            })
            .collect();
        assert_eq!(needed, given, "{name}");
    }
}

#[test]
fn results_leave_the_blocks_that_run() {
    let results = |files: &Files, name: &str| {
        let loaded = load(files, name).expect("scenario loads");
        let results = needs(&loaded).expect("graph is known").results.into_iter();
        results.map(|name| name.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(results(&loop_files(), "loop.nfscen"), ["y"]);
    // The block `probe` of the top graph records it.
    let mut files = loop_files();
    let step = files.remove("../step.nfscen").expect("fixture exists");
    files.insert("step.nfscen".to_owned(), step);
    let project = "project \"../loop-sim.nfproj\"";
    edit(
        &mut files,
        "step.nfscen",
        "project \"loop-sim.nfproj\"",
        project,
    );
    edit(&mut files, "step.nfscen", "catalog \"", "catalog \"../");
    assert_eq!(results(&files, "step.nfscen"), ["plant.out"]);
    let loaded = load(&loop_files(), "loop.nfscen").expect("scenario loads");
    let signals = needs(&loaded).expect("graph is known").signals;
    let signals: Vec<_> = signals.iter().map(|name| name.as_str()).collect();
    assert_eq!(signals, ["y", "ctrl.u", "err.out", "plant.out", "setpoint"]);
    let mut files = bench_files();
    // The block `gen` reads others that run.
    assert_eq!(results(&files, "lowpass.nfscen"), ["gen_amp_m.out"]);
    // `lp_err` reads `gen`, which does not run, and `lp`.
    let cut = "cut fast_src gen lp_err";
    edit(&mut files, "lowpass.nfscen", "cut fast_src gen", cut);
    assert_eq!(
        results(&files, "lowpass.nfscen"),
        ["gen_amp_m.out", "lp.out"]
    );
}

#[test]
fn a_scenario_needs_the_values_of_schedules_that_the_graph_lacks() {
    let schedules = |mut files: Files, name: &str| {
        without(&mut files, name, "schedule");
        let loaded = load(&files, name).expect("scenario loads");
        let needs = needs(&loaded).expect("graph is known");
        let schedules = needs.schedules.into_iter();
        let schedules = schedules.map(|own| {
            (
                own.name.to_string(),
                own.needs_frequency,
                own.needs_priority,
            )
        });
        schedules.collect::<Vec<_>>()
    };
    assert_eq!(
        schedules(loop_files(), "loop.nfscen"),
        [
            ("loop".to_owned(), true, true),
            ("plant".to_owned(), true, true)
        ]
    );
    assert_eq!(
        schedules(bench_files(), "lowpass.nfscen"),
        [
            ("fast".to_owned(), true, false),
            ("slow".to_owned(), false, false)
        ]
    );
}

#[test]
fn a_permit_of_a_cut_block_is_no_possible_input() {
    let mut files = loop_files();
    edit(
        &mut files,
        "loop.nfgraph",
        "block ctrl",
        "block gate module=arming_always {\n    at 0 0\n    arg schedule=loop\n}
block shown module=arming_to_bool {\n    at 0 0\n    arg schedule=loop\n    input in from=\"gate.out\"\n}
block ctrl",
    );
    edit(
        &mut files,
        "loop.nfscen",
        "duration 1.0",
        "cut gate\nduration 1.0",
    );
    let loaded = load(&files, "loop.nfscen").expect("scenario loads");
    let needs = needs(&loaded).expect("graph is known");
    let inputs = needs.inputs.iter();
    let types: Vec<_> = inputs
        .map(|input| (input.signal.as_str(), input.signal_type))
        .collect();
    assert_eq!(
        types,
        [
            ("gate.out", NeededType::Unsupported(LinkType::Arming)),
            ("setpoint", NeededType::Known(SignalType::Float)),
        ]
    );
}

#[test]
fn needs_of_an_unknown_graph_are_errors() {
    let mut files = loop_files();
    edit(
        &mut files,
        "loop.nfscen",
        "test \"loop_test\"",
        "test other",
    );
    let loaded = load(&files, "loop.nfscen").expect("scenario loads");
    let errors = needs(&loaded).expect_err("graph is not known");
    assert!(
        texts(&errors)
            .iter()
            .any(|error| error.contains("[reference error]: Unknown graph other")),
        "{errors:?}"
    );
    assert!(block_support(&loaded).simulated.is_empty());
}

#[test]
fn blocks_that_need_a_device_are_foreign() {
    // The timer drives a schedule by other means than simulated time.
    let foreign = |files: &Files, name: &str| {
        let loaded = load(files, name).expect("scenario loads");
        let names = block_support(&loaded).foreign.into_iter();
        names.map(|name| name.to_string()).collect::<Vec<_>>()
    };
    let mut files = bench_files();
    assert_eq!(foreign(&files, "lowpass.nfscen"), ["fast_src"]);
    edit(
        &mut files,
        "../system.nfgraph",
        "block gen module=add_f",
        "block gen module=no_such",
    );
    assert_eq!(foreign(&files, "lowpass.nfscen"), ["fast_src", "gen"]);
    // An instance is foreign with a block inside of it.
    let mut files = loop_files();
    assert!(foreign(&files, "loop.nfscen").is_empty());
    edit(
        &mut files,
        "../lib/nf-wave/lowpass1.nfgraph",
        "block int module=int_f",
        "block int module=no_such",
    );
    assert_eq!(foreign(&files, "loop.nfscen"), ["plant"]);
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
                &["loop.nfscen:18:14: [io error]: Cannot read ../a.nfrec"],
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
                &["loop.nfgraph:28:14: [reference error]: Unknown source no.u"],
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
                "output dir=\"/ext/nf\"\nai default=read { level no read; }",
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
                    "loop.nfscen:17:10: [reference error]: Unknown signal sp",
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
                "loop frequency=1000 ",
                "loop ",
                &["loop.nfscen:11:10: [scenario error]: Missing frequency of schedule loop"],
            ),
            (
                scenario,
                "param \"ctrl/ki\"",
                "schedule fast priority=1\nparam \"ctrl/ki\"",
                &["loop.nfscen:13:10: [reference error]: Unknown schedule fast"],
            ),
            (
                scenario,
                "ctrl/ki",
                "ctrl/kd",
                &["loop.nfscen:13:7: [reference error]: Unknown parameter ctrl/kd"],
            ),
            (
                scenario,
                "ctrl/ki",
                "no/ki",
                &["loop.nfscen:13:7: [reference error]: Unknown parameter no/ki"],
            ),
            (
                scenario,
                "ctrl/ki",
                "ki",
                &["loop.nfscen:13:7: [reference error]: Unknown parameter ki"],
            ),
            (
                scenario,
                "20.0",
                "-1",
                &["loop.nfscen:13:17: [range error]: Invalid value -1 of ctrl/ki, range 0 to 1000"],
            ),
            (
                scenario,
                "20.0",
                "#true",
                &["loop.nfscen:13:17: [type error]: Expected float for ctrl/ki, found #true"],
            ),
            // A param that follows one of the graph has its value there.
            (
                graph,
                "    input e from",
                "    param ki from=k\n    input e from",
                &[
                    "loop.nfgraph:17:14: [reference error]: Unknown parameter k",
                    "loop.nfscen:13:7: [reference error]: Unknown parameter ctrl/ki",
                ],
            ),
            (
                scenario,
                "record \"ctrl.u\"",
                "record \"ctrl.no\"",
                &["loop.nfscen:20:8: [reference error]: Unknown signal ctrl.no"],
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
                &["loop.nfscen:20:8: [reference error]: Unknown signal ctrl/no.out"],
            ),
            (
                scenario,
                "record \"ctrl.u\"",
                "record \"err/a.out\"",
                &["loop.nfscen:20:8: [reference error]: Unknown signal err/a.out"],
            ),
            (
                scenario,
                "check \"y\"",
                "check \"z\"",
                &["loop.nfscen:22:7: [reference error]: Unknown signal z"],
            ),
            (
                graph,
                "module=sub_f",
                "module=mpu_9",
                &["loop.nfgraph:19:11: [reference error]: Unknown module mpu_9 of block err"],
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
                &["loop.nfgraph:14:12: [graph error]: Recursive graph pi"],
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
                "input pos from=\"gen.out\"",
                "input pos from=\"gen.no\"",
                &["../system.nfgraph:69:15: [reference error]: Unknown source gen.no"],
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

/// Loop with a bool inport, a block with bool outputs and a reader of an int.
fn bool_files() -> Files {
    let mut files = loop_files();
    edit(
        &mut files,
        "loop.nfgraph",
        "block ctrl",
        "inport armed {\n    at 0 0\n}\nblock rx module=fport {\n    at 0 0\n}
block link module=nfcp {\n    at 0 0\n    input prohibit_write from=armed\n}\nblock ctrl",
    );
    edit(
        &mut files,
        "loop.nfscen",
        "record \"ctrl.u\"",
        "stimulus armed { constant #true; }\nrecord \"ctrl.u\" \"rx.failsafe\" armed",
    );
    files
}

#[test]
fn signals_are_floats_or_bools() {
    let mut files = bool_files();
    let scenario = "loop.nfscen";
    let loaded = load(&files, scenario).expect("scenario loads");
    let resolved = resolve(&loaded).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let inputs = resolved.inputs.iter();
    let inputs: Vec<_> = inputs
        .map(|input| (input.signal.value.as_str(), input.values.signal_type()))
        .collect();
    let expected = [("armed", SignalType::Bool), ("setpoint", SignalType::Float)];
    assert_eq!(inputs, expected);
    let outputs = resolved.outputs.iter();
    let outputs: Vec<_> = outputs
        .map(|output| (output.signal.as_str(), output.limits.signal_type()))
        .collect();
    let expected = [
        ("y", SignalType::Float),
        ("ctrl.u", SignalType::Float),
        ("rx.failsafe", SignalType::Bool),
        ("armed", SignalType::Bool),
    ];
    assert_eq!(outputs, expected);
    // The signal tells the type of a playback.
    let playback = "playback \"r.nfrec\" channel=c";
    edit(&mut files, scenario, "constant #true", playback);
    edit(&mut files, scenario, "step at=0.1 to=1.0", playback);
    // Its content is read by the run alone.
    files.insert("r.nfrec".to_owned(), Vec::new());
    let loaded = load(&files, scenario).expect("scenario loads");
    let resolved = resolve(&loaded).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    assert!(matches!(
        resolved.inputs[..],
        [
            ScenarioInput {
                values: InputValues::Bool(ValueSource::Playback(_)),
                ..
            },
            ScenarioInput {
                values: InputValues::Float(ValueSource::Playback(_)),
                ..
            }
        ]
    ));
}

#[test]
fn the_types_of_a_scenario_are_those_of_its_signals() {
    let scenario = "loop.nfscen";
    check_changes(
        &bool_files(),
        scenario,
        &[
            (
                scenario,
                "constant #true",
                "constant 1",
                &[
                    "loop.nfscen:20:10: [type error]: Expected bool for armed, found float of constant",
                ],
            ),
            (
                scenario,
                "step at=0.1 to=1.0",
                "switch 0.1 from=#false",
                &[
                    "loop.nfscen:17:10: [type error]: Expected float for setpoint, found bool of switch",
                ],
            ),
            (
                scenario,
                "stimulus armed { constant #true; }\n",
                "",
                &["loop.nfscen:2:1: [scenario error]: Missing stimulus armed"],
            ),
            (
                scenario,
                "    settle",
                "    holds #true\n    settle",
                &["loop.nfscen:23:7: [type error]: Expected float for y, found bool of holds"],
            ),
            (
                scenario,
                "check \"y\"",
                "check armed { range max=1; }\ncheck \"y\"",
                &["loop.nfscen:23:7: [type error]: Expected bool for armed, found float of range"],
            ),
            (
                scenario,
                "check \"y\"",
                "check \"rx.failsafe\" { holds #true; settle to=1 tolerance=0 after=0; }\ncheck \"y\"",
                &[
                    "loop.nfscen:23:7: [type error]: Expected bool for rx.failsafe, found float of settle",
                ],
            ),
        ],
    );
}

#[test]
fn a_stimulus_or_limit_tells_an_unknown_type() {
    // Nothing reads the inport.
    let mut files = loop_files();
    edit(
        &mut files,
        "loop.nfgraph",
        "block ctrl",
        "inport unread { at 0 0; }\nblock ctrl",
    );
    edit(
        &mut files,
        "loop.nfscen",
        "record \"ctrl.u\"",
        "stimulus unread { constant #true; }\nrecord \"ctrl.u\"\ncheck unread { holds #true; }",
    );
    check_changes(
        &files,
        "loop.nfscen",
        &[(
            "loop.nfscen",
            "holds #true",
            "range max=1",
            &["loop.nfscen:22:7: [type error]: Expected bool for unread, found float of range"],
        )],
    );
    let loaded = load(&files, "loop.nfscen").expect("scenario loads");
    let resolved = resolve(&loaded).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let limits = resolved.outputs.iter().map(|output| &output.limits);
    let bools =
        limits.filter(|limits| matches!(limits, SignalLimits::Bool(limits) if limits.len() == 1));
    assert_eq!(bools.count(), 1);
}

#[test]
fn a_reader_tells_the_type_of_an_unknown_output() {
    // The type of an output whose module the catalog lacks is the one of its
    // reader.
    let mut files = bool_files();
    let (graph, scenario) = ("loop.nfgraph", "loop.nfscen");
    edit(&mut files, graph, "inport armed {\n    at 0 0\n}\n", "");
    edit(&mut files, graph, "from=armed", "from=\"rx.any\"");
    edit(&mut files, graph, "module=fport", "module=no_port");
    edit(&mut files, scenario, "duration", "cut rx\nduration");
    edit(
        &mut files,
        scenario,
        "stimulus armed",
        "stimulus \"rx.any\"",
    );
    edit(&mut files, scenario, " \"rx.failsafe\" armed", "");
    check_changes(
        &files,
        scenario,
        &[(
            scenario,
            "constant #true",
            "constant 1.0",
            &["loop.nfscen:21:10: [type error]: Expected bool for rx.any, found float of constant"],
        )],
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
            // A bench has a project for the compiler, whatever that finds.
            if let Ok(loaded) = load(&files, name)
                && let Ok(resolved) = resolve(&loaded)
                && let Ok(bench) = build(&loaded, &resolved)
            {
                let _: Result<_, _> = compile(&bench.project);
            }
            counts[usize::from(findings(&files, name).is_empty())] += 1;
        }
    }
    assert!(counts.iter().all(|count| *count > 20), "{counts:?}");
}
