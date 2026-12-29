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

//! Diagnostics of the compiler, one case each.

mod common;

use common::flat::{Edit, build, edited, files, report, stage};
use common::projects::texts;

const GRAPH: &str = "top.nfgraph";
const HARDWARE: &str = "flat.nfhw";
const BOOT: &str = "catalog/int/boot.nfnet";
const DEFAULTS: &str = "catalog/int/defaults.nfnet";
const CHIPS: &str = "catalog/hw/fam.nfchip";

/// Checks the errors of the project after each list of edits.
fn errors(cases: &[(&[Edit<'_>], &[&str])]) {
    for (edits, expected) in cases {
        let (compiles, found) = report(&edited(edits));
        assert_eq!(found, *expected, "{edits:?}");
        assert!(!compiles, "{edits:?}");
    }
}

/// Checks the diagnostics of a project that compiles after the edits.
fn notices(cases: &[(&[Edit<'_>], &[&str])]) {
    for (edits, expected) in cases {
        assert_eq!(
            report(&edited(edits)),
            (true, expected.iter().map(|s| (*s).to_owned()).collect()),
            "{edits:?}"
        );
    }
}

#[test]
fn the_project_has_no_diagnostics() {
    assert_eq!(report(&files()), (true, Vec::new()));
}

#[test]
fn hardware_patch_has_no_ports() {
    errors(&[
        (
            &[(GRAPH, "param level", "schedule port\nparam level")],
            &["top.nfgraph:3:10: error: [graph error]: Invalid schedule port in hardware patch"],
        ),
        (
            &[(GRAPH, "param level", "inport i { at 0 0; }\nparam level")],
            &["top.nfgraph:3:8: error: [graph error]: Invalid inport i in hardware patch"],
        ),
        (
            &[(
                GRAPH,
                "param level",
                "outport o from=\"time.t\" { at 0 0; }\nparam level",
            )],
            &["top.nfgraph:3:9: error: [graph error]: Invalid outport o in hardware patch"],
        ),
    ]);
}

#[test]
fn schedules_have_one_source() {
    errors(&[
        (
            &[(
                GRAPH,
                "param level",
                "schedule slow priority=1\nparam level",
            )],
            &["top.nfgraph:3:10: error: [graph error]: Missing source of schedule slow"],
        ),
        (
            &[(
                GRAPH,
                "block view",
                "block again module=clock { at 0 0; arg s=fast f=10; }\nblock view",
            )],
            &[
                "top.nfgraph:7:40: error: [graph error]: Duplicate source of schedule fast, also clock",
            ],
        ),
        // The error of the source hides the missing one.
        (
            &[(GRAPH, "s=fast f=1000", "s=quick f=1000")],
            &["top.nfgraph:4:40: error: [reference error]: Unknown schedule quick"],
        ),
        (
            &[(GRAPH, "module=clock", "module=clocks")],
            &["top.nfgraph:4:13: error: [reference error]: Unknown module clocks"],
        ),
        (
            &[(GRAPH, "arg s=fast f=1000;", "arg f=1000;")],
            &["top.nfgraph:4:1: error: [argument error]: Missing argument s of clock"],
        ),
    ]);
}

#[test]
fn outputs_on_a_side_exist() {
    let with = |nodes: &str| format!("input k param=level; {nodes}");
    errors(&[
        (
            &[(GRAPH, "input k param=level;", &with("output on side=top;"))],
            &["top.nfgraph:6:100: error: [reference error]: Unknown output on of scaled"],
        ),
        // An input is no output. Apart from the missing input.
        (
            &[(GRAPH, "input k param=level;", "output k side=left;")],
            &[
                "top.nfgraph:6:1: error: [argument error]: Missing input k of scaled",
                "top.nfgraph:6:79: error: [reference error]: Unknown output k of scaled",
            ],
        ),
        (
            &[(GRAPH, "arg count=3;", "arg count=3; output low side=top;")],
            &["top.nfgraph:9:56: error: [reference error]: Unknown output low of const"],
        ),
        // Nothing is known about the outputs of an unknown module.
        (
            &[
                (GRAPH, "module=every", "module=none"),
                (GRAPH, "arg count=3;", "output low side=top;"),
            ],
            &["top.nfgraph:9:13: error: [reference error]: Unknown module none"],
        ),
    ]);
    notices(&[
        (
            &[(
                GRAPH,
                "input k param=level;",
                &with("output out side=left;"),
            )],
            &[],
        ),
        // The canonical form leaves the node out.
        (
            &[(
                GRAPH,
                "input k param=level;",
                &with("output on side=right;"),
            )],
            &[],
        ),
    ]);
}

#[test]
fn names_have_a_target() {
    errors(&[
        (
            &[(GRAPH, "module=elapsed", "module=clocks")],
            &["top.nfgraph:5:12: error: [reference error]: Unknown module clocks"],
        ),
        (
            &[(GRAPH, "from=\"time.t\"", "from=\"time.x\"")],
            &["top.nfgraph:6:57: error: [reference error]: Unknown source time.x"],
        ),
        (
            &[(GRAPH, "from=\"time.t\"", "from=\"tame.t\"")],
            &["top.nfgraph:6:57: error: [reference error]: Unknown source tame.t"],
        ),
        (
            &[(GRAPH, "from=\"time.t\"", "from=\"time\"")],
            &["top.nfgraph:6:57: error: [reference error]: Unknown source time"],
        ),
        (
            &[(GRAPH, "k param=level", "k param=leval")],
            &["top.nfgraph:6:80: error: [reference error]: Unknown parameter leval"],
        ),
        (
            &[(
                GRAPH,
                "elapsed { at 0 0; arg s=fast",
                "elapsed { at 0 0; arg s=slow",
            )],
            &["top.nfgraph:5:41: error: [reference error]: Unknown schedule slow"],
        ),
        (
            &[(GRAPH, "port=ser", "port=sir")],
            &["top.nfgraph:8:38: error: [reference error]: Unknown peripheral sir"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 counts=3")],
            &["top.nfgraph:9:48: error: [reference error]: Unknown argument counts of const"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 on=#true")],
            &["top.nfgraph:9:48: error: [reference error]: Unknown argument on of const"],
        ),
        (
            &[(GRAPH, "input k ", "input s ")],
            &["top.nfgraph:6:78: error: [reference error]: Unknown input s of scaled"],
        ),
        (
            &[(GRAPH, "quantity=\"1\"", "quantity=\"weight\"")],
            &["top.nfgraph:3:24: error: [reference error]: Unknown quantity weight"],
        ),
    ]);
}

#[test]
fn required_arguments_are_given() {
    errors(&[
        (
            &[(GRAPH, "arg count=3;", "")],
            &["top.nfgraph:9:1: error: [argument error]: Missing argument count of const"],
        ),
        (
            &[(GRAPH, " input k param=level;", "")],
            &["top.nfgraph:6:1: error: [argument error]: Missing input k of scaled"],
        ),
        // The unknown name is the missing one, misspelled.
        (
            &[(GRAPH, "count=3", "cuont=3")],
            &["top.nfgraph:9:40: error: [reference error]: Unknown argument cuont of const"],
        ),
    ]);
}

#[test]
fn values_have_the_type_of_the_argument() {
    errors(&[
        (
            &[(GRAPH, "count=3", "count=3.5")],
            &["top.nfgraph:9:40: error: [type error]: Expected int for count, found 3.5"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 real=#true")],
            &["top.nfgraph:9:48: error: [type error]: Expected float for real, found #true"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 real=a")],
            &["top.nfgraph:9:48: error: [type error]: Expected float for real, found a"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 flag=1")],
            &["top.nfgraph:9:48: error: [type error]: Expected bool for flag, found 1"],
        ),
        (
            &[(GRAPH, "port=ser", "port=1")],
            &["top.nfgraph:8:38: error: [type error]: Expected name for port, found 1"],
        ),
        (
            &[(
                GRAPH,
                "elapsed { at 0 0; arg s=fast",
                "elapsed { at 0 0; arg s=#true",
            )],
            &["top.nfgraph:5:41: error: [type error]: Expected name for s, found #true"],
        ),
        (
            &[(
                GRAPH,
                "show { at 0 0; arg s=fast",
                "show { at 0 0; arg s=fast label=1",
            )],
            &["top.nfgraph:7:45: error: [type error]: Expected string for label, found 1"],
        ),
        (
            &[(GRAPH, "from=\"scaled.out\"", "from=\"const.high\"")],
            &[
                "top.nfgraph:7:55: error: [type error]: Expected float for in, found bool of const.high",
            ],
        ),
        (
            &[(GRAPH, "count=3;", "count=3; input on param=level;")],
            &["top.nfgraph:9:58: error: [type error]: Expected bool for on, found float of level"],
        ),
        (
            &[
                (GRAPH, "port=ser", "port=pin"),
                (
                    HARDWARE,
                    "peripheral ser",
                    "peripheral pin instance=gpio_a00 pin=pin_a00\nperipheral ser",
                ),
            ],
            &[
                "top.nfgraph:8:38: error: [type error]: Expected peripheral type serial for port, found gpio of pin",
            ],
        ),
    ]);
}

#[test]
fn values_are_in_range_and_have_a_spelling() {
    errors(&[
        (
            &[(GRAPH, "count=3", "count=11")],
            &["top.nfgraph:9:40: error: [range error]: Invalid value 11 of count, range 1 to 10"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 real=1.5")],
            &["top.nfgraph:9:48: error: [range error]: Invalid value 1.5 of real, range -1 to 1"],
        ),
        (
            &[(GRAPH, "f=1000", "f=0.5")],
            &["top.nfgraph:4:47: error: [range error]: Invalid value 0.5 of f, range 1 to inf"],
        ),
        (
            &[(GRAPH, "count=3", "count=3 free=-2147483648")],
            &[
                "top.nfgraph:9:48: error: [range error]: Invalid value -2147483648 of free, range -2147483647 to 2147483647",
            ],
        ),
        (
            &[(
                GRAPH,
                "show { at 0 0; arg s=fast",
                "show { at 0 0; arg s=fast label=\"-\"",
            )],
            &["top.nfgraph:7:45: error: [argument error]: Invalid string - for label"],
        ),
        (
            &[(
                GRAPH,
                "show { at 0 0; arg s=fast",
                "show { at 0 0; arg s=fast label=\"5 µs\"",
            )],
            &["top.nfgraph:7:45: error: [argument error]: Invalid string 5 µs for label"],
        ),
        (
            &[(
                GRAPH,
                "block clock",
                "param i type=int quantity=\"1\" default=-2147483648 min=-2147483648 max=0\nblock clock",
            )],
            &[
                "top.nfgraph:4:31: error: [range error]: Invalid value -2147483648 of i, range -2147483647 to 2147483647",
                "top.nfgraph:4:51: error: [range error]: Invalid value -2147483648 of i, range -2147483647 to 2147483647",
            ],
        ),
        (
            &[(GRAPH, "default=2 min=0 max=10", "default=20 min=0 max=10")],
            &["top.nfgraph:3:37: error: [range error]: Invalid value 20 of level, range 0 to 10"],
        ),
    ]);
}

#[test]
fn variable_values_match_the_declaration() {
    let level = "version=1\nvalue level";
    errors(&[
        (
            &[("b.nfvars", "version=1", &format!("{level} #true"))],
            &["b.nfvars:2:13: error: [type error]: Expected float for level, found #true"],
        ),
        (
            &[("a.nfvars", "version=1", &format!("{level} 11"))],
            &["a.nfvars:2:13: error: [range error]: Invalid value 11 of level, range 0 to 10"],
        ),
        (
            &[
                (
                    GRAPH,
                    "type=float quantity=\"1\" default=2 min=0 max=10",
                    "type=int quantity=\"1\" default=2",
                ),
                (GRAPH, " input k param=level;", ""),
                ("a.nfvars", "version=1", &format!("{level} 1.5")),
                ("b.nfvars", "version=1", &format!("{level} -2147483648")),
            ],
            &[
                "a.nfvars:2:13: error: [type error]: Expected int for level, found 1.5",
                "b.nfvars:2:13: error: [range error]: Invalid value -2147483648 of level, range -2147483647 to 2147483647",
                "top.nfgraph:6:1: error: [argument error]: Missing input k of scaled",
            ],
        ),
    ]);
    notices(&[(
        &[("a.nfvars", "version=1", "version=1\nvalue gain 1")],
        &["a.nfvars:2:7: warning: [variables warning]: Unknown parameter gain"],
    )]);
}

#[test]
fn peripherals_match_the_target() {
    errors(&[
        (
            &[(HARDWARE, "uart2", "uart3")],
            &["flat.nfhw:2:16: error: [hardware error]: Unknown instance uart3"],
        ),
        (
            &[(HARDWARE, "pin_tx=pin_a02", "pin_tx=pin_a02 pin_rx=pin_a03")],
            &["flat.nfhw:2:46: error: [hardware error]: Unknown slot pin_rx of uart"],
        ),
        // The value that stands for a left-out slot does not hide its name.
        (
            &[(HARDWARE, "pin_tx=pin_a02", "pin_tx=pin_a02 pin_rx=pin_none")],
            &["flat.nfhw:2:46: error: [hardware error]: Unknown slot pin_rx of uart"],
        ),
        (
            &[
                (HARDWARE, "pin_tx=pin_a02", "pin_xt=pin_a02"),
                (HARDWARE, "uart2", "uart1"),
            ],
            &["flat.nfhw:2:31: error: [hardware error]: Unknown slot pin_xt of uart"],
        ),
        (
            &[(HARDWARE, "pin_a02", "pin_a03")],
            &[
                "flat.nfhw:2:31: error: [hardware error]: Invalid resource pin_a03 in slot pin_tx of uart2",
            ],
        ),
        // The family has the pin, the chip does not.
        (
            &[(
                CHIPS,
                "with pin a b c",
                "with pin a members=2\n    with pin b c",
            )],
            &[
                "flat.nfhw:2:31: error: [hardware error]: Invalid resource pin_a02 in slot pin_tx of uart2",
            ],
        ),
        (
            &[(HARDWARE, "pin_a02", "dma_1_3")],
            &[
                "flat.nfhw:2:31: error: [hardware error]: Invalid resource dma_1_3 in slot pin_tx of uart2",
            ],
        ),
        (
            &[(HARDWARE, "uart2 pin_tx=pin_a02", "uart1 pin_tx=pin_a09")],
            &["flat.nfhw:2:1: error: [hardware error]: Missing slot dma_tx of uart1"],
        ),
        (
            &[(
                HARDWARE,
                "uart2 pin_tx=pin_a02",
                "uart1 pin_tx=pin_a09 dma_tx=dma_none",
            )],
            &[
                "flat.nfhw:2:46: error: [hardware error]: Invalid resource dma_none in slot dma_tx of uart1",
            ],
        ),
        // Used or not.
        (
            &[(
                HARDWARE,
                "peripheral ser",
                "peripheral free instance=uart4\nperipheral ser",
            )],
            &[
                "flat.nfhw:2:1: error: [hardware error]: Missing slot dma_tx of uart4",
                "flat.nfhw:2:1: error: [hardware error]: Missing slot pin_tx of uart4",
            ],
        ),
    ]);
}

#[test]
fn peripherals_and_resources_are_in_use_once() {
    errors(&[
        (
            &[(GRAPH, "port=ser", "port=ser other=ser")],
            &["top.nfgraph:8:47: error: [hardware error]: Duplicate use of ser, also in port"],
        ),
        (
            &[
                (GRAPH, "port=ser", "port=ser other=pin"),
                (
                    HARDWARE,
                    "peripheral ser",
                    "peripheral pin instance=gpio_a02 pin=pin_a02\nperipheral ser",
                ),
            ],
            &["flat.nfhw:3:31: error: [hardware error]: Duplicate resource pin_a02, also in pin"],
        ),
        // The boot file uses a peripheral of its own.
        (
            &[(
                BOOT,
                "begin boot 0.1\n",
                "begin boot 0.1\nper pin gpio_a02 pin_a02\nper log uart1 pin_a09 dma_2_0\nmod - send log pin\n",
            )],
            &["flat.nfhw:2:31: error: [hardware error]: Duplicate resource pin_a02, also in pin"],
        ),
        // Two peripherals of the board.
        (
            &[
                (
                    DEFAULTS,
                    "end",
                    "per one uart2 pin_a02 dma_none\nper two gpio_a02 pin_a02\nend",
                ),
                (GRAPH, "port=ser", "port=one other=two"),
            ],
            &["top.nfgraph:8:47: error: [hardware error]: Duplicate resource pin_a02, also in one"],
        ),
        (
            &[
                (DEFAULTS, "end", "per two gpio_a02 pin_a02\nend"),
                (GRAPH, "port=ser", "port=ser other=two"),
            ],
            &["flat.nfhw:2:31: error: [hardware error]: Duplicate resource pin_a02, also in two"],
        ),
    ]);
}

#[test]
fn instances_are_in_use_once() {
    let second = "block port module=send { at 0 0; arg port=ser; }\nblock more module=send { at 0 0; arg port=again; }";
    let block = "block port module=send { at 0 0; arg port=ser; }";
    let uart = "peripheral ser instance=uart2 pin_tx=pin_a02";
    let usb = "peripheral again instance=usb_vcp\nperipheral ser instance=usb_vcp";
    let boot = "begin boot 0.1\nper log usb_vcp\nmod - send log -\n";
    let begin = "begin boot 0.1\n";
    errors(&[
        // Two blocks with one tag, whose instance has no resource.
        (
            &[
                (HARDWARE, uart, "peripheral ser instance=usb_vcp"),
                (GRAPH, block, &second.replace("again", "ser")),
            ],
            &["top.nfgraph:9:38: error: [hardware error]: Duplicate use of ser, also in port"],
        ),
        // Two tags without a resource.
        (
            &[(HARDWARE, uart, usb), (GRAPH, block, second)],
            &["flat.nfhw:3:16: error: [hardware error]: Duplicate instance usb_vcp, also in again"],
        ),
        // The pin is the same as well, which is no error of its own.
        (
            &[
                (
                    HARDWARE,
                    uart,
                    "peripheral again instance=uart2 pin_tx=pin_a02\nperipheral ser instance=uart2 pin_tx=pin_a02",
                ),
                (GRAPH, block, second),
            ],
            &["flat.nfhw:3:16: error: [hardware error]: Duplicate instance uart2, also in again"],
        ),
        // Two arguments of one block.
        (
            &[
                (HARDWARE, uart, usb),
                (GRAPH, "port=ser", "port=ser other=again"),
            ],
            &["flat.nfhw:3:16: error: [hardware error]: Duplicate instance usb_vcp, also in again"],
        ),
        // A third peripheral with the pin has a conflict with the holder only.
        (
            &[
                (
                    HARDWARE,
                    uart,
                    "peripheral again instance=uart2 pin_tx=pin_a02\nperipheral pin instance=gpio_a02 pin=pin_a02\nperipheral ser instance=uart2 pin_tx=pin_a02",
                ),
                (
                    GRAPH,
                    block,
                    &second.replace("port=again", "port=again other=pin"),
                ),
            ],
            &[
                "flat.nfhw:3:34: error: [hardware error]: Duplicate resource pin_a02, also in again",
                "flat.nfhw:4:16: error: [hardware error]: Duplicate instance uart2, also in again",
            ],
        ),
        // A module of the device has the instance.
        (
            &[
                (BOOT, begin, boot),
                (HARDWARE, uart, "peripheral ser instance=usb_vcp"),
            ],
            &["flat.nfhw:2:16: error: [hardware error]: Duplicate instance usb_vcp, also in log"],
        ),
        // The tag of the block is one of the board.
        (
            &[
                (BOOT, begin, boot),
                (DEFAULTS, "end", "per con usb_vcp\nend"),
                (GRAPH, "port=ser", "port=con"),
            ],
            &["top.nfgraph:8:38: error: [hardware error]: Duplicate instance usb_vcp, also in log"],
        ),
        // Both are of the device.
        (
            &[(
                BOOT,
                begin,
                "begin boot 0.1\nper log usb_vcp\nper con usb_vcp\nmod - send log -\nmod - send con -\n",
            )],
            &["catalog/int/boot.nfnet:5:12: error: [config error]: Peripheral busy usb_vcp"],
        ),
    ]);
    // Only one of the two is in use.
    notices(&[(
        &[(HARDWARE, uart, usb)],
        &["flat.nfhw:2:12: info: [hardware info]: Unused peripheral again"],
    )]);
}

#[test]
fn board_defaults_give_peripherals() {
    let mut files = edited(&[
        (
            DEFAULTS,
            "end",
            "per ser uart1 pin_a09 dma_2_0\nper own uart4 pin_a00 dma_1_2\nend",
        ),
        (GRAPH, "port=ser", "port=own"),
    ]);
    let hardware = b"nodeflight-hw version=1\n".to_vec();
    files.insert(HARDWARE.to_owned(), hardware);
    assert_eq!(report(&files), (true, Vec::new()));
    assert!(!stage(&files).iter().any(|line| line.starts_with("per")));
}

#[test]
fn names_differ_from_those_of_the_device() {
    let lines = "begin boot 0.1\nsch fast 1\nmod - clock fast 10\nmod time elapsed fast\nvar level float 1\n";
    errors(&[
        (
            &[(BOOT, "begin boot 0.1\n", lines)],
            &[
                "top.nfgraph:2:10: error: [name error]: Duplicate schedule fast, also catalog/int/boot.nfnet",
                "top.nfgraph:3:7: error: [name error]: Duplicate param level, also catalog/int/boot.nfnet",
                "top.nfgraph:5:7: error: [name error]: Duplicate block time, also catalog/int/boot.nfnet",
            ],
        ),
        (
            &[(
                DEFAULTS,
                "end defaults",
                "end defaults\nbegin flat 0.1\nend flat",
            )],
            &["flat.nfproj:2:6: error: [stage error]: Duplicate stage flat"],
        ),
        (
            &[(
                DEFAULTS,
                "end defaults",
                "end defaults\nbegin vars 0.1\nend vars",
            )],
            &["flat.nfproj:3:9: error: [stage error]: Duplicate stage vars"],
        ),
    ]);
}

#[test]
fn netlists_of_the_catalog_are_checked() {
    errors(&[
        (
            &[(BOOT, "end boot\n", "sch s 9x\nend boot\n")],
            &["catalog/int/boot.nfnet:2:7: error: [config error]: Bad int 9x"],
        ),
        (
            &[(DEFAULTS, "end", "per one uart2 pin_a03 dma_none\nend")],
            &["catalog/int/defaults.nfnet:2:15: error: [config error]: Bad resource pin_a03"],
        ),
        (
            &[(BOOT, "inc /ext/nf/main.nfnet", "inc /ext/nf/man.nfnet")],
            &[
                "catalog/int/boot.nfnet:3:5: error: [output error]: Missing file /ext/nf/man.nfnet, included by /int/boot.nfnet",
            ],
        ),
    ]);
    notices(&[
        (
            &[(BOOT, "inc /ext/nf/main.nfnet\n", "")],
            &[
                "flat.nfproj:8:8: warning: [output warning]: Missing inc /ext/nf/main.nfnet in int/boot.nfnet",
            ],
        ),
        // The file system skips repeated separators.
        (
            &[(BOOT, "inc /ext/nf/main.nfnet", "inc /ext//nf/main.nfnet")],
            &[],
        ),
    ]);
}

#[test]
fn further_netlists_of_int_are_checked_when_loaded() {
    const EXTRA: &str = "catalog/int/extra.nfnet";
    let with = |boot: &str, extra: &str| {
        let mut files = edited(&[(BOOT, "inc /ext", &format!("{boot}inc /ext"))]);
        files.insert(EXTRA.to_owned(), extra.as_bytes().to_vec());
        report(&files)
    };
    let clash = "begin flat 0.1\nvar level float 1\nend flat\n";
    assert_eq!(with("", clash), (true, Vec::new()));
    let (compiles, found) = with("inc /int/extra.nfnet\n", clash);
    assert!(!compiles);
    assert_eq!(
        found,
        [
            "flat.nfproj:2:6: error: [stage error]: Duplicate stage flat",
            "top.nfgraph:3:7: error: [name error]: Duplicate param level, also catalog/int/extra.nfnet",
        ]
    );
    let (_, found) = with("inc /int/extra.nfnet\n", "inc /int/none.nfnet\n");
    assert_eq!(
        found,
        [
            "catalog/int/extra.nfnet:1:5: error: [output error]: Missing file /int/none.nfnet, included by /int/extra.nfnet",
        ]
    );
    let (_, found) = with("inc /int/none.nfnet\n", "");
    assert_eq!(
        found,
        [
            "catalog/int/boot.nfnet:3:5: error: [output error]: Missing file /int/none.nfnet, included by /int/boot.nfnet",
        ]
    );
}

#[test]
fn lines_have_the_limits_of_the_loader() {
    let label = "a".repeat(500);
    let label = format!("show {{ at 0 0; arg s=fast label=\"{label}\"");
    errors(&[(
        &[(GRAPH, "show { at 0 0; arg s=fast", &label)],
        &[
            "top.nfgraph:7:1: error: [output error]: Invalid line of view, expected at most 509 bytes and 32 words",
        ],
    )]);
}

#[test]
fn unused_peripherals_are_infos() {
    notices(&[(
        &[(
            HARDWARE,
            "peripheral ser",
            "peripheral free instance=gpio_b01 pin=pin_b01\nperipheral ser",
        )],
        &["flat.nfhw:2:12: info: [hardware info]: Unused peripheral free"],
    )]);
}

#[test]
fn quantities_agree() {
    errors(&[(
        &[
            (
                GRAPH,
                "module=show { at 0 0; arg s=fast; input in",
                "module=wait { at 0 0; arg s=fast; input t",
            ),
            (GRAPH, "quantity=\"1\"", "quantity=\"time\""),
        ],
        &[
            "top.nfgraph:7:54: error: [quantity error]: Expected time for t, found time*time of scaled.out",
        ],
    )]);
}

#[test]
fn one_run_reports_every_mistake() {
    errors(&[(
        &[
            (GRAPH, "f=1000", "f=0"),
            (GRAPH, "module=elapsed", "module=elapse"),
            (GRAPH, "port=ser", "port=sir"),
            (GRAPH, "count=3", "count=a"),
            (HARDWARE, "pin_a02", "pin_a03"),
            (
                "a.nfvars",
                "version=1",
                "version=1\nvalue level 99\nvalue nothing 1",
            ),
            (BOOT, "inc /ext/nf/main.nfnet\n", ""),
        ],
        &[
            "a.nfvars:2:13: error: [range error]: Invalid value 99 of level, range 0 to 10",
            "a.nfvars:3:7: warning: [variables warning]: Unknown parameter nothing",
            "flat.nfhw:2:31: error: [hardware error]: Invalid resource pin_a03 in slot pin_tx of uart2",
            "flat.nfproj:8:8: warning: [output warning]: Missing inc /ext/nf/main.nfnet in int/boot.nfnet",
            "top.nfgraph:4:47: error: [range error]: Invalid value 0 of f, range 1 to inf",
            "top.nfgraph:5:12: error: [reference error]: Unknown module elapse",
            "top.nfgraph:8:38: error: [reference error]: Unknown peripheral sir",
            "top.nfgraph:9:40: error: [type error]: Expected int for count, found a",
        ],
    )]);
    let errors = build(&edited(&[(GRAPH, "f=1000", "f=0")])).expect_err("rate is out of range");
    assert_eq!(texts(&errors).len(), 1);
}
