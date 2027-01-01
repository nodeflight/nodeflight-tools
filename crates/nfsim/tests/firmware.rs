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

//! `nfsim run` with the native firmware. The environment variable
//! `NF_SIM_FIRMWARE` names the program; the tests are skipped without it.

#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use nf_core::compile::computed;
use nf_core::model::LoadedProject;

use common::{Bench, FIRMWARE, examples, fixtures, named, nfsim, values};

/// Returns the program that [`FIRMWARE`] names. Without the variable, the test
/// `test` is to be skipped.
fn firmware(test: &str) -> Option<PathBuf> {
    let program = named(FIRMWARE, test)?;
    assert!(program.is_file(), "{FIRMWARE} names no file: {program:?}");
    Some(program)
}

/// Gives a catalog the build ID in the note of the program, which can be of
/// another build than the catalog of the fixtures.
fn adapt_catalog(catalog: &Path, program: &Path) {
    let bytes = fs::read(program).expect("program is readable");
    // Sizes of name and content, type, name.
    let note = b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0";
    let start = bytes.windows(note.len()).position(|part| part == note);
    let start = start.expect("program has a build ID") + note.len();
    let digits = bytes[start..start + 20].iter();
    let digits: String = digits.map(|byte| format!("{byte:02x}")).collect();
    let index = catalog.join("catalog.nfcat");
    let text = fs::read_to_string(&index).expect("index is readable");
    let (before, rest) = text
        .split_once("build-id=\"")
        .expect("index has a build ID");
    let (_, after) = rest.split_once('"').expect("build ID has an end");
    fs::write(&index, format!("{before}build-id=\"{digits}\"{after}")).expect("index is written");
}

#[test]
fn inputs_reach_the_outputs_of_every_schedule() {
    let Some(program) = firmware("inputs_reach_the_outputs_of_every_schedule") else {
        return;
    };
    let bench = Bench::new(
        r#"duration 0.02
param gain 2.5
stimulus u { ramp at=0.002 until=0.012 to=1.0; }
stimulus v { step at=0.004 from=-1.0 to=0.3; }
stimulus w { step at=0.007 from=-1.0 to=0.3; }
record "scaled.out" u v
check w {
    range min=0.3 after=0.007
    range max=-1.0 until=0.0069
}
"#,
    );
    adapt_catalog(&bench.path("project/catalog"), &program);
    let ended = bench.run_with(&program, "out", &[]);
    assert_eq!((ended.0, ended.2.as_str()), (Some(0), ""), "{}", ended.1);
    // The run of `slow` at 7 ms has the step, the one before does not.
    let slow = values(&bench.path("out/slow.nfrec"), "w_2");
    assert_eq!(slow, [-1.0, 0.3, 0.3, 0.3, 0.3]);
    let fast = bench.path("out/fast.nfrec");
    let (u, scaled) = (values(&fast, "u_2"), values(&fast, "scaled.out"));
    assert_eq!((u[1], u[7], u[12]), (0.0, 0.5, 1.0));
    let expected: Vec<_> = u.iter().map(|value| value * 2.5).collect();
    assert_eq!(scaled, expected);
    assert_eq!(bench.run_with(&program, "again", &[]), ended);
    for name in bench.names("out") {
        let read = |directory| fs::read(bench.path(directory).join(&name)).expect("file");
        assert!(read("out") == read("again"), "{name}");
    }
}

#[test]
fn inputs_of_paused_schedules_have_the_values_of_their_times() {
    let Some(program) = firmware("inputs_of_paused_schedules_have_the_values_of_their_times")
    else {
        return;
    };
    // Every input is its time in ms.
    let bench = Bench::new(
        r#"duration 0.03
schedule fast { pause after=0 until=0.0025; pause after=0.01 until=0.015; }
schedule odd { pause after=0.0005 until=0.0071; }
stimulus u { ramp at=0 until=0.03 to=30; }
stimulus v { ramp at=0 until=0.03 to=30; }
stimulus w { ramp at=0 until=0.03 to=30; }
check u {
    range min=2.999 max=3.001 until=0.0035
    range min=9 max=9 after=0.0085 until=0.0149
    range min=15 max=15 after=0.0095 until=0.0151
}
check v { range min=7.33 max=7.34 after=0.0005 until=0.0075; }
check w { range min=6 max=6 until=0.007; }
"#,
    );
    adapt_catalog(&bench.path("project/catalog"), &program);
    let (code, out, err) = bench.run_with(&program, "out", &[]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    let fast: Vec<f32> = (3..10).chain(15..30).map(|time| time as f32).collect();
    assert_eq!(values(&bench.path("out/fast.nfrec"), "u_2"), fast);
    let slow: Vec<f32> = fast.iter().copied().skip(3).step_by(4).collect();
    assert_eq!(values(&bench.path("out/slow.nfrec"), "w_2"), slow);
    let odd = values(&bench.path("out/odd.nfrec"), "v_2");
    let runs = [0, 1].into_iter().chain(22..90);
    let expected: Vec<f32> = runs.map(|run| (f64::from(run) / 3.0) as f32).collect();
    assert_eq!(odd.len(), expected.len());
    for (found, expected) in odd.iter().zip(&expected) {
        assert!((found - expected).abs() < 1e-5, "{found} {expected}");
    }
}

#[test]
fn another_build_is_an_error() {
    let Some(program) = firmware("another_build_is_an_error") else {
        return;
    };
    let bench = Bench::new(
        "duration 0.01\nstimulus u { constant 0; }\nstimulus v { constant 0; }\nstimulus w { constant 0; }\n",
    );
    adapt_catalog(&bench.path("project/catalog"), &program);
    let index = bench.path("project/catalog/catalog.nfcat");
    let text = fs::read_to_string(&index).expect("index is readable");
    let (before, after) = text
        .split_once("build-id=\"")
        .expect("index has a build ID");
    let text = format!("{before}build-id=\"{}{}", "0".repeat(8), &after[8..]);
    fs::write(&index, text).expect("index is written");
    let (code, out, err) = bench.run_with(&program, "out", &[]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        err.starts_with("[identity error]: Expected build ID 00000000"),
        "{err}"
    );
    assert!(!bench.path("out").exists());
}

/// Runs a scenario of the examples into a new directory, and returns the report.
fn run(program: &Path, scenario: &Path, out: &Path) -> String {
    let paths = [scenario, program, out].map(|path| path.display().to_string());
    let [scenario, program, out] = &paths;
    let (code, text, err) = nfsim(&["run", scenario, "--firmware", program, "--out", out]);
    assert_eq!(code, Some(0), "{text}{err}");
    text
}

#[test]
fn the_scenarios_of_the_examples_pass() {
    let Some(program) = firmware("the_scenarios_of_the_examples_pass") else {
        return;
    };
    let scratch = examples(&fixtures().join("sim/catalog"));
    let root = scratch.path();
    for catalog in ["examples/loop-sim/catalog", "sim/catalog"] {
        adapt_catalog(&root.join(catalog), &program);
    }
    let scenario = root.join("examples/loop-sim/scenarios/loop.nfscen");
    run(&program, &scenario, &root.join("loop"));
    // The zero of the controller cancels the pole of the plant, so the loop is of
    // first order with 20/s. The step is at sample 100, the integrators advance
    // by 1 ms.
    let output = values(&root.join("loop/plant.nfrec"), "y");
    assert_eq!(output[99], 0.0);
    for index in [150, 200, 400] {
        let expected = 1.0 - (-20.0 * (index - 100) as f64 / 1000.0).exp();
        let found = f64::from(output[index]);
        assert!(
            (found - expected).abs() < 0.02,
            "{index}: {found} {expected}"
        );
    }

    // Signals of instances have their values, and change no other.
    let text = fs::read_to_string(&scenario).expect("scenario is readable");
    let more = text.replace(
        "record \"ctrl.u\"",
        "record \"ctrl.u\" \"plant/int.out\" \"ctrl/i.out\"",
    );
    assert_ne!(text, more);
    fs::write(&scenario, more).expect("scenario is written");
    run(&program, &scenario, &root.join("more"));
    let record = root.join("more/plant.nfrec");
    assert_eq!(values(&record, "y"), output);
    assert_eq!(values(&record, "plant/int.out"), output);
    // The integrator of the controller holds the command at the end: 1.
    let last = values(&root.join("more/loop.nfrec"), "ctrl/i.out")
        .pop()
        .expect("record has samples");
    assert!((last - 1.0).abs() < 0.01, "{last}");

    let scenario = root.join("examples/bench/scenarios/lowpass.nfscen");
    let report = run(&program, &scenario, &root.join("lowpass"));
    assert!(report.starts_with("lowpass.nfscen: passed\n"), "{report}");
    // A step at 100 ms into a low-pass of 20/s.
    let output = values(&root.join("lowpass/fast.nfrec"), "lp.out");
    let expected = 1.0 - (-20.0_f64 * 0.1).exp();
    assert!(
        (f64::from(output[200]) - expected).abs() < 0.03,
        "{}",
        output[200]
    );
}

/// Graph with the blocks whose ranges the compiler calculates. The sources `a`, `b`, `c`,
/// `share` and `rate` stand at the ends of their ranges for most of the time, in every
/// combination.
const RANGES: &str = r#"nodeflight-graph version=1
schedule fast priority=3
block clock module=sch_sim { at 0 0; arg schedule=fast frequency=1000; }
block u module=sim_in_f { at 0 0; arg schedule=fast name=u; }
block v module=sim_in_f { at 0 0; arg schedule=fast name=v; }
block w module=sim_in_f { at 0 0; arg schedule=fast name=w; }
block x module=sim_in_f { at 0 0; arg schedule=fast name=x; }
block y module=sim_in_f { at 0 0; arg schedule=fast name=y; }
block a module=map_f { at 0 0; arg schedule=fast in_min=-1.0 in_max=1.0 out_min=-2.0 out_max=3.0; input in from="u.out"; }
block b module=map_f { at 0 0; arg schedule=fast in_min=-1.0 in_max=1.0 out_min=0.5 out_max=-1.5; input in from="v.out"; }
block c module=map_f { at 0 0; arg schedule=fast in_min=-1.0 in_max=1.0 out_min=0.5 out_max=4.0; input in from="w.out"; }
block share module=map_f { at 0 0; arg schedule=fast in_min=-1.0 in_max=1.0 out_min=0.1 out_max=0.4; input in from="x.out"; }
block rate module=map_f { at 0 0; arg schedule=fast in_min=-1.0 in_max=1.0 out_min=-500.0 out_max=500.0; input in from="y.out"; }
block is_on module=threshold_f { at 0 0; arg schedule=fast level=0.0 hysteresis=0.0; input in from="x.out"; }
block add module=add_f { at 0 0; arg schedule=fast; input a from="a.out"; input b from="b.out"; input c from="c.out"; }
block clamp module=clamp_f { at 0 0; arg schedule=fast; input in from="a.out"; input min from="b.out"; input max from="c.out"; }
block clamp_crossed module=clamp_f { at 0 0; arg schedule=fast; input in from="a.out"; input min from="c.out"; input max from="b.out"; }
block correction module=clamp_f { at 0 0; arg schedule=fast; input in from="a.out"; input min from="limit_min.out"; input max from="limit.out"; }
block div module=div_f { at 0 0; arg schedule=fast; input num from="a.out"; input den from="c.out"; }
block hold module=hold_f { at 0 0; arg schedule=fast; input in from="c.out"; input follow from="is_on.out"; }
block integral module=int_limit_f { at 0 0; arg schedule=fast; input in from="rate.out"; input reset from="is_on.out"; input min from="b.out"; input max from="c.out"; }
block limit module=mul_f { at 0 0; arg schedule=fast; input a from="c.out"; input b from="share.out"; }
block limit_min module=neg_f { at 0 0; arg schedule=fast; input in from="limit.out"; }
block max module=max_f { at 0 0; arg schedule=fast; input a from="b.out"; input b from="c.out"; }
block min module=min_f { at 0 0; arg schedule=fast; input a from="a.out"; input b from="c.out"; }
block mixed module=add_f { at 0 0; arg schedule=fast; input a from="correction.out"; input b from="c.out"; }
block mul module=mul_f { at 0 0; arg schedule=fast; input a from="a.out"; input b from="b.out"; }
block none module=sub_f { at 0 0; arg schedule=fast; input pos from="a.out"; input neg from="a.out"; }
block phase module=int_wrap_f { at 0 0; arg schedule=fast min=-0.25 max=0.75; input in from="a.out"; }
block select module=select_f { at 0 0; arg schedule=fast; input sel from="is_on.out"; input on from="a.out"; input off from="c.out"; }
block sin module=sin_f { at 0 0; arg schedule=fast; input in from="y.out"; }
block sub module=sub_f { at 0 0; arg schedule=fast; input pos from="a.out"; input neg from="b.out"; }
"#;

/// The rules of the compiler and the calculations of the firmware are two copies. A rule is
/// wrong when a value leaves the range, and useless when the values stay far from its ends.
#[test]
fn calculated_ranges_are_those_of_the_firmware() {
    let Some(program) = firmware("calculated_ranges_are_those_of_the_firmware") else {
        return;
    };
    let blocks = [
        "a",
        "add",
        "b",
        "c",
        "clamp",
        "clamp_crossed",
        "correction",
        "div",
        "hold",
        "integral",
        "limit",
        "limit_min",
        "max",
        "min",
        "mixed",
        "mul",
        "none",
        "phase",
        "select",
        "sin",
        "sub",
    ];
    let signals: Vec<_> = blocks
        .iter()
        .map(|name| format!("\"{name}.out\""))
        .collect();
    // The maps clip the sines to the ends of their ranges.
    let inputs = [("u", 47), ("v", 29), ("w", 17), ("x", 7), ("y", 3)];
    let inputs = inputs
        .map(|(name, rate)| format!("stimulus {name} {{ sine frequency={rate} amplitude=20; }}\n"));
    let bench = Bench::new(&format!(
        "duration 4\n{}record {}\n",
        inputs.concat(),
        signals.join(" ")
    ));
    // The compiler tells a range where an input reads it.
    let readers = blocks.map(|name| {
        format!("block of_{name} module=neg_f {{ at 0 0; arg schedule=fast; input in from=\"{name}.out\"; }}\n")
    });
    bench.write(
        "project/top.nfgraph",
        &(RANGES.to_owned() + &readers.concat()),
    );
    bench.write("project/sim.nfvars", "nodeflight-vars version=1\n");
    adapt_catalog(&bench.path("project/catalog"), &program);
    let project = LoadedProject::open(&bench.path("project/sim.nfproj")).expect("project loads");
    let ranges = computed(&project).ranges;
    let ended = bench.run_with(&program, "out", &[]);
    assert_eq!((ended.0, ended.2.as_str()), (Some(0), ""), "{}", ended.1);
    for name in blocks {
        let reader = format!("of_{name}");
        let mut ranges = ranges.iter();
        let (_, range) = ranges
            .find(|((block, _), _)| block.as_str() == reader)
            .expect("range is known");
        let (min, max) = (range.min().expect("limit"), range.max().expect("limit"));
        let values = values(&bench.path("out/fast.nfrec"), &format!("{name}.out"));
        let ends = values
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), value| {
                (a.min(f64::from(*value)), b.max(f64::from(*value)))
            });
        // Rounding of `float`, whose values here are below 10.
        let rounding = 1e-5;
        assert!(
            ends.0 >= min - rounding && ends.1 <= max + rounding,
            "{name}: {ends:?} leaves {range}"
        );
        let near = 0.01 * (max - min) + rounding;
        assert!(
            ends.0 <= min + near && ends.1 >= max - near,
            "{name}: {ends:?} does not reach {range}"
        );
    }
}
