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

//! Completion, also in text with errors.

mod common;

use common::core::{projects, symbols};
use common::{edit, example, firmware, flat, opened, text};
use nflsp::language::complete::{Completion, complete};
use nflsp::language::diagnostics::check;
use nflsp::language::edit::apply;
use nflsp::language::storage::Memory;

const SYMBOLS: &str = "/w/catalog/modules/m.nfsym";

fn items(memory: &Memory, path: &str, from: &str, to: &str) -> Vec<Completion> {
    let (state, cursor) = opened(memory, path, from, to);
    complete(&state, path, cursor)
}

fn labels(items: &[Completion]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

/// Checks that the labels are exactly the expected ones, in any order.
fn assert_labels(memory: &Memory, path: &str, from: &str, to: &str, expected: &[&str]) {
    let found = items(memory, path, from, to);
    let mut found = labels(&found);
    let mut expected = expected.to_vec();
    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(found, expected, "{to}");
}

/// Checks that the labels contain the expected ones.
fn assert_has(memory: &Memory, path: &str, from: &str, to: &str, expected: &[&str]) {
    let found = items(memory, path, from, to);
    for label in expected {
        assert!(
            labels(&found).contains(label),
            "{to}: {label} in {:?}",
            labels(&found)
        );
    }
}

#[test]
fn a_graph_suggests_names_of_every_kind() {
    let memory = flat();
    let path = "/w/top.nfgraph";
    let last = "arg count=3; }\n";
    let more = |text: &str| format!("{last}{text}");
    for (text, expected) in [
        (
            "|",
            &[
                "schedule", "param", "inport", "outport", "label", "block", "note", "doc",
            ][..],
        ),
        (
            "block a module=gain {\n  |",
            &["at", "size", "doc", "arg", "show", "input", "output"],
        ),
        // Only an instance of a graph binds params.
        (
            "block a graph=other {\n  |",
            &[
                "at", "size", "doc", "arg", "show", "param", "input", "output",
            ],
        ),
        (
            "block a module=gain { at 0 0; |",
            &["size", "doc", "arg", "show", "input", "output"],
        ),
        ("block a module=gain { arg |", &["s"]),
        ("block a module=gain { arg s=|", &["fast"]),
        // A schedule has a mark of its own in the drawing.
        ("block a module=gain { show |", &["in", "k"]),
        ("block a module=gain { show k |", &["in"]),
        ("block a module=gain { input |", &["in", "k"]),
        (
            "block a module=gain { input in from=\"time.t\"; input |",
            &["k"],
        ),
        (
            "block a module=gain { input in |",
            &["from", "param", "side"],
        ),
        (
            "block a module=gain { input in from=\"time.t\" |",
            &["side"],
        ),
        // An input that reads a param has neither a wire nor a port.
        ("block a module=gain { input in param=level |", &[]),
        ("block a module=gain { input in param=level { |", &[]),
        (
            "block a module=gain { input in from=\"time.t\" { |",
            &["via"],
        ),
        (
            "block a module=gain { input in from=\"time.t\" side=|",
            &["left", "right", "top", "bottom"],
        ),
        ("block a module=gain { output |", &["out"]),
        ("block a module=gain { output out side=top; output |", &[]),
        ("block a module=gain { output out |", &["side"]),
        (
            "block a module=gain { output out side=|",
            &["left", "right", "top", "bottom"],
        ),
        (
            "block a module=gain { input in from=|",
            &["a.out", "time.t", "scaled.out", "const.high"],
        ),
        (
            "block a module=gain { input in from=\"sc|\"; }",
            &["a.out", "time.t", "scaled.out", "const.high"],
        ),
        (
            "block a module=gain { input in from=\"sc|\n",
            &["a.out", "time.t", "scaled.out", "const.high"],
        ),
        ("block a module=gain { input in param=|", &["level"]),
        ("block a module=send { arg port=|", &["ser"]),
        ("block a module=every { arg flag=|", &["#true", "#false"]),
        ("block a module=every { arg real=|", &["0.5"]),
        ("block a |", &["module", "graph"]),
        ("block a module=gain |", &[]),
        ("param a type=|", &["float", "int", "bool"]),
        ("param a type=bool |", &["default"]),
        ("param a quantity=|", &["angle", "time", "1"]),
        (
            "block a { at 0 0 orient=|",
            &["right", "left", "up", "down"],
        ),
        ("// |", &[]),
    ] {
        assert_labels(&memory, path, last, &more(text), expected);
    }
    assert_has(
        &memory,
        path,
        last,
        &more("block a module=|"),
        &["gain", "clock", "every"],
    );
    assert_has(&memory, path, last, &more("block a module=ga|"), &["gain"]);
    assert_has(
        &memory,
        path,
        "module=gain",
        "module=g|ain",
        &["gain", "clock"],
    );
}

#[test]
fn suggestions_replace_the_word_and_compile() {
    let memory = flat();
    let path = "/w/top.nfgraph";
    for (from, to, label, expected) in [
        ("module=gain", "module=ga|", "gain", "module=gain"),
        (
            "from=\"scaled.out\"",
            "from=sca|",
            "scaled.out",
            "from=\"scaled.out\"",
        ),
        (
            "from=\"scaled.out\"",
            "from=\"sca|led.x\"",
            "scaled.out",
            "from=\"scaled.out\"",
        ),
        (
            "from=\"scaled.out\"",
            "from=\"|\"",
            "scaled.out",
            "from=\"scaled.out\"",
        ),
        ("arg count=3", "arg cou|=3", "count", "arg count=3"),
        (
            "arg count=3",
            "arg real=|0.1 count=3",
            "0.5",
            "arg real=0.5 count=3",
        ),
    ] {
        let (state, cursor) = opened(&memory, path, from, to);
        let items = complete(&state, path, cursor);
        let item = items.iter().find(|item| item.label == label);
        let mut item = item
            .unwrap_or_else(|| panic!("no {label} for {to}"))
            .clone();
        let document = state.document(path).expect("file is open");
        // The `=` is there already when a key is edited.
        if to.contains("cou|=") {
            item.edit.text.pop();
        }
        let result = apply(document.text(), &[item.edit]);
        assert!(result.contains(expected), "{to}: {result}");
        let state = state.with_texts([(path, result)]);
        assert!(check(&state).is_empty(), "{to}: {:?}", check(&state));
    }
}

#[test]
fn project_files_suggest_names_of_the_project() {
    let memory = flat();
    let hardware = "peripheral ser instance=uart2 pin_tx=pin_a02";
    let path = "/w/flat.nfhw";
    assert_labels(&memory, path, hardware, "peripheral |", &["ser"]);
    assert_labels(
        &memory,
        path,
        hardware,
        "peripheral ser instance=uart2 |",
        &["pin_tx", "dma_tx"],
    );
    assert_labels(
        &memory,
        path,
        hardware,
        "peripheral ser instance=uart2 pin_tx=|",
        &["pin_none", "pin_a02"],
    );
    assert_has(
        &memory,
        path,
        hardware,
        "peripheral ser instance=|",
        &["uart1", "gpio_a00"],
    );
    // The members of the family that the chip lacks are not offered.
    let mut limited = flat();
    edit(
        &mut limited,
        "/w/catalog/hw/fam.nfchip",
        "with pin a b c",
        "with pin a members=2\n    with pin b c",
    );
    let slot = "peripheral ser instance=uart2 pin_tx=|";
    assert_labels(&limited, path, hardware, slot, &["pin_none"]);
    let instances = items(&limited, path, hardware, "peripheral ser instance=|");
    let instances = labels(&instances);
    assert!(instances.contains(&"gpio_a01") && !instances.contains(&"gpio_a02"));
    let end = "variables \"b.nfvars\"\n";
    let path = "/w/flat.nfproj";
    let more = |text: &str| format!("{end}{text}");
    assert_labels(&memory, path, end, &more("top |"), &["top.nfgraph"]);
    assert_labels(
        &memory,
        path,
        end,
        &more("variables \"|"),
        &["a.nfvars", "b.nfvars"],
    );
    assert_labels(&memory, path, end, &more("graph x |"), &["top.nfgraph"]);
    assert_labels(
        &memory,
        path,
        end,
        &more("library x |"),
        &["path", "version"],
    );
    assert_labels(&memory, path, end, &more("ai default=|"), &["read", "edit"]);
    let files = [
        "a.nfvars",
        "b.nfvars",
        "catalog/board.nfboard",
        "catalog/catalog.nfcat",
        "catalog/hw/fam.nfchip",
        "catalog/hw/types.nfperiph",
        "catalog/int/boot.nfnet",
        "catalog/int/defaults.nfnet",
        "catalog/modules/m.nfmod",
        "catalog/units.nfunits",
        "flat.nfhw",
        "top.nfgraph",
    ];
    assert_labels(&memory, path, end, &more("ai { lock |"), &files);
    let files = [&files[..], &["flat.nfproj"]].concat();
    assert_labels(&memory, path, end, &more("ai { level |"), &files);
    let stage = more("output dir=\"/ext/nf\" { stage a { include clock |");
    let blocks = ["time", "scaled", "view", "port", "const"];
    assert_labels(&memory, path, end, &stage, &blocks);

    let path = "/w/a.nfvars";
    let header = "nodeflight-vars version=1\n";
    let more = |text: &str| format!("{header}{text}");
    assert_labels(&memory, path, header, "|", &["nodeflight-vars version=1"]);
    assert_labels(&memory, path, header, &more("|"), &["value"]);
    assert_labels(&memory, path, header, &more("value |"), &["level"]);
    assert_labels(&memory, path, header, &more("value level |"), &["2"]);
}

/// `lock` and `level` name input files, those of libraries and of the catalog included.
#[test]
fn the_ai_node_suggests_the_input_files() {
    let files = projects::project("bench-lib");
    let project = projects::load(&files, "bench-lib.nfproj").expect("project loads");
    let inputs = project.inputs().map(|file| file.name.as_str());
    let inputs: Vec<&str> = inputs.collect();
    assert!(inputs.contains(&"lib/nf-wave/wave.nflib"));
    // The symbols are no input.
    assert!(files.contains_key("catalog/modules/arithmetic.nfsym"));
    let memory = example("bench-lib");
    let path = "/w/bench-lib.nfproj";
    let from = "level \"system.nfgraph\" edit";
    assert_labels(&memory, path, from, "level |", &inputs);
    let is_other = |path: &&str| *path != "bench-lib.nfproj";
    let others: Vec<&str> = inputs.into_iter().filter(is_other).collect();
    assert_labels(&memory, path, from, "lock |", &others);
}

#[test]
fn instances_of_graphs_suggest_their_ports() {
    let memory = example("bench-lib");
    let path = "/w/system.nfgraph";
    let from = "arg loop=slow";
    assert_labels(&memory, path, from, "arg |", &["loop"]);
    assert_labels(&memory, path, from, "arg loop=|", &["fast", "slow"]);
    assert_labels(&memory, path, from, "param |", &["amp", "offset", "omega"]);
    assert_labels(&memory, path, from, "output |", &["out"]);
    assert_has(
        &memory,
        path,
        from,
        "input in from=|",
        &["gen.out", "lp.out"],
    );
    assert_has(
        &memory,
        path,
        "graph=\"wave/sine_gen\"",
        "graph=|",
        &["wave/sine_gen", "wave/lowpass1"],
    );
    let values = text(&memory, "/w/variables.nfvars");
    let last = values.lines().last().expect("file has lines");
    assert_has(
        &memory,
        "/w/variables.nfvars",
        last,
        "value |",
        &["gen/amp", "lp/gain"],
    );
    // An item with a `/` is no bare word.
    let items = items(&memory, "/w/variables.nfvars", last, "value |");
    let item = items.iter().find(|item| item.label == "gen/amp");
    assert_eq!(item.expect("param is suggested").edit.text, "\"gen/amp\"");
}

#[test]
fn a_netlist_suggests_the_words_of_its_load() {
    let memory = firmware();
    let path = "/fw/deployments/nucleo-f722ze/boot.nfnet";
    let end = "end boot\n";
    let more = |text: &str| format!("sch fast 3\nsch slow 2\n{text}\n{end}");
    for (text, expected) in [
        (
            "|",
            &["begin", "end", "per", "mod", "sch", "var", "inc"][..],
        ),
        ("m|", &["begin", "end", "per", "mod", "sch", "var", "inc"]),
        ("end |", &["boot"]),
        ("mod |", &["-"]),
        ("mod - stdout |", &["uart_st", "ser_usb", "usb_log"]),
        ("mod x sdcard sdcard_spi |", &["sdcard_cs"]),
        ("mod x int_f |", &["fast", "slow"]),
        ("mod x int_f fast |", &["x.out", "@test_kp"]),
        ("mod x int_f fast @te|st_kp", &["x.out", "@test_kp"]),
        (
            "mod x int_f fast x|\nmod y int_f fast @test_kp",
            &["x.out", "y.out", "@test_kp"],
        ),
        (
            "per x uart3 |",
            &["pin_none", "pin_b10", "pin_c10", "pin_d08"],
        ),
        ("var x |", &["float", "int", "bool"]),
        ("var x bool |", &["true", "false"]),
        ("# mod |", &[]),
    ] {
        assert_labels(&memory, path, end, &more(text), expected);
    }
    assert_has(
        &memory,
        path,
        end,
        &more("mod x |"),
        &["int_f", "servo", "sch_timer"],
    );
    assert_has(
        &memory,
        path,
        end,
        &more("per x |"),
        &["uart3", "gpio_a00", "spi1"],
    );
    // At the end of a file without a newline.
    assert_has(
        &memory,
        path,
        "inc /ext/nf/main.nfnet\n",
        "inc |",
        &["/int/defaults.nfnet"],
    );
}

#[test]
fn description_files_suggest_their_words() {
    let memory = firmware();
    let path = "/fw/src/fundamentals/math/calculus.nfmod";
    let first = "module int_f {";
    let more = |text: &str| format!("module x {{ {text}\n}}\n{first}");
    for (text, expected) in [
        (
            "|",
            &["doc", "class", "warning", "symbol", "arg", "output"][..],
        ),
        ("class |", &["dangerous"]),
        ("warning |", &[]),
        (
            "arg a kind=link type=|",
            &["float", "int", "bool", "arming", "heartbeat"],
        ),
        ("arg a kind=const type=|", &["float", "int", "bool"]),
        (
            "arg a kind=link type=arming |",
            &["downsample", "list", "optional"],
        ),
        ("arg a kind=link type=bool list=|", &["0", "1"]),
        ("arg a kind=link type=bool list=1 |", &["downsample"]),
        (
            "arg a kind=link type=bool optional=#true |",
            &["downsample"],
        ),
        (
            "arg a kind=link type=bool downsample=|",
            &["#true", "#false"],
        ),
        ("output o type=arming |", &[]),
        (
            "arg a |",
            &["kind", "type", "quantity", "unit", "min", "max", "optional"],
        ),
        (
            "arg a kind=|",
            &["peripheral", "scheduler", "link", "const", "string"],
        ),
        ("arg a kind=peripheral |", &["type", "optional"]),
        (
            "arg a kind=peripheral type=pwm |",
            &["rate", "factor", "mode", "optional"],
        ),
        ("arg a kind=peripheral type=gpio |", &["edge", "optional"]),
        ("arg a kind=peripheral type=pwm mode=|", &["capture"]),
        (
            "arg a kind=scheduler |",
            &["dir", "rate", "any_stage", "optional"],
        ),
        ("arg a kind=scheduler dir=out |", &["rate", "optional"]),
        ("arg a kind=scheduler dir=in |", &["any_stage", "optional"]),
        ("arg a kind=scheduler dir=|", &["in", "out"]),
        ("arg a kind=string |", &["instance", "optional"]),
        ("arg a kind=string instance=m |", &[]),
        ("arg a kind=const type=bool |", &["default", "optional"]),
        (
            "output o type=|",
            &["float", "int", "bool", "arming", "heartbeat"],
        ),
        (
            "output o type=float quantity=\"|",
            &[
                "time",
                "temperature",
                "angle",
                "acceleration",
                "1",
                "bandpass_coef",
                "highpass_coef",
                "lowpass2_coef",
                "lowpass_coef",
                "notch_coef",
            ],
        ),
    ] {
        assert_labels(&memory, path, first, &more(text), expected);
    }
    let path = "/fw/src/target/stm32f/f7/stm32f7xx.nfchip";
    let family = "    gpio\n";
    let more = |text: &str| format!("{family}{text}");
    assert_has(
        &memory,
        path,
        family,
        &more("    |"),
        &["uart", "spi", "usb_vcp"],
    );
    // Each family describes its own `uart`, and the completion takes the first.
    let mut stm32 = memory.clone();
    for family in ["nrf52", "rp2350", "native"] {
        let directory = format!("/fw/src/target/{family}/");
        stm32.retain(|path, _| !path.starts_with(&directory));
    }
    let slots = ["pin_tx", "pin_rx", "dma_tx", "dma_rx"];
    assert_labels(&stm32, path, family, &more("uart u U 1 { |"), &slots);
    assert_has(
        &memory,
        path,
        family,
        &more("uart u U 1 { pin_tx |"),
        &["pin_a09", "af"],
    );
    assert_has(&memory, path, family, &more("pin |"), &["name"]);
    assert_has(&memory, path, family, &more("dma |"), &["name", "channels"]);
    let flash = r#"sectors="16K*4 64K 128K*3""#;
    let chip = "/fw/src/target/stm32f/f7/stm32f7xx.nfchip";
    assert_has(&memory, chip, flash, &format!("{flash} |"), &["l1conf"]);
    let more = |text: &str| format!("{flash}\n    {text}");
    assert_labels(&memory, chip, flash, &more("with pin a |"), &["members"]);
    assert_labels(&memory, chip, flash, &more("with dma 1 2 |"), &["members"]);
    for text in [
        "with pin |",
        "with gpio a |",
        "with pin a members=4 |",
        "with pin a members=|",
    ] {
        assert_labels(&memory, chip, flash, &more(text), &[]);
    }
    let path = "/fw/deployments/nucleo-f722ze/board.nfboard";
    assert_has(
        &memory,
        path,
        "target \"stm32f722xe\"",
        "target |",
        &["stm32f722xe"],
    );
}

#[test]
fn symbol_files_suggest_their_words() {
    let mut memory = flat();
    memory.extend([(SYMBOLS.to_owned(), symbols::SYMBOLS.into())]);
    let first = "symbol product width=40 height=40 {";
    let more = |text: &str| format!("symbol x {{ {text}\n}}\n{first}");
    for (text, expected) in [
        (
            "|",
            &[
                "circle",
                "rectangle",
                "polygon",
                "path",
                "bubble",
                "origin",
                "line",
                "curve",
                "text",
                "param-name",
                "port",
            ][..],
        ),
        ("path 0 0 { |", &["line", "curve"]),
        ("circle 0 0 |", &["radius"]),
        ("bubble 0 |", &["radius"]),
        ("port a |", &["text", "side"]),
        ("port a side=|", &["left", "right", "top", "bottom"]),
        ("line |", &[]),
    ] {
        assert_labels(&memory, SYMBOLS, first, &more(text), expected);
    }
    let new = format!("symbol x |\n{first}");
    assert_labels(
        &memory,
        SYMBOLS,
        first,
        &new,
        &["width", "height", "stretch"],
    );
    let new = format!("symbol x stretch=|\n{first}");
    assert_labels(&memory, SYMBOLS, first, &new, &["#true", "#false"]);

    // A module names the symbols of the file beside its own.
    let modules = "/w/catalog/modules/m.nfmod";
    let doc = "doc \"Sum.\"";
    let names = ["product", "amplifier", "sum", "when"];
    assert_labels(&memory, modules, doc, "symbol |", &names);
    assert_labels(&memory, modules, doc, "symbol sum |", &["when"]);
    assert_labels(&memory, modules, doc, "symbol sum when=|", &["param"]);
    memory.remove(SYMBOLS);
    assert_labels(&memory, modules, doc, "symbol |", &["when"]);
}
