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

//! Heartbeats between schedules: types, the place of a source, and what the compiler
//! reports about schedules that read each other.

mod common;

use common::flat::report;
use common::heartbeat::project;

/// Schedules `fast` and `slow` with a clock each, on lines 2 to 5.
const CLOCKS: &str = "schedule fast priority=2
schedule slow priority=1
block clock module=clock { at 0 0; arg s=fast f=1000; }
block timer module=clock { at 0 0; arg s=slow f=100; }
";

/// As [`CLOCKS`], with `slow` triggered by `fast`.
const DIVIDED: &str = "schedule fast priority=2
schedule slow priority=1
block clock module=clock { at 0 0; arg s=fast f=1000; }
block divide module=divide { at 0 0; arg in=fast out=slow f=100; }
";

/// Source on `fast` and monitor on `slow`.
const PAIR: &str = r#"block beat module=heartbeat_source { at 0 0; arg schedule=fast; }
block ok module=heartbeat_monitor { at 0 0; arg schedule=slow max_age=0.01; input in from="beat.out"; }
"#;

/// Two blocks of `slow` that read `a` of `fast` by three inputs.
const READERS: &str = r#"block a module=sum { at 0 0; arg s=fast; }
block r module=sum { at 0 0; arg s=slow; input a from="a.out"; input b from="a.out"; }
block t module=sum { at 0 0; arg s=slow; input a from="a.out"; }
"#;

/// Returns the findings about heartbeats without the path. The project compiles.
fn found(nodes: &str) -> Vec<String> {
    let (compiles, found) = report(&project(nodes));
    assert!(compiles, "{found:#?}");
    let found = found.iter().filter(|line| line.contains("[heartbeat "));
    let found = found.map(|line| line.strip_prefix("top.nfgraph:").expect("path").to_owned());
    found.collect()
}

fn errors(nodes: &str) -> Vec<String> {
    let (compiles, found) = report(&project(nodes));
    assert!(!compiles, "{found:#?}");
    found
}

const NONE: [&str; 0] = [];

#[test]
fn schedules_that_read_each_other_are_reported_once() {
    assert_eq!(
        found(&format!("{CLOCKS}{READERS}")),
        ["7:42: info: [heartbeat info]: r.a on slow reads a.out on fast without monitor, 3 inputs"]
    );
    // Each direction is a pair of its own, and one input has no number.
    let back = "block b module=sum { at 0 0; arg s=fast; input a from=\"r.out\"; }\n";
    assert_eq!(
        found(&format!("{CLOCKS}{READERS}{back}")),
        [
            "7:42: info: [heartbeat info]: r.a on slow reads a.out on fast without monitor, 3 inputs",
            "9:42: info: [heartbeat info]: b.a on fast reads r.out on slow without monitor",
        ]
    );
}

#[test]
fn a_monitor_on_the_reading_schedule_is_enough() {
    assert_eq!(found(&format!("{CLOCKS}{READERS}{PAIR}")), NONE);
    // One that runs on the monitored schedule does not count for the readers.
    let other = PAIR
        .replace("schedule=fast", "schedule=other")
        .replace("schedule=slow", "schedule=fast")
        .replace("schedule=other", "schedule=slow");
    assert_eq!(
        found(&format!("{CLOCKS}{READERS}{other}")),
        ["7:42: info: [heartbeat info]: r.a on slow reads a.out on fast without monitor, 3 inputs"]
    );
}

/// The firmware c1b4b3f and older ones have it.
#[test]
fn a_module_that_runs_on_both_schedules_is_a_monitor() {
    let old =
        "block ok module=sch_monitor { at 0 0; arg schedule=slow monitored=fast max_age=0.01; }\n";
    assert_eq!(found(&format!("{CLOCKS}{READERS}{old}")), NONE);
    let wrong = old.replace(
        "schedule=slow monitored=fast",
        "schedule=fast monitored=slow",
    );
    assert_eq!(found(&format!("{CLOCKS}{READERS}{wrong}")).len(), 1);
}

#[test]
fn a_schedule_that_is_triggered_by_the_other_one_stops_with_it() {
    let reads = found(&format!("{DIVIDED}{READERS}"));
    assert_eq!(
        reads,
        [
            "7:42: info: [heartbeat info]: r.a on slow reads a.out on fast, slow stops with fast, 3 inputs"
        ]
    );
    // The source of the trigger reads a schedule that stops only with its own.
    let back = "block a module=sum { at 0 0; arg s=slow; }
block r module=sum { at 0 0; arg s=fast; input a from=\"a.out\"; }\n";
    assert_eq!(found(&format!("{DIVIDED}{back}")), NONE);
}

#[test]
fn a_monitor_that_stops_with_its_source_is_a_warning() {
    let monitor = |clocks: &str| found(&format!("{clocks}{PAIR}"));
    assert_eq!(monitor(CLOCKS), NONE);
    assert_eq!(
        monitor(DIVIDED),
        [
            "7:77: warning: [heartbeat warning]: Invalid monitor ok of beat.out, slow stops with fast"
        ]
    );
    let same = PAIR.replace("schedule=slow", "schedule=fast");
    assert_eq!(
        found(&format!("{CLOCKS}{same}")),
        ["7:77: warning: [heartbeat warning]: Invalid monitor ok of beat.out, both on fast"]
    );
    // Through a third schedule.
    let chain = "schedule last priority=0
block again module=divide { at 0 0; arg in=slow out=last f=10; }\n";
    let last = PAIR.replace("schedule=slow", "schedule=last");
    assert_eq!(
        found(&format!("{DIVIDED}{chain}{last}")),
        [
            "9:77: warning: [heartbeat warning]: Invalid monitor ok of beat.out, last stops with fast"
        ]
    );
    // The other way round, the monitor has a trigger of its own.
    let back = PAIR
        .replace("schedule=slow", "schedule=x")
        .replace("schedule=fast", "schedule=slow")
        .replace("schedule=x", "schedule=fast");
    assert_eq!(found(&format!("{DIVIDED}{back}")), NONE);
}

/// Schedules that trigger each other have no source that starts them. The search for
/// the trigger ends all the same.
#[test]
fn a_loop_of_triggers_ends() {
    let clocks = "schedule fast priority=2
schedule slow priority=1
block divide module=divide { at 0 0; arg in=fast out=slow f=100; }
block multiply module=divide { at 0 0; arg in=slow out=fast f=100; }
";
    assert_eq!(found(&format!("{clocks}{PAIR}")).len(), 1);
}

#[test]
fn a_permit_between_schedules_needs_no_monitor() {
    let permits = "block a module=permit { at 0 0; arg schedule=fast; }
block b module=permit { at 0 0; arg schedule=slow; input in from=\"a.out\"; }\n";
    assert_eq!(found(&format!("{CLOCKS}{permits}")), NONE);
}

/// A monitor is slower than the schedule that it monitors, and no low-pass fits between.
#[test]
fn a_heartbeat_to_a_slower_schedule_is_no_rate_warning() {
    let (compiles, found) = report(&project(&format!("{CLOCKS}{PAIR}")));
    assert!(compiles);
    assert_eq!(
        found,
        ["top.nfgraph:7:77: info: [rate info]: ok.in reads beat.out at 100 Hz from 1000 Hz"]
    );
}

#[test]
fn a_heartbeat_connects_to_heartbeats_only() {
    let read = |input: &str| format!("{CLOCKS}{PAIR}{input}\n");
    let permit =
        r#"block p module=permit { at 0 0; arg schedule=fast; input in from="beat.out"; }"#;
    assert_eq!(
        errors(&read(permit)),
        [
            "top.nfgraph:8:61: error: [type error]: Expected arming for in, found heartbeat of beat.out"
        ]
    );
    let gate = r#"block g module=heartbeat_source_gated { at 0 0; arg schedule=fast; input healthy from="beat.out"; }"#;
    assert_eq!(
        errors(&read(gate)),
        [
            "top.nfgraph:8:82: error: [type error]: Expected bool for healthy, found heartbeat of beat.out, expected heartbeat_monitor between"
        ]
    );
    let monitor = |from: &str| {
        let ok = format!(
            "block m module=heartbeat_monitor {{ at 0 0; arg schedule=slow max_age=1; input in from=\"{from}\"; }}\nblock p module=permit {{ at 0 0; arg schedule=fast; }}"
        );
        errors(&read(&ok))
    };
    assert_eq!(
        monitor("p.out"),
        ["top.nfgraph:8:82: error: [type error]: Expected heartbeat for in, found arming of p.out"]
    );
    assert_eq!(
        monitor("ok.healthy"),
        [
            "top.nfgraph:8:82: error: [type error]: Expected heartbeat for in, found bool of ok.healthy, expected heartbeat_source_gated between"
        ]
    );
}
