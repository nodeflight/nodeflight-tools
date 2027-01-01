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

//! `nfutil import`.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use common::{arithmetic_of_bench, export_board, export_to, fixtures, run, scratch, text, tree};
use nf_core::compile::{Compiled, compile};
use nf_core::diagnostic::Severity;
use nf_core::model::LoadedProject;
use nf_core::netlist::Netlist;

/// Directory of a test with a catalog of the NUCLEO-F746ZG.
struct Setup {
    root: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let root = scratch(name);
        export_to(&root.join("catalog"));
        Self { root }
    }

    /// Writes a file and returns its path.
    fn write(&self, path: &str, content: &str) -> String {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().expect("file has a directory")).expect("directory");
        fs::write(&path, content).expect("file is written");
        text(&path).to_owned()
    }

    fn out(&self) -> PathBuf {
        self.root.join("out")
    }

    /// Imports a netlist into `out`, with `ext` below the root as `/ext`.
    fn import(&self, file: &str, options: &[&str]) -> (Option<i32>, String) {
        let catalog = self.root.join("catalog");
        let out = self.out();
        let mut arguments = vec!["import", file];
        arguments.extend(["--catalog", text(&catalog), "--out", text(&out)]);
        arguments.extend(options);
        let (code, stdout, stderr) = run(&arguments, "");
        assert_eq!(stdout, "");
        (code, stderr)
    }

    /// Imports the lines of a stage `a` and returns the messages.
    fn import_stage(&self, lines: &str) -> (Option<i32>, String) {
        let _ = fs::remove_dir_all(self.out());
        let file = self.write("a.nfnet", &stage(lines));
        self.import(&file, &[])
    }

    /// Returns the text of a file of the project.
    fn output(&self, path: &str) -> String {
        fs::read_to_string(self.out().join(path)).expect("file of the project is readable")
    }
}

fn stage(lines: &str) -> String {
    format!("begin a 0.1\n{lines}end a\n")
}

fn build(project: &Path) -> Compiled {
    let result = LoadedProject::open(project).and_then(|project| compile(&project));
    result.unwrap_or_else(|errors| panic!("{errors:#?}"))
}

/// Returns the instructions of the files of the output, one line each.
fn stream(compiled: &Compiled) -> String {
    let files = compiled
        .files
        .iter()
        .filter(|file| file.name.ends_with(".nfnet"));
    let files = files.map(|file| Netlist::parse(file.bytes.clone()).canonical_stream());
    files.collect()
}

/// Function of a netlist without the order of its lines.
#[derive(Debug, PartialEq, Eq)]
struct Function {
    /// Lines other than `mod`, and those of stages.
    definitions: BTreeSet<String>,
    /// Module and arguments by name.
    named: BTreeMap<String, String>,
    /// Module and arguments of the blocks without a name, sorted.
    unnamed: Vec<String>,
    /// Module, arguments and source of the inputs that read the value of the
    /// run before.
    delays: BTreeSet<(String, String)>,
}

impl Function {
    /// `named` holds the names of the blocks that have one in the card.
    fn new(stream: &str, is_named: impl Fn(&str) -> bool) -> Self {
        let mut function = Self {
            definitions: BTreeSet::new(),
            named: BTreeMap::new(),
            unnamed: Vec::new(),
            delays: BTreeSet::new(),
        };
        // Name, schedule and rest of each `mod` line.
        let mut order = Vec::new();
        for line in stream.lines() {
            let words: Vec<_> = line.split(' ').collect();
            match words[0] {
                "begin" | "end" | "inc" => {}
                "mod" => {
                    let rest = words[2..].join(" ");
                    // The peripherals of a servo come before its schedule.
                    let schedule = words[3..].iter().find(|w| SCHEDULES.contains(w));
                    order.push((words[1].to_owned(), schedule.copied(), rest.clone()));
                    if is_named(words[1]) {
                        function.named.insert(words[1].to_owned(), rest);
                    } else {
                        function.unnamed.push(rest);
                    }
                }
                _ => assert!(function.definitions.insert(line.to_owned()), "{line}"),
            }
        }
        function.unnamed.sort();
        for (place, (_, schedule, rest)) in order.iter().enumerate() {
            for word in rest.split(' ') {
                let driver = word.split_once('.').map(|(driver, _)| driver);
                let found = order
                    .iter()
                    .position(|(name, _, _)| Some(name.as_str()) == driver);
                if found.is_some_and(|found| found >= place && order[found].1 == *schedule) {
                    function.delays.insert((rest.clone(), word.to_owned()));
                }
            }
        }
        function
    }
}

const SCHEDULES: [&str; 4] = ["fast", "slow", "gyro", "pid"];

/// Imports the card of a board, checks the files of the project, and compares
/// its netlist with the card. Returns the function of both.
fn import_card(board: &str, target: &str, name: &str, count: usize) -> Function {
    let setup = Setup {
        root: scratch(&format!("import-{board}")),
    };
    export_board(&setup.root.join("catalog"), board, target);
    let card = fixtures().join(format!("cards/{board}/ext"));
    let file = card.join(format!("nf/{name}.nfnet"));
    assert_eq!(setup.import(text(&file), &[]), (Some(0), String::new()));

    // The main file of the card gives the same project.
    let direct = tree(&setup.out());
    fs::remove_dir_all(setup.out()).expect("directory is writable");
    let main = card.join("nf/main.nfnet");
    let map = format!("/ext={}", text(&card));
    let imported = setup.import(text(&main), &["--map", &map]);
    assert_eq!(imported, (Some(0), String::new()));
    let files = tree(&setup.out());
    assert_eq!(files, direct);

    let own: Vec<_> = files.keys().filter(|path| !path.contains('/')).collect();
    let mut expected = [
        format!("{name}.nfhw"),
        format!("{name}.nfproj"),
        "system.nfgraph".to_owned(),
        "variables.nfvars".to_owned(),
    ];
    expected.sort();
    assert_eq!(own, expected.iter().collect::<Vec<_>>());
    assert_eq!(
        tree(&setup.out().join("catalog")),
        tree(&setup.root.join("catalog"))
    );
    let checked = run(&["fmt", "--check", text(&setup.out())], "");
    assert_eq!(checked, (Some(0), String::new(), String::new()));

    let card = fs::read(&file).expect("card is readable");
    let card = Netlist::parse(card).canonical_stream();
    let names: BTreeSet<String> = card
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.split(' ').next())
        .filter(|name| *name != "-")
        .map(str::to_owned)
        .collect();
    let compiled = build(&setup.out().join(format!("{name}.nfproj")));
    let card = Function::new(&card, |name| names.contains(name));
    let project = Function::new(&stream(&compiled), |name| names.contains(name));
    assert_eq!(project, card);
    assert_eq!(card.named.len() + card.unnamed.len(), count);
    card
}

#[test]
fn the_bench_card_keeps_its_function() {
    let card = import_card("nucleo-f746zg", "stm32f746xg", "bench", 14);
    let delay = ("sub_f fast gen.out lp.out".to_owned(), "lp.out".to_owned());
    assert_eq!(card.delays, BTreeSet::from([delay]));
}

#[test]
fn the_sensor_card_keeps_its_function() {
    let card = import_card("nucleo-f722ze", "stm32f722xe", "sensors", 8);
    assert_eq!(card.delays, BTreeSet::new());
}

#[test]
fn compiled_output_gives_an_equivalent_project() {
    let setup = Setup::new("import-round-trip");
    let example = setup.root.join("example");
    fs::create_dir(&example).expect("directory is writable");
    let source = fixtures().join("examples/bench");
    for name in [
        "bench.nfproj",
        "bench.nfhw",
        "variables.nfvars",
        "system.nfgraph",
    ] {
        fs::copy(source.join(name), example.join(name)).expect("fixture is copied");
    }
    export_to(&example.join("catalog"));
    arithmetic_of_bench(&example.join("catalog"));
    let compiled = build(&example.join("bench.nfproj"));
    for file in &compiled.files {
        let content = String::from_utf8(file.bytes.clone()).expect("output is UTF-8");
        setup.write(&format!("ext/nf/{}", file.name), &content);
    }
    let main = setup.root.join("ext/nf/main.nfnet");
    let map = format!("/ext={}", text(&setup.root.join("ext")));
    let imported = setup.import(text(&main), &["--map", &map]);
    assert_eq!(imported, (Some(0), String::new()));
    let again = build(&setup.out().join("bench.nfproj"));
    assert_eq!(stream(&again), stream(&compiled));

    // The quantities of the params are those of the example.
    let quantities = |text: &str| -> BTreeSet<String> {
        let params = text.lines().filter(|line| line.starts_with("param "));
        let params = params.map(|line| line.split(" default=").next().expect("text").to_owned());
        params.collect()
    };
    let example = fs::read_to_string(example.join("system.nfgraph")).expect("file is readable");
    let imported = quantities(&setup.output("system.nfgraph"));
    assert_eq!(imported, quantities(&example));
    assert_eq!(imported.len(), 5);
}

/// Copies the build of an example into the card of a test, and returns the
/// path of its start file.
fn card_of(setup: &Setup, example: &str) -> String {
    let build = tree(&fixtures().join("examples").join(example).join("build"));
    for (name, bytes) in build {
        let content = String::from_utf8(bytes).expect("output is UTF-8");
        setup.write(&format!("ext/nf/{name}"), &content);
    }
    text(&setup.root.join("ext/nf/main.nfnet")).to_owned()
}

/// Returns the lines of a stream without their order, with names of instances
/// as the import writes them.
fn flat_lines(stream: &str) -> Vec<String> {
    let lines = stream.replace("gen/", "gen_").replace("lp/", "lp_");
    let mut lines: Vec<_> = lines.lines().map(str::to_owned).collect();
    lines.sort();
    lines
}

#[test]
fn output_with_instances_gives_a_flat_project() {
    let setup = Setup::new("import-instances");
    let main = card_of(&setup, "bench-lib");
    let map = format!("/ext={}", text(&setup.root.join("ext")));
    let (code, err) = setup.import(&main, &["--map", &map]);
    let nf = text(&setup.root.join("ext/nf")).to_owned();
    let expected: String = [
        "bench_lib.nfnet:19:5: info: [name info]: Renamed block lp/err to lp_err",
        "bench_lib.nfnet:21:5: info: [name info]: Renamed block lp/rate to lp_rate",
        "bench_lib.nfnet:23:5: info: [name info]: Renamed block lp/int to lp_int",
        "bench_lib.nfnet:30:5: info: [name info]: Renamed block gen/ph to gen_ph",
        "bench_lib.nfnet:32:5: info: [name info]: Renamed block gen/sin to gen_sin",
        "bench_lib.nfnet:34:5: info: [name info]: Renamed block gen/amp to gen_amp",
        "bench_lib.nfnet:36:5: info: [name info]: Renamed block gen/add to gen_add",
        "vars.nfnet:6:5: info: [name info]: Renamed param gen/amp to gen_amp",
        "vars.nfnet:8:5: info: [name info]: Renamed param gen/offset to gen_offset",
        "vars.nfnet:10:5: info: [name info]: Renamed param gen/omega to gen_omega",
        "vars.nfnet:12:5: info: [name info]: Renamed param lp/gain to lp_gain",
    ]
    .iter()
    .map(|line| format!("{nf}/{line}\n"))
    .collect();
    assert_eq!((code, err), (Some(0), expected));

    // One graph and one stage: the instances are gone.
    let files = tree(&setup.out());
    let own: Vec<_> = files.keys().filter(|path| !path.contains('/')).collect();
    let expected = [
        "bench_lib.nfhw",
        "bench_lib.nfproj",
        "system.nfgraph",
        "variables.nfvars",
    ];
    assert_eq!(own, expected);
    assert!(!setup.output("system.nfgraph").contains("graph="));
    assert!(!setup.output("bench_lib.nfproj").contains("stage "));

    let build_of = |name: &str| {
        let netlist = fs::read(setup.root.join("ext/nf").join(name)).expect("file is readable");
        Netlist::parse(netlist).canonical_stream()
    };
    let source = ["vars.nfnet", "bench_lib.nfnet", "main.nfnet"].map(build_of);
    let compiled = build(&setup.out().join("bench_lib.nfproj"));
    assert_eq!(flat_lines(&stream(&compiled)), flat_lines(&source.concat()));
}

#[test]
fn output_with_several_stages_is_refused() {
    let setup = Setup {
        root: scratch("import-stages"),
    };
    export_board(&setup.root.join("catalog"), "nucleo-f722ze", "stm32f722xe");
    let main = card_of(&setup, "servo-wave");
    let map = format!("/ext={}", text(&setup.root.join("ext")));
    let (code, err) = setup.import(&main, &["--map", &map]);
    assert_eq!(code, Some(1));
    let expected = "error: [stage error]: Unsupported stage wave, blocks also in sensors\n";
    assert!(err.ends_with(expected), "{err}");
    assert!(!setup.out().exists());
}

#[test]
fn a_changed_name_is_free() {
    let setup = Setup::new("import-free");
    // `test_kp` is a param of the boot file, `pace_a` a schedule of it.
    let boot = setup.root.join("catalog/int/boot.nfnet");
    let content = fs::read_to_string(&boot).expect("file is readable");
    let schedule = "sch pace_a 1\nper bt tim5_ch1 pin_none dma_none\n\
                    mod - sch_timer bt pace_a 100\nvar test_kp";
    let content = content.replacen("var test_kp", schedule, 1);
    fs::write(&boot, content).expect("file is written");
    let (code, err) = setup.import_stage(
        "sch pace/a 4\nper t tim4_ch1 pin_none dma_none\nmod - sch_timer t pace/a 1000\n\
         var a/b float 2\nvar a_b float 3\nvar a_b_2 float 4\nvar test/kp float 5\n\
         mod a/b mul_f pace/a @a/b @a_b\nmod a_b mul_f pace/a a/b.out @a_b_2\n\
         mod x mul_f pace/a a_b.out @test/kp\nmod - print_f pace/a x.out 1\n",
    );
    let file = text(&setup.root.join("a.nfnet")).to_owned();
    let expected: String = [
        "2:5: info: [name info]: Renamed schedule pace/a to pace_a_2",
        "5:5: info: [name info]: Renamed param a/b to a_b_3",
        "8:5: info: [name info]: Renamed param test/kp to test_kp_2",
        "9:5: info: [name info]: Renamed block a/b to a_b_2",
    ]
    .iter()
    .map(|line| format!("{file}:{line}\n"))
    .collect();
    assert_eq!((code, err), (Some(0), expected));
    let output = stream(&build(&setup.out().join("a.nfproj")));
    for line in [
        "var a_b float 3\n",
        "var a_b_2 float 4\n",
        "var a_b_3 float 2\n",
        "var test_kp_2 float 5\n",
        "mod a_b_2 mul_f pace_a_2 @a_b_3 @a_b\n",
        "mod a_b mul_f pace_a_2 a_b_2.out @a_b_2\n",
        "mod x mul_f pace_a_2 a_b.out @test_kp_2\n",
    ] {
        assert!(output.contains(line), "{line}{output}");
    }
}

#[test]
fn options_name_the_project() {
    let setup = Setup::new("import-name");
    let file = setup.write("a.nfnet", &stage(""));
    assert_eq!(
        setup.import(&file, &["--name", "other"]),
        (Some(0), String::new())
    );
    assert!(setup.output("other.nfproj").contains("name other\n"));
    assert_eq!(setup.output("other.nfhw"), "nodeflight-hw version=1\n");
    let compiled = build(&setup.out().join("other.nfproj"));
    assert!(stream(&compiled).contains("begin other 0.1\n"));

    fs::remove_dir_all(setup.out()).expect("directory is writable");
    for name in ["main", "Vars", "a-b", "a23456789012345678901234567890123"] {
        let (code, err) = setup.import(&file, &["--name", name]);
        assert_eq!(code, Some(2));
        let expected = format!("[usage error]: Invalid value {name} of --name, ");
        assert!(err.starts_with(&expected), "{err}");
    }

    // Without blocks, the file names the project; a stage name is changed.
    let file = setup.write("my-vars.nfnet", "begin x 0.1\nvar v int 3 -1 7\nend x\n");
    assert_eq!(setup.import(&file, &[]), (Some(0), String::new()));
    assert!(setup.output("my_vars.nfproj").contains("name my_vars\n"));
    let param = "param v type=int quantity=\"1\" default=3 min=-1 max=7\n";
    assert!(setup.output("system.nfgraph").contains(param));

    fs::remove_dir_all(setup.out()).expect("directory is writable");
    let timer = "per t tim4_ch1 pin_none dma_none\nsch s 1\nmod - sch_timer t s 5\n";
    let file = setup.write(
        "b.nfnet",
        &format!("begin my-stage 0.1\n{timer}end my-stage\n"),
    );
    let expected = format!("{file}:1:7: info: [name info]: Renamed stage my-stage to my_stage\n");
    assert_eq!(setup.import(&file, &[]), (Some(0), expected));
    fs::remove_dir_all(setup.out()).expect("directory is writable");
    let file = setup.write("c.nfnet", &format!("begin main 0.1\n{timer}end main\n"));
    let expected = "[usage error]: Missing --name, cannot name project main\n".to_owned();
    assert_eq!(setup.import(&file, &[]), (Some(2), expected));
}

/// Lines of a schedule `fast` with its source.
const FAST: &str = "sch fast 4\nper t tim4_ch1 pin_none dma_none\nmod - sch_timer t fast 1000\n";

#[test]
fn names_become_identifiers() {
    let setup = Setup::new("import-names");
    let lines = format!(
        "{FAST}var a/k float 2\nvar true bool false\nper 1u uart4 pin_none pin_none dma_none dma_none\n\
         mod gen/ph time_diff_f fast\nmod gen_ph time_diff_f fast\nmod ext print_f fast gen/ph.out 1\n\
         mod x mul_f fast gen/ph.out @a/k\nmod - print_f fast x.out 1\nmod print_f print_f fast gen_ph.out 1\n\
         mod n nfcp 1u @true\n"
    );
    let (code, err) = setup.import_stage(&lines);
    assert_eq!(code, Some(0), "{err}");
    let file = text(&setup.root.join("a.nfnet")).to_owned();
    // `ext` is a block of the boot file.
    let expected = [
        "5:5: info: [name info]: Renamed param a/k to a_k",
        "6:5: info: [name info]: Renamed param true to _true",
        "7:5: info: [name info]: Renamed peripheral 1u to _1u",
        "8:5: info: [name info]: Renamed block gen/ph to gen_ph_2",
        "10:5: info: [name info]: Renamed block ext to ext_2",
    ];
    let expected: String = expected
        .iter()
        .map(|line| format!("{file}:{line}\n"))
        .collect();
    assert_eq!(err, expected);
    let output = stream(&build(&setup.out().join("a.nfproj")));
    for line in [
        "mod fast_src sch_timer t fast 1000\n",
        "mod ext_2 print_f fast gen_ph_2.out 1\n",
        "mod x mul_f fast gen_ph_2.out @a_k\n",
        "mod print_f print_f fast gen_ph.out 1\n",
        "mod print_f_2 print_f fast x.out 1\n",
        "mod n nfcp _1u @_true\n",
    ] {
        assert!(output.contains(line), "{line}{output}");
    }
}

#[test]
fn inputs_of_a_list_have_letters_as_names() {
    let setup = Setup::new("import-lists");
    let modules = fixtures().join("examples/bench/catalog/modules");
    for name in ["arithmetic.nfmod", "arithmetic.nfsym", "logic.nfmod"] {
        let path = setup.root.join("catalog/modules").join(name);
        fs::copy(modules.join(name), path).expect("fixture is copied");
    }
    let lines = [
        "mod none add_f fast",
        "mod three add_f fast none.out @k none.out",
        "mod both and_b fast @on @on",
    ];
    let text = format!(
        "{FAST}var k float 2\nvar on bool true\n{}\n",
        lines.join("\n")
    );
    let (code, err) = setup.import_stage(&text);
    assert_eq!(code, Some(0), "{err}");
    let graph = setup.output("system.nfgraph");
    let inputs = graph.lines().map(str::trim);
    let inputs: Vec<_> = inputs.filter(|line| line.starts_with("input ")).collect();
    let expected = [
        "input a param=on",
        "input b param=on",
        "input a from=\"none.out\"",
        "input b param=k",
        "input c from=\"none.out\"",
    ];
    assert_eq!(inputs, expected);
    let output = stream(&build(&setup.out().join("a.nfproj")));
    for line in lines {
        assert!(output.contains(&format!("{line}\n")), "{line}\n{output}");
    }
}

#[test]
fn a_block_keeps_the_peripheral_of_its_line() {
    let setup = Setup::new("import-tags");
    let defaults = "begin defaults 0.1\nper led tim2_ch1 pin_a00 dma_none\nend defaults\n";
    setup.write("catalog/int/defaults.nfnet", defaults);
    let lines = "sch a 1\nsch b 1\nsch c 1\n\
                 mod - sch_timer led a 10\n\
                 per led tim4_ch1 pin_none dma_none\nper t tim5_ch1 pin_none dma_none\n\
                 per t tim3_ch1 pin_none dma_none\nmod - sch_timer led b 20\nmod - sch_timer t c 30\n";
    let file = setup.write("a.nfnet", "inc /int/defaults.nfnet\ninc /ext/b.nfnet\n");
    setup.write("ext/b.nfnet", &stage(lines));
    let map = format!("/ext={}", text(&setup.root.join("ext")));
    let (code, err) = setup.import(&file, &["--map", &map]);
    let shown = text(&setup.root.join("ext/b.nfnet")).to_owned();
    let expected = format!(
        "{shown}:6:5: info: [name info]: Renamed peripheral led to led_2\n\
         {shown}:7:5: info: [import info]: Dropped peripheral t, replaced before use\n"
    );
    assert_eq!((code, err), (Some(0), expected));
    let output = stream(&build(&setup.out().join("a.nfproj")));
    for line in [
        "inc /int/defaults.nfnet\n",
        "per led_2 tim4_ch1 pin_none dma_none\n",
        "per t tim3_ch1 pin_none dma_none\n",
        "mod a_src sch_timer led a 10\n",
        "mod b_src sch_timer led_2 b 20\n",
    ] {
        assert!(output.contains(line), "{line}{output}");
    }
    assert!(!output.contains("per led "));
}

#[test]
fn a_block_avoids_the_names_of_the_load() {
    let setup = Setup::new("import-further");
    let boot = setup.root.join("catalog/int/boot.nfnet");
    let content = fs::read_to_string(&boot).expect("file is readable");
    fs::write(&boot, format!("{content}inc /int/extra.nfnet\n")).expect("file is written");
    let extra = "begin extra 0.1\nper ex uart4 pin_none pin_none dma_none dma_none\nmod d stdout ex\nend extra\n";
    setup.write("catalog/int/extra.nfnet", extra);
    let (code, err) = setup.import_stage(&format!("{FAST}mod d time_diff_f fast\n"));
    assert_eq!(code, Some(0), "{err}");
    assert!(
        err.contains("[name info]: Renamed block d to d_2\n"),
        "{err}"
    );
}

#[test]
fn another_execution_order_is_a_warning() {
    let setup = Setup::new("import-order");
    let file = text(&setup.root.join("a.nfnet")).to_owned();
    let lines = format!("{FAST}mod p print_f fast d.out 1\nmod d time_diff_f fast\n");
    let expected = format!(
        "{file}:5:20: warning: [order warning]: p.in reads d.out of the same run, previous run in netlist\n"
    );
    assert_eq!(setup.import_stage(&lines), (Some(0), expected));

    // The feedback of a loop at another input than the one of the compiler.
    let lines = format!(
        "{FAST}var k float 1\nmod b mul_f fast a.out @k\nmod a sub_f fast c.out b.out\nmod c mul_f fast a.out @k\n"
    );
    let (code, err) = setup.import_stage(&lines);
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("[order warning]: "), "{err}");

    // A schedule with a higher priority interrupts the one that triggers it.
    let decimated = |priority: u8| {
        format!(
            "{FAST}sch slow {priority}\nmod - sch_decim fast slow 10\n\
             mod d time_diff_f fast\nmod p print_f slow d.out 1\n"
        )
    };
    let expected = format!(
        "{file}:8:20: warning: [order warning]: p.in reads d.out of the same run, previous run in netlist\n"
    );
    assert_eq!(setup.import_stage(&decimated(5)), (Some(0), expected));
    for priority in [3, 4] {
        assert_eq!(
            setup.import_stage(&decimated(priority)),
            (Some(0), String::new())
        );
    }

    // Blocks without a schedule start in the order of their lines.
    let lines = "per u uart4 pin_none pin_none dma_none dma_none\n\
                 per v uart5 pin_none pin_none dma_none dma_none\nmod z stdout u\nmod b stdout v\n";
    let expected =
        format!("{file}:4:5: warning: [order warning]: z starts after b, before it in netlist\n");
    assert_eq!(setup.import_stage(lines), (Some(0), expected));
}

#[test]
fn a_project_with_quantity_errors_is_written() {
    let setup = Setup::new("import-quantity");
    let lines = format!("{FAST}mod t time_diff_f fast\nmod s sin_f fast t.out\n");
    let (code, err) = setup.import_stage(&lines);
    assert_eq!(code, Some(1));
    let out = setup.out();
    let error = "error: [quantity error]: Expected angle for in, found time of t.out\n";
    assert!(
        err.starts_with(&format!("{}/system.nfgraph:", text(&out))),
        "{err}"
    );
    assert!(err.ends_with(error) && err.lines().count() == 1, "{err}");
    let (code, _, err) = run(&["check", text(&out.join("a.nfproj"))], "");
    assert_eq!(code, Some(1));
    assert!(err.ends_with(error), "{err}");
}

/// Checks that an import fails with `expected` in its messages and leaves
/// nothing.
#[track_caller]
fn assert_fails(setup: &Setup, file: &str, options: &[&str], code: i32, expected: &str) {
    let before = tree(&setup.root);
    let (found, err) = setup.import(file, options);
    assert_eq!(found, Some(code), "{err}");
    assert!(err.contains(expected), "{err}\n{expected}");
    assert_eq!(tree(&setup.root), before);
}

#[test]
fn an_error_leaves_nothing() {
    let setup = Setup::new("import-errors");
    let write = |lines: &str| setup.write("a.nfnet", lines);
    let blocks = |stage: &str, uart: &str| {
        let tag = format!("{stage}_out");
        let slots = "pin_none pin_none dma_none dma_none";
        format!("begin {stage} 0.1\nper {tag} {uart} {slots}\nmod - stdout {tag}\nend {stage}\n")
    };
    let two = format!("{}{}", blocks("x", "uart4"), blocks("y", "uart5"));
    for (lines, expected) in [
        (stage("mod a none\n"), ":2:7: error: [config error]: "),
        (
            two,
            ":5:7: error: [stage error]: Unsupported stage y, blocks also in x\n",
        ),
        (
            "inc /ext/nf/b.nfnet\n".to_owned(),
            ":1:5: error: [io error]: Cannot read /ext/nf/b.nfnet\n",
        ),
        (
            "inc /int/none.nfnet\n".to_owned(),
            ":1:5: error: [io error]: Cannot read /int/none.nfnet\n",
        ),
        // The boot file loads /ext/nf/main.nfnet, which is not mapped.
        ("inc /int/boot.nfnet\n".to_owned(), "/int/boot.nfnet:"),
        // The boot file defines the parameter.
        (
            stage("var test_kp float 1\n"),
            "/system.nfgraph:3:7: error: [name error]: Duplicate param test_kp, also catalog/int/boot.nfnet\n",
        ),
    ] {
        assert_fails(&setup, &write(&lines), &[], 1, expected);
    }
    // A file of the catalog that is not for a netlist to include.
    let boot = "begin boot 0.1\nend boot\n";
    setup.write("catalog/int/boot.nfnet", boot);
    let file = write("inc /int/boot.nfnet\n");
    let expected = ":1:5: error: [import error]: Unsupported inc /int/boot.nfnet\n";
    assert_fails(&setup, &file, &[], 1, expected);
    // A definition of the defaults other than a peripheral.
    let defaults = "begin defaults 0.1\nvar k float 1\nend defaults\n";
    setup.write("catalog/int/defaults.nfnet", defaults);
    let lines = format!("{FAST}mod d time_diff_f fast\nmod m mul_f fast d.out @k\n");
    let file = write("inc /int/defaults.nfnet\ninc /ext/b.nfnet\n");
    setup.write("ext/b.nfnet", &stage(&lines));
    let map = format!("/ext={}", text(&setup.root.join("ext")));
    let expected = "b.nfnet:6:24: error: [import error]: Unsupported use of @k, defined in /int\n";
    assert_fails(&setup, &file, &["--map", &map], 1, expected);

    let file = write(&stage(""));
    let missing = format!("{file}.none");
    assert_fails(&setup, &missing, &[], 1, "[io error]: Cannot read ");
    let other = setup.write("a.nfvars", "nodeflight-vars version=1\n");
    assert_fails(&setup, &other, &[], 1, "Unsupported suffix .nfvars\n");
    let internal = format!("/int={}", text(&setup.root));
    let expected = "[usage error]: Unexpected --map /int, the catalog has its files\n";
    assert_fails(&setup, &file, &["--map", &internal], 2, expected);
    fs::remove_file(setup.root.join("catalog/units.nfunits")).expect("file is removed");
    assert_fails(
        &setup,
        &file,
        &[],
        1,
        "[catalog error]: Missing file units.nfunits\n",
    );
    fs::remove_dir_all(setup.root.join("catalog")).expect("directory is writable");
    assert_fails(&setup, &file, &[], 2, "[io error]: Cannot read ");
}

#[test]
fn the_output_directory_is_missing_or_empty() {
    let setup = Setup::new("import-out");
    let file = setup.write("a.nfnet", &stage(""));
    let other = setup.write("out/notes.txt", "a");
    let expected = format!(
        "[output error]: Expected empty directory, found files in {}\n",
        text(&setup.out())
    );
    assert_fails(&setup, &file, &[], 2, &expected);
    fs::remove_file(other).expect("file is removed");
    assert_eq!(setup.import(&file, &[]), (Some(0), String::new()));

    let catalog = setup.root.join("catalog");
    let nested = setup.root.join("none/out");
    let arguments = [
        "import",
        &file,
        "--catalog",
        text(&catalog),
        "--out",
        text(&nested),
    ];
    let (code, _, err) = run(&arguments, "");
    assert_eq!(code, Some(2));
    assert!(err.starts_with("[io error]: Cannot write "), "{err}");
    let (code, _, err) = run(&["import", &file, "--out", text(&nested)], "");
    assert_eq!(code, Some(2));
    assert!(err.starts_with("[usage error]: Missing argument"), "{err}");

    // From stdin.
    let out = setup.root.join("stdin");
    let arguments = [
        "import",
        "-",
        "--catalog",
        text(&catalog),
        "--out",
        text(&out),
    ];
    let result = run(&[&arguments[..], &["--name", "a"]].concat(), &stage(""));
    assert_eq!(result, (Some(0), String::new(), String::new()));
    assert_eq!(tree(&out), tree(&setup.out()));
}

/// Changed cards give a project that compiles, a project with quantity errors
/// or no project, never a crash or a rest of files.
#[test]
fn changed_cards_give_a_project_or_errors() {
    let setup = Setup::new("import-mutation");
    let card = fixtures().join("cards/nucleo-f746zg/ext/nf/bench.nfnet");
    let card = fs::read_to_string(card).expect("card is readable");
    let lines: Vec<&str> = card
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let mut random = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |limit: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % limit as u64) as usize
    };
    let mut cards = Vec::new();
    for _ in 0..120 {
        let mut lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
        // The first and the last line are the stage.
        let mut inner = |lines: &[String]| 1 + next(lines.len() - 2);
        let (a, b) = (inner(&lines), inner(&lines));
        if cards.len() % 3 == 0 {
            lines.swap(a, b);
            cards.push(lines.join("\n") + "\n");
            continue;
        }
        let words = |line: &str| line.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let (mut to, from) = (words(&lines[a]), words(&lines[b]));
        let at = next(to.len());
        let of = if cards.len() % 3 == 1 {
            at.min(from.len() - 1)
        } else {
            next(from.len())
        };
        to[at].clone_from(&from[of]);
        lines[a] = to.join(" ");
        cards.push(lines.join("\n") + "\n");
    }
    let catalog = setup.root.join("catalog");
    let results: Vec<(bool, bool)> = std::thread::scope(|scope| {
        let chunks = cards.chunks(30).enumerate();
        let threads = chunks.map(|(thread, cards)| {
            let (setup, catalog) = (&setup, &catalog);
            scope.spawn(move || {
                let results = cards.iter().enumerate().map(|(index, card)| {
                    let file = setup.write(&format!("{thread}-{index}.nfnet"), card);
                    let out = setup.root.join(format!("{thread}-{index}"));
                    let arguments = [
                        "import",
                        &file,
                        "--catalog",
                        text(catalog),
                        "--out",
                        text(&out),
                    ];
                    let (code, _, err) = run(&arguments, "");
                    let is_written = out.exists();
                    if is_written {
                        let loaded =
                            LoadedProject::open(&out.join("bench.nfproj")).expect("project loads");
                        match compile(&loaded) {
                            Ok(_) => assert_eq!(code, Some(0), "{card}{err}"),
                            Err(errors) => {
                                let mut errors =
                                    errors.iter().filter(|e| e.severity == Severity::Error);
                                assert!(errors.all(|e| e.code == "quantity error"), "{card}{err}");
                                assert_eq!(code, Some(1), "{card}{err}");
                            }
                        }
                    } else {
                        assert_eq!(code, Some(1), "{card}{err}");
                    }
                    (is_written, code == Some(0))
                });
                results.collect::<Vec<_>>()
            })
        });
        let threads: Vec<_> = threads.collect();
        let results = threads
            .into_iter()
            .map(|thread| thread.join().expect("imports end"));
        results.flatten().collect()
    });
    let count = |found| results.iter().filter(|result| **result == found).count();
    let counts = (
        count((true, true)),
        count((true, false)),
        count((false, false)),
    );
    assert!(counts.0 > 5 && counts.1 > 0 && counts.2 > 20, "{counts:?}");
}

#[test]
fn a_warning_of_a_module_does_not_stop_an_import() {
    let setup = Setup::new("import-warning");
    setup.write(
        "catalog/modules/force.nfmod",
        "nodeflight-modules version=2
module force {
    doc \"Grants the permit at all times.\"
    class dangerous
    warning \"Motors can start at power on.\"
    output out type=arming { doc \"Permit.\"; }
}
",
    );
    let (code, messages) = setup.import_stage("mod f force\n");
    assert_eq!(code, Some(0), "{messages}");
    let expected =
        "a.nfnet:2:1: warning: [module warning]: f uses force: Motors can start at power on.";
    assert!(messages.contains(expected), "{messages}");
    assert!(setup.out().is_dir());
    let (code, messages) = setup.import_stage("mod f force\nmod g none\n");
    assert_eq!(code, Some(1), "{messages}");
    assert!(!setup.out().exists());
}

#[test]
fn a_named_recorder_gets_the_name_of_its_block() {
    let setup = Setup::new("import-recorder");
    let modules = fixtures().join("examples/bench/catalog/modules");
    let text = fs::read_to_string(modules.join("recorder.nfmod")).expect("fixture is readable");
    let marked = text.replace(
        "arg recorder kind=string {",
        "arg recorder kind=string instance=recorder {",
    );
    let marked = marked.replace(
        "nodeflight-modules version=1",
        "nodeflight-modules version=2",
    );
    setup.write("catalog/modules/recorder.nfmod", &marked);
    let lines = format!(
        "{FAST}mod log/rec recorder fast ext 1 4096 1 -\nmod p time_diff_f fast\nmod - rec_f log/rec p.out\n"
    );
    let (code, err) = setup.import_stage(&lines);
    assert_eq!(code, Some(0), "{err}");
    let output = stream(&build(&setup.out().join("a.nfproj")));
    let recorder = output.find("mod log_rec recorder fast ext 1 4096 1 -\n");
    let value = output.find(" rec_f log_rec p.out\n");
    assert!(recorder.is_some() && recorder < value, "{output}");
}
