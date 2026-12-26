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

//! Compiles the example projects that use the library `wave`.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use common::Random;
use common::function::{Function, stream};
use common::projects::{Files, load, project, servo_wave, texts};
use nf_core::compile::{Compiled, Transfer, compile, computed, execution_order, param_quantities};
use nf_core::model::{
    Digest, Graph, Items, Manifest, MovedOutput, Side, Source, SourceFile, WireReference,
};

fn compiled(files: &Files, name: &str) -> Compiled {
    let project = load(files, name).unwrap_or_else(|errors| panic!("{errors:#?}"));
    compile(&project).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)))
}

fn fixture(path: &str) -> String {
    fs::read_to_string(common::root().join(path)).expect("fixture is readable")
}

fn text<'a>(output: &'a Compiled, name: &str) -> &'a str {
    let file = output.files.iter().find(|file| file.name == name);
    let file = file.expect("output has the file");
    std::str::from_utf8(&file.bytes).expect("output is UTF-8")
}

fn assert_golden(output: &Compiled, example: &str, names: &[&str]) {
    let found: Vec<_> = output.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(found, [names, &["main.nfman"]].concat());
    for name in names {
        let golden = fixture(&format!("examples/{example}/build/{name}"));
        assert_eq!(text(output, name), golden, "{name}");
    }
}

/// Returns the diagnostics that the examples list for a project.
fn listed(project: &str) -> Vec<String> {
    let readme = fixture("examples/README.md");
    let start = format!("`nfutil check {project}`:\n\n```\n");
    let (_, list) = readme
        .split_once(&start)
        .expect("the diagnostics are listed");
    let (list, _) = list.split_once("```").expect("the list ends");
    list.lines().map(str::to_owned).collect()
}

const BENCH: [&str; 3] = ["main.nfnet", "vars.nfnet", "bench_lib.nfnet"];
const SERVO: [&str; 4] = ["main.nfnet", "vars.nfnet", "sensors.nfnet", "wave.nfnet"];

#[test]
fn examples_give_their_golden_output() {
    let output = compiled(&project("bench-lib"), "bench-lib.nfproj");
    assert_golden(&output, "bench-lib", &BENCH);
    let found = texts(&output.diagnostics);
    assert_eq!(found, listed("bench-lib/bench-lib.nfproj"));

    let output = compiled(&servo_wave(), "servo-wave.nfproj");
    assert_golden(&output, "servo-wave", &SERVO);
    let found = texts(&output.diagnostics);
    assert_eq!(found, listed("servo-wave/servo-wave.nfproj"));
}

#[test]
fn modules_that_do_not_exist_are_errors() {
    let files = project("loop-sim");
    let project = load(&files, "loop-sim.nfproj").expect("project loads");
    let errors = compile(&project).expect_err("the catalog lacks modules");
    assert_eq!(texts(&errors), listed("loop-sim/loop-sim.nfproj"));
}

/// Replaces names in the words of a function. A name stands alone, after `@`,
/// or before the output of a link.
fn renamed(function: Function, names: &[(&str, &str)]) -> Function {
    let rename = |word: &String| {
        let (at, rest) = match word.strip_prefix('@') {
            Some(rest) => ("@", rest),
            None => ("", word.as_str()),
        };
        let (name, output) = match rest.split_once('.') {
            Some((name, output)) => (name, format!(".{output}")),
            None => (rest, String::new()),
        };
        let found = names.iter().find(|(old, _)| *old == name);
        found.map_or(word.clone(), |(_, new)| format!("{at}{new}{output}"))
    };
    let line = |line: &String| {
        let words: Vec<_> = line.split(' ').map(|w| rename(&w.to_owned())).collect();
        words.join(" ")
    };
    let blocks = function.blocks.iter();
    let delays = function.delays.iter();
    Function {
        definitions: function.definitions.iter().map(line).collect(),
        blocks: blocks
            .map(|(name, words)| (rename(name), words.iter().map(&rename).collect()))
            .collect(),
        delays: delays.map(|(a, b)| (rename(a), rename(b))).collect(),
    }
}

#[test]
fn the_library_gives_the_function_of_the_flat_project() {
    let library = compiled(&project("bench-lib"), "bench-lib.nfproj");
    let library = Function::new(&BENCH.map(|name| text(&library, name)));
    let flat = compiled(&project("bench"), "bench.nfproj");
    let mut flat =
        Function::new(&["main", "vars", "bench"].map(|name| text(&flat, &format!("{name}.nfnet"))));
    // What the flat project has beside the generator and the filter.
    flat.definitions.retain(|line| !line.contains("tf_"));
    let is_shared = |name: &str| !name.starts_with("tf") && name != "dt";
    flat.blocks.retain(|name, _| is_shared(name));
    let names = [
        ("gen", "gen/add"),
        ("gen_amp", "gen/amp"),
        ("gen_amp_m", "gen/amp"),
        ("gen_offset", "gen/offset"),
        ("gen_omega", "gen/omega"),
        ("gen_ph", "gen/ph"),
        ("gen_sin", "gen/sin"),
        ("lp", "lp/int"),
        ("lp_err", "lp/err"),
        ("lp_gain", "lp/gain"),
        ("lp_rate", "lp/rate"),
    ];
    assert_eq!(library, renamed(flat, &names));
    let delay = ("lp/err".to_owned(), "lp/int.out".to_owned());
    assert_eq!(library.delays, BTreeSet::from([delay]));
}

#[test]
fn servo_wave_has_the_function_of_its_card() {
    let output = compiled(&servo_wave(), "servo-wave.nfproj");
    let mut found = Function::new(&SERVO.map(|name| text(&output, name)));

    // The card has two blocks without a name, which one map does not hold.
    let card = fixture("cards/nucleo-f722ze/ext/nf/sensors.nfnet");
    let card = card
        .replace("mod servo_1 ", "mod gen/amp ")
        .replace("servo_1.out", "gen/amp.out")
        .replace("mod servo_2 ", "mod accel_map ")
        .replace("servo_2.out", "accel_map.out")
        .replace("mod - servo pwm1", "mod servo_1 servo pwm1")
        .replace("mod - servo pwm2", "mod servo_2 servo pwm2");
    let names = [
        ("gen_amp", "gen/amp"),
        ("gen_omega", "gen/omega"),
        ("gen_ph", "gen/ph"),
        ("gen_sin", "gen/sin"),
    ];
    let mut card = renamed(Function::new(&[&card]), &names);

    // The library adds an offset, which is 0 here.
    let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let offset = found.blocks.remove("gen/add");
    assert_eq!(offset, Some(words("add_f pid gen/amp.out @gen/offset")));
    for word in found.blocks.values_mut().flatten() {
        if word == "gen/add.out" {
            *word = "gen/amp.out".to_owned();
        }
    }
    let is_offset = |line: &String| line.starts_with("var gen/offset float 0 ");
    assert!(found.definitions.iter().any(is_offset));
    found.definitions.retain(|line| !is_offset(line));

    // The library declares wider ranges than the card.
    for function in [&mut found, &mut card] {
        let lines = function.definitions.iter().map(|line| {
            let length = if line.starts_with("var ") { 4 } else { 99 };
            words(line)
                .into_iter()
                .take(length)
                .collect::<Vec<_>>()
                .join(" ")
        });
        function.definitions = lines.collect();
    }
    assert_eq!(found, card);
    assert_eq!(found.blocks.len(), 8);
}

fn manifest(output: &Compiled) -> Manifest {
    let source = SourceFile {
        name: "main.nfman".to_owned(),
        bytes: text(output, "main.nfman").into(),
    };
    Manifest::parse(&source).expect("manifest is valid")
}

#[test]
fn manifests_have_the_digests_of_the_files() {
    let servo = servo_wave();
    let bench = project("bench-lib");
    // Every file of the directory is an input of the project, library
    // included.
    for (files, name, netlists) in [
        (&servo, "servo-wave.nfproj", &SERVO[..]),
        (&bench, "bench-lib.nfproj", &BENCH[..]),
    ] {
        let output = compiled(files, name);
        let manifest = manifest(&output);
        let found = manifest.files.iter();
        let found: Vec<_> = found.map(|f| (f.path.to_string(), f.sha256)).collect();
        let expected = netlists.iter().map(|name| {
            let digest = Digest::of(text(&output, name));
            (format!("/ext/nf/{name}"), digest)
        });
        assert_eq!(found, expected.collect::<Vec<_>>());
        let found = manifest.sources.iter();
        let found: Vec<_> = found.map(|f| (f.path.to_string(), f.sha256)).collect();
        let expected = files.iter();
        let expected = expected.map(|(path, bytes)| (path.clone(), Digest::of(bytes)));
        assert_eq!(found, expected.collect::<Vec<_>>());

        let internal = |name: &str| {
            let bytes = &files[&format!("catalog/int/{name}")];
            std::str::from_utf8(bytes).expect("netlist is ASCII")
        };
        let mut loaded = stream(internal("boot.nfnet"));
        loaded += &stream(text(&output, "main.nfnet"));
        loaded += &stream(internal("defaults.nfnet"));
        for name in &netlists[1..] {
            loaded += &stream(text(&output, name));
        }
        assert_eq!(manifest.config_digest, Digest::of(&loaded), "{name}");
    }

    // Name, a zero byte, the type and the value in big-endian order, sorted
    // by name.
    let mut bytes = Vec::new();
    for (name, kind, value) in [
        ("gen/amp", 1, 0.8_f32.to_be_bytes()),
        ("gen/offset", 1, 0.0_f32.to_be_bytes()),
        ("gen/omega", 1, 6.283_185_5_f32.to_be_bytes()),
        ("nfcp_lock", 2, [0; 4]),
        ("test_kp", 1, 0.5_f32.to_be_bytes()),
    ] {
        bytes.extend(name.as_bytes());
        bytes.extend([0, kind]);
        bytes.extend(value);
    }
    let output = compiled(&servo, "servo-wave.nfproj");
    assert_eq!(manifest(&output).param_digest, Digest::of(bytes));
}

#[test]
fn computed_values_cover_instances() {
    let files = project("bench-lib");
    let project = load(&files, "bench-lib.nfproj").expect("project loads");
    let found = computed(&project);
    let rates = found.rates.iter();
    let rates: Vec<_> = rates.map(|(name, rate)| (&**name, rate.as_str())).collect();
    assert_eq!(rates, [("fast", "1000"), ("slow", "100")]);

    let quantities = found.quantities.iter();
    let quantities: BTreeMap<_, _> = quantities
        .map(|((block, input), q)| (format!("{block}.{input}"), q.to_string()))
        .collect();
    // Of an input inside an instance, and of the instance itself.
    assert_eq!(quantities["gen/ph.in"], "angle/time");
    assert_eq!(quantities["lp/rate.in_2"], "1/time");
    assert_eq!(quantities["lp.in"], "1");
    assert_eq!(quantities["filt.in"], "1");

    let place = |block: &str| {
        let place = &found.places[block];
        (place.schedule.to_string(), place.place)
    };
    assert_eq!(place("lp/err"), ("fast".to_owned(), 1));
    assert_eq!(place("gen/add"), ("slow".to_owned(), 4));
    assert!(!found.places.contains_key("lp"));

    let output = compiled(&files, "bench-lib.nfproj");
    let lines = text(&output, "bench_lib.nfnet").lines();
    let expected: Vec<_> = lines
        .filter_map(|line| line.strip_prefix("mod ")?.split(' ').next())
        .collect();
    let order = execution_order(&project).expect("every block is known");
    assert_eq!(order, expected);

    let quantities = param_quantities(&project);
    let quantities: Vec<_> = quantities.iter().map(|(n, q)| format!("{n} {q}")).collect();
    assert_eq!(
        quantities,
        [
            "gen/amp 1",
            "gen/offset 1",
            "gen/omega angle/time",
            "lp/gain 1/time"
        ]
    );
}

#[test]
fn a_schedule_counts_its_blocks_over_all_stages() {
    let project = load(&servo_wave(), "servo-wave.nfproj").expect("project loads");
    let found = computed(&project);
    let place = |block: &str| {
        (
            found.places[block].schedule.to_string(),
            found.places[block].place,
        )
    };
    // `sensors` has accel_map, servo_2 and decim on gyro.
    assert_eq!(place("decim"), ("gyro".to_owned(), 3));
    assert_eq!(place("servo_1"), ("gyro".to_owned(), 4));
    let order = execution_order(&project).expect("every block is known");
    assert_eq!(order.first().map(|name| &**name), Some("motion"));
    assert_eq!(order.last().map(|name| &**name), Some("servo_1"));
}

/// Places every wired input and every output that a wire reads on random
/// sides.
fn with_sides(graph: &Graph, random: &mut Random) -> Graph {
    let mut read = BTreeSet::new();
    let mut wire = |from: &WireReference| {
        if let WireReference::Output { block, output } = from {
            read.insert((block.clone(), output.clone()));
        }
    };
    for block in &graph.blocks {
        for input in &block.inputs {
            if let Source::Wire { from, .. } = &input.source {
                wire(&from.value);
            }
        }
    }
    graph
        .outports
        .iter()
        .for_each(|port| wire(&port.from.value));

    let mut blocks = graph.blocks.as_slice().to_vec();
    for block in &mut blocks {
        let mut inputs = block.inputs.as_slice().to_vec();
        for input in &mut inputs {
            if let Source::Wire { side, .. } = &mut input.source {
                *side = Side::ALL[random.next(4)];
            }
        }
        block.inputs = Items::new(inputs).expect("names are unique");
        let own = read.iter().filter(|(name, _)| *name == block.name.value);
        let moved = own.filter_map(|(_, output)| {
            MovedOutput::new(output.clone().into(), Side::ALL[random.next(4)])
        });
        block.moved_outputs = Items::new(moved.collect()).expect("names are unique");
    }
    Graph {
        blocks: Items::new(blocks).expect("names are unique"),
        ..graph.clone()
    }
}

#[test]
fn sides_do_not_change_the_netlists() {
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let examples = [
        ("bench", "bench.nfproj", project("bench")),
        ("bench-lib", "bench-lib.nfproj", project("bench-lib")),
        ("servo-wave", "servo-wave.nfproj", servo_wave()),
    ];
    for (example, name, files) in examples {
        for _ in 0..10 {
            let mut edited = files.clone();
            let mut count = 0;
            for (path, bytes) in &mut edited {
                if path.ends_with(".nfgraph") {
                    let file = SourceFile {
                        name: path.clone(),
                        bytes: bytes.clone(),
                    };
                    let graph = Graph::parse(&file).expect("graph is valid");
                    let text = with_sides(&graph, &mut random).to_text();
                    count += text.matches(" side=").count();
                    *bytes = text.into_bytes();
                }
            }
            assert!(count > 0);
            let names: &[&str] = match example {
                "bench" => &["main.nfnet", "vars.nfnet", "bench.nfnet"],
                "bench-lib" => &BENCH,
                _ => &SERVO,
            };
            assert_golden(&compiled(&edited, name), example, names);
        }
    }
}

#[test]
fn outputs_of_an_instance_of_a_library_graph_are_checked() {
    let mut files = project("bench-lib");
    let path = "system.nfgraph";
    let text = String::from_utf8(files[path].clone()).expect("fixture is UTF-8");
    let edited = text.replace("arg loop=slow", "arg loop=slow\n    output sine side=top");
    files.insert(path.to_owned(), edited.into_bytes());
    let loaded = load(&files, "bench-lib.nfproj").expect("project loads");
    let errors = compile(&loaded).expect_err("output is unknown");
    let expected =
        "system.nfgraph:20:12: error: [reference error]: Unknown output sine of wave/sine_gen";
    assert_eq!(texts(&errors), [expected]);
}

/// The transfers are those of the infos and warnings of the compiler.
#[test]
fn transfers_match_the_diagnostics() {
    for (files, name, count) in [
        (project("bench"), "bench.nfproj", 3),
        (project("bench-lib"), "bench-lib.nfproj", 3),
        (servo_wave(), "servo-wave.nfproj", 1),
    ] {
        let project = load(&files, name).expect("project loads");
        let compiled = compile(&project).expect("project compiles");
        let lines = compiled.diagnostics.iter().filter_map(|diagnostic| {
            let (input, _) = diagnostic.headline.split_once(" reads ")?;
            Some((input.to_owned(), diagnostic.code == "feedback info"))
        });
        let mut lines: Vec<_> = lines.collect();
        lines.sort();
        let transfers = computed(&project).transfers.into_iter();
        let found = transfers.map(|((block, input), transfer)| {
            (format!("{block}.{input}"), transfer == Transfer::Delay)
        });
        let mut found: Vec<_> = found.collect();
        found.sort();
        assert_eq!(found, lines, "{name}");
        assert_eq!(found.len(), count, "{name}");
    }
}
