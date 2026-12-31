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

//! Test benches of scenarios: blocks, order, diagnostics.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use common::Random;
use common::labels::{Tags, with_labels};
use common::nested::Nested;
use common::projects::{Files, edit, texts};
use common::scenarios::{add, bench_files, load, loop_files};
use nf_core::compile::bench::{Bench, BenchSchedule, Delay, ScheduleClock, build};
use nf_core::compile::scenario::resolve;
use nf_core::compile::{Compiled, Computed, Transfer, compile, computed};
use nf_core::model::LoadedScenario;

/// Uses the bench of a valid scenario.
fn with_bench<R>(files: &Files, name: &str, test: impl FnOnce(&Bench<'_>) -> R) -> R {
    let loaded = loaded(files, name);
    let resolved = resolve(&loaded).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let bench = build(&loaded, &resolved);
    test(&bench.unwrap_or_else(|errors| panic!("{:#?}", texts(&errors))))
}

fn loaded(files: &Files, name: &str) -> LoadedScenario {
    load(files, name).unwrap_or_else(|errors| panic!("{errors:#?}"))
}

/// Returns the inputs of a bench with a delay, each with the signal that it reads.
fn delays(bench: &Bench<'_>) -> Vec<String> {
    let delays = bench.delays().into_iter();
    let delays = delays.map(|Delay { input, signal }| format!("{input} < {signal}"));
    delays.collect()
}

fn compiled(bench: &Bench<'_>) -> Compiled {
    compile(&bench.project).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)))
}

/// Returns the errors of a scenario or its bench, or all diagnostics of the
/// compiler.
fn findings(files: &Files, name: &str) -> Vec<String> {
    let loaded = loaded(files, name);
    let bench = resolve(&loaded).and_then(|resolved| build(&loaded, &resolved));
    match bench.and_then(|bench| compile(&bench.project)) {
        Ok(compiled) => texts(&compiled.diagnostics),
        Err(errors) => texts(&errors),
    }
}

/// Returns the lines of the netlists of a bench, without `inc` lines and the
/// frames of the stages, and with the feedback annotations.
fn lines(bench: &Bench<'_>) -> Vec<String> {
    let mut result = Vec::new();
    for file in compiled(bench).files {
        if !file.name.ends_with(".nfnet") {
            continue;
        }
        let text = String::from_utf8(file.bytes).expect("output is ASCII");
        for line in text.lines() {
            let keyword = line.split(' ').next().unwrap_or_default();
            if ["sch", "mod", "var"].contains(&keyword) || line.starts_with("#@ feedback") {
                result.push(line.to_owned());
            }
        }
    }
    result
}

fn channels(bench: &Bench<'_>) -> Vec<String> {
    let inputs = bench.inputs.iter().map(|input| {
        let signal = &input.signal.value;
        format!("{signal} < {} {}", input.schedule, input.channel)
    });
    let outputs = bench.outputs.iter();
    let outputs =
        outputs.map(|output| format!("{} > {} {}", output.signal, output.schedule, output.channel));
    inputs.chain(outputs).collect()
}

/// Returns each schedule with its rate, the source of the rate and its priority.
fn schedules(bench: &Bench<'_>) -> Vec<String> {
    let schedules = bench.schedules.iter();
    let line = |schedule: &BenchSchedule| {
        let BenchSchedule { name, clock, .. } = schedule;
        let ScheduleClock {
            rate,
            pauses,
            factors,
        } = clock;
        let pauses: String = pauses.iter().map(|pause| format!(" -{pause}")).collect();
        let hertz = clock.hertz();
        let frequency = &schedule.frequency;
        let priority = schedule.priority;
        format!("{name} {rate}/{factors:?}={hertz} {frequency:?} {priority:?}{pauses}")
    };
    schedules.map(line).collect()
}

#[test]
fn a_loop_gets_inputs_outputs_and_a_clock() {
    with_bench(&loop_files(), "loop.nfscen", |bench| {
        assert_eq!(
            lines(bench),
            [
                "var ctrl/ki float 20 0 1000",
                "var ctrl/kp float 10 0 100",
                "var plant/gain float 2 0 500",
                "sch loop 4",
                "sch plant 3",
                "mod clock_loop sch_sim loop 1000",
                "mod clock_plant sch_sim plant 1000",
                "mod setpoint sim_in_f loop setpoint",
                "mod err sub_f loop setpoint.out plant/int.out",
                "mod ctrl/i_gain mul_f loop err.out @ctrl/ki",
                "mod ctrl/i int_f loop ctrl/i_gain.out",
                "mod ctrl/p mul_f loop err.out @ctrl/kp",
                "mod ctrl/sum add_f loop ctrl/p.out ctrl/i.out",
                "mod out_ctrl_u sim_out_f loop ctrl.u ctrl/sum.out",
                "#@ feedback neg plant/int.out",
                "mod plant/err sub_f plant ctrl/sum.out plant/int.out",
                "mod plant/rate mul_f plant plant/err.out @plant/gain",
                "mod plant/int int_f plant plant/rate.out",
                "mod out_y sim_out_f plant y plant/int.out",
            ]
        );
        assert_eq!(
            channels(bench),
            [
                "setpoint < loop setpoint",
                "y > plant y",
                "ctrl.u > loop ctrl.u"
            ]
        );
        assert_eq!(
            schedules(bench),
            [
                "loop 1000/[]=1000 Scenario Scenario(4)",
                "plant 1000/[]=1000 Scenario Scenario(3)"
            ]
        );
    });
}

#[test]
fn a_plant_on_the_schedule_of_its_controller_gives_a_delay() {
    // The plant integrates its own output, on any schedule.
    let of_plant = "plant/err.neg < plant/int.out";
    let mut files = loop_files();
    assert_eq!(with_bench(&files, "loop.nfscen", delays), [of_plant]);
    for (path, from, to) in [
        ("loop.nfgraph", "loop=plant", "loop=loop"),
        ("loop.nfgraph", "schedule plant\n", ""),
        (
            "loop.nfscen",
            "schedule plant frequency=1000 priority=3\n",
            "",
        ),
    ] {
        edit(&mut files, path, from, to);
    }
    assert_eq!(
        with_bench(&files, "loop.nfscen", delays),
        ["err.neg < plant/int.out", of_plant]
    );
}

#[test]
fn a_delay_names_the_signal_of_a_cut_block() {
    let top = format!(
        "{TWO}block reader module=sum {{ at 0 0; arg s=fast; input a from=\"zone.value\"; }}
block zone module=lost {{ at 0 0; arg s=fast; input x from=\"reader.out\"; }}
"
    );
    let scenario = "schedule fast frequency=1000
cut clock zone
stimulus \"zone.value\" { constant 1.0; }
record \"reader.out\" \"zone.value\"
";
    with_bench(&files(&top, "", scenario), "s.nfscen", |bench| {
        assert_eq!(delays(bench), ["reader.a < zone.value"]);
        // The block of the bench has another output.
        let feedback = "#@ feedback a zone.out".to_owned();
        assert!(lines(bench).contains(&feedback));
    });
}

#[test]
fn a_cut_project_keeps_its_other_blocks() {
    with_bench(&bench_files(), "lowpass.nfscen", |bench| {
        // `gen` keeps its schedule and its turn.
        assert_eq!(
            lines(bench),
            [
                "var gen_amp float 1 -100 100",
                "var gen_offset float 0 -100 100",
                "var gen_omega float 6.2831855 -1000 1000",
                "var lp_gain float 20 0 500",
                "var tf_scale float 1000000",
                "sch fast 4",
                "sch slow 2",
                "mod clock_fast sch_sim fast 1000",
                "mod tf time_diff_f fast",
                "mod tf_us mul_f fast tf.out @tf_scale",
                "mod dt print_f fast tf_us.out 1000",
                "#@ feedback neg lp.out",
                "mod lp_err sub_f fast gen.out lp.out",
                "mod lp_rate mul_f fast lp_err.out @lp_gain",
                "mod lp int_f fast lp_rate.out",
                "mod slow_src sch_decim fast slow 10 100",
                "mod out_lp_out sim_out_f fast lp.out lp.out",
                "mod out_tf_out sim_out_f fast tf.out tf.out",
                "mod gen_ph int_wrap_f slow @gen_omega -3.1415927 3.1415927",
                "mod gen_sin sin_f slow gen_ph.out",
                "mod gen_amp_m mul_f slow gen_sin.out @gen_amp",
                "mod gen sim_in_f slow gen.out",
                "mod filt print_f slow lp.out 10",
                "mod sine print_f slow gen.out 10",
            ]
        );
        assert_eq!(
            channels(bench),
            [
                "gen.out < slow gen.out",
                "lp.out > fast lp.out",
                "tf.out > fast tf.out"
            ]
        );
        assert_eq!(
            schedules(bench),
            [
                "fast 1000/[]=1000 Scenario Project(4)",
                "slow 1000/[10]=100 Project Project(2)"
            ]
        );
    });
}

/// Module of the board only.
const BOARD: &str = r#"nodeflight-modules version=1
module board_sum {
    doc "Sum."
    arg s kind=scheduler dir=in { doc "S."; }
    arg a kind=link type=float quantity="x" optional=#true { doc "A."; }
    arg b kind=link type=float quantity="x" optional=#true { doc "B."; }
    arg c kind=link type=float quantity="x" optional=#true { doc "C."; }
    output out type=float quantity="x" { doc "Out."; }
}
module board_clock {
    doc "Source of a schedule."
    arg s kind=scheduler dir=out { doc "S."; }
    arg f kind=const type=int quantity="1/time" min=1 { doc "F."; }
    output n type=float quantity="1" { doc "N."; }
}
module board_fixed {
    doc "Source of a schedule with a rate of its own."
    arg s kind=scheduler dir=out rate=1000 { doc "S."; }
}
"#;

/// Two schedules, the second one by the runs of the first one.
const TWO: &str = "schedule fast priority=2
schedule slow priority=1
block clock module=board_clock { at 0 0; arg s=fast f=1000; }
block divide module=sch_decim { at 0 0; arg schedule_in=fast schedule_out=slow decimation_factor=10 out_frequency=100; }
";

/// Graph with a block on each of two schedules.
const PAIR: &str = "schedule one
schedule two
inport in { at 0 0; }
outport out from=\"second.out\" { at 0 0; }
block first module=sum { at 0 0; arg s=one; input a from=\"in\"; input b from=\"second.out\"; }
block second module=sum { at 0 0; arg s=two; input a from=\"first.out\"; }
";

/// Returns a project with a catalog of the board, `catalog`, and one of the
/// simulation, `sim`. `s.nfscen` has the nodes `scenario`.
fn files(top: &str, stages: &str, scenario: &str) -> Files {
    let nested = Nested {
        lists: "graph pair \"pair.nfgraph\"",
        stages,
        top,
        files: &[("pair.nfgraph", PAIR)],
    };
    let mut files = nested.files();
    let mut modules = Files::new();
    add(&mut modules, "sim/catalog/modules", "modules");
    for name in ["sim_in", "sim_out", "sch_sim", "sch_decim"] {
        let path = format!("modules/{name}.nfmod");
        files.insert(format!("catalog/{path}"), modules[&path].clone());
    }
    let catalog: Vec<_> = files
        .iter()
        .filter_map(|(path, bytes)| {
            let path = path.strip_prefix("catalog/")?;
            Some((format!("sim/{path}"), bytes.clone()))
        })
        .collect();
    files.extend(catalog);
    files.insert("catalog/modules/board.nfmod".to_owned(), BOARD.into());
    let scenario = format!(
        "nodeflight-scenario version=1\nproject \"flat.nfproj\"\ncatalog \"sim\"\nduration 1.0\n{scenario}"
    );
    files.insert("s.nfscen".to_owned(), scenario.into_bytes());
    files
}

/// Order of the blocks of each schedule, and the delays and rate transitions of
/// their inputs.
type Order = (
    BTreeMap<String, Vec<String>>,
    BTreeMap<(String, String), Transfer>,
);

/// Returns the order of a compiled project, of the blocks that `is_kept` tells
/// from the name in the top graph.
fn order(computed: Computed, is_kept: impl Fn(&str) -> bool) -> Order {
    let is_kept = |name: &str| is_kept(name.split('/').next().unwrap_or(name));
    let mut places: Vec<_> = computed.places.into_iter().collect();
    places.sort_by_key(|(_, placement)| placement.place);
    let mut blocks: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, placement) in places {
        if is_kept(&name) {
            let schedule = blocks.entry(placement.schedule.to_string()).or_default();
            schedule.push(name.to_string());
        }
    }
    let transfers = computed.transfers.into_iter();
    let transfers = transfers.map(|((block, input), t)| ((block.to_string(), input), t));
    let transfers = transfers.filter(|((block, _), _)| is_kept(block));
    (blocks, transfers.collect())
}

/// Checks that the blocks of the full build have their order and their delays in
/// the bench. `cut` has the names of those that are left out.
fn check_order(files: &Files, cut: &BTreeSet<&str>, blocks: &BTreeSet<&str>) {
    let is_kept = |name: &str| blocks.contains(name) && !cut.contains(name);
    let project = common::projects::load(files, "flat.nfproj").expect("project loads");
    compile(&project).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let full = order(computed(&project), is_kept);
    with_bench(files, "s.nfscen", |bench| {
        compiled(bench);
        let found = order(computed(&bench.project), is_kept);
        assert_eq!(found, full);
        // No added block has a delay, so these are all of them.
        let expected = found.1.into_iter().filter(|(_, t)| *t == Transfer::Delay);
        let expected = expected.map(|((block, input), _)| format!("{block}.{input}"));
        let delays = bench.delays().into_iter().map(|delay| delay.input);
        assert_eq!(delays.collect::<BTreeSet<_>>(), expected.collect());
    });
    check_labels(files, "s.nfscen");
}

/// Checks that labels in place of the wires leave the bench of a scenario as it is.
fn check_labels(files: &Files, name: &str) {
    let summary = |bench: &Bench<'_>| (lines(bench), channels(bench), schedules(bench));
    let expected = with_bench(files, name, summary);
    for tags in [Tags::PerReader, Tags::Shared] {
        let (files, count) = with_labels(files, tags);
        assert!(count > 0);
        assert_eq!(with_bench(&files, name, summary), expected);
    }
}

#[test]
fn labels_leave_a_bench_as_it_is() {
    check_labels(&loop_files(), "loop.nfscen");
    // The scenario cuts a block that a label reads.
    check_labels(&bench_files(), "lowpass.nfscen");
}

#[test]
fn a_label_shows_the_unknown_output_of_a_cut_block() {
    let top = format!(
        "{TWO}label l from=\"gone.no\" {{ at 0 0; tag t {{ at 0 0; }}; }}
block gone module=sum {{ at 0 0; arg s=fast; }}
block reader module=sum {{ at 0 0; arg s=fast; input a from=\"l.t\"; input b from=\"l.t\"; }}
"
    );
    let scenario = "schedule fast frequency=1000\ncut clock gone\nrecord \"reader.out\"
";
    let found = findings(&files(&top, "", scenario), "s.nfscen");
    assert_eq!(
        found,
        ["top.nfgraph:6:9: error: [reference error]: Unknown source gone.no"]
    );
}

#[test]
fn random_cuts_keep_order_and_delays() {
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let mut delays = 0;
    for round in 0..400 {
        let count = 2 + random.next(12);
        let names: Vec<String> = (0..count)
            .map(|index| {
                let letter = ["b", "k", "x", "h", "p", "B", "X", "H"][random.next(8)];
                format!("{letter}{}_{index}", random.next(10))
            })
            .collect();
        let is_reader = |name: &str| name.starts_with(['x', 'X']);
        let outputs: Vec<&str> = names.iter().map(String::as_str).collect();
        let outputs: Vec<&str> = outputs
            .into_iter()
            .filter(|name| !is_reader(name))
            .collect();
        if outputs.is_empty() {
            continue;
        }
        let mut cut = BTreeSet::from(["clock"]);
        let mut top = TWO.to_owned();
        let mut read: BTreeSet<&str> = BTreeSet::new();
        for name in &names {
            let kind = name.chars().next().expect("name has a letter");
            let schedule = if kind.is_ascii_uppercase() {
                "slow"
            } else {
                "fast"
            };
            let is_cut = kind.eq_ignore_ascii_case(&'h') || random.next(4) == 0;
            let (module, inputs): (_, &[&str]) = match kind.to_ascii_lowercase() {
                'x' => ("module=show", &["in"]),
                'p' => ("graph=pair", &["in"]),
                'h' => ("module=board_sum", &["a", "b", "c"]),
                _ => ("module=sum", &["a", "b", "c"]),
            };
            let arguments = if kind == 'p' {
                "one=fast two=slow".to_owned()
            } else {
                format!("s={schedule}")
            };
            let _ = write!(top, "block {name} {module} {{ at 0 0; arg {arguments}; ");
            for input in inputs {
                if inputs.len() > 1 && random.next(4) == 0 {
                    continue;
                }
                let from = outputs[random.next(outputs.len())];
                let _ = write!(top, "input {input} from=\"{from}.out\"; ");
                if !is_cut {
                    read.insert(from);
                }
            }
            top += "}\n";
            if is_cut {
                cut.insert(name);
            }
        }
        let mut scenario = "schedule fast frequency=1000\ncut".to_owned();
        for name in &cut {
            let _ = write!(scenario, " {name}");
        }
        scenario.push('\n');
        for name in read.intersection(&cut) {
            let _ = writeln!(scenario, "stimulus \"{name}.out\" {{ constant 1.0; }}");
        }
        let mut records = Vec::new();
        for name in outputs.iter().filter(|name| !cut.contains(**name)) {
            if random.next(2) == 0 {
                records.push(format!("record \"{name}.out\"\n"));
            }
            if name.starts_with('p') && random.next(2) == 0 {
                records.push(format!("record \"{name}/first.out\"\n"));
            }
        }
        if records.is_empty() {
            let Some(name) = read.intersection(&cut).next() else {
                continue;
            };
            records.push(format!("record \"{name}.out\"\n"));
        }
        scenario += &records.concat();
        let files = files(&top, "", &scenario);
        let blocks: BTreeSet<&str> = names.iter().map(String::as_str).chain(["divide"]).collect();
        println!("round {round}:\n{top}\n{scenario}");
        check_order(&files, &cut, &blocks);
        let project = common::projects::load(&files, "flat.nfproj").expect("project loads");
        let transfers = computed(&project).transfers;
        delays += usize::from(transfers.values().any(|t| *t == Transfer::Delay));
    }
    assert!(delays > 100, "{delays} graphs with a feedback");
}

#[test]
fn a_block_that_the_scenario_replaces_keeps_its_stage() {
    let stages = "stage base
stage middle { include gone divide; }
stage last { include reader lost; }
stage none { include alone; }";
    let top = format!(
        "{TWO}block first module=sum {{ at 0 0; arg s=fast; }}
block gone module=board_sum {{ at 0 0; arg s=fast; input a from=\"first.out\"; }}
block lost module=board_sum {{ at 0 0; arg s=fast; }}
block reader module=sum {{ at 0 0; arg s=fast; input a from=\"gone.out\"; }}
block alone module=board_sum {{ at 0 0; arg s=slow; }}
"
    );
    let scenario = "schedule fast frequency=1000
cut clock gone lost alone
stimulus \"gone.out\" { constant 1.0; }
record \"reader.out\"
";
    let files = files(&top, stages, scenario);
    let blocks = BTreeSet::from(["first", "gone", "reader", "lost", "divide"]);
    check_order(&files, &BTreeSet::from(["gone", "lost"]), &blocks);
    with_bench(&files, "s.nfscen", |bench| {
        let files = compiled(bench).files.into_iter();
        let stages: Vec<_> = files
            .filter(|file| file.name.ends_with(".nfnet"))
            .map(|file| {
                let text = String::from_utf8(file.bytes).expect("output is ASCII");
                let blocks = text.lines().filter_map(|line| line.strip_prefix("mod "));
                let blocks = blocks.filter_map(|line| line.split(' ').next());
                (file.name, blocks.collect::<Vec<_>>().join(" "))
            })
            .filter(|(_, blocks)| !blocks.is_empty())
            .collect();
        let expected = [
            ("base.nfnet", "clock_fast first"),
            ("last.nfnet", "reader out_reader_out"),
            ("middle.nfnet", "gone divide"),
        ];
        let mut stages: Vec<_> = stages
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_str()))
            .collect();
        stages.sort_unstable();
        assert_eq!(stages, expected);
    });
}

#[test]
fn signals_of_instances_are_recorded() {
    let mut files = loop_files();
    let before = files.clone();
    edit(
        &mut files,
        "loop.nfscen",
        "record \"ctrl.u\"",
        "record \"ctrl.u\" \"ctrl/i.out\" \"ctrl/sum.out\" \"plant/int.out\" \"plant/rate.out\"",
    );
    let plain = with_bench(&before, "loop.nfscen", lines);
    with_bench(&files, "loop.nfscen", |bench| {
        let lines = lines(bench);
        let (records, others): (Vec<_>, Vec<_>) = lines
            .into_iter()
            .partition(|line| line.contains(" sim_out_f "));
        let plain = plain
            .into_iter()
            .filter(|line| !line.contains(" sim_out_f "));
        assert_eq!(others, plain.collect::<Vec<_>>());
        assert_eq!(
            records,
            [
                "mod out_ctrl_u sim_out_f loop ctrl.u ctrl/sum.out",
                "mod out_ctrl_i_out sim_out_f loop ctrl/i.out ctrl/i.out",
                "mod out_ctrl_sum_out sim_out_f loop ctrl/sum.out ctrl/sum.out",
                "mod out_y sim_out_f plant y plant/int.out",
                "mod out_plant_int_out sim_out_f plant plant/int.out plant/int.out",
                "mod out_plant_rate_out sim_out_f plant plant/rate.out plant/rate.out",
            ]
        );
    });
}

#[test]
fn a_graph_of_a_library_runs() {
    let mut files = loop_files();
    let scenario = "nodeflight-scenario version=1
project \"../loop-sim.nfproj\"
catalog \"../catalog\"
test \"wave/lowpass1\"
duration 1.0
schedule loop frequency=100 priority=3
param gain 5.0
stimulus in { constant 1.0; }
record out rate.out in
";
    files.insert("lib.nfscen".to_owned(), scenario.into());
    with_bench(&files, "lib.nfscen", |bench| {
        assert_eq!(
            lines(bench),
            [
                "var gain float 5 0 500",
                "sch loop 3",
                "mod clock_loop sch_sim loop 100",
                "mod in sim_in_f loop in",
                "#@ feedback neg int.out",
                "mod err sub_f loop in.out int.out",
                "mod rate mul_f loop err.out @gain",
                "mod int int_f loop rate.out",
                "mod out_out sim_out_f loop out int.out",
                "mod out_rate_out sim_out_f loop rate.out rate.out",
                "mod out_in sim_out_f loop in in.out"
            ]
        );
        assert_eq!(
            channels(bench),
            [
                "in < loop in",
                "out > loop out",
                "rate.out > loop rate.out",
                "in > loop in"
            ]
        );
    });
}

#[test]
fn added_names_differ_from_those_of_the_graph() {
    let long = "l".repeat(64);
    let top = format!(
        "{TWO}block clock_fast module=sum {{ at 0 0; arg s=fast; input a from=\"far.out\"; }}
block far module=board_sum {{ at 0 0; arg s=slow; }}
block out_clock_fast_out module=show {{ at 0 0; arg s=fast; input in from=\"clock_fast.out\"; }}
block {long} module=board_sum {{ at 0 0; arg s=fast; }}
block own module=sim_out_f {{ at 0 0; arg schedule=slow name=clock_fast.out; input value from=\"{long}.out\"; }}
"
    );
    let scenario = format!(
        "schedule fast frequency=1000
cut clock far {long}
stimulus far.out {{ constant 1.0; }}
stimulus {long}.out {{ constant 1.0; }}
record clock_fast.out
"
    );
    let files = files(&top, "", &scenario);
    with_bench(&files, "s.nfscen", |bench| {
        // The first name is free, the second one is not, and 64 bytes are the limit.
        let expected = [
            "sch fast 2",
            "sch slow 1",
            "mod clock_fast_2 sch_sim fast 1000",
            "mod clock_fast sum fast far.out - -",
            "mod LONG sim_in_f fast LONG",
            "mod out_clock_fast_out show fast clock_fast.out -",
            "mod divide sch_decim fast slow 10 100",
            "mod out_clock_fast_out_2 sim_out_f fast clock_fast.out_2 clock_fast.out",
            "mod far sim_in_f slow far.out",
            "mod own sim_out_f slow clock_fast.out LONG.out",
        ];
        assert_eq!(
            lines(bench),
            expected.map(|line| line.replace("LONG", &long))
        );
        assert_eq!(
            channels(bench),
            [
                "far.out < slow far.out".to_owned(),
                format!("{long}.out < fast {long}"),
                "clock_fast.out > fast clock_fast.out_2".to_owned()
            ]
        );
    });
}

/// Two blocks behind a clock of the simulation.
const DRIVEN: &str = "schedule fast priority=2
schedule slow priority=1
block clock module=sch_sim { at 0 0; arg schedule=fast frequency=1000; }
block divide module=sch_decim { at 0 0; arg schedule_in=fast schedule_out=slow decimation_factor=10 out_frequency=100; }
block a module=sum { at 0 0; arg s=fast; }
block b module=sum { at 0 0; arg s=slow; }
";

#[test]
fn an_override_takes_the_place_of_the_source() {
    let rates = |scenario: &str| {
        let stages = "stage base\nstage late { include clock divide a b; }";
        let files = files(DRIVEN, stages, &format!("{scenario}\nrecord b.out"));
        with_bench(&files, "s.nfscen", |bench| {
            let lines = lines(bench);
            let sources = lines.into_iter().filter(|line| line.contains(" sch_"));
            (sources.collect::<Vec<_>>(), schedules(bench))
        })
    };
    let own = "mod clock sch_sim fast 1000";
    let divide = "mod divide sch_decim fast slow 10 100";
    let expect = |scenario: &str, blocks: &[&str], schedules: &[&str]| {
        let (found, rates) = rates(scenario);
        assert_eq!(found, blocks, "{scenario}");
        assert_eq!(rates, schedules, "{scenario}");
    };
    expect(
        "",
        &[own, divide],
        &[
            "fast 1000/[]=1000 Project Project(2)",
            "slow 1000/[10]=100 Project Project(1)",
        ],
    );
    expect(
        "schedule fast frequency=500 priority=0 override=#true",
        &["mod clock_fast sch_sim fast 500", divide],
        &[
            "fast 500/[]=500 Override { project: Some(1000.0) } Override { scenario: 0, project: 2 }",
            "slow 500/[10]=50 Project Project(1)",
        ],
    );
    expect(
        "schedule slow frequency=50 override=#true",
        &[own, "mod clock_slow sch_sim slow 50"],
        &[
            "fast 1000/[]=1000 Project Project(2)",
            "slow 50/[]=50 Override { project: Some(100.0) } Project(1)",
        ],
    );
}

#[test]
fn pauses_follow_the_source_of_their_schedule() {
    let found = |top: &str, stages: &str, scenario: &str| {
        let files = files(top, stages, &format!("{scenario}\nrecord a.out b.out"));
        with_bench(&files, "s.nfscen", |bench| {
            let lines = lines(bench).into_iter();
            let sources = lines.filter(|line| line.contains(" sch_")).collect();
            let files = compiled(bench).files.into_iter();
            let stage = files.filter(|file| {
                let text = String::from_utf8_lossy(&file.bytes);
                file.name.ends_with(".nfnet") && text.contains(" sch_sim_pause ")
            });
            let stages = stage.map(|file| file.name).collect();
            (sources, schedules(bench), stages)
        })
    };
    let own = "mod clock sch_sim fast 1000";
    let divide = "mod divide sch_decim fast slow 10 100";
    let two = "{ pause after=0.5 until=0.8; pause after=0 until=0.000001; }";
    // Blocks of a schedule are in the order of their names.
    let pauses = [
        "mod pause_fast sch_sim_pause fast 0 1",
        "mod pause_fast_2 sch_sim_pause fast 500000 800000",
    ];
    let stages = "stage base\nstage late { include clock divide a b; }";
    for (stages, file) in [("", "flat.nfnet"), (stages, "late.nfnet")] {
        // The source of the project.
        let (sources, schedules, files): (Vec<_>, Vec<_>, Vec<_>) =
            found(DRIVEN, stages, &format!("schedule fast {two}"));
        for line in [own, divide].iter().chain(&pauses) {
            assert!(
                sources.iter().any(|found| found == line),
                "{line}: {sources:?}"
            );
        }
        assert_eq!((sources.len(), sources[0].as_str()), (4, own));
        assert_eq!(
            schedules,
            [
                "fast 1000/[]=1000 Project Project(2) -0 to 0.000001 -0.5 to 0.8",
                // The runs of the source are those of a schedule behind it.
                "slow 1000/[10]=100 Project Project(1) -0 to 0.000001 -0.5 to 0.8",
            ]
        );
        assert_eq!(files, [file]);
        // The scenario drives the schedule.
        let (sources, _, files) = found(
            DRIVEN,
            stages,
            &format!("schedule fast frequency=500 override=#true {two}"),
        );
        assert_eq!(sources[0], "mod clock_fast sch_sim fast 500");
        assert!(
            pauses
                .iter()
                .all(|line| sources.iter().any(|found| found == line))
        );
        assert_eq!(files, [file]);
        // A schedule that the scenario takes from its `sch_decim`.
        let (sources, schedules, files) = found(
            DRIVEN,
            stages,
            "schedule slow frequency=50 override=#true { pause after=0.1 until=0.2; }",
        );
        assert_eq!(
            sources,
            [
                own,
                "mod clock_slow sch_sim slow 50",
                "mod pause_slow sch_sim_pause slow 100000 200000",
            ]
        );
        assert_eq!(schedules[0], "fast 1000/[]=1000 Project Project(2)");
        assert_eq!(
            schedules[1],
            "slow 50/[]=50 Override { project: Some(100.0) } Project(1) -0.1 to 0.2"
        );
        assert_eq!(files, [file]);
    }
}

#[test]
fn pauses_of_the_graph_count_too() {
    let top = DRIVEN.to_owned()
        + "block stop module=sch_sim_pause { at 0 0; arg schedule=fast after=200000 until=300000; }\n";
    let rates = |scenario: &str| {
        let files = files(&top, "", &format!("{scenario}\nrecord a.out"));
        with_bench(&files, "s.nfscen", |bench| schedules(bench)[0].clone())
    };
    let own = "fast 1000/[]=1000 Project Project(2)";
    assert_eq!(rates(""), format!("{own} -0.2 to 0.3"));
    assert_eq!(rates("cut stop"), own);
    assert_eq!(
        rates("schedule fast { pause after=0.3 until=0.4; pause after=0.1 until=0.2; }"),
        format!("{own} -0.1 to 0.2 -0.2 to 0.3 -0.3 to 0.4")
    );
    let scenario = "schedule fast { pause after=0.25 until=0.4; }\nrecord a.out";
    assert_eq!(
        findings(&files(&top, "", scenario), "s.nfscen"),
        [
            "s.nfscen:5:17: error: [scenario error]: Invalid pause 0.25 to 0.4 of fast, overlaps 0.2 to 0.3 of stop"
        ]
    );
}

#[test]
fn a_pause_needs_a_source_and_a_module_that_can_pause() {
    let scenario =
        "schedule slow { pause after=0.1 until=0.2; pause after=0.3 until=0.4; }\nrecord a.out";
    assert_eq!(
        findings(&files(DRIVEN, "", scenario), "s.nfscen"),
        [
            "s.nfscen:5:17: error: [scenario error]: Invalid pause of schedule slow, expected source sch_sim, found sch_decim"
        ]
    );
    let top = DRIVEN.replace(
        "module=sch_sim { at 0 0; arg schedule=fast frequency=1000; }",
        "module=clock { at 0 0; arg s=fast f=1000; }",
    );
    let scenario = "schedule fast { pause after=0.1 until=0.2; }\nrecord a.out";
    assert_eq!(
        findings(&files(&top, "", scenario), "s.nfscen"),
        [
            "top.nfgraph:4:7: error: [scenario error]: Invalid source clock of schedule fast, expected sch_sim or sch_decim"
        ]
    );
    // A catalog of an older firmware.
    let mut files = files(DRIVEN, "", scenario);
    edit(
        &mut files,
        "sim/modules/sch_sim.nfmod",
        "module sch_sim_pause",
        "module other",
    );
    assert_eq!(
        findings(&files, "s.nfscen"),
        ["s.nfscen:3:9: error: [scenario error]: Missing module sch_sim_pause in sim"]
    );
    edit(
        &mut files,
        "s.nfscen",
        "schedule fast { pause after=0.1 until=0.2; }",
        "",
    );
    assert_eq!(findings(&files, "s.nfscen"), [""; 0]);
}

/// The simulation replaces a source whose module fixes the rate.
#[test]
fn a_rate_of_a_module_is_the_rate_of_the_project() {
    let fixed = DRIVEN.replace("module=sch_sim", "module=board_fixed");
    let fixed = fixed.replace("schedule=fast frequency=1000", "s=fast");
    let half = "schedule fast frequency=500 override=#true\nrecord b.out";
    let found = |top: &str| {
        let mut files = files(top, "", half);
        // The module of a source that is replaced is in both catalogs.
        files.insert("sim/modules/board.nfmod".to_owned(), BOARD.into());
        with_bench(&files, "s.nfscen", |bench| {
            compiled(bench);
            (schedules(bench).swap_remove(0), texts(&bench.warnings))
        })
    };
    let replaced = "fast 500/[]=500 Override { project: Some(1000.0) } Project(2)";
    let warning = "s.nfscen:5:15: warning: [rate warning]: divide drives slow at 50 Hz, out_frequency is 100 Hz";
    assert_eq!(
        found(&fixed),
        (replaced.to_owned(), vec![warning.to_owned()])
    );
    // The project has the wrong rate itself.
    let wrong = fixed.replace("out_frequency=100", "out_frequency=200");
    assert_eq!(found(&wrong), (replaced.to_owned(), Vec::new()));
}

/// The firmware calculates the period of the schedule, so no argument can be wrong.
#[test]
fn a_divider_without_a_rate_of_its_own_follows_the_scenario() {
    let top = DRIVEN.replace(" out_frequency=100", "");
    let scenario = "schedule fast frequency=500 override=#true\nrecord b.out";
    let mut files = files(&top, "", scenario);
    let mut changed = 0;
    for (path, bytes) in &mut files {
        if path.ends_with("/sch_decim.nfmod") {
            let text = String::from_utf8(bytes.clone()).expect("file is UTF-8");
            let end = text.find("    arg out_frequency");
            let end = end.expect("module has the argument");
            *bytes = format!("{}}}\n", &text[..end]).into_bytes();
            changed += 1;
        }
    }
    assert!(changed > 0);
    with_bench(&files, "s.nfscen", |bench| {
        let files = compiled(bench).files;
        let line = b" sch_decim fast slow 10\n";
        let has_line = |bytes: &[u8]| bytes.windows(line.len()).any(|own| own == line);
        assert!(files.iter().any(|file| has_line(&file.bytes)));
        assert_eq!(texts(&bench.warnings), [""; 0]);
        let slow = bench.schedule("slow").expect("bench has the schedule");
        assert!((slow.clock.hertz() - 50.0).abs() < 1e-9);
    });
}

#[test]
fn a_rate_of_the_scenario_that_makes_out_frequency_wrong_is_a_warning() {
    let check = |top: &str, scenario: &str, expected: &[&str]| {
        let files = files(top, "", &format!("{scenario}\nrecord b.out"));
        let found = with_bench(&files, "s.nfscen", |bench| {
            compiled(bench);
            texts(&bench.warnings)
        });
        assert_eq!(found, expected, "{scenario}");
    };
    let half = "schedule fast frequency=500 override=#true";
    check(
        DRIVEN,
        half,
        &[
            "s.nfscen:5:15: warning: [rate warning]: divide drives slow at 50 Hz, out_frequency is 100 Hz",
        ],
    );
    for scenario in [
        "",
        "schedule fast frequency=1000 override=#true",
        "schedule fast priority=1 override=#true",
        // The scenario replaces `divide`.
        "schedule slow frequency=70 override=#true",
        "schedule fast frequency=500 override=#true\nschedule slow frequency=50 override=#true",
        "cut divide\nschedule fast frequency=500 override=#true\nschedule slow frequency=50",
        "cut clock\nschedule fast frequency=1000",
    ] {
        check(DRIVEN, scenario, &[]);
    }
    // The project has the wrong rate itself.
    let wrong = DRIVEN.replace("out_frequency=100", "out_frequency=200");
    check(&wrong, half, &[]);
    check(&wrong, "cut clock\nschedule fast frequency=500", &[]);
    // 1000 / 3, as near as an integer can be.
    let third = DRIVEN.replace("factor=10 out_frequency=100", "factor=3 out_frequency=333");
    check(&third, "schedule fast frequency=1001 override=#true", &[]);
    check(
        &third,
        "schedule fast frequency=2000 override=#true",
        &[
            "s.nfscen:5:15: warning: [rate warning]: divide drives slow at 666.6666666666666 Hz, out_frequency is 333 Hz",
        ],
    );
    // A source that is left out has its rate in the project; one that does not
    // tell it, or a missing one, is no reason to be silent.
    let expected = [
        "s.nfscen:6:15: warning: [rate warning]: divide drives slow at 50 Hz, out_frequency is 100 Hz",
    ];
    check(DRIVEN, "cut clock\nschedule fast frequency=500", &expected);
    let missing = DRIVEN.replace("module=sch_sim", "module=trigger");
    let missing = missing.replace("schedule=fast frequency=1000", "p=ser s=fast");
    check(
        &missing,
        "cut clock\nschedule fast frequency=500",
        &expected,
    );

    // Each `sch_decim` behind the rate has a warning.
    let chain = format!(
        "schedule last priority=0\n{DRIVEN}block again module=sch_decim {{ at 0 0; arg schedule_in=slow schedule_out=last decimation_factor=2 out_frequency=50; }}\nblock c module=sum {{ at 0 0; arg s=last; }}\n"
    );
    check(
        &chain,
        half,
        &[
            "s.nfscen:5:15: warning: [rate warning]: again drives last at 25 Hz, out_frequency is 50 Hz",
            "s.nfscen:5:15: warning: [rate warning]: divide drives slow at 50 Hz, out_frequency is 100 Hz",
        ],
    );
    check(
        &chain,
        "schedule slow frequency=10 override=#true",
        &[
            "s.nfscen:5:15: warning: [rate warning]: again drives last at 5 Hz, out_frequency is 50 Hz",
        ],
    );
}

#[test]
fn errors_are_at_the_items_of_the_user() {
    let check = |top: &str, scenario: &str, expected: &[&str]| {
        let found = findings(&files(top, "", scenario), "s.nfscen");
        assert_eq!(found, expected, "{scenario}");
    };
    let start = "schedule fast frequency=1000\nrecord a.out\n";
    // The project has the module, the catalog of the simulation does not.
    let top = format!(
        "{TWO}block a module=sum {{ at 0 0; arg s=fast; }}\nblock b module=board_sum {{ at 0 0; arg s=fast; }}\n"
    );
    check(
        &top,
        &format!("{start}cut clock"),
        &["top.nfgraph:7:9: error: [reference error]: Unknown module board_sum of block b"],
    );
    // A source that does not follow the simulated time, and an override of it.
    let top = DRIVEN.replace(
        "module=sch_sim { at 0 0; arg schedule=fast frequency=1000; }",
        "module=clock { at 0 0; arg s=fast f=1000; }",
    );
    check(
        &top,
        "record a.out",
        &[
            "top.nfgraph:4:7: error: [scenario error]: Invalid source clock of schedule fast, expected sch_sim or sch_decim",
        ],
    );
    check(
        &top,
        "schedule fast frequency=10 override=#true\nrecord a.out",
        &[],
    );
    // The compiler checks wires and arguments of the bench.
    let top = DRIVEN.replace(
        "block b module=sum { at 0 0; arg s=slow; }",
        "block b module=show { at 0 0; arg s=slow; }",
    );
    check(
        &top,
        "record a.out",
        &["top.nfgraph:7:1: error: [argument error]: Missing input in of b"],
    );
    let top = DRIVEN.replace("frequency=1000;", "frequency=0;");
    check(
        &top,
        "record a.out",
        &[
            "top.nfgraph:4:56: error: [range error]: Invalid value 0 of frequency, range 1 to 1000000",
        ],
    );
}

#[test]
fn a_source_that_does_more_is_not_replaced() {
    let top = DRIVEN.to_owned() + "block pins module=trigger { at 0 0; arg p=ser s=fast; }\n";
    let top = top.replace(
        "block clock module=sch_sim { at 0 0; arg schedule=fast frequency=1000; }\n",
        "",
    );
    let files = files(
        &top,
        "",
        "schedule fast frequency=10 override=#true\nrecord a.out",
    );
    assert_eq!(
        findings(&files, "s.nfscen"),
        [
            "s.nfscen:5:15: error: [scenario error]: Invalid override of schedule fast, expected pins in cut"
        ]
    );
}

#[test]
fn a_catalog_needs_the_modules_of_the_simulation() {
    let mut files = files(DRIVEN, "", "record a.out");
    files.remove("sim/modules/sim_in.nfmod");
    files.remove("sim/modules/sim_out.nfmod");
    assert_eq!(
        findings(&files, "s.nfscen"),
        [
            "s.nfscen:3:9: error: [scenario error]: Missing module sim_in_f in sim",
            "s.nfscen:3:9: error: [scenario error]: Missing module sim_out_f in sim"
        ]
    );
}

/// The blocks in the places of the inports take any quantity.
#[test]
fn inports_keep_their_quantities() {
    let run = |quantity: &str, cut: &str| {
        let mut files = loop_files();
        let graph = "loop.nfgraph";
        let more = format!(
            "inport trim quantity=\"{quantity}\" {{ at 0 200; }}\n\
             block trimmed module=sub_f {{ at 100 200; arg schedule=loop; \
             input pos from=\"setpoint\"; input neg from=\"trim\"; }}\n\ninport setpoint"
        );
        edit(&mut files, graph, "inport setpoint", &more);
        let node = format!("{cut}stimulus \"trim\" {{ constant 1.0; }}\nstimulus \"setpoint\"");
        edit(&mut files, "loop.nfscen", "stimulus \"setpoint\"", &node);
        findings(&files, "loop.nfscen")
    };
    assert_eq!(run("1", ""), run("1", "cut trimmed\n"));
    let found = run("time", "");
    let expected = "loop.nfgraph:8:98: error: [quantity error]: \
                    Expected 1 for neg, given by trimmed.pos, found time of trim";
    assert_eq!(found, [expected]);
    // The block that brings them together does not run.
    assert_eq!(run("time", "cut trimmed\n"), run("1", ""));
}

#[test]
fn a_graph_of_a_library_finds_its_own_graphs() {
    let mut files = loop_files();
    edit(
        &mut files,
        "../lib/nf-wave/wave.nflib",
        "graph lowpass1",
        "graph twice \"twice.nfgraph\"\ngraph lowpass1",
    );
    let twice = "nodeflight-graph version=1
schedule loop
inport in quantity=\"1\" { at 0 0; }
outport out from=\"b.out\" { at 0 0; }
block a graph=lowpass1 { at 0 0; arg loop=loop; input in from=\"in\"; }
block b graph=lowpass1 { at 0 0; arg loop=loop; input in from=\"a.out\"; }
";
    files.insert("../lib/nf-wave/twice.nfgraph".to_owned(), twice.into());
    let scenario = "nodeflight-scenario version=1
project \"../loop-sim.nfproj\"
catalog \"../catalog\"
test \"wave/twice\"
cut a
duration 1.0
schedule loop frequency=100 priority=3
stimulus in { constant 1.0; }
stimulus a.out { constant 1.0; }
record out \"b/rate.out\"
";
    // `in` has no reader without `a`, and is an input all the same.
    files.insert("lib.nfscen".to_owned(), scenario.into());
    with_bench(&files, "lib.nfscen", |bench| {
        assert_eq!(
            lines(bench),
            [
                "var b/gain float 10 0 500",
                "sch loop 3",
                "mod clock_loop sch_sim loop 100",
                "mod in sim_in_f loop in",
                "mod a sim_in_f loop a.out",
                "#@ feedback neg b/int.out",
                "mod b/err sub_f loop a.out b/int.out",
                "mod b/rate mul_f loop b/err.out @b/gain",
                "mod b/int int_f loop b/rate.out",
                "mod out_out sim_out_f loop out b/int.out",
                "mod out_b_rate_out sim_out_f loop b/rate.out b/rate.out"
            ]
        );
    });
}

#[test]
fn a_sim_in_of_an_instance_is_an_input() {
    let top = DRIVEN.to_owned()
        + "block p graph=pair { at 0 0; arg one=fast two=slow; input in from=\"a.out\"; }\n";
    let mut files = files(
        &top,
        "",
        "stimulus given { constant 1.0; }\nrecord given p.out \"p/first.out\"\n",
    );
    edit(
        &mut files,
        "pair.nfgraph",
        "block first",
        "block given module=sim_in_f { at 0 0; arg schedule=two name=given; }\nblock first",
    );
    with_bench(&files, "s.nfscen", |bench| {
        assert_eq!(
            channels(bench),
            [
                "given < slow given",
                "given > slow given",
                "p.out > slow p.out",
                "p/first.out > fast p/first.out"
            ]
        );
    });
}

#[test]
fn a_bool_input_module_is_an_input() {
    let block = "block arm module=sim_in_b { at 0 0; arg schedule=fast name=arm; }\n";
    let top = DRIVEN.to_owned() + block;
    let bench = |scenario: &str| files(&top, "", scenario);
    assert_eq!(
        findings(&bench("record a.out"), "s.nfscen"),
        ["s.nfscen:1:1: error: [scenario error]: Missing stimulus arm"]
    );
    assert_eq!(
        findings(
            &bench("stimulus arm { constant 1.0; }\nrecord a.out arm"),
            "s.nfscen"
        ),
        ["s.nfscen:5:10: error: [type error]: Expected bool for arm, found float of constant"]
    );
    let stimulated = bench("stimulus arm { constant #true; }\nrecord a.out arm");
    with_bench(&stimulated, "s.nfscen", |bench| {
        assert_eq!(
            channels(bench),
            ["arm < fast arm", "a.out > fast a.out", "arm > fast arm"]
        );
        let lines = lines(bench);
        assert!(lines.contains(&"mod out_arm sim_out_b fast arm arm.out".to_owned()));
        let inputs = lines.iter().filter(|line| line.contains(" sim_in_b "));
        assert_eq!(inputs.count(), 1, "{lines:?}");
    });
    // The names of both types are unique together.
    let float = block.replace("block arm module=sim_in_b", "block other module=sim_in_f");
    let twice = files(
        &(top.clone() + &float),
        "",
        "stimulus arm { constant #true; }\nrecord a.out",
    );
    let found = findings(&twice, "s.nfscen");
    let duplicates = found
        .iter()
        .filter(|line| line.contains("[name error]: Duplicate signal arm"));
    assert_eq!(duplicates.count(), 1, "{found:?}");
}

/// Graph with a gate that reads three bool inports and a bool of a block.
const GATED: &str = "nodeflight-graph version=1
schedule fast
inport arm { at 0 0; }
inport arm_criteria { at 0 0; }
inport run_criteria { at 0 0; }
outport passed from=\"arm\" { at 0 0; }
outport armed from=\"show.out\" { at 0 0; }
block level module=threshold_f { at 0 0; arg schedule=fast level=0.5 hysteresis=0; input in from=\"source.out\"; }
block source module=sim_in_f { at 0 0; arg schedule=fast name=source; }
block gate module=arming_gate { at 0 0; arg schedule=fast; input pre_arm from=\"level.out\"; input arm from=\"arm\"; input arm_criteria from=\"arm_criteria\"; input run_criteria from=\"run_criteria\"; }
block show module=arming_to_bool { at 0 0; arg schedule=fast; input in from=\"gate.out\"; }
";

/// Returns the files of a scenario of [`GATED`].
fn gated(scenario: &str) -> Files {
    let mut files = loop_files();
    files.insert("gated.nfgraph".to_owned(), GATED.into());
    let scenario = format!(
        "nodeflight-scenario version=1
project \"../loop-sim.nfproj\"
catalog \"../catalog\"
graph gated \"gated.nfgraph\"
test gated
duration 1.0
schedule fast frequency=100 priority=3
{scenario}"
    );
    files.insert("gated.nfscen".to_owned(), scenario.into());
    files
}

#[test]
fn bools_get_modules_of_their_type() {
    let files = gated(
        "cut level source
stimulus arm { switch 0.2 from=#false; }
stimulus arm_criteria { constant #true; }
stimulus run_criteria { constant #true; }
stimulus level.out { constant #true; }
record passed level.out
check armed { changes 0.2 from=#false within=0; }
",
    );
    with_bench(&files, "gated.nfscen", |bench| {
        assert_eq!(
            lines(bench),
            [
                "sch fast 3",
                "mod clock_fast sch_sim fast 100",
                "mod arm sim_in_b fast arm",
                "mod arm_criteria sim_in_b fast arm_criteria",
                "mod run_criteria sim_in_b fast run_criteria",
                "mod level sim_in_b fast level.out",
                "mod gate arming_gate fast level.out arm.out arm_criteria.out run_criteria.out",
                "mod show arming_to_bool fast gate.out",
                "mod out_armed sim_out_b fast armed show.out",
                "mod out_passed sim_out_b fast passed arm.out",
                "mod out_level_out sim_out_b fast level.out level.out",
            ]
        );
    });
}

#[test]
fn a_scenario_with_bools_needs_their_modules() {
    let stimuli = "stimulus arm { constant #true; }
stimulus arm_criteria { constant #true; }
stimulus run_criteria { constant #true; }
stimulus source { constant 1.0; }
record armed
";
    let mut files = gated(stimuli);
    for module in ["sim_in", "sim_out"] {
        let path = format!("../catalog/modules/{module}.nfmod");
        let bool_module = format!("module {module}_b");
        edit(
            &mut files,
            &path,
            &bool_module,
            &format!("module other_{module}"),
        );
    }
    assert_eq!(
        findings(&files, "gated.nfscen"),
        [
            "gated.nfscen:3:9: error: [scenario error]: Missing module sim_in_b in ../catalog",
            "gated.nfscen:3:9: error: [scenario error]: Missing module sim_out_b in ../catalog",
        ]
    );
    // Floats alone need none of them.
    let of_loop = findings(&files, "loop.nfscen");
    assert!(
        of_loop.iter().all(|line| !line.contains(" error: ")),
        "{of_loop:?}"
    );
}

#[test]
fn a_channel_differs_from_that_of_a_bool_of_the_graph() {
    let mut files = Files::new();
    add(&mut files, "sim", "..");
    let graph = files.get_mut("../top.nfgraph").expect("fixture exists");
    graph.extend(
        b"block over module=threshold_f { at 0 600; arg schedule=fast level=0.5 hysteresis=0; input in from=\"u.out\"; }
block out_over module=sim_out_b { at 200 600; arg schedule=fast name=scaled.out; input value from=\"over.out\"; }
",
    );
    let scenario = "nodeflight-scenario version=1
project \"../sim.nfproj\"
catalog \"../catalog\"
duration 1.0
stimulus u { constant 1.0; }
stimulus v { constant 1.0; }
stimulus w { constant 1.0; }
record \"scaled.out\"
";
    files.insert("s.nfscen".to_owned(), scenario.into());
    with_bench(&files, "s.nfscen", |bench| {
        let found = channels(bench);
        let output = found.last().map(String::as_str);
        assert_eq!(output, Some("scaled.out > fast scaled.out_2"));
        // The compiler takes both.
        let lines = lines(bench);
        let recorders = lines
            .iter()
            .filter(|line| line.contains(" fast scaled.out"));
        assert_eq!(recorders.count(), 2, "{lines:?}");
    });
}

#[test]
fn errors_of_added_blocks_are_at_the_items_that_they_stand_for() {
    // The modules need an argument that the bench does not know.
    let mut files = loop_files();
    for module in ["sim_in", "sim_out", "sch_sim"] {
        edit(
            &mut files,
            &format!("../catalog/modules/{module}.nfmod"),
            "    arg schedule ",
            "    arg more kind=const type=int quantity=\"1\" { doc \"More.\"; }\n    arg schedule ",
        );
    }
    assert_eq!(
        findings(&files, "loop.nfscen"),
        [
            "../loop-sim.nfproj:14:8: warning: [output warning]: Missing inc /ext/nf/main.nfnet in int/boot.nfnet",
            "loop.nfgraph:5:10: error: [argument error]: Missing argument more of clock_loop",
            "loop.nfgraph:6:10: error: [argument error]: Missing argument more of clock_plant",
            "loop.nfgraph:7:8: error: [argument error]: Missing argument more of setpoint",
            "loop.nfgraph:10:9: error: [argument error]: Missing argument more of out_y",
            "loop.nfgraph:14:7: error: [argument error]: Missing argument more of out_ctrl_u"
        ]
    );
}
