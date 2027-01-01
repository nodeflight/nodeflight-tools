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

//! Modules whose last argument is a list of inputs.

mod common;

use common::descriptions::{errors, file, replace};
use common::flat::{report_without_heartbeats as report, stage};
use common::lists::{MODULES, files};
use common::nested::lines;
use common::projects::{Files, load, texts};
use nf_core::catalog::{Catalog, Descriptions, Least, Modules, Presence};
use nf_core::compile::{WireTarget, Wiring, computed};
use nf_core::model::{HierarchicalName, Name, WireReference};
use nf_core::netlist::{PathMap, check};

fn block(module: &str, inputs: &str) -> Files {
    files(&format!(
        "block x module={module} {{ at 0 0; arg s=fast; {inputs} }}"
    ))
}

/// Returns the `mod` line of the block `x`.
fn line(files: &Files) -> String {
    let mut lines = stage(files).into_iter();
    lines
        .find(|line| line.starts_with("mod x "))
        .expect("block has a line")
}

fn catalog(text: &str) -> Catalog {
    let read = Descriptions::read(&[file("lists.nfmod", text)]).expect("description is valid");
    read.into_catalog(None).expect("no target is asked for")
}

fn modules(text: &str) -> Modules {
    let catalog = catalog(text);
    catalog.modules().expect("text has a module").clone()
}

#[test]
fn a_description_has_the_least_number_of_inputs() {
    let modules = modules(MODULES);
    let presence = |name: &str| {
        let list = modules.get(name).and_then(|module| module.list());
        list.expect("module has a list").kind.presence()
    };
    assert_eq!(presence("total"), Presence::List(Least::Zero));
    assert_eq!(presence("all"), Presence::List(Least::One));
}

#[test]
fn a_description_with_another_list_is_an_error() {
    let with = |version: u8, arguments: &str| {
        let head = format!("nodeflight-modules version={version}\nmodule m {{\ndoc \"M.\"\n");
        errors("m.nfmod", &format!("{head}{arguments}\n}}\n"))
    };
    let link = |list: &str| format!("arg in kind=link type=bool {list} {{ doc \"I.\"; }}");
    for list in ["list=0", "list=1", "list=0 downsample=#true"] {
        assert_eq!(with(2, &link(list)), [""; 0], "{list}");
    }
    for (list, expected) in [
        (
            "list=2",
            "4:28: [range error]: Invalid list 2, expected 0 or 1",
        ),
        (
            "list=-1",
            "4:28: [range error]: Invalid list -1, expected 0 or 1",
        ),
        (
            "list=#true",
            "4:28: [schema error]: Invalid list #true, expected 0 or 1",
        ),
        (
            "list=1.0",
            "4:28: [schema error]: Invalid list 1.0, expected 0 or 1",
        ),
        (
            "list=1 optional=#true",
            "4:35: [schema error]: Unexpected optional beside list of arg in",
        ),
    ] {
        assert_eq!(with(2, &link(list)), [expected], "{list}");
    }
    assert_eq!(
        with(1, &link("list=0")),
        ["4:28: [schema error]: Unexpected list in version 1, expected version 2"]
    );
    let text = "arg t kind=string list=0 { doc \"T.\"; }";
    assert_eq!(
        with(2, text),
        ["4:19: [schema error]: Unknown property list"]
    );
    let second = format!("{}\narg t kind=string {{ doc \"T.\"; }}", link("list=0"));
    assert_eq!(
        with(2, &second),
        ["5:1: [schema error]: Unexpected arg t after list in"]
    );
}

#[test]
fn the_free_input_has_the_first_free_name() {
    let modules = modules(MODULES);
    let free = |module: &str, inputs: &[&str]| {
        let module = modules.get(module).expect("module exists");
        module.free_input(inputs.iter().copied())
    };
    assert_eq!(free("total", &[]), Some("a"));
    assert_eq!(free("total", &["a", "b"]), Some("c"));
    assert_eq!(free("total", &["b", "c"]), Some("a"));
    assert_eq!(free("total", &["gyro", "trim"]), Some("a"));
    // The names of the other arguments are taken.
    assert_eq!(free("total", &["a"]), Some("b"));
    assert_eq!(free("pick", &[]), Some("b"));
    let letters: Vec<String> = ('a'..='z').map(String::from).collect();
    let mut taken: Vec<&str> = letters.iter().map(String::as_str).collect();
    taken.retain(|name| *name != "s");
    assert_eq!(free("total", &taken), Some("aa"));
    taken.push("aa");
    assert_eq!(free("total", &taken), Some("ab"));
}

#[test]
fn a_free_input_that_the_list_needs_is_not_spare() {
    let modules = modules(MODULES);
    let spare = |module: &str, inputs: &[&str]| {
        let module = modules.get(module).expect("module exists");
        module.spare_input(inputs.iter().copied())
    };
    assert_eq!(spare("total", &[]), Some("a"));
    assert_eq!(spare("total", &["a"]), Some("b"));
    assert_eq!(spare("all", &[]), None);
    assert_eq!(spare("all", &["a"]), Some("b"));
}

#[test]
fn a_line_has_the_inputs_in_the_order_of_the_file() {
    let wire = |name: &str| format!("input {name} from=\"time.t\"; ");
    assert_eq!(line(&block("total", "")), "mod x total fast");
    assert_eq!(line(&block("total", &wire("a"))), "mod x total fast time.t");
    let named = "input z param=level; input in param=level; input a from=\"p.out\"; }
        block p module=gain { at 0 0; arg s=fast; input in param=level; input k param=level;";
    assert_eq!(
        line(&block("total", named)),
        "mod x total fast @level @level p.out"
    );
    assert_eq!(
        line(&block("all", "input b param=on;")),
        "mod x all fast @on"
    );
    // An input of its own argument has its place before the list.
    let beside = format!("{}input a param=level;", wire("t"));
    assert_eq!(
        line(&block("pick", &beside)),
        "mod x pick fast @level time.t"
    );
}

#[test]
fn a_list_of_one_or_more_needs_an_input() {
    assert_eq!(report(&block("total", "")), (true, vec![]));
    let (compiles, found) = report(&block("all", ""));
    assert!(!compiles);
    assert_eq!(
        found,
        ["top.nfgraph:9:1: error: [argument error]: Missing input in of x"]
    );
}

#[test]
fn a_line_has_room_for_28_inputs() {
    let inputs = |count: usize| {
        let inputs = (0..count).map(|index| format!("input i{index} param=level; "));
        block("total", &inputs.collect::<String>())
    };
    let expected = format!("mod x total fast{}", " @level".repeat(28));
    assert_eq!(line(&inputs(28)), expected);
    let (compiles, found) = report(&inputs(29));
    assert!(!compiles);
    assert_eq!(
        found,
        [
            "top.nfgraph:9:1: error: [output error]: Invalid line of x, expected at most 509 bytes and 32 words"
        ]
    );
}

#[test]
fn each_input_is_checked_under_its_name() {
    for (inputs, expected) in [
        // Name of another argument.
        (
            "input s from=\"time.t\";",
            "9:50: error: [reference error]: Unknown input s of x",
        ),
        (
            "input a from=\"time.t\"; input b from=\"nothing.t\";",
            "9:75: error: [reference error]: Unknown source nothing.t",
        ),
        (
            "input a param=level; input b param=on;",
            "9:73: error: [type error]: Expected float for b, found bool of on",
        ),
        (
            "input a from=\"time.t\"; input b param=level;",
            "9:75: error: [quantity error]: Expected time for b, given by x.a, found 1 of level",
        ),
        (
            "input in_1 from=\"time.t\"; input in_2 param=level;",
            "9:81: error: [quantity error]: Expected time for in_2, given by x.in_1, found 1 of level",
        ),
        (
            "input a from=\"time.t\"; show b;",
            "9:72: info: [show info]: Unused b in show of x",
        ),
    ] {
        let (_, found) = report(&block("total", inputs));
        assert_eq!(found, [format!("top.nfgraph:{expected}")], "{inputs}");
    }
}

#[test]
fn feedback_and_rates_have_the_name_of_the_input() {
    let files = files(
        "block x module=total { at 0 0; arg s=fast; input own from=\"x.out\"; input other from=\"y.out\"; }
block y module=total { at 0 0; arg s=slow; input c param=level; }",
    );
    let (compiles, found) = report(&files);
    assert!(compiles, "{found:#?}");
    assert_eq!(
        found,
        [
            "top.nfgraph:9:44: info: [feedback info]: x.own reads x.out of the previous run",
            "top.nfgraph:9:68: info: [rate info]: x.other reads y.out at 1000 Hz from 100 Hz",
        ]
    );
    assert_eq!(
        lines(&files, "flat.nfnet", &["feedback", "rate"]),
        ["feedback own x.out", "rate other y.out slow 100 fast 1000"]
    );
    let computed = computed(&load(&files, "flat.nfproj").expect("project loads"));
    let x = HierarchicalName::new("x").expect("name is valid");
    for input in ["own", "other"] {
        let key = (x.clone(), input.to_owned());
        assert!(computed.quantities.contains_key(&key), "{input}");
        assert!(computed.transfers.contains_key(&key), "{input}");
    }
}

#[test]
fn a_wire_to_the_free_input_is_known_to_be_valid() {
    let project = load(&block("total", "input a from=\"time.t\";"), "flat.nfproj");
    let project = project.expect("project loads");
    let wiring = Wiring::of(&project, "top.nfgraph").expect("graph is in the project");
    let name = |text: &str| Name::new(text).expect("name is valid");
    let time = WireReference::Output {
        block: name("time"),
        output: name("t"),
    };
    let own = WireReference::Output {
        block: name("x"),
        output: name("out"),
    };
    let target = |input: &str| WireTarget::Input {
        block: name("x"),
        input: name(input),
    };
    assert!(wiring.targets(&time, &[]).contains(&target("b")));
    assert!(wiring.targets(&own, &[]).contains(&target("b")));
    assert!(!wiring.targets(&time, &[]).contains(&target("s")));
}

#[test]
fn a_netlist_gives_the_remaining_words() {
    let read = |lines: &str| {
        let text =
            format!("begin s 0.1\nsch fast 1\nvar k float 1\nvar b bool true\n{lines}\nend s\n");
        let clock = "module clock { doc \"C.\"; arg s kind=scheduler dir=out { doc \"S.\"; }; }\n";
        let catalog = catalog(&format!("{MODULES}{clock}"));
        texts(&check(
            file("main", &text),
            &PathMap::default(),
            Some(&catalog),
        ))
    };
    let clock = "mod - clock fast\n";
    for line in [
        "mod x total fast",
        "mod x total fast @k",
        "mod x total fast @k x.out @k",
        "mod x all fast @b",
        "mod x all fast @b x.out",
    ] {
        assert_eq!(read(&format!("{clock}{line}")), [""; 0], "{line}");
    }
    for (line, expected) in [
        ("mod x total", "[config error]: Args 2, need 3"),
        ("mod x all fast", "[config error]: Args 3, need 4"),
        ("mod x total fast @k -", "[link error]"),
        ("mod x total fast @k @b", "[link error]"),
        ("mod x total fast @k y.out", "[link error]"),
    ] {
        let found = read(&format!("{clock}{line}"));
        assert_eq!(found.len(), 1, "{line}: {found:#?}");
        assert!(found[0].contains(expected), "{line}: {found:#?}");
    }
}

#[test]
fn two_catalogs_agree_in_the_least_number() {
    let own = modules(MODULES);
    for (to, shown) in [
        ("list=0", " list=0"),
        ("optional=#true", " optional"),
        ("", ""),
    ] {
        let found = own.check_compatible(&modules(&replace(MODULES, "list=1", to)), ["all"]);
        assert_eq!(
            texts(&found),
            [format!(
                "lists.nfmod:11:9: error: [compatibility error]: Expected in link bool list=1 as argument 2 of all, found in link bool{shown}"
            )]
        );
    }
}
