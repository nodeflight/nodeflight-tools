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

//! Acceptance of `nfsim run` with the native firmware and the catalog that its
//! build exported. The environment variables `NF_SIM_FIRMWARE` and
//! `NF_SIM_CATALOG` name them; the tests are skipped without one of them.
//!
//! No test changes the catalog, so the identity of every record is checked
//! against the build that the user has.

#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Ended, FIRMWARE, examples, named, nfsim, values};
use tempfile::TempDir;

/// Names the directory of the catalog.
const CATALOG: &str = "NF_SIM_CATALOG";

/// Examples with the catalog of the program.
struct Acceptance {
    program: PathBuf,
    scratch: TempDir,
}

impl Acceptance {
    /// Returns `None` when the test `test` is to be skipped.
    fn new(test: &str) -> Option<Self> {
        let (program, catalog) = (named(FIRMWARE, test)?, named(CATALOG, test)?);
        let index = catalog.join("catalog.nfcat");
        assert!(index.is_file(), "{CATALOG} names no catalog: {catalog:?}");
        Some(Self {
            program,
            scratch: examples(&catalog),
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    /// Runs scenarios into the directory `out`.
    fn run(&self, scenarios: &[&str], out: &str) -> Ended {
        let shown = |path: &Path| path.display().to_string();
        let scenarios: Vec<_> = scenarios
            .iter()
            .map(|name| shown(&self.path(name)))
            .collect();
        let (program, out) = (shown(&self.program), shown(&self.path(out)));
        let mut arguments = vec!["run", "--firmware", &program, "--out", &out];
        arguments.extend(scenarios.iter().map(String::as_str));
        nfsim(&arguments)
    }
}

const LOOP: &str = "examples/loop-sim/scenarios/loop.nfscen";

#[test]
fn a_closed_loop_passes_and_misses_a_tighter_limit() {
    let Some(acceptance) = Acceptance::new("a_closed_loop_passes_and_misses_a_tighter_limit")
    else {
        return;
    };
    let (code, out, err) = acceptance.run(&[LOOP], "loop");
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.starts_with("loop.nfscen: passed\n"), "{out}");

    // The loop is of first order with 20/s: 0.86 at 0.1 s after the step.
    let text = fs::read_to_string(acceptance.path(LOOP)).expect("scenario is readable");
    let settle = "settle to=1.0 tolerance=0.02 after=";
    let tight = text.replace(&format!("{settle}0.6"), &format!("{settle}0.2"));
    assert_ne!(tight, text);
    let variant = "examples/loop-sim/scenarios/tight.nfscen";
    fs::write(acceptance.path(variant), tight).expect("scenario is written");
    let (code, out, err) = acceptance.run(&[variant], "tight");
    assert_eq!(code, Some(1), "{out}{err}");
    assert!(
        out.contains(&format!("y: failed, {settle}0.2\n    first 0.8")),
        "{out}"
    );

    let (code, out, err) = acceptance.run(&[variant, LOOP], "both");
    assert_eq!(code, Some(1), "{out}{err}");
    let end = "summary: 1 passed, 1 failed, 0 error\n  1-tight: failed\n  2-loop: passed\n";
    assert!(out.ends_with(end), "{out}");
}

#[test]
fn a_project_with_simulation_modules_passes() {
    let Some(acceptance) = Acceptance::new("a_project_with_simulation_modules_passes") else {
        return;
    };
    let (code, out, err) = acceptance.run(&["examples/loop-sim/step.nfscen"], "step");
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.starts_with("step.nfscen: passed\n"), "{out}");
}

#[test]
fn a_graph_runs_alone() {
    let Some(acceptance) = Acceptance::new("a_graph_runs_alone") else {
        return;
    };
    let scenario = "examples/loop-sim/pi.nfscen";
    let text = "nodeflight-scenario version=1
project \"loop-sim.nfproj\"
catalog \"catalog\"
test pi
duration 0.5
schedule loop frequency=1000 priority=1
param kp 3.0
param ki 4.0
stimulus e { step at=0.1 to=1.0; }
check u { range min=-0.001 max=4.61; }
";
    fs::write(acceptance.path(scenario), text).expect("scenario is written");
    let (code, out, err) = acceptance.run(&[scenario], "pi");
    assert_eq!(code, Some(0), "{out}{err}");
    let output = values(&acceptance.path("pi/loop.nfrec"), "u");
    assert_eq!((output.len(), output[99]), (500, 0.0));
    for index in [100, 300, 499] {
        let expected = 3.0 + 4.0 * (index - 100) as f32 / 1000.0;
        let found = output[index];
        assert!(
            (found - expected).abs() < 0.01,
            "{index}: {found} {expected}"
        );
    }
}

#[test]
fn two_runs_give_the_same_bytes() {
    let Some(acceptance) = Acceptance::new("two_runs_give_the_same_bytes") else {
        return;
    };
    let scenarios = [LOOP, "examples/bench/scenarios/lowpass.nfscen"];
    let first = acceptance.run(&scenarios, "first");
    assert_eq!(first.0, Some(0), "{}{}", first.1, first.2);
    assert_eq!(acceptance.run(&scenarios, "second"), first);
    for name in [
        "summary.txt",
        "summary.json",
        "1-loop/report.txt",
        "1-loop/report.json",
        "1-loop/loop.nfrec",
        "2-lowpass/report.txt",
        "2-lowpass/report.json",
        "2-lowpass/fast.nfrec",
    ] {
        let read = |out| fs::read(acceptance.path(out).join(name)).expect("file is written");
        assert!(read("first") == read("second"), "{name}");
    }
}

/// Arming gate with its four inputs, at a rate that keeps a permit valid.
const ARMING_GRAPH: &str = "nodeflight-graph version=1
schedule radio
inport pre_arm { at 0 100; }
inport arm { at 0 200; }
inport arm_criteria { at 0 300; }
inport run_criteria { at 0 400; }
outport armed from=\"show.out\" { at 600 200; }
block gate module=arming_gate {
    at 200 200
    arg schedule=radio
    input pre_arm from=\"pre_arm\"
    input arm from=\"arm\"
    input arm_criteria from=\"arm_criteria\"
    input run_criteria from=\"run_criteria\"
}
block show module=arming_to_bool {
    at 400 200
    arg schedule=radio
    input in from=\"gate.out\"
}
";

/// Arms, stays armed without `arm_criteria`, disarms without `run_criteria`, and arms again
/// after the whole sequence.
const ARMING: &str = "nodeflight-scenario version=1
project \"loop-sim.nfproj\"
catalog \"catalog\"
graph arming \"arming.nfgraph\"
test arming
duration 1.0
schedule radio frequency=100 priority=3
stimulus pre_arm { switch 0.1 0.3 0.7 from=#false; }
stimulus arm { switch 0.2 0.6 0.8 from=#false; }
stimulus arm_criteria { switch 0.3 0.4 from=#true; }
stimulus run_criteria { switch 0.4 0.5 from=#true; }
record pre_arm arm arm_criteria run_criteria
check armed {
    holds #true after=0.2 until=0.39
    holds #false after=0.4 until=0.79
    changes 0.2 0.4 0.8 from=#false within=0.0
}
";

#[test]
fn a_gate_arms_after_each_whole_sequence() {
    let Some(acceptance) = Acceptance::new("a_gate_arms_after_each_whole_sequence") else {
        return;
    };
    let write = |name: &str, text: &str| {
        let path = acceptance.path("examples/loop-sim").join(name);
        fs::write(path, text).expect("file is written");
    };
    let run = |name: &str, code| {
        let (found, out, err) =
            acceptance.run(&[&format!("examples/loop-sim/{name}.nfscen")], name);
        assert_eq!(found, Some(code), "{out}{err}");
        out
    };
    write("arming.nfgraph", ARMING_GRAPH);
    write("arming.nfscen", ARMING);
    let changes = "    changes: true at 0.2 s, false at 0.4 s, true at 0.8 s\n";
    let out = run("arming", 0);
    assert!(out.contains(changes), "{out}");

    // Without a second sequence, the return of `run_criteria` does not arm.
    let held = ARMING
        .replace("0.1 0.3 0.7", "0.1")
        .replace("0.2 0.6 0.8 from=#false;", "0.2 from=#false;");
    write("held.nfscen", &held);
    let out = run("held", 1);
    let difference = "    first difference: missing true at 0.8 s\n";
    assert!(out.contains(difference), "{out}");

    // A refused arming stays refused when the criteria come later.
    let refused = ARMING.replace("switch 0.3 0.4 from=#true", "switch 0.15 0.25 from=#true");
    write("refused.nfscen", &refused);
    let out = run("refused", 1);
    let difference = "    first difference: missing true at 0.2 s\n";
    assert!(out.contains(difference), "{out}");

    // The other inputs: a module of the graph and a block that is left out. One
    // plays back what the first run recorded.
    let graph = ARMING_GRAPH
        .replace("inport arm { at 0 200; }\n", "")
        .replace("inport run_criteria { at 0 400; }\n", "")
        .replace("from=\"arm\"", "from=\"switch.out\"")
        .replace("from=\"run_criteria\"", "from=\"level.out\"")
        + "block switch module=sim_in_b { at 0 200; arg schedule=radio name=arm; }
block level module=threshold_f { at 0 300; arg schedule=radio level=0.5 hysteresis=0.0; input in from=\"zero.out\"; }
block zero module=sim_in_f { at 0 400; arg schedule=radio name=zero; }
";
    write("others.nfgraph", &graph);
    let playback = "playback \"../../arming/radio.nfrec\" channel=arm;";
    let others = ARMING
        .replace("arming.nfgraph", "others.nfgraph")
        .replace("switch 0.2 0.6 0.8 from=#false;", playback)
        .replace(
            "stimulus run_criteria",
            "cut level zero\nstimulus \"level.out\"",
        )
        .replace(
            "arm_criteria run_criteria\n",
            "arm_criteria \"level.out\"\n",
        );
    write("others.nfscen", &others);
    let out = run("others", 0);
    assert!(out.contains(changes), "{out}");
}

/// Loses the receiver for 0.3 s while armed. The same text is an example of the
/// format.
const DROPOUT: &str = "nodeflight-scenario version=1

project \"../loop-sim.nfproj\"
catalog \"../catalog\"
graph arming \"arming.nfgraph\"
test \"arming\"
duration 1.5

schedule radio frequency=100 priority=3 {
    pause after=0.5 until=0.8
}

stimulus \"pre_arm\" {
    switch 0.1 0.3 1.1 from=#false
}
stimulus \"arm\" {
    switch 0.2 1.0 1.2 from=#false
}
stimulus \"arm_criteria\" {
    constant #true
}
stimulus \"run_criteria\" {
    constant #true
}

check \"armed\" {
    holds #true after=0.2 until=0.49
    holds #false after=0.8 until=1.19
    changes 0.2 0.8 1.2 from=#false within=0.0
}
";

#[test]
fn a_gate_stays_blocked_after_a_dropout() {
    let Some(acceptance) = Acceptance::new("a_gate_stays_blocked_after_a_dropout") else {
        return;
    };
    let run = |name: &str, scenario: &str, code| {
        let path = format!("examples/loop-sim/scenarios/{name}.nfscen");
        fs::write(acceptance.path(&path), scenario).expect("file is written");
        let (found, out, err) = acceptance.run(&[&path], name);
        assert_eq!(found, Some(code), "{out}{err}");
        out
    };
    let graph = acceptance.path("examples/loop-sim/scenarios/arming.nfgraph");
    fs::write(graph, ARMING_GRAPH).expect("file is written");
    let out = run("dropout", DROPOUT, 0);
    let changes = "    changes: true at 0.2 s, false at 0.8 s, true at 1.2 s\n";
    assert!(out.contains(changes), "{out}");

    // A pause below the life of a permit, 200 ms, does not disarm.
    let short = DROPOUT.replace("until=0.8\n", "until=0.6\n");
    let out = run("short", &short, 1);
    let first = "holds #false after=0.8 until=1.19\n    first true at 0.8 s\n";
    assert!(out.contains(first), "{out}");
}

#[test]
fn the_example_of_a_dropout_is_the_tested_one() {
    let format = include_str!("../../../docs/formats/nfscen.md");
    assert!(format.contains(DROPOUT));
}

/// Shows the time in ms, `ramp`, on a schedule with pauses and on one behind it.
/// The input is on `steady`, the fastest schedule, which has no pause.
const PAUSED_GRAPH: &str = "nodeflight-graph version=1
schedule steady priority=4
schedule paused priority=3
schedule slow priority=2
inport ramp { at 0 0; }
outport at_paused from=\"twice.out\" { at 0 0; }
outport at_slow from=\"twice_slow.out\" { at 0 0; }
outport step from=\"since.out\" { at 0 0; }
block copy module=add_f { at 0 0; arg schedule=steady; input a from=\"ramp\"; input b from=\"ramp\"; }
block divide module=sch_decim { at 0 0; arg schedule_in=paused schedule_out=slow decimation_factor=7 out_frequency=429; }
block since module=time_diff_f { at 0 0; arg schedule=paused; }
block twice module=add_f { at 0 0; arg schedule=paused; input a from=\"ramp\"; input b from=\"ramp\"; }
block twice_slow module=add_f { at 0 0; arg schedule=slow; input a from=\"ramp\"; input b from=\"ramp\"; }
";

/// The pauses start at 0, are adjacent, and end between two due times.
const PAUSED: &str = "nodeflight-scenario version=1
project \"loop-sim.nfproj\"
catalog \"catalog\"
graph paused \"paused.nfgraph\"
test paused
duration 0.1
schedule steady frequency=6000
schedule paused frequency=3000 {
    pause after=0.05 until=0.0604
    pause after=0 until=0.0105
    pause after=0.04 until=0.05
}
stimulus ramp { ramp at=0 until=0.1 to=100; }
record step
check at_paused {
    range min=21.33 max=21.34 until=0.0108
    range min=79.33 max=79.34 after=0.0395 until=0.0603
    range min=121.33 max=121.34 after=0.04 until=0.0607
}
check at_slow { range min=25.33 max=25.34 until=0.013; }
";

#[test]
fn times_of_a_paused_schedule_are_those_of_the_firmware() {
    let Some(acceptance) = Acceptance::new("times_of_a_paused_schedule_are_those_of_the_firmware")
    else {
        return;
    };
    let write = |name: &str, text: &str| {
        let path = acceptance.path("examples/loop-sim").join(name);
        fs::write(path, text).expect("file is written");
    };
    let run = |name: &str| acceptance.run(&[&format!("examples/loop-sim/{name}.nfscen")], name);
    write("paused.nfgraph", PAUSED_GRAPH);
    write("paused.nfscen", PAUSED);
    let (code, out, err) = run("paused");
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.contains("21.333334 at 0.010666 s"), "{out}");

    // Due times by their number: 3 per ms. The first run is at 10.667 ms.
    let due: Vec<i32> = (32..120).chain(182..300).collect();
    let near = |found: &[f32], expected: &[f64]| {
        assert_eq!(found.len(), expected.len());
        for (index, (found, expected)) in found.iter().zip(expected).enumerate() {
            let difference = (f64::from(*found) - expected).abs();
            assert!(difference < 1e-3, "{index}: {found} {expected}");
        }
    };
    let twice = |due: &i32| f64::from(*due) * 2.0 / 3.0;
    let record = acceptance.path("paused/paused.nfrec");
    let expected: Vec<f64> = due.iter().map(twice).collect();
    near(&values(&record, "at_paused"), &expected);
    // Every seventh run that takes place, so the pause shifts the later ones.
    let slow: Vec<i32> = due.iter().copied().skip(6).step_by(7).collect();
    assert_eq!((slow[0], slow[12], slow[13]), (38, 184, 191));
    let expected: Vec<f64> = slow.iter().map(twice).collect();
    near(
        &values(&acceptance.path("paused/slow.nfrec"), "at_slow"),
        &expected,
    );
    // The clock of the firmware, in ms.
    let steps = values(&record, "step");
    let steps: Vec<f32> = steps[1..].iter().map(|step| step * 1000.0).collect();
    let expected = due
        .windows(2)
        .map(|pair| f64::from(pair[1] - pair[0]) / 3.0);
    near(&steps, &expected.collect::<Vec<_>>());

    // A pause in the graph counts as one in the scenario.
    let pauses = "    pause after=0.05 until=0.0604\n    pause after=0 until=0.0105\n";
    let own = PAUSED_GRAPH.to_owned()
        + "block late module=sch_sim_pause { at 0 0; arg schedule=paused after=50000 until=60400; }
block start module=sch_sim_pause { at 0 0; arg schedule=paused after=0 until=10500; }
";
    write("paused.nfgraph", &own);
    write("own.nfscen", &PAUSED.replace(pauses, ""));
    let (code, out, err) = run("own");
    assert_eq!(code, Some(0), "{out}{err}");
    let found = values(&acceptance.path("own/paused.nfrec"), "at_paused");
    assert_eq!(found, values(&record, "at_paused"));
}

#[test]
fn a_schedule_without_a_run_has_a_record_without_samples() {
    let test = "a_schedule_without_a_run_has_a_record_without_samples";
    let Some(acceptance) = Acceptance::new(test) else {
        return;
    };
    let scenario = "examples/loop-sim/still.nfscen";
    let run = |checks: &str, out: &str| {
        let text = format!(
            "nodeflight-scenario version=1
project \"loop-sim.nfproj\"
catalog \"catalog\"
test pi
duration 0.5
schedule loop frequency=1000 priority=1 {{ pause after=0 until=0.5; }}
stimulus e {{ constant 1.0; }}
{checks}
"
        );
        fs::write(acceptance.path(scenario), text).expect("scenario is written");
        acceptance.run(&[scenario], out)
    };
    let (code, out, err) = run("record u", "record");
    assert_eq!(code, Some(0), "{out}{err}");
    let found = values(&acceptance.path("record/loop.nfrec"), "u");
    assert_eq!(found, [0.0; 0]);
    let (code, out, err) = run("check u { range max=1000; }", "check");
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        err.ends_with("[check error]: Missing samples in time of limit: range max=1000 after=0\n"),
        "{err}"
    );
}
