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

//! Rates of the schedules, and the marks of module descriptions that count for them.

mod common;

use std::collections::BTreeMap;

use common::descriptions::replace;
use common::flat::{edited, report_without_heartbeats as report, with_graph};
use common::nested::{lines, project};
use common::projects::{Files, load};
use nf_core::compile::computed;

const MODULES: &str = "catalog/modules/m.nfmod";

/// Sensor with a rate of its own and a constant that is no rate, beside the
/// modules of the project.
const SENSOR: &str = r#"module sensor {
    doc "Sensor."
    arg s kind=scheduler dir=out rate=8000 { doc "S."; }
    arg extra kind=scheduler dir=out optional=#true { doc "E."; }
    arg cut kind=const type=float quantity="1/time" { doc "C."; }
    output n type=float quantity="1" { doc "N."; }
}
module log {
    doc "Reader of samples."
    arg s kind=scheduler dir=in { doc "S."; }
    arg in kind=link type=float quantity="x" downsample=#true { doc "In."; }
}
"#;

/// Adds the modules to the catalog of a project.
fn with_sensor(mut files: Files) -> Files {
    let bytes = files.get_mut(MODULES).expect("file exists");
    bytes.extend_from_slice(SENSOR.as_bytes());
    files
}

fn change(files: &mut Files, from: &str, to: &str) {
    let bytes = files.get_mut(MODULES).expect("file exists");
    let text = std::str::from_utf8(bytes).expect("file is UTF-8");
    *bytes = replace(text, from, to).into_bytes();
}

fn rates(files: &Files) -> BTreeMap<String, String> {
    let computed = computed(&load(files, "flat.nfproj").expect("project loads"));
    let rates = computed.rates.into_iter();
    rates.map(|(name, rate)| (name.to_string(), rate)).collect()
}

const TOP: &str = "schedule fast priority=2
schedule slow priority=1
block gyro module=sensor { at 0 0; arg s=fast cut=98.0; }
block clock module=clock { at 0 0; arg s=slow f=1000; }
block view module=show { at 0 0; arg s=slow; input in from=\"gyro.n\"; }
";

#[test]
fn the_rate_of_the_module_counts_beside_a_frequency() {
    let files = with_sensor(with_graph(TOP));
    let (compiles, found) = report(&files);
    assert!(compiles, "{found:#?}");
    assert_eq!(
        found,
        [
            "top.nfgraph:6:46: warning: [rate warning]: view.in reads gyro.n at 1000 Hz from 8000 Hz without low-pass"
        ]
    );
    let expected = [("fast", "8000"), ("slow", "1000")];
    let expected = expected.map(|(name, rate)| (name.to_owned(), rate.to_owned()));
    assert_eq!(rates(&files), BTreeMap::from(expected));
    assert_eq!(
        lines(&files, "flat.nfnet", &["rate"]),
        ["rate in gyro.n fast 8000 slow 1000"]
    );
}

/// The rate belongs to one argument; another one follows the only frequency.
#[test]
fn each_schedule_of_a_source_has_its_own_rate() {
    let top = replace(TOP, "s=fast cut", "s=fast extra=slow cut");
    let top = replace(
        &top,
        "block clock module=clock { at 0 0; arg s=slow f=1000; }\n",
        "",
    );
    let found = rates(&with_sensor(with_graph(&top)));
    assert_eq!((&*found["fast"], &*found["slow"]), ("8000", "98"));
}

#[test]
fn without_the_mark_a_frequency_or_nothing_tells_the_rate() {
    let info = |rate: &str| {
        format!("top.nfgraph:6:46: info: [rate info]: view.in reads gyro.n at 1000 Hz from {rate}")
    };
    let mut files = with_sensor(with_graph(TOP));
    change(&mut files, " rate=8000", "");
    assert_eq!(report(&files), (true, vec![info("98 Hz")]));
    // Two frequencies tell no rate.
    let second = "module log {";
    let cut = "    output n type=float quantity=\"1\" { doc \"N.\"; }\n}\n";
    let other =
        "    arg other kind=const type=float quantity=\"1/time\" default=1 { doc \"O.\"; }\n";
    let from = format!("{cut}{second}");
    change(&mut files, &from, &format!("{other}{from}"));
    assert_eq!(report(&files), (true, vec![info("unknown rate")]));
    // The mark makes it known.
    change(
        &mut files,
        "dir=out { doc \"S.\"; }\n    arg extra",
        "dir=out rate=111.1 { doc \"S.\"; }\n    arg extra",
    );
    assert_eq!(report(&files), (true, vec![info("111.1 Hz")]));
}

#[test]
fn a_reader_of_samples_has_an_info() {
    let top = replace(TOP, "module=show", "module=log");
    let mut files = with_sensor(with_graph(&top));
    let text = "view.in reads gyro.n at 1000 Hz from 8000 Hz";
    let info = format!("top.nfgraph:6:45: info: [rate info]: {text}");
    assert_eq!(report(&files), (true, vec![info]));
    change(&mut files, "downsample=#true", "downsample=#false");
    let warning = format!("top.nfgraph:6:45: warning: [rate warning]: {text} without low-pass");
    assert_eq!(report(&files), (true, vec![warning]));
}

#[test]
fn the_mark_changes_no_other_rate_info() {
    let marked = (
        "catalog/modules/m.nfmod",
        "module show {\n    doc \"Reader without outputs.\"\n    arg s kind=scheduler dir=in { doc \"S.\"; }\n    arg in kind=link type=float quantity=\"x\"",
        "module show {\n    doc \"Reader without outputs.\"\n    arg s kind=scheduler dir=in { doc \"S.\"; }\n    arg in kind=link type=float quantity=\"x\" downsample=#true",
    );
    // Without a transition, the mark has no effect.
    assert_eq!(report(&edited(&[marked])), (true, Vec::new()));
    let top = replace(TOP, "f=1000", "f=9000");
    let top = replace(&top, "module=show", "module=log");
    let info = "top.nfgraph:6:45: info: [rate info]: view.in reads gyro.n at 9000 Hz from 8000 Hz";
    let found = report(&with_sensor(with_graph(&top)));
    assert_eq!(found, (true, vec![info.to_owned()]));
}

/// The mark at an instance stands for a warning inside, so a reader of samples
/// gives none. The transition itself stays.
#[test]
fn an_instance_counts_only_readers_with_a_warning() {
    let inner = "schedule loop
inport in { at 0 0; }
block log module=log { at 0 0; arg s=loop; input in from=\"in\"; }
block show module=show { at 0 0; arg s=loop; input in from=\"in\"; }
";
    let top = "block t module=elapsed { at 0 0; arg s=fast; }
block i graph=inner { at 0 0; arg loop=slow; input in from=\"t.t\"; }
";
    let found = |inner: &str| {
        let files = with_sensor(project(top, &[("inner", inner)]));
        let computed = computed(&load(&files, "flat.nfproj").expect("project loads"));
        let names = |(block, input): &(_, String)| format!("{block}.{input}");
        let lowered: Vec<_> = computed
            .lowered
            .iter()
            .map(|(inport, readers)| (names(inport), readers.iter().map(names).collect()))
            .collect();
        let transfers: Vec<_> = computed.transfers.keys().map(names).collect();
        (lowered, transfers)
    };
    let both = vec!["i/log.in".to_owned(), "i/show.in".to_owned()];
    let marked: Vec<(String, Vec<String>)> =
        vec![("i.in".to_owned(), vec!["i/show.in".to_owned()])];
    assert_eq!(found(inner), (marked, both.clone()));
    let samples = inner.replace("module=show", "module=log");
    assert_eq!(found(&samples), (Vec::new(), both));
}

/// `sch_decim` of a firmware that calculates the period.
const DIVIDER: &str = r#"module sch_decim {
    doc "Divider."
    arg schedule_in kind=scheduler dir=in { doc "I."; }
    arg schedule_out kind=scheduler dir=out { doc "O."; }
    arg decimation_factor kind=const type=int quantity="1" min=1 { doc "D."; }
}
"#;

/// Adds the divider and the sensor to the catalog of a project.
fn with_divider(top: &str) -> Files {
    let mut files = with_sensor(with_graph(top));
    let bytes = files.get_mut(MODULES).expect("file exists");
    bytes.extend_from_slice(DIVIDER.as_bytes());
    files
}

/// Each source comes later in the file than the divider that follows it.
const DIVIDED: &str = "schedule last priority=0
schedule slow priority=1
schedule fast priority=2
block again module=sch_decim { at 0 0; arg schedule_in=slow schedule_out=last decimation_factor=3; }
block divide module=sch_decim { at 0 0; arg schedule_in=fast schedule_out=slow decimation_factor=4; }
block gyro module=sensor { at 0 0; arg s=fast cut=98.0; }
block view module=show { at 0 0; arg s=slow; input in from=\"gyro.n\"; }
";

#[test]
fn a_divider_has_the_rate_of_its_source_divided_by_the_factor() {
    let files = with_divider(DIVIDED);
    let found = rates(&files);
    assert_eq!(
        (&*found["fast"], &*found["slow"], &*found["last"]),
        ("8000", "2000", "666.6667")
    );
    let (compiles, found) = report(&files);
    assert!(compiles, "{found:#?}");
    let text = "view.in reads gyro.n at 2000 Hz from 8000 Hz without low-pass";
    let warnings: Vec<_> = found
        .iter()
        .filter(|line| line.contains("warning"))
        .collect();
    assert_eq!(
        warnings,
        [&format!(
            "top.nfgraph:8:46: warning: [rate warning]: {text}"
        )]
    );
    assert_eq!(
        lines(&files, "flat.nfnet", &["mod"])
            .iter()
            .filter(|line| line.contains("sch_decim"))
            .collect::<Vec<_>>(),
        [
            "mod again sch_decim slow last 3",
            "mod divide sch_decim fast slow 4"
        ]
    );
}

/// An argument for the rate, as descriptions of an older firmware have it, counts.
#[test]
fn a_divider_with_a_rate_of_its_own_keeps_it() {
    let mut files = with_divider(&replace(DIVIDED, "factor=4", "factor=4 out_frequency=100"));
    let from =
        "    arg decimation_factor kind=const type=int quantity=\"1\" min=1 { doc \"D.\"; }\n";
    let own = "    arg out_frequency kind=const type=int quantity=\"1/time\" optional=#true { doc \"F.\"; }\n";
    change(&mut files, from, &format!("{from}{own}"));
    assert_eq!(rates(&files)["slow"], "100");
}

#[test]
fn a_divider_of_an_unknown_rate_has_none() {
    let files = with_divider(DIVIDED);
    let mut unknown = files.clone();
    change(&mut unknown, " rate=8000", "");
    change(
        &mut unknown,
        "    arg cut kind=const type=float quantity=\"1/time\" {",
        "    arg cut kind=const type=float quantity=\"1\" {",
    );
    assert_eq!(rates(&unknown), BTreeMap::new());
}

/// None of the schedules would run, and the firmware refuses them. Each circle has one error.
#[test]
fn schedules_that_follow_each_other_are_an_error() {
    let own = |top: &str| {
        let (compiles, mut found) = report(&with_divider(top));
        found.retain(|line| line.contains("graph error"));
        (compiles, found)
    };
    let error = |place: &str, name: &str| {
        format!("top.nfgraph:{place}: error: [graph error]: Schedule {name} follows itself")
    };
    let one = "schedule slow priority=0\nblock divide module=sch_decim { at 0 0; arg schedule_in=slow schedule_out=slow decimation_factor=1; }\n";
    assert_eq!(own(one), (false, vec![error("2:10", "slow")]));
    // `last` only hangs on the circle.
    let two = "schedule last priority=0
schedule a priority=1
schedule b priority=2
block x module=sch_decim { at 0 0; arg schedule_in=a schedule_out=b decimation_factor=2; }
block y module=sch_decim { at 0 0; arg schedule_in=b schedule_out=a decimation_factor=2; }
block z module=sch_decim { at 0 0; arg schedule_in=b schedule_out=last decimation_factor=2; }
";
    assert_eq!(own(two), (false, vec![error("3:10", "a")]));
    assert_eq!(own(DIVIDED), (true, Vec::new()));
}
