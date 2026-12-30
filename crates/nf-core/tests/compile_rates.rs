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
