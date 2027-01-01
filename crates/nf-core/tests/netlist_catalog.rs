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

//! Netlist checks that need the modules and peripherals of a firmware.

mod common;

use std::collections::BTreeMap;

use common::descriptions::{FAMILY, TYPES, export_files, file, lines};
use nf_core::catalog::{Catalog, Descriptions};
use nf_core::netlist::{DeviceDirectory, PathMap, check};

const MODULES: &str = r#"nodeflight-modules version=1
module timer {
    doc "Drives a schedule."
    arg schedule kind=scheduler dir=out { doc "Schedule." }
    arg frequency kind=const type=int quantity="1/time" min=1 max=1000 { doc "Frequency." }
}
module sum {
    doc "Adds."
    arg schedule kind=scheduler dir=in { doc "Schedule." }
    arg a kind=link type=float quantity="1" { doc "First." }
    arg b kind=link type=float quantity="1" optional=#true { doc "Second." }
    output out type=float quantity="1" { doc "Sum." }
}
module port {
    doc "Uses a serial port."
    arg port kind=peripheral type=serial { doc "Port." }
    arg select kind=peripheral type=gpio optional=#true { doc "Pin." }
}
module button {
    doc "Reads a pin."
    arg pin kind=peripheral type=any { doc "Pin." }
    arg inverted kind=const type=bool { doc "Level." }
    arg label kind=string { doc "Label." }
    output on type=bool { doc "State." }
    output count type=int quantity="1" { doc "Edges." }
}
module twice {
    doc "Uses two pins."
    arg first kind=peripheral type=gpio { doc "Pin." }
    arg second kind=peripheral type=gpio { doc "Pin." }
}
module gain {
    doc "Scales."
    arg k kind=const type=float quantity="1" min=0 { doc "Factor." }
    arg enable kind=link type=bool optional=#true { doc "Switch." }
    output out type=float quantity="1" { doc "Product." }
}
module decim {
    doc "Divides a schedule."
    arg from kind=scheduler dir=in { doc "Source." }
    arg to kind=scheduler dir=out { doc "Target." }
    arg second kind=scheduler dir=out optional=#true { doc "Second target." }
}
module sch_decim {
    doc "Divides a schedule."
    arg schedule_in kind=scheduler dir=in { doc "Source." }
    arg schedule_out kind=scheduler dir=out { doc "Target." }
    arg decimation_factor kind=const type=int quantity="1" min=1 { doc "Factor." }
}
"#;

fn descriptions(files: &[(&str, &str)], target: Option<&str>) -> Catalog {
    let files: Vec<_> = files.iter().map(|(name, text)| file(name, text)).collect();
    let descriptions = Descriptions::read(&files).expect("descriptions are valid");
    descriptions.into_catalog(target).expect("target exists")
}

const HARDWARE: [(&str, &str); 2] = [("types.nfperiph", TYPES), ("fam.nfchip", FAMILY)];

fn catalog() -> Catalog {
    let files = [&HARDWARE[..], &[("m.nfmod", MODULES)]].concat();
    descriptions(&files, Some("big"))
}

/// Checks the file `main` that includes `files`.
fn errors_with(text: &str, files: &[(&str, &str)], catalog: &Catalog) -> Vec<String> {
    let files = files
        .iter()
        .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()));
    let mut map = PathMap::default();
    let files: BTreeMap<String, Vec<u8>> = files.collect();
    map.insert(DeviceDirectory::internal(), files);
    lines("main", &check(file("main", text), &map, Some(catalog)))
}

/// Checks the lines of a stage. Line 1 is the `begin` line.
fn stage(text: &str) -> Vec<String> {
    let text = format!("begin s 0.1\n{text}\nend s\n");
    errors_with(&text, &[], &catalog())
}

const NONE: [&str; 0] = [];

#[test]
fn a_valid_stage_has_no_errors() {
    let text = "\
sch fast 1
sch slow 2
var kp float 1.5
var on bool true
per com uart1 pin_a09 dma_2_0
per com2 uart2 pin_none dma_none
per usb usb_vcp
per idle usb_vcp
per cs gpio_a03 pin_a03
mod - timer fast 1000
mod - decim fast slow -
mod - port com cs
mod - port com2 -
mod s1 sum fast s2.out @kp
mod s2 sum slow s1.out -
mod g gain 0 @on
mod - button usb false -";
    assert_eq!(stage(text), NONE);
}

#[test]
fn each_rule_has_its_error() {
    let cases = [
        // Module type and arguments.
        ("mod - tomer s 1", "2:7: [config error]: Unknown type tomer"),
        ("mod - gain 1", "2:1: [config error]: Args 3, need 4"),
        ("mod - gain 1 - 2", "2:1: [config error]: Args 5, need 4"),
        ("mod - gain x -", "2:12: [config error]: Bad float x"),
        ("mod - gain - -", "2:12: [config error]: Bad float -"),
        ("mod - gain 1e3 -", "2:12: [config error]: Bad float 1e3"),
        (
            "mod - gain -0.5 -",
            "2:12: [range error]: Invalid value -0.5 of k, range 0 to inf",
        ),
        (
            "per p gpio_a00 pin_a00\nmod - button p 1 x",
            "3:16: [config error]: Bad bool 1",
        ),
        // Schedules.
        (
            "mod - timer fast 1",
            "2:13: [config error]: Unknown sch fast",
        ),
        (
            "sch fast 1\nmod - timer fast 1.5",
            "3:18: [config error]: Bad int 1.5",
        ),
        (
            "sch fast 1\nmod - timer fast 1001",
            "3:18: [range error]: Invalid value 1001 of frequency, range 1 to 1000",
        ),
        (
            "sch fast 1\nmod - timer fast 1\nmod - timer fast 2",
            "4:13: [config error]: Sch fast has source",
        ),
        (
            "sch a 1\nsch b 1\nmod - timer a 1\nmod - decim a b b",
            "5:17: [config error]: Sch b has source",
        ),
        ("sch slow 1", "2:5: [config error]: No period slow"),
        // Peripherals.
        (
            "per p uart9 pin_a02 dma_1_3",
            "2:7: [config error]: Unknown peripheral uart9",
        ),
        ("per p uart2 pin_a02", "2:1: [config error]: Args 3, need 4"),
        (
            "per p usb_vcp pin_a02",
            "2:1: [config error]: Args 3, need 2",
        ),
        (
            "per p uart2 pin_a09 dma_1_3",
            "2:13: [config error]: Bad resource pin_a09",
        ),
        (
            "per p uart2 dma_1_3 pin_a02",
            "2:13: [config error]: Bad resource dma_1_3",
        ),
        (
            "per p uart1 pin_none dma_2_0",
            "2:13: [config error]: Bad resource pin_none",
        ),
        ("mod - port com -", "2:12: [config error]: Unknown per com"),
        ("mod - port - -", "2:12: [config error]: Unknown per -"),
        (
            "per p gpio_a00 pin_a00\nmod - port p -",
            "3:12: [config error]: Bad type gpio_a00",
        ),
        (
            "per p gpio_a02 pin_a02\nper q uart2 pin_a02 dma_none\nmod - port q p",
            "4:14: [config error]: Resource busy pin_a02",
        ),
        (
            "per p gpio_a02 pin_a02\nmod a button p true x\nmod b button p true x",
            "4:14: [config error]: Peripheral busy gpio_a02",
        ),
        (
            "per p usb_vcp\nmod - port p -\nmod - port p -",
            "4:12: [config error]: Peripheral busy usb_vcp",
        ),
        (
            "per p usb_vcp\nper q usb_vcp\nmod - port p -\nmod - port q -",
            "5:12: [config error]: Peripheral busy usb_vcp",
        ),
        (
            "per p gpio_a02 pin_a02\nmod - twice p p",
            "3:15: [config error]: Peripheral busy gpio_a02",
        ),
        (
            "per p gpio_a02 pin_a02\nper q gpio_a02 pin_a02\nmod - twice p q",
            "4:15: [config error]: Peripheral busy gpio_a02",
        ),
        // The type comes first.
        (
            "per p gpio_a02 pin_a02\nmod - button p true x\nmod - port p -",
            "4:12: [config error]: Bad type gpio_a02",
        ),
        // Instances and links.
        (
            "mod g gain 1 -\nmod g gain 2 -",
            "3:5: [link error]: Dup source g",
        ),
        ("mod - gain 1 @on", "2:14: [link error]: Unknown @on"),
        (
            "var on float 1\nmod - gain 1 @on",
            "3:14: [link error]: Bad type @on",
        ),
        (
            "mod - gain 1 @on\nvar on bool true",
            "2:14: [link error]: Unknown @on",
        ),
        ("mod - gain 1 on", "2:14: [link error]: Bad name on"),
        ("mod - gain 1 .on", "2:14: [link error]: Bad name .on"),
        ("mod - gain 1 on.", "2:14: [link error]: Bad name on."),
        ("mod - gain 1 b.on", "2:14: [link error]: Unknown b.on"),
        ("mod g gain 1 g.on", "2:14: [link error]: Unknown g.on"),
        ("mod g gain 1 g.out", "2:14: [link error]: Bad type g.out"),
    ];
    for (text, expected) in cases {
        assert_eq!(stage(text), [expected], "{text}");
    }
}

#[test]
fn a_name_without_outputs_may_repeat() {
    let text = "per u usb_vcp\nper v uart2 pin_none dma_none\nmod a port u -\nmod a port v -\nmod a gain 1 -";
    assert_eq!(stage(text), NONE);
    // Such an instance is no source of links.
    assert_eq!(
        stage("per u usb_vcp\nmod a port u -\nmod - gain 1 a.x"),
        ["4:14: [link error]: Unknown a.x"]
    );
}

#[test]
fn a_later_per_line_replaces_the_tag() {
    let text = "\
per p gpio_a02 pin_a02
mod a button p true x
per p gpio_a03 pin_a03
mod b button p true x";
    assert_eq!(stage(text), NONE);
}

/// The files of the device are loaded before those of the project.
#[test]
fn a_peripheral_of_an_included_file_is_busy() {
    let files = [
        ("a", "begin a 0.1\nper p usb_vcp\nmod - port p -\nend a\n"),
        ("b", "begin b 0.1\nper q usb_vcp\nmod - port q -\nend b\n"),
    ];
    let files = files.map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()));
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), BTreeMap::from(files));
    let main = file("main", "inc /int/a\ninc /int/b\n");
    let found = check(main, &map, Some(&catalog()));
    let found: Vec<_> = found.iter().map(ToString::to_string).collect();
    assert_eq!(
        found,
        ["b:3:12: error: [config error]: Peripheral busy usb_vcp"]
    );
}

#[test]
fn links_resolve_at_the_end_of_their_stage() {
    let text = "\
begin a 0.1
mod - gain 1 later.on
mod g gain 1 -
end a
begin b 0.1
per p gpio_a00 pin_a00
mod later button p true x
sch s 1
mod - timer s 1
mod - sum s g.out -
end b
begin c 0.1
sch t 1
mod - decim s t -
end c
";
    let found = errors_with(text, &[], &catalog());
    assert_eq!(found, ["2:14: [link error]: Unknown later.on"]);
}

#[test]
fn definitions_last_across_files() {
    let files = [
        (
            "a",
            "begin a 0.1\nvar on bool true\nsch s 1\nmod - timer s 1\nend a\n",
        ),
        (
            "b",
            "begin b 0.1\nmod g gain 1 @on\nmod - sum s g.out -\nend b\n",
        ),
    ];
    let text = "inc /int/a\ninc /int/b\n";
    assert_eq!(errors_with(text, &files, &catalog()), NONE);
}

#[test]
fn a_mistake_gives_one_error() {
    let cases = [
        // The names of a rejected line are not unknown.
        (
            "per p uart2 pin_x dma_none\nmod - port p -",
            "2:13: [config error]: Bad resource pin_x",
        ),
        ("per\nmod a gain 1 -", "2:1: [config error]: Args 0, need 2"),
        (
            "sch s 9\nmod - timer s 1",
            "2:7: [config error]: Prio 9, 0<=x<8",
        ),
        (
            "var on bool 1\nmod - gain 1 @on",
            "2:13: [config error]: Bad bool 1",
        ),
        (
            "var on bol true\nmod - gain 1 @on",
            "2:8: [config error]: Unknown type bol",
        ),
        (
            "var x int 1\nvar x bool true\nmod - gain 1 @x",
            "3:5: [config error]: Dup var x",
        ),
        (
            "mod g gian 1 -\nmod - gain 1 g.y",
            "2:7: [config error]: Unknown type gian",
        ),
        (
            "mod g gain x -\nsch s 1\nmod - timer s 1\nmod - sum s g.out -",
            "2:12: [config error]: Bad float x",
        ),
        (
            "sch s 1\nmod - timer s 0.5\nmod - timer s 1",
            "3:15: [config error]: Bad int 0.5",
        ),
        (
            "sch s 1\nmod - tmier s 1",
            "3:7: [config error]: Unknown type tmier",
        ),
        (
            "sch s 1\nmdo - timer s 1",
            "3:1: [config error]: Unknown instr mdo",
        ),
        (
            "vra on bool true\nmod - gain 1 @on",
            "2:1: [config error]: Unknown instr vra",
        ),
        (
            "mod g gain 1 -\nper p gpio_a00 pin_a00\nmod g button p true x\nmod - gain 1 g.on",
            "4:5: [link error]: Dup source g",
        ),
        // A rejected line takes no resources.
        (
            "per p gpio_a00 pin_a00\nmod - button p 1 x\nmod - button p true x",
            "3:16: [config error]: Bad bool 1",
        ),
        (
            "per p gpio_a00 pin_a00\nper q usb_vcp\nmod - port q -\nmod - port q p\nmod - button p true x",
            "5:12: [config error]: Peripheral busy usb_vcp",
        ),
        (
            "per p uart2 pin_x dma_none\nmod - port p -\nmod - port p -",
            "2:13: [config error]: Bad resource pin_x",
        ),
        // The instance is the cause, not each of its resources.
        (
            "per p uart2 pin_a02 dma_1_3\nmod - port p -\nmod - port p -",
            "4:12: [config error]: Peripheral busy uart2",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(stage(text), [expected], "{text}");
    }
}

/// The loader stops at the line that closes the circle, with the same words.
#[test]
fn a_line_that_closes_a_circle_of_schedules_is_an_error() {
    let schedules = "sch a 1\nsch b 1\nsch c 1\n";
    let divide = |from: &str, to: &str| format!("mod - sch_decim {from} {to} 2\n");
    let stage = |lines: &[String]| stage(format!("{schedules}{}", lines.concat()).trim_end());
    let timer = |schedule: &str| format!("mod - timer {schedule} 1\n");

    let one = [divide("a", "a"), timer("b"), timer("c")];
    let error = "5:19: [config error]: Sch a follows itself";
    assert_eq!(stage(&one), [error]);
    // `c` only hangs on the circle.
    let two = [divide("a", "b"), divide("b", "c"), divide("b", "a")];
    let error = "7:19: [config error]: Sch a follows itself";
    assert_eq!(stage(&two), [error]);
    let three = [divide("b", "c"), divide("c", "a"), divide("a", "b")];
    let error = "7:19: [config error]: Sch b follows itself";
    assert_eq!(stage(&three), [error]);
    // The loader looks for the circle before the second source.
    let driven = [timer("a"), divide("a", "b"), divide("b", "a"), timer("c")];
    let error = "7:19: [config error]: Sch a follows itself";
    assert_eq!(stage(&driven), [error]);

    let chain = [divide("b", "c"), divide("a", "b"), timer("a")];
    assert_eq!(stage(&chain), NONE);
    let branches = [timer("a"), divide("a", "b"), divide("a", "c")];
    assert_eq!(stage(&branches), NONE);
}

/// The firmware accepts such a constant.
#[test]
fn a_line_with_a_constant_outside_its_range_takes_effect() {
    let text = "sch s 1\nmod - timer s 0\nmod - timer s 1";
    let expected = [
        "3:15: [range error]: Invalid value 0 of frequency, range 1 to 1000",
        "4:13: [config error]: Sch s has source",
    ];
    assert_eq!(stage(text), expected);
}

#[test]
fn a_misplaced_line_defines_its_name() {
    let text = "\
var on bool true
sch s 1
per p gpio_a00 pin_a00
begin a 0.1
mod g gain 1 @on
mod - timer s 1
mod - button p true x
end b
";
    let expected = [
        "1:1: [config error]: Not in stage",
        "2:1: [config error]: Not in stage",
        "3:1: [config error]: Not in stage",
        "8:5: [config error]: End b, open a",
    ];
    assert_eq!(errors_with(text, &[], &catalog()), expected);
}

#[test]
fn a_stage_without_end_has_no_error_at_its_end() {
    let text = "begin a 0.1\nsch s 1\nmod - gain 1 later.on\n";
    let found = errors_with(text, &[], &catalog());
    assert_eq!(found, ["1:1: [config error]: No end a"]);
}

#[test]
fn a_mismatched_end_closes_the_stage() {
    let text = "begin a 0.1\nsch s 1\nend b\n";
    let expected = [
        "2:5: [config error]: No period s",
        "3:5: [config error]: End b, open a",
    ];
    assert_eq!(errors_with(text, &[], &catalog()), expected);
}

#[test]
fn a_file_that_is_left_out_may_define_names() {
    let files = [(
        "b",
        "begin b 0.1\nmod - gain x g.on\nmod - gain 1 @on\nmod - port p -\nmod - timer s 1\nend b\n",
    )];
    // The error in the file `b` is the one that needs no name.
    let check_with = |start: &str| {
        let mut map = PathMap::default();
        let files = files.map(|(name, text)| (name.to_owned(), text.as_bytes().to_vec()));
        map.insert(DeviceDirectory::internal(), BTreeMap::from(files));
        let found = check(file("main", start), &map, Some(&catalog()));
        found.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let bad = "b:2:12: error: [config error]: Bad float x";
    assert_eq!(check_with("inc /ext/a\ninc /int/b\n"), [bad]);
    assert_eq!(
        check_with("inc /int/none\ninc /int/b\n"),
        [bad, "main:1:5: error: [io error]: Cannot read /int/none"]
    );
    assert_eq!(check_with("inc /int/b\n").len(), 4);
}

#[test]
fn checks_without_their_data_are_left_out() {
    let text = "\
begin s 9.9
sch s 1
per p uart9 x
mod - port p -
mod - port q -
mod - tomer s
end s
";
    let modules = descriptions(&[("m.nfmod", MODULES)], None);
    let expected = [
        "5:12: [config error]: Unknown per q",
        "6:7: [config error]: Unknown type tomer",
    ];
    assert_eq!(errors_with(text, &[], &modules), expected);
    let hardware = descriptions(&HARDWARE, Some("big"));
    let expected = ["3:7: [config error]: Unknown peripheral uart9"];
    assert_eq!(errors_with(text, &[], &hardware), expected);
    assert_eq!(errors_with(text, &[], &descriptions(&HARDWARE, None)), NONE);
}

#[test]
fn an_exported_catalog_gives_the_version() {
    let catalog = Catalog::export(&export_files()).expect("catalog is valid");
    let text = "\
begin a 0.1
end a
begin b 0.0
end b
begin c 0.2
end c
begin c 1.1
end c
begin d 01.1
end d
begin e 0.x
end e
";
    let expected = [
        "5:9: [config error]: Version 0.2, need 0.1",
        "7:9: [config error]: Version 1.1, need 0.1",
        "9:9: [config error]: Version 01.1, need 0.1",
        "11:9: [config error]: Bad version 0.x",
    ];
    assert_eq!(errors_with(text, &[], &catalog), expected);
}

#[test]
fn a_module_runs_in_a_schedule_of_its_own_stage() {
    let argument = "arg from kind=scheduler dir=in";
    let modules = MODULES.replacen("version=1", "version=2", 1);
    let modules = modules.replacen(argument, &format!("{argument} any_stage=#true"), 1);
    let files = [&HARDWARE[..], &[("m.nfmod", &modules)]].concat();
    let confined = descriptions(&files, Some("big"));
    let first = "begin a 0.1\nsch fast 1\nmod - timer fast 1000\nmod x sum fast x.out -\nend a\n";
    let second = |line: &str| {
        format!("{first}begin b 0.1\nsch slow 1\nmod - decim fast slow -\n{line}\nend b\n")
    };
    for (line, expected) in [
        ("mod y sum slow x.out -", None),
        (
            "mod y sum fast x.out -",
            Some("9:11: [config error]: Sch fast of other stage"),
        ),
        // The loader checks the stage before the source.
        (
            "mod - timer fast 1000",
            Some("9:13: [config error]: Sch fast of other stage"),
        ),
        (
            "mod y sum none x.out -",
            Some("9:11: [config error]: Unknown sch none"),
        ),
    ] {
        let found = errors_with(&second(line), &[], &confined);
        assert_eq!(found, Vec::from_iter(expected), "{line}");
    }
    // A firmware without the mark takes each schedule.
    let found = errors_with(&second("mod y sum fast x.out -"), &[], &catalog());
    assert_eq!(found, NONE);
}
