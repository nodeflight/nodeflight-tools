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

//! `nfsim run` with a stand-in for the firmware.

#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::{Bench, nfsim};
use nf_record::{BuildId, Digest, Header, Reader, Value};

/// Runs of `fast` every 1 ms, of `odd` 3 times as often, of `slow` at 3 ms,
/// 7 ms and so on.
const SCENARIO: &str = r#"duration 0.02

param gain 2.5

stimulus u {
    ramp at=0.002 until=0.012 to=1.0
}
stimulus v {
    constant 0.5
}
stimulus w {
    playback "../../w.nfrec" channel=w start=0.004
}
record "w.out"

check "scaled.out" {
    range min=0.0 max=2.5
    settle to=2.5 tolerance=0.1 after=0.012
}
"#;

/// Text report without the digests.
const TEXT: &str = "s.nfscen: passed
duration 0.02 s

firmware and configuration
  build ID <build ID>

schedules
  fast: 1000 Hz, priority 3
  odd: 3000 Hz, priority 2
  slow: 250 Hz, priority 1

inputs
  u: schedule fast
  v: schedule odd
  w: schedule slow

records
  scaled.out: fast.nfrec
  w.out: slow.nfrec

checks
  scaled.out: passed, range min=0.0 max=2.5 after=0
    worst 0.0 at 0 s, bounds 0.0 to 2.5
  scaled.out: passed, settle to=2.5 tolerance=0.1 after=0.012
    worst 2.5 at 0.012 s, bounds 2.4 to 2.6
";

/// JSON report without the digests.
const JSON: &str = r#"{
  "version": 1,
  "scenario": "s.nfscen",
  "result": "passed",
  "duration": 0.02,
  "build_id": "<build ID>",
  "schedules": [
    {
      "name": "fast",
      "frequency": 1000.0,
      "priority": 3
    },
    {
      "name": "odd",
      "frequency": 3000.0,
      "priority": 2
    },
    {
      "name": "slow",
      "frequency": 250.0,
      "priority": 1
    }
  ],
  "overrides": [],
  "inputs": [
    {
      "signal": "u",
      "schedule": "fast",
      "channel": "u"
    },
    {
      "signal": "v",
      "schedule": "odd",
      "channel": "v"
    },
    {
      "signal": "w",
      "schedule": "slow",
      "channel": "w"
    }
  ],
  "delays": [],
  "records": [
    {
      "signal": "scaled.out",
      "file": "fast.nfrec",
      "channel": "scaled.out"
    },
    {
      "signal": "w.out",
      "file": "slow.nfrec",
      "channel": "w.out"
    }
  ],
  "checks": [
    {
      "signal": "scaled.out",
      "limit": "range min=0.0 max=2.5 after=0",
      "min": 0.0,
      "max": 2.5,
      "result": "passed",
      "worst": {
        "time": 0.0,
        "value": 0.0
      }
    },
    {
      "signal": "scaled.out",
      "limit": "settle to=2.5 tolerance=0.1 after=0.012",
      "min": 2.4,
      "max": 2.6,
      "result": "passed",
      "worst": {
        "time": 0.012,
        "value": 2.5
      }
    }
  ]
}
"#;

/// Creates a bench whose input `w` is a record outside of the project.
fn bench(nodes: &str) -> Bench {
    let bench = Bench::new(nodes);
    let table = bench.path("w.nfrec");
    let channel = nf_record::Channel {
        name: nf_record::Name::new("w").expect("name is valid"),
        value_type: nf_record::Type::Float,
    };
    let channels = nf_record::Channels::new(vec![channel]).expect("one channel is valid");
    let file = fs::File::create(table).expect("record is created");
    let mut writer =
        nf_record::Writer::new(file, &Header::new(channels)).expect("record is written");
    for (number, value) in [(0, 1.0), (1, 2.0)] {
        let sample = nf_record::Sample {
            number,
            time_us: 5000 * number,
            values: vec![Value::Float(value)],
        };
        writer.write(&sample).expect("sample is written");
    }
    writer.finish().expect("record is written");
    bench
}

/// Value of the signal `scaled.out` of the firmware.
fn scaled(time_us: u64) -> f32 {
    2.5 * ((time_us.saturating_sub(2000)) as f32 / 10_000.0).min(1.0)
}

fn values(channel: &str, time_us: u64) -> f32 {
    if channel == "scaled.out" {
        scaled(time_us)
    } else {
        1.0
    }
}

#[test]
fn a_run_writes_reports_and_records() {
    let bench = bench(SCENARIO);
    bench.prepare(values, |_| {});
    let (code, out, err) = bench.run("out");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(
        bench.names("out"),
        ["fast.nfrec", "report.json", "report.txt", "slow.nfrec"]
    );
    assert_eq!(bench.read("out/report.txt"), out);
    let index = common::fixtures().join("sim/catalog/catalog.nfcat");
    let index = fs::read_to_string(index).expect("index is readable");
    let (_, build_id) = index
        .split_once("build-id=\"")
        .expect("index has a build ID");
    let build_id = build_id.split('"').next().expect("value ends");
    let without_digests = |text: &str| {
        let lines = text.lines().filter(|line| !line.contains("digest"));
        lines.map(|line| format!("{line}\n")).collect::<String>()
    };
    assert_eq!(without_digests(&out), TEXT.replace("<build ID>", build_id));
    assert_eq!(
        without_digests(&bench.read("out/report.json")),
        JSON.replace("<build ID>", build_id)
    );
    for name in ["fast.nfrec", "slow.nfrec"] {
        let read = |directory| fs::read(bench.path(directory).join(name)).expect("record");
        assert!(read("out") == read("records"), "{name}");
    }

    // The firmware gets the channels of the inputs, with a sample at time 0.
    let mut received = Vec::new();
    for name in bench.names("received") {
        let record = fs::read(bench.path("received").join(name)).expect("record is readable");
        let reader = Reader::new(&record[..]).expect("header is valid");
        let channel = reader.header().channels[0].name.to_string();
        let samples: Vec<_> = reader
            .map(|sample| sample.expect("sample is valid"))
            .collect();
        let first: Vec<_> = samples
            .iter()
            .take(4)
            .map(|s| (s.time_us, s.values[0]))
            .collect();
        received.push((channel, samples.len(), first));
    }
    let float = |steps: [(u32, f32); 4]| steps.map(|(t, v)| (t, Value::Float(v))).to_vec();
    assert_eq!(
        received,
        [
            (
                "u".to_owned(),
                20,
                float([(0, 0.0), (1000, 0.0), (1000, 0.0), (1000, 0.1)])
            ),
            (
                "v".to_owned(),
                60,
                float([(0, 0.5), (333, 0.5), (333, 0.5), (334, 0.5)])
            ),
            (
                "w".to_owned(),
                6,
                float([(0, 1.0), (3000, 1.0), (4000, 1.0), (4000, 2.0)])
            ),
        ]
    );

    // A second run gives the same bytes in a directory that is there.
    fs::create_dir(bench.path("again")).expect("directory is created");
    assert_eq!(bench.run("again"), (code, out, err));
    for name in bench.names("out") {
        let read = |directory| fs::read(bench.path(directory).join(&name)).expect("file");
        assert!(read("out") == read("again"), "{name}");
    }
}

#[test]
fn a_signal_beyond_a_limit_fails() {
    let bench = bench(SCENARIO);
    let values = |channel: &str, time| match (channel, time) {
        ("scaled.out", 5000) => 2.6,
        ("scaled.out", 6000) => -0.2,
        _ => values(channel, time),
    };
    bench.prepare(values, |_| {});
    let (code, out, _) = bench.run("out");
    assert_eq!(code, Some(1));
    let start = out.find("\nchecks\n").expect("report has checks");
    assert_eq!(
        &out[start..],
        "
checks
  scaled.out: failed, range min=0.0 max=2.5 after=0
    first 2.6 at 0.005 s, worst -0.2 at 0.006 s, bounds 0.0 to 2.5
  scaled.out: passed, settle to=2.5 tolerance=0.1 after=0.012
    worst 2.5 at 0.012 s, bounds 2.4 to 2.6
"
    );
    assert!(out.starts_with("s.nfscen: failed\n"), "{out}");
    assert_eq!(bench.names("out").len(), 4);
}

/// Control loop with its plant on one schedule. The plant is an instance that
/// integrates its own output.
const LOOP: &str = "nodeflight-graph version=1
schedule fast
inport setpoint { at 0 0; }
outport y from=\"plant.y\" { at 0 0; }
block err module=sub_f { at 0 0; arg schedule=fast; input pos from=\"setpoint\"; input neg from=\"plant.y\"; }
block plant graph=plant { at 0 0; arg fast=fast; input u from=\"err.out\"; }
";
const PLANT: &str = "nodeflight-graph version=1
schedule fast
inport u { at 0 0; }
outport y from=\"sum.out\" { at 0 0; }
block sum module=add_f { at 0 0; arg schedule=fast; input a from=\"u\"; input b from=\"sum.out\"; }
";

/// Returns the bench of a graph with the plant of [`PLANT`] beside it.
fn loop_bench(graph: &str, schedules: &str) -> Bench {
    let bench = Bench::new(&format!(
        "graph closed \"closed.nfgraph\"
graph plant \"plant.nfgraph\"
test closed
duration 0.02
{schedules}
stimulus setpoint {{ constant 1.0; }}
record y
"
    ));
    bench.write("project/scenarios/closed.nfgraph", graph);
    bench.write("project/scenarios/plant.nfgraph", PLANT);
    bench.prepare(|_, _| 1.0, |_| {});
    bench
}

#[test]
fn a_report_has_the_delays() {
    let delays = |bench: &Bench| {
        let (code, out, err) = bench.run("out");
        assert_eq!(code, Some(0), "{err}");
        let json = bench.read("out/report.json");
        let part = |text: &str, from, to| {
            let start = text.find(from).expect("report has the start");
            let end = text.find(to).expect("report has the end");
            text[start..end].to_owned()
        };
        (
            part(&out, "\ninputs", "\nrecords"),
            part(&json, "  \"delays\"", "  \"records\""),
        )
    };
    let one = loop_bench(LOOP, "schedule fast frequency=1000 priority=2");
    let (text, json) = delays(&one);
    assert_eq!(
        text,
        "
inputs
  setpoint: schedule fast

delays
  err.neg: reads plant/sum.out of the previous run
  plant/sum.b: reads plant/sum.out of the previous run
"
    );
    assert_eq!(
        json,
        r#"  "delays": [
    {
      "input": "err.neg",
      "signal": "plant/sum.out"
    },
    {
      "input": "plant/sum.b",
      "signal": "plant/sum.out"
    }
  ],
"#
    );

    // A plant on a schedule of its own leaves the delay in the instance alone.
    let graph = LOOP
        .replace("schedule fast\n", "schedule fast\nschedule slow\n")
        .replace("arg fast=fast", "arg fast=slow");
    let schedules =
        "schedule fast frequency=1000 priority=2\nschedule slow frequency=1000 priority=1";
    let (text, json) = delays(&loop_bench(&graph, schedules));
    let end = "\ndelays\n  plant/sum.b: reads plant/sum.out of the previous run\n";
    assert!(text.ends_with(end), "{text}");
    assert_eq!(json.matches("\"input\"").count(), 1, "{json}");
}

/// Bools of the graph `sim`: an input of `odd`, and a block of `fast`.
const BOOLS: &str = r#"duration 0.02

param gain 2.5

stimulus arm {
    switch 0.001 0.002 from=#false
}
stimulus u {
    constant 1.0
}
stimulus v {
    constant 1.0
}
stimulus w {
    constant 1.0
}

check "over.out" {
    holds #false until=0.004
    changes 0.005 0.0102 from=#false within=0.001
}
"#;

fn bool_bench(nodes: &str) -> Bench {
    let bench = Bench::new(nodes);
    let graph = bench.read("project/top.nfgraph")
        + "block over module=threshold_f { at 0 600; arg schedule=fast level=0.5 hysteresis=0; input in from=\"u.out\"; }
block arm module=sim_in_b { at 0 700; arg schedule=odd name=arm; }
";
    bench.write("project/top.nfgraph", &graph);
    bench
}

/// Prepares records of a bool that changes at each of the times.
fn prepare_changes(bench: &Bench, times_us: &[u64]) {
    let value = |_: &str, time| {
        let past = times_us.iter().filter(|change| **change <= time).count();
        Value::Bool(past % 2 == 1)
    };
    bench.prepare_values(value, |_| {});
}

/// Returns the lines of the report after `checks`, and the checks of the JSON.
fn checks(bench: &Bench, out: &str) -> (String, serde_json::Value) {
    let (_, checks) = out.split_once("\nchecks\n").expect("report has checks");
    let json = bench.read("out/report.json");
    let document: serde_json::Value = serde_json::from_str(&json).expect("report is JSON");
    (checks.to_owned(), document["checks"].clone())
}

#[test]
fn a_report_names_the_changes_of_a_bool() {
    let bench = bool_bench(BOOLS);
    prepare_changes(&bench, &[5000, 12_000]);
    let (code, out, err) = bench.run("out");
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    let (text, json) = checks(&bench, &out);
    assert_eq!(
        text,
        "  over.out: passed, holds #false after=0 until=0.004
  over.out: passed, changes 0.005 0.0102 from=#false within=0.001
    changes: true at 0.005 s, false at 0.012 s
"
    );
    assert_eq!(
        json,
        serde_json::json!([
            {
                "signal": "over.out",
                "limit": "holds #false after=0 until=0.004",
                "result": "passed",
            },
            {
                "signal": "over.out",
                "limit": "changes 0.005 0.0102 from=#false within=0.001",
                "result": "passed",
                "changes": [
                    { "time": 0.005, "value": true },
                    { "time": 0.012, "value": false },
                ],
            },
        ])
    );
    // The firmware gets a channel of bools.
    let mut values = Vec::new();
    for name in bench.names("received") {
        let record = fs::read(bench.path("received").join(name)).expect("record is readable");
        let reader = Reader::new(&record[..]).expect("header is valid");
        if reader.header().channels[0].name.as_str() == "arm" {
            values.extend(reader.map(|sample| sample.expect("sample is valid").values[0]));
        }
    }
    let expected = (0..60).map(|run| Value::Bool((3..6).contains(&run)));
    assert_eq!(values, expected.collect::<Vec<_>>());
}

#[test]
fn a_report_names_the_first_difference_of_a_bool() {
    for (times, holds, changes, first) in [
        (
            &[3000][..],
            "failed, holds #false after=0 until=0.004\n    first true at 0.003 s\n",
            "first difference: unexpected true at 0.003 s",
            serde_json::json!({ "difference": "unexpected", "time": 0.003, "value": true }),
        ),
        (
            &[7000],
            "passed, holds #false after=0 until=0.004\n",
            "first difference: missing true from 0.005 s to 0.006 s",
            serde_json::json!({
                "difference": "missing", "from": 0.005, "until": 0.006, "value": true
            }),
        ),
        (
            &[6000, 8000],
            "passed, holds #false after=0 until=0.004\n",
            "first difference: unexpected false at 0.008 s",
            serde_json::json!({ "difference": "unexpected", "time": 0.008, "value": false }),
        ),
    ] {
        let bench = bool_bench(BOOLS);
        prepare_changes(&bench, times);
        let (code, out, _) = bench.run("out");
        assert_eq!(code, Some(1), "{out}");
        assert!(out.starts_with("s.nfscen: failed\n"), "{out}");
        let (text, json) = checks(&bench, &out);
        let limit = "changes 0.005 0.0102 from=#false within=0.001";
        assert_eq!(
            text,
            format!("  over.out: {holds}  over.out: failed, {limit}\n    {changes}\n")
        );
        assert_eq!(json[1]["result"], "failed");
        assert_eq!(json[1]["first"], first);
        if json[0]["result"] == "failed" {
            let first = serde_json::json!({ "time": 0.003, "value": true });
            assert_eq!(json[0]["first"], first);
        }
        assert!(!out.contains("worst"), "{out}");
    }
}

#[test]
fn a_check_of_a_bool_without_its_samples_is_an_error() {
    let changes = "changes 0.005 0.0102 from=#false within=0.001";
    for (to, error) in [
        (
            "changes 0.005 0.0102 from=#false within=0.006",
            "Overlapping samples of times 0.005 and 0.0102",
        ),
        (
            "changes 0.0051 0.0052 from=#false within=0",
            "Overlapping samples of times 0.0051 and 0.0052",
        ),
        (
            "changes 0.0195 from=#false within=0.001",
            "Missing sample from time 0.0195 on",
        ),
    ] {
        let bench = bool_bench(&BOOLS.replace(changes, to));
        prepare_changes(&bench, &[5000, 12_000]);
        check_error(
            &bench,
            &format!("s.nfscen:21:7: error: [check error]: {error}: {to}\n"),
        );
    }
    let bench = bool_bench(&BOOLS.replace("until=0.004", "after=0.0041 until=0.0049"));
    prepare_changes(&bench, &[5000, 12_000]);
    check_error(
        &bench,
        "s.nfscen:21:7: error: [check error]: Missing samples in time of limit: holds #false after=0.0041 until=0.0049\n",
    );
    // A record with another type is not the one of the bench.
    let bench = bool_bench(BOOLS);
    bench.prepare(|_, _| 1.0, |_| {});
    check_error(
        &bench,
        "[record error]: Invalid type of channel over.out, expected bool, found float in fast.nfrec\n",
    );
}

#[test]
fn a_value_that_is_not_finite_fails_every_limit() {
    let bench = bench(SCENARIO);
    let values = |channel: &str, time| match (channel, time) {
        ("scaled.out", 5000) => f32::NAN,
        _ => values(channel, time),
    };
    bench.prepare(values, |_| {});
    let (code, out, _) = bench.run("out");
    assert_eq!(code, Some(1));
    let start = out.find("\nchecks\n").expect("report has checks");
    assert_eq!(
        &out[start..],
        "
checks
  scaled.out: failed, range min=0.0 max=2.5 after=0
    not finite: NaN at 0.005 s
  scaled.out: failed, settle to=2.5 tolerance=0.1 after=0.012
    not finite: NaN at 0.005 s
"
    );
    let json = bench.read("out/report.json");
    let document: serde_json::Value = serde_json::from_str(&json).expect("report is JSON");
    let expected = serde_json::json!({ "time": 0.005, "value": "NaN" });
    assert_eq!(document["checks"][1]["first"], expected);
    assert_eq!(document["checks"][1]["result"], "not_finite");
}

#[test]
fn replaced_rates_and_priorities_are_reported() {
    let nodes = SCENARIO.replace(
        "param gain 2.5\n",
        "param gain 2.5\nschedule fast frequency=2000 override=#true\nschedule odd priority=5 override=#true\n",
    );
    let bench = bench(&nodes);
    bench.prepare(|_, _| 2.5, |_| {});
    let (code, out, err) = bench.run("out");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let start = out.find("\nschedules\n").expect("report has schedules");
    let end = out.find("\ninputs\n").expect("report has inputs");
    assert_eq!(
        &out[start..end],
        "
schedules
  fast: 2000 Hz, priority 3
  odd: 3000 Hz, priority 5
  slow: 500 Hz, priority 1

overrides
  fast: frequency 2000 Hz in place of 1000 Hz
  odd: priority 5 in place of 2
"
    );
    let json = bench.read("out/report.json");
    let document: serde_json::Value = serde_json::from_str(&json).expect("report is JSON");
    assert_eq!(
        document["overrides"],
        serde_json::json!([
            { "schedule": "fast", "item": "frequency", "scenario": 2000.0, "project": 1000.0 },
            { "schedule": "odd", "item": "priority", "scenario": 5, "project": 2 },
        ])
    );
}

/// Checks that a run ends with an error, and writes nothing.
fn check_error(bench: &Bench, expected: &str) {
    let (code, out, err) = bench.run("out");
    assert_eq!((code, out.as_str(), err.as_str()), (Some(2), "", expected));
    assert!(!bench.path("out").exists());
}

#[test]
fn records_of_another_run_are_errors() {
    let bench = bench(SCENARIO);
    type Change = fn(&mut Header);
    let changes: [(&str, Change); 4] = [
        ("build ID", |header| {
            header.build_id = BuildId::new(&[1; 20])
        }),
        ("config digest", |header| {
            header.config_digest = Digest::new([1; 32])
        }),
        ("parameter digest", |header| {
            header.parameter_digest = Digest::new([1; 32])
        }),
        ("parameter digest", |header| header.parameter_digest = None),
    ];
    for (item, change) in changes {
        bench.prepare(values, change);
        let (code, out, err) = bench.run("out");
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(
            err.starts_with(&format!("[identity error]: Expected {item} ")),
            "{err}"
        );
        assert!(err.ends_with(" in fast.nfrec\n"), "{err}");
        assert!(!bench.path("out").exists());
    }
}

#[test]
fn incomplete_records_are_errors() {
    let bench = bench(SCENARIO);
    bench.prepare(values, |_| {});
    let record = fs::read(bench.path("records/slow.nfrec")).expect("record is readable");
    fs::remove_file(bench.path("records/slow.nfrec")).expect("record is removed");
    check_error(&bench, "[record error]: Missing record slow.nfrec\n");
    fs::write(bench.path("records/other.nfrec"), &record).expect("record is written");
    check_error(&bench, "[record error]: Unknown schedule of other.nfrec\n");
    fs::remove_file(bench.path("records/other.nfrec")).expect("record is removed");
    fs::write(
        bench.path("records/slow.nfrec"),
        &record[..record.len() - 1],
    )
    .expect("written");
    let (code, _, err) = bench.run("out");
    assert_eq!(code, Some(2));
    assert!(err.ends_with(" in slow.nfrec\n"), "{err}");
    fs::remove_dir_all(bench.path("records")).expect("records are removed");
    fs::create_dir(bench.path("records")).expect("directory is created");
    check_error(&bench, "[record error]: Missing output records\n");
}

#[test]
fn a_limit_without_a_sample_is_an_error() {
    let nodes = SCENARIO.replace("max=2.5\n", "max=2.5 after=0.0101 until=0.0109\n");
    let bench = bench(&nodes);
    bench.prepare(values, |_| {});
    check_error(
        &bench,
        "s.nfscen:19:7: error: [check error]: Missing samples in time of limit: range min=0.0 max=2.5 after=0.0101 until=0.0109\n",
    );
}

/// Runs of `fast` at 0, 1, 5, 6 ms and so on, of `slow` at 6 ms, 10 ms and so on.
const PAUSED: &str = "0.02\nschedule fast { pause after=0.002 until=0.005; }\n";

#[test]
fn times_of_a_report_count_the_pauses() {
    let nodes = SCENARIO.replace("0.02\n", PAUSED);
    let nodes = nodes.replace("max=2.5\n", "max=1.0\n");
    let bench = bench(&nodes);
    // At 6.0 ms the value is 1.0, the bound.
    bench.prepare(values, |_| {});
    let (code, out, err) = bench.run("out");
    assert_eq!((code, err.as_str()), (Some(1), ""), "{out}");
    let (out, json) = checks(&bench, &out);
    let expected = "range min=0.0 max=1.0 after=0
    first 1.25 at 0.007 s, worst 2.5 at 0.012 s, bounds 0.0 to 1.0";
    assert!(out.contains(expected), "{out}");
    assert_eq!(json[0]["first"]["time"], 0.007);
    let count = |name: &str| {
        let record = fs::File::open(bench.path(name)).expect("record is there");
        Reader::new(record).expect("header is valid").count()
    };
    assert_eq!((count("out/fast.nfrec"), count("out/slow.nfrec")), (17, 4));

    // A firmware without the pause gives other samples.
    let other = self::bench(SCENARIO);
    other.prepare(values, |_| {});
    let record = fs::read(other.path("records/slow.nfrec")).expect("record is readable");
    let own = fs::read(bench.path("records/slow.nfrec")).expect("record is readable");
    let header = |record: &[u8], samples: usize| record.len() - samples * 12;
    let mixed = [&own[..header(&own, 4)], &record[header(&record, 5)..]].concat();
    fs::write(bench.path("records/slow.nfrec"), mixed).expect("record is written");
    fs::remove_dir_all(bench.path("out")).expect("output is removed");
    check_error(
        &bench,
        "[record error]: Expected 4 samples, found 5 in slow.nfrec\n",
    );
}

#[test]
fn a_check_in_a_pause_is_an_error() {
    let whole = "0.02\nschedule fast { pause after=0 until=0.02; }\n";
    for (pause, limit) in [
        (PAUSED, "range max=2.5 after=0.002 until=0.0049"),
        (whole, "range min=0.0 max=2.5 after=0"),
    ] {
        let nodes = SCENARIO.replace("0.02\n", pause);
        let bench =
            bench(&nodes.replace("range min=0.0 max=2.5", limit.trim_end_matches(" after=0")));
        bench.prepare(values, |_| {});
        let expected = format!(
            "s.nfscen:20:7: error: [check error]: Missing samples in time of limit: {limit}\n"
        );
        check_error(&bench, &expected);
    }
}

#[test]
fn errors_of_the_input_have_a_place() {
    for (from, to, expected) in [
        (
            "record \"w.out\"",
            "record \"x.out\"",
            "s.nfscen:17:8: error: [reference error]: Unknown signal x.out\n",
        ),
        (
            "constant 0.5",
            "sine frequency=1500 amplitude=1",
            "s.nfscen:11:10: error: [value error]: Invalid frequency 1500 Hz, expected below half of schedule rate 3000 Hz\n",
        ),
        (
            "channel=w",
            "channel=x",
            "s.nfscen:14:10: error: [playback error]: Missing channel x in ../../w.nfrec\n",
        ),
        (
            "w.nfrec",
            "x.nfrec",
            "s.nfscen:15:14: error: [io error]: Cannot read ../../x.nfrec\n",
        ),
        (
            "0.02\n",
            "0.02\nschedule fast frequency=10\n",
            "s.nfscen:5:15: error: [scenario error]: Duplicate frequency of schedule fast, expected override=#true\n",
        ),
        (
            "0.02\n",
            "0.02\nschedule slow { pause after=0 until=0.01; }\n",
            "s.nfscen:5:17: error: [scenario error]: Invalid pause of schedule slow, expected source sch_sim, found sch_decim\n",
        ),
    ] {
        let bench = bench(&SCENARIO.replace(from, to));
        let (code, out, err) = bench.run("out");
        assert_eq!((code, out.as_str(), err.as_str()), (Some(2), "", expected));
        assert!(!bench.path("out").exists());
    }
}

#[test]
fn a_directory_with_files_stays_as_it_is() {
    let bench = bench(SCENARIO);
    bench.prepare(values, |_| {});
    fs::create_dir(bench.path("out")).expect("directory is created");
    bench.write("out/report.txt", "mine");
    let (code, out, err) = bench.run("out");
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        err.starts_with("[output error]: Expected empty directory, found files in "),
        "{err}"
    );
    assert_eq!(bench.names("out"), ["report.txt"]);
    assert_eq!(bench.read("out/report.txt"), "mine");
    // The firmware did not start.
    assert_eq!(bench.names("received"), [""; 0]);
}

#[test]
fn a_firmware_that_does_not_end_is_ended() {
    let bench = bench(SCENARIO);
    bench.prepare(values, |_| {});
    bench.write("records/hang", "");
    let start = Instant::now();
    let (code, out, err) = bench.run_with(&bench.path("firmware"), "out", &["--time-limit", "0.3"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert_eq!(err, "[run error]: Firmware not finished within 0.3 s\n");
    assert!(start.elapsed() < Duration::from_secs(60));
}

#[test]
fn arguments_have_errors_of_their_own() {
    let usage = "Usage: nfsim run --firmware <PROGRAM> --out <DIR> <SCENARIO>...\n";
    let (code, out, err) = nfsim(&["run", "s.nfscen", "--firmware", "f"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert_eq!(
        err,
        format!("[usage error]: Missing argument `--out <DIR>`\n{usage}")
    );
    for limit in ["0", "-1", "nan", "1e999", "x"] {
        let limit = format!("--time-limit={limit}");
        let (code, _, err) = nfsim(&["run", "s", "--firmware", "f", "--out", "o", &limit]);
        assert_eq!(code, Some(2));
        assert!(err.ends_with(", expected finite number above 0\n"), "{err}");
    }
    for jobs in ["0", "-1", "1.5", "x"] {
        let jobs = format!("--jobs={jobs}");
        let (code, _, err) = nfsim(&["run", "s", "--firmware", "f", "--out", "o", &jobs]);
        assert_eq!(code, Some(2));
        assert!(err.ends_with(", expected integer above 0\n"), "{err}");
    }
    let none = ["--firmware", "f", "--out", "none"];
    for (name, expected) in [
        (
            "none.nfscen",
            "none.nfscen:1:1: error: [io error]: Cannot read none.nfscen\n",
        ),
        ("none", "none:1:1: error: [io error]: Cannot read none\n"),
        (
            "Cargo.toml",
            "Cargo.toml:1:1: error: [format error]: Unknown suffix .toml\n",
        ),
    ] {
        let (code, _, err) = nfsim(&[&["run", name], &none[..]].concat());
        assert_eq!((code, err.as_str()), (Some(2), expected));
    }
    let (code, out, _) = nfsim(&["--version"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("nfsim "), "{out}");
}
