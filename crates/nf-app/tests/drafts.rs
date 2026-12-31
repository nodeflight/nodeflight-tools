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

//! Drafts of scenarios.

mod support;

use std::collections::BTreeSet;

use nf_app::{Draft, DraftNeeds, Extent, Missing};
use nf_core::compile::scenario::{NeededType, SignalType, resolve};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::Format;
use nf_core::model::{
    BoolWaveform, ChannelName, FloatWaveform, GraphReference, LoadedScenario, Name, ProjectPath,
    Real, RecordedChannel, SignalReference, Waveform, canonical,
};
use support::{Files, Memory, projects};

/// Project whose top graph has a timer, with the native catalog in `native`.
fn bench() -> Memory {
    let mut files = projects::complete("examples/bench");
    add(&mut files, "native", "sim/catalog");
    support::open(&files, "bench.nfproj")
}

fn add(files: &mut Files, directory: &str, source: &str) {
    let added = projects::complete(source).into_iter();
    files.extend(added.map(|(path, bytes)| (format!("{directory}/{path}"), bytes)));
}

fn path(text: &str) -> ProjectPath {
    ProjectPath::new(text).expect("path is valid")
}

fn signal(text: &str) -> SignalReference {
    SignalReference::new(text).expect("signal is valid")
}

fn name(text: &str) -> Name {
    Name::new(text).expect("name is valid")
}

fn real(value: f32) -> Real {
    Real::new(value).expect("value is finite")
}

fn constant(value: f32) -> Waveform {
    Waveform::Float(FloatWaveform::Constant(real(value).into()))
}

fn blocks(names: &[&str]) -> Extent {
    Extent::Blocks(names.iter().map(|text| name(text)).collect::<BTreeSet<_>>())
}

fn texts(names: &[impl ToString]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

fn examine(workspace: &Memory, draft: &Draft) -> Result<DraftNeeds, Vec<Diagnostic>> {
    let scenarios = workspace.project_scenarios();
    scenarios.examine(workspace.storage(), draft)
}

/// Writes a draft to `place` and loads it from there.
fn written(workspace: &Memory, draft: &Draft, place: &str) -> (String, LoadedScenario) {
    let needs = examine(workspace, draft).expect("draft is known");
    let scenarios = workspace.project_scenarios();
    let file = scenarios.write(draft, &needs, Some(&path(place)));
    assert_eq!(file.name, place);
    let text = String::from_utf8(file.bytes.clone()).expect("text is UTF-8");
    let formatted = canonical(&file, Format::Scenario).expect("draft is a scenario");
    assert_eq!(text, formatted);
    let loaded = scenarios.load(workspace.storage(), file);
    (text, loaded.expect("scenario loads"))
}

#[test]
fn selected_blocks_run_alone() {
    let workspace = bench();
    let extent = blocks(&["lp", "lp_err", "lp_rate"]);
    let mut draft = Draft::new(None, extent, path("native"));
    let needs = examine(&workspace, &draft).expect("draft is known");
    assert_eq!(texts(&needs.running), ["lp", "lp_err", "lp_rate"]);
    assert!(needs.foreign.is_empty());
    assert!(texts(&needs.cut).contains(&"gen".to_owned()));
    let [input] = &needs.needs.inputs[..] else {
        panic!("{needs:?}");
    };
    assert_eq!(input.signal, signal("gen.out"));
    assert_eq!(input.signal_type, NeededType::Known(SignalType::Float));
    assert!(needs.needs.results.contains(&signal("lp.out")));

    // One thing after the other is missing.
    let missing = |draft: &Draft| draft.missing(&examine(&workspace, draft).expect("known"));
    assert_eq!(missing(&draft), Some(Missing::Curve(signal("gen.out"))));
    let is_on = BoolWaveform::Constant(true.into());
    let curves = &mut draft.curves;
    curves.insert(signal("gen.out"), Waveform::Bool(is_on));
    assert_eq!(missing(&draft), Some(Missing::Curve(signal("gen.out"))));
    assert_eq!(draft.unused(&needs.needs), [&signal("gen.out")]);
    draft.curves.insert(signal("gen.out"), constant(1.0));
    assert!(draft.unused(&needs.needs).is_empty());
    assert_eq!(missing(&draft), Some(Missing::Frequency(name("fast"))));
    draft.frequencies.insert(name("fast"), 1000);
    assert_eq!(missing(&draft), Some(Missing::Frequency(name("slow"))));
    draft.frequencies.insert(name("slow"), 100);
    // The results are recorded until the user chooses.
    assert_eq!(missing(&draft), None);
    for result in &needs.needs.results {
        draft.toggle_record(&needs.needs, result);
    }
    assert_eq!(missing(&draft), Some(Missing::Record));
    draft.toggle_record(&needs.needs, &signal("lp.out"));
    assert_eq!(draft.recorded(&needs.needs), [signal("lp.out")]);
    assert_eq!(missing(&draft), None);

    let (text, loaded) = written(&workspace, &draft, "scenarios/new/lp.nfscen");
    let resolved = resolve(&loaded).unwrap_or_else(|errors| panic!("{errors:?}\n{text}"));
    assert_eq!(resolved.inputs.len(), 1);
    assert_eq!(resolved.cut.len(), needs.cut.len());
    assert!(text.contains("project \"../../bench.nfproj\""), "{text}");
    assert!(text.contains("catalog \"../../native\""), "{text}");
}

#[test]
fn a_whole_graph_runs_without_what_needs_a_device() {
    let workspace = bench();
    let draft = Draft::new(None, Extent::Whole, path("native"));
    let needs = examine(&workspace, &draft).expect("draft is known");
    assert!(texts(&needs.foreign).contains(&"fast_src".to_owned()));
    assert_eq!(needs.foreign, needs.cut);
    assert!(needs.needs.inputs.is_empty(), "{needs:?}");
    // The divider still drives the other schedule.
    let missing = draft.missing(&needs);
    assert_eq!(missing, Some(Missing::Frequency(name("fast"))));
}

#[test]
fn a_draft_of_a_device_block_alone_runs_nothing() {
    let workspace = bench();
    let draft = Draft::new(None, blocks(&["fast_src", "gone"]), path("native"));
    let needs = examine(&workspace, &draft).expect("draft is known");
    assert_eq!(texts(&needs.foreign), ["fast_src"]);
    assert_eq!(draft.missing(&needs), Some(Missing::Block));
}

#[test]
fn a_graph_of_the_project_runs_with_its_ports() {
    let mut files = projects::complete("examples/loop-sim");
    add(&mut files, "lib/nf-wave", "examples/nf-wave");
    add(&mut files, "catalog", "sim/catalog");
    // Only a run reads its content.
    files.insert("records/flight.nfrec".to_owned(), Vec::new());
    let workspace = support::open(&files, "loop-sim.nfproj");
    let graph = GraphReference::Own(name("pi"));
    let mut draft = Draft::new(Some(graph), Extent::Whole, path("catalog"));
    let needs = examine(&workspace, &draft).expect("draft is known");
    assert!(needs.cut.is_empty());
    assert_eq!(needs.needs.results, [signal("u")]);
    let [schedule] = &needs.needs.schedules[..] else {
        panic!("{needs:?}");
    };
    assert!(schedule.needs_frequency && schedule.needs_priority);
    draft.frequencies.insert(schedule.name.clone(), 1000);
    let missing = |draft: &Draft| draft.missing(&needs);
    let record = RecordedChannel {
        path: path("records/flight.nfrec").into(),
        channel: ChannelName::new("e").expect("name is valid").into(),
        start: real(0.0).into(),
    };
    for input in &needs.needs.inputs {
        let curve = Waveform::Playback(record.clone());
        draft.curves.insert(input.signal.clone(), curve);
    }
    let priority = Missing::Priority(schedule.name.clone());
    assert_eq!(missing(&draft), Some(priority));
    draft.priorities.insert(schedule.name.clone(), 4);
    assert_eq!(missing(&draft), None);
    // What no input needs is not written.
    draft.curves.insert(signal("old.out"), constant(1.0));
    draft.frequencies.insert(name("old"), 1);
    let (text, loaded) = written(&workspace, &draft, "scenarios/pi.nfscen");
    assert!(resolve(&loaded).is_ok(), "{text}");
    assert!(
        text.contains("playback \"../records/flight.nfrec\""),
        "{text}"
    );
    assert!(!text.contains("old"), "{text}");
}

#[test]
fn an_unknown_graph_is_an_error() {
    let graph = GraphReference::Own(name("gone"));
    let draft = Draft::new(Some(graph), Extent::Whole, path("native"));
    let errors = examine(&bench(), &draft).expect_err("graph is gone");
    let errors = texts(&errors);
    assert!(errors[0].contains("Unknown graph gone"), "{errors:?}");
}

#[test]
fn the_catalogs_of_the_scenarios_are_known() {
    let mut files = projects::complete("examples/loop-sim");
    add(&mut files, "lib/nf-wave", "examples/nf-wave");
    let workspace = support::open(&files, "loop-sim.nfproj");
    let list = workspace.project_scenarios().list(workspace.storage());
    // Two scenarios in different directories name one catalog.
    assert_eq!(list.sources.len(), 2);
    assert_eq!(list.catalogs(), [path("catalog")]);
}
