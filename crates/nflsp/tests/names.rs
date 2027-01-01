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

//! Hover, definitions, references, hints, tokens and the outline.

mod common;

use common::{add, cursor, example, firmware, flat, opened, shown, snapshot, text, tree};
use nf_core::Span;
use nflsp::language::diagnostics::check;
use nflsp::language::hint::{Side, hints};
use nflsp::language::hover::hover;
use nflsp::language::navigate::{definition, highlights, references};
use nflsp::language::outline::{Item, outline};
use nflsp::language::storage::Memory;
use nflsp::language::symbol::Role;
use nflsp::language::tokens::{WordKind, tokens};

const BOOT: &str = "/fw/deployments/nucleo-f722ze/boot.nfnet";

fn hovered(memory: &Memory, path: &str, pattern: &str) -> String {
    let state = snapshot(memory);
    let hover = hover(&state, path, cursor(memory, path, pattern));
    hover
        .unwrap_or_else(|| panic!("no hover at {pattern}"))
        .text
}

fn defined(memory: &Memory, path: &str, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    shown(
        &state,
        &definition(&state, path, cursor(memory, path, pattern)),
    )
}

fn used(memory: &Memory, path: &str, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    shown(
        &state,
        &references(&state, path, cursor(memory, path, pattern), true),
    )
}

#[test]
fn a_hover_has_documentation_and_computed_values() {
    let memory = flat();
    let graph = "/w/top.nfgraph";
    for (pattern, parts) in [
        (
            "module=ga|in",
            &[
                "**module** `gain`",
                "Product.",
                "`in`: link float x",
                "output `out`: float x*y",
            ][..],
        ),
        (
            "from=\"time.|t",
            &["**output** `elapsed.t`", "float time [s]", "T."],
        ),
        (
            "from=\"ti|me.t",
            &[
                "**block** `time`",
                "runs as number 1 of `fast`",
                "`elapsed`",
            ],
        ),
        (
            "s=f|ast",
            &["**schedule** `fast`", "priority 4", "rate 1000 Hz"],
        ),
        (
            "param=l|evel",
            &["**param** `level`", "float", "default 2", "min 0", "max 10"],
        ),
        (
            "coun|t=3",
            &[
                "**argument** `every.count`",
                "const int 1, range 1 to 10",
                "Count.",
            ],
        ),
        ("port=s|er", &["**peripheral** `ser`", "instance `uart2`"]),
    ] {
        let found = hovered(&memory, graph, pattern);
        for part in parts {
            assert!(found.contains(part), "{pattern}: {part} in {found}");
        }
    }
    // The value of the last variables file counts.
    let mut memory = memory;
    for (file, value) in [("a", 3), ("b", 4)] {
        let values = format!("nodeflight-vars version=1\nvalue level {value}\n");
        memory.insert(format!("/w/{file}.nfvars"), values.into_bytes());
    }
    assert!(hovered(&memory, "/w/a.nfvars", "value l|evel").contains("value 4"));
    let found = hovered(&memory, "/w/flat.nfhw", "ua|rt2");
    assert!(found.contains("`pin_tx`: pin_none, pin_a02"), "{found}");
    let found = hovered(&memory, "/w/flat.nfhw", "pin_t|x");
    assert!(found.contains("**slot** `uart.pin_tx`"), "{found}");
}

/// Small design whose block `scaled` has ports on sides of their own.
fn with_sides() -> Memory {
    let mut memory = flat();
    let graph = text(&memory, "/w/top.nfgraph").replace(
        "input in from=\"time.t\"; input k param=level;",
        "input in side=top from=\"time.t\"; input k param=level; output out side=bottom;",
    );
    memory.insert("/w/top.nfgraph".to_owned(), graph.into_bytes());
    memory
}

#[test]
fn outputs_and_sides_have_a_hover() {
    let memory = with_sides();
    let graph = "/w/top.nfgraph";
    let found = hovered(&memory, graph, "output o|ut side");
    assert!(
        found.contains("**output** `gain.out`\n\nfloat x*y"),
        "{found}"
    );
    for pattern in ["out si|de=bottom", "out side=bot|tom"] {
        let found = hovered(&memory, graph, pattern);
        assert_eq!(found, "**side** `bottom`\n\nof output `out`");
    }
    let found = hovered(&memory, graph, "in sid|e=top");
    assert_eq!(found, "**side** `top`\n\nof input `in`");
    // The orientation turns the side.
    let (state, at) = opened(
        &memory,
        graph,
        "module=gain { at 0 0; arg s=fast; input in side=top",
        "module=gain { at 0 0 orient=down; arg s=fast; input in side=t|op",
    );
    let found = hover(&state, graph, at).expect("side has a hover");
    assert_eq!(
        found.text,
        "**side** `top`\n\nof input `in`, drawn on the left with orientation down"
    );
    let state = snapshot(&memory);
    for pattern in ["out|put out", "input in fr|om=\"scaled"] {
        assert_eq!(hover(&state, graph, cursor(&memory, graph, pattern)), None);
    }
}

#[test]
fn an_output_node_leads_to_the_output() {
    let memory = with_sides();
    let graph = "/w/top.nfgraph";
    let module = defined(&memory, graph, "output o|ut side");
    assert_eq!(module, defined(&memory, graph, "from=\"scaled.o|ut"));
    assert!(module[0].ends_with(" out"), "{module:?}");
    let node = "/w/top.nfgraph:6:109 out".to_owned();
    let uses = used(&memory, graph, "from=\"scaled.o|ut");
    assert!(uses.contains(&node), "{uses:?}");

    let mut memory = example("bench-lib");
    let system = text(&memory, "/w/system.nfgraph");
    let system = system.replace("arg loop=slow", "arg loop=slow\n    output out side=top");
    memory.insert("/w/system.nfgraph".to_owned(), system.into_bytes());
    let found = defined(&memory, "/w/system.nfgraph", "output o|ut side");
    assert_eq!(found, ["/w/lib/nf-wave/sine_gen.nfgraph:17:9 out"]);
}

#[test]
fn a_hover_in_a_netlist_tells_the_argument() {
    let memory = firmware();
    for (pattern, parts) in [
        ("- nfc|p", &["**module** `nfcp`"][..]),
        (
            "@nfcp_|lock",
            &[
                "**parameter** `nfcp_lock`",
                "value false",
                "`nfcp.prohibit_write`",
            ],
        ),
        (
            "stdout uart|_st",
            &["**tag** `uart_st`", "`uart3 pin_d08", "`stdout.serial`"],
        ),
        ("uart3 pin|_d08", &["**slot** `uart.pin_tx`", "TX pin"]),
        ("usb_msc in|t", &["**argument** `usb_msc.disk`"]),
        ("var test|_kp", &["float, value 0.5, range 0 to 2"]),
    ] {
        let found = hovered(&memory, BOOT, pattern);
        for part in parts {
            assert!(found.contains(part), "{pattern}: {part} in {found}");
        }
    }
    // Each family describes its own `uart`.
    for (chip, family) in [
        ("nrf52/nrf52", "nRF52"),
        ("rp2350/rp2350", "RP2350"),
        ("stm32f/f7/stm32f7xx", "STM32"),
    ] {
        let found = hovered(
            &memory,
            &format!("/fw/src/target/{chip}.nfchip"),
            " ua|rt uart",
        );
        assert!(found.contains(&format!("of the {family}")), "{found}");
    }
    let mut memory = example("bench");
    add(&mut memory, "/w/build", tree("examples/bench/build"));
    let found = hovered(&memory, "/w/build/bench.nfnet", "sch sl|ow");
    assert!(found.contains("rate 100 Hz"), "{found}");
    let netlist = text(&memory, "/w/build/bench.nfnet").replace("fast slow 10", "fast slow 4");
    memory.insert("/w/build/bench.nfnet".to_owned(), netlist.into_bytes());
    let found = hovered(&memory, "/w/build/bench.nfnet", "sch sl|ow");
    assert!(found.contains("rate 250 Hz"), "{found}");
    let units = hovered(
        &firmware(),
        "/fw/src/fundamentals/math/calculus.nfmod",
        "x*ti|me",
    );
    assert!(units.contains("unit s"), "{units}");
}

#[test]
fn a_hover_has_the_marks_of_a_module() {
    let path = "/w/catalog/modules/m.nfmod";
    let mut memory = flat();
    let mut change = |path: &str, from: &str, to: &str| {
        let changed = text(&memory, path).replace(from, to);
        memory.insert(path.to_owned(), changed.into_bytes());
    };
    change(
        path,
        "kind=link type=float quantity=\"x\" {",
        "kind=link type=float quantity=\"x\" downsample=#true {",
    );
    change(path, "dir=out {", "dir=out rate=111.1 {");
    let graph = "/w/top.nfgraph";
    for (pattern, part) in [
        ("module=clo|ck", "`s`: schedule out, 111.1 Hz"),
        ("module=sh|ow", "`in`: link float x, downsample"),
        // The constant of `clock` is no longer the rate.
        ("schedule fa|st", "rate 111.1 Hz"),
    ] {
        let found = hovered(&memory, graph, pattern);
        assert!(found.contains(part), "{pattern}: {part} in {found}");
    }

    let mut memory = example("bench");
    add(&mut memory, "/w/build", tree("examples/bench/build"));
    let (path, timer) = ("/w/catalog/modules/sch_timer.nfmod", "dir=out");
    let changed = text(&memory, path).replace(timer, "dir=out rate=8000");
    memory.insert(path.to_owned(), changed.into_bytes());
    let found = hovered(&memory, "/w/build/bench.nfnet", "sch fa|st");
    assert!(found.contains("rate 8000 Hz"), "{found}");
}

#[test]
fn a_name_leads_to_its_definition() {
    let mut memory = example("bench-lib");
    add(&mut memory, "/fw", tree("firmware"));
    add(&mut memory, "/fw/cards", tree("cards"));
    let graph = "/w/system.nfgraph";
    let values = "/w/variables.nfvars";
    let card = "/fw/cards/nucleo-f746zg/ext/nf/main.nfnet";
    let library = "/w/lib/nf-wave";
    for (path, pattern, expected) in [
        (
            graph,
            "from=\"ge|n.out",
            "/w/system.nfgraph:17:7 gen".to_owned(),
        ),
        (
            graph,
            "from=\"gen.o|ut",
            format!("{library}/sine_gen.nfgraph:17:9 out"),
        ),
        (
            graph,
            "graph=\"wa|ve",
            format!("{library}/sine_gen.nfgraph:1:1"),
        ),
        (
            graph,
            "arg lo|op",
            format!("{library}/sine_gen.nfgraph:5:10 loop"),
        ),
        (
            graph,
            "timer=bench|_tim",
            "/w/bench.nfhw:5:12 bench_tim".to_owned(),
        ),
        (
            graph,
            "module=print|_f",
            "/w/catalog/modules/print.nfmod:4:8 print_f".to_owned(),
        ),
        (
            values,
            "gen/|amp",
            format!("{library}/sine_gen.nfgraph:11:7 amp"),
        ),
        (values, "g|en/amp", "/w/system.nfgraph:17:7 gen".to_owned()),
        (
            "/w/bench-lib.nfproj",
            "top \"sys|tem",
            "/w/system.nfgraph:1:1".to_owned(),
        ),
        (
            "/w/bench-lib.nfproj",
            "library wa|ve path",
            format!("{library}/wave.nflib:1:1"),
        ),
        (BOOT, "@nfcp_|lock", format!("{BOOT}:22:5 nfcp_lock")),
        (BOOT, "stdout uart|_st", format!("{BOOT}:15:5 uart_st")),
        (
            BOOT,
            "- std|out",
            "/fw/src/common/stdout/stdout.nfmod:4:8 stdout".to_owned(),
        ),
        (
            card,
            "/ext/nf/b|ench",
            card.replace("main", "bench") + ":1:1",
        ),
    ] {
        // The line of the catalog files is not a part of the test.
        let place = |text: &str| -> String {
            let (path, rest) = text.split_once(':').expect("place has a path");
            let name = rest.split_once(' ').map_or("", |(_, name)| name);
            format!("{path} {name}")
        };
        let found = defined(&memory, path, pattern);
        assert_eq!(found.len(), 1, "{pattern}: {found:?}");
        if expected.contains("/w/catalog/")
            || expected.contains("/lib/")
            || expected.contains("src/")
        {
            assert_eq!(place(&found[0]), place(&expected), "{pattern}");
        } else {
            assert_eq!(found[0], expected, "{pattern}");
        }
    }
}

#[test]
fn links_lead_across_the_files_of_a_load() {
    let mut memory = Memory::new();
    for (path, text) in [
        (
            "main.nfnet",
            "inc /ext/nf/vars.nfnet\ninc /ext/nf/app.nfnet\n",
        ),
        ("vars.nfnet", "begin vars 0.1\nvar kp float 1\nend vars\n"),
        (
            "app.nfnet",
            "begin app 0.1\nsch s 1\nmod gen m - s @kp 5 t\nmod out m - s gen.o 5 t\nend app\n",
        ),
    ] {
        memory.insert(format!("/w/card/ext/nf/{path}"), text.as_bytes().to_vec());
    }
    let units = common::core::descriptions::UNITS.as_bytes().to_vec();
    memory.insert("/w/d/u.nfunits".to_owned(), units);
    let modules = common::core::descriptions::MODULES.as_bytes().to_vec();
    memory.insert("/w/d/m.nfmod".to_owned(), modules);
    let app = "/w/card/ext/nf/app.nfnet";
    assert_eq!(
        defined(&memory, app, "@k|p"),
        ["/w/card/ext/nf/vars.nfnet:2:5 kp"]
    );
    assert_eq!(
        defined(&memory, app, "ge|n.o"),
        ["/w/card/ext/nf/app.nfnet:3:5 gen"]
    );
    assert_eq!(defined(&memory, app, "gen.|o"), ["/w/d/m.nfmod:19:12 o"]);
    let expected = [
        "/w/card/ext/nf/app.nfnet:3:16 kp",
        "/w/card/ext/nf/vars.nfnet:2:5 kp",
    ];
    assert_eq!(
        used(&memory, "/w/card/ext/nf/vars.nfnet", "var k|p"),
        expected
    );
    // A module leads to its users.
    let expected = [
        "/w/card/ext/nf/app.nfnet:3:9 m",
        "/w/card/ext/nf/app.nfnet:4:9 m",
        "/w/d/m.nfmod:2:8 m",
    ];
    assert_eq!(used(&memory, "/w/d/m.nfmod", "module |m "), expected);
}

#[test]
fn each_family_has_its_own_peripheral_types() {
    let memory = firmware();
    let target = |rest: &str| format!("/fw/src/target/{rest}");
    let families = [
        ("nrf52", "nrf52/nrf52.nfchip"),
        ("rp2350", "rp2350/rp2350.nfchip"),
        ("stm32f", "stm32f/f7/stm32f7xx.nfchip"),
    ];
    for (family, chip) in families {
        let types = target(&format!("{family}/peripheral/uart.nfperiph"));
        let is_type = |place: &String| place.starts_with(&types);
        for pattern in [" ua|rt uart", "pin_|tx pin_", "with ua|rt"] {
            let found = defined(&memory, &target(chip), pattern);
            assert!(found.len() == 1 && is_type(&found[0]), "{chip}: {found:?}");
        }

        // From both ends, the references are in the directory of the family only.
        for (path, pattern) in [
            (target(chip), " ua|rt uart"),
            (types.clone(), "peripheral ua|rt"),
            (types.clone(), "arg pin_|tx"),
        ] {
            let found = used(&memory, &path, pattern);
            let of_chip = target(chip);
            assert_eq!(found.iter().filter(|p| is_type(p)).count(), 1, "{found:?}");
            assert!(found.iter().any(|p| p.starts_with(&of_chip)), "{found:?}");
            let own = target(&format!("{family}/"));
            let foreign = found
                .iter()
                .find(|p| p.starts_with("/fw/src/target/") && !p.starts_with(&own));
            assert_eq!(foreign, None, "{path}: {pattern}");
        }
    }

    // A netlist uses the types of its target.
    let found = used(
        &memory,
        &target("stm32f/peripheral/uart.nfperiph"),
        "arg pin_|tx",
    );
    assert!(found.iter().any(|p| p.starts_with(BOOT)), "{found:?}");
    let other = "/fw/deployments/nrf52840-dk/";
    assert!(!found.iter().any(|p| p.starts_with(other)), "{found:?}");
}

#[test]
fn references_include_other_files() {
    let memory = flat();
    let expected = ["/w/flat.nfhw:2:12 ser", "/w/top.nfgraph:8:43 ser"];
    assert_eq!(used(&memory, "/w/flat.nfhw", "peripheral s|er"), expected);
    let found = used(&memory, "/w/catalog/modules/m.nfmod", "module ga|in");
    assert_eq!(
        found,
        [
            "/w/catalog/modules/m.nfmod:24:8 gain",
            "/w/top.nfgraph:6:21 gain"
        ]
    );
    let state = snapshot(&memory);
    let at = cursor(&memory, "/w/top.nfgraph", "param le|vel");
    let roles: Vec<Role> = highlights(&state, "/w/top.nfgraph", at)
        .into_iter()
        .map(|(_, role)| role)
        .collect();
    assert_eq!(roles, [Role::Definition, Role::Reference]);
}

/// Returns a line of a file with its hints in brackets.
fn hinted(memory: &Memory, path: &str, line: &str) -> String {
    let state = snapshot(memory);
    let text = text(memory, path);
    let start = text.find(line).unwrap_or_else(|| panic!("no {line}"));
    let range = Span {
        start,
        end: start + line.len(),
    };
    let mut result = line.to_owned();
    for hint in hints(&state, path, range).iter().rev() {
        let label = match hint.side {
            Side::Before => format!("[{}]", hint.label),
            Side::After => format!("[={}]", hint.label),
        };
        result.insert_str(hint.offset - start, &label);
    }
    result
}

#[test]
fn hints_name_arguments_and_show_computed_values() {
    let memory = firmware();
    for (line, expected) in [
        (
            "per uart_st uart3 pin_d08 pin_none dma_1_4 dma_none",
            "per uart_st uart3 [pin_tx:]pin_d08 [pin_rx:]pin_none [dma_tx:]dma_1_4 [dma_rx:]dma_none",
        ),
        (
            "mod - nfcp ser_usb @nfcp_lock",
            "mod - nfcp [serial:]ser_usb [prohibit_write:]@nfcp_lock",
        ),
        ("var nfcp_lock bool false", "var nfcp_lock bool false"),
    ] {
        assert_eq!(hinted(&memory, BOOT, line), expected);
    }
    let memory = flat();
    let line = "block scaled module=gain { at 0 0; arg s=fast; input in from=\"time.t\"; input k param=level; }";
    let expected = "block scaled[=fast #2] module=gain { at 0 0; arg s=fast; input in from=\"time.t\"[=time [s]]; input k param=level[=1]; }";
    assert_eq!(hinted(&memory, "/w/top.nfgraph", line), expected);
}

#[test]
fn hints_survive_an_error_of_a_quantity() {
    let memory = flat();
    // `wait` reads a time, and `scaled.out` is a time by its inputs.
    let to = "block other module=wait { at 0 0; arg s=fast; input t param=level; }\nblock port";
    let (state, _) = opened(&memory, "/w/top.nfgraph", "block port", to);
    let all = Span {
        start: 0,
        end: usize::MAX,
    };
    let found = hints(&state, "/w/top.nfgraph", all);
    let labels: Vec<&str> = found.iter().map(|hint| hint.label.as_str()).collect();
    assert!(
        labels.iter().filter(|label| **label == "time [s]").count() >= 3,
        "{labels:?}"
    );
}

#[test]
fn words_have_kinds() {
    let kinds = |memory: &Memory, path: &str, line: &str| -> Vec<(String, WordKind)> {
        let state = snapshot(memory);
        let document = state.document(path).expect("file exists");
        let start = document.text().find(line).expect("line exists");
        let tokens = tokens(&state, &document).into_iter();
        let inside = tokens.filter(|t| t.span.start >= start && t.span.end <= start + line.len());
        inside
            .map(|t| (document.slice(t.span).to_owned(), t.kind))
            .collect()
    };
    let check = |found: Vec<(String, WordKind)>, expected: &[(&str, WordKind)]| {
        let found: Vec<_> = found
            .iter()
            .map(|(text, kind)| (text.as_str(), *kind))
            .collect();
        assert_eq!(found, expected);
    };
    let memory = flat();
    check(
        kinds(
            &memory,
            "/w/top.nfgraph",
            "arg s=fast; input in from=\"time.t\"; input k param=level",
        ),
        &[
            ("arg", WordKind::Keyword),
            ("s", WordKind::Property),
            ("fast", WordKind::Schedule),
            ("input", WordKind::Keyword),
            ("in", WordKind::Property),
            ("from", WordKind::Property),
            ("\"", WordKind::String),
            ("time", WordKind::Block),
            (".", WordKind::String),
            ("t", WordKind::Property),
            ("\"", WordKind::String),
            ("input", WordKind::Keyword),
            ("k", WordKind::Property),
            ("param", WordKind::Property),
            ("level", WordKind::Param),
        ],
    );
    let memory = with_sides();
    check(
        kinds(&memory, "/w/top.nfgraph", "output out side=bottom"),
        &[
            ("output", WordKind::Keyword),
            ("out", WordKind::Property),
            ("side", WordKind::Property),
            ("bottom", WordKind::Constant),
        ],
    );
    let memory = firmware();
    check(
        kinds(
            &memory,
            BOOT,
            "var test_kp float 0.5 0 2\nmod - nfcp ser_usb @nfcp_lock",
        ),
        &[
            ("var", WordKind::Keyword),
            ("test_kp", WordKind::Param),
            ("float", WordKind::Type),
            ("0.5", WordKind::Number),
            ("0", WordKind::Number),
            ("2", WordKind::Number),
            ("mod", WordKind::Keyword),
            ("-", WordKind::Constant),
            ("nfcp", WordKind::Type),
            ("ser_usb", WordKind::Peripheral),
            ("@", WordKind::Constant),
            ("nfcp_lock", WordKind::Param),
        ],
    );
    // The tokens of every file are in order and within lines.
    let mut all = memory;
    all.extend(example("bench-lib"));
    let state = snapshot(&all);
    for path in all.keys() {
        let document = state.document(path).expect("file exists");
        let mut end = 0;
        for token in tokens(&state, &document) {
            assert!(
                end <= token.span.start && token.span.start < token.span.end,
                "{path}"
            );
            assert!(!document.slice(token.span).contains('\n'), "{path}");
            end = token.span.end;
        }
    }
}

#[test]
fn the_outline_lists_named_items() {
    let memory = firmware();
    let state = snapshot(&memory);
    let items = |path: &str| outline(&state.document(path).expect("file exists"));
    let names = |items: &[Item]| -> Vec<String> {
        items
            .iter()
            .map(|item| format!("{} {}", item.kind, item.name))
            .collect()
    };
    let boot = items(BOOT);
    assert_eq!(
        names(&boot),
        ["begin boot", "begin board", "inc /ext/nf/main.nfnet"]
    );
    let inner = names(&boot[0].items);
    assert!(
        inner.starts_with(&["per uart_st".to_owned(), "mod stdout".to_owned()]),
        "{inner:?}"
    );
    let modules = items("/fw/src/fundamentals/math/calculus.nfmod");
    assert_eq!(names(&modules)[..2], ["module int_f", "module int_wrap_f"]);
    assert_eq!(
        names(&modules[0].items),
        ["arg schedule", "arg in", "output out"]
    );
}

#[test]
fn hints_show_the_quantity_that_a_free_output_takes() {
    let mut memory = Memory::new();
    add(&mut memory, "/w", tree("free"));
    let path = "/w/top.nfgraph";
    // The wires give the quantity of the first two, and leave the last one open.
    for (line, expected) in [
        (
            "input time from=\"delay.out\"",
            "input time from=\"delay.out\"[=time [s]]",
        ),
        (
            "input in from=\"attitude.rate\"",
            "input in from=\"attitude.rate\"[=angle/time [rad/s]]",
        ),
        ("input in from=\"level.out\"", "input in from=\"level.out\""),
    ] {
        assert_eq!(hinted(&memory, path, line), expected);
    }
    let pause = "input time from=\"delay.out\"";
    let (state, _) = opened(&memory, path, pause, pause);
    let found = check(&state);
    assert!(found.values().all(Vec::is_empty), "{found:?}");

    let to = "input time from=\"attitude.value\"";
    let (state, _) = opened(&memory, path, pause, to);
    let headlines: Vec<_> = check(&state)[path]
        .iter()
        .map(|finding| finding.headline.clone())
        .collect();
    assert_eq!(
        headlines,
        ["Expected time for time, found angle of attitude.value, given by motor.angle"]
    );
}

#[test]
fn the_outline_of_symbols_lists_ports() {
    let mut memory = Memory::new();
    add(&mut memory, "/w", common::core::symbols::files());
    let state = snapshot(&memory);
    let names = |path: &str| -> Vec<String> {
        let items = outline(&state.document(path).expect("file exists"));
        let show = |item: &Item| format!("{} {}", item.kind, item.name);
        let line = |item: &Item| {
            let inner: Vec<_> = item.items.iter().map(show).collect();
            format!("{}: {}", show(item), inner.join(", "))
        };
        items.iter().map(line).collect()
    };
    assert_eq!(
        names("/w/catalog/modules/m.nfsym"),
        [
            "symbol product: port k",
            "symbol amplifier: ",
            "symbol sum: port a, port b"
        ]
    );
    let modules = names("/w/catalog/modules/m.nfmod");
    assert!(
        modules.contains(&"module sum: arg s, arg a, arg b, arg c, output out".to_owned()),
        "{modules:?}"
    );
}
