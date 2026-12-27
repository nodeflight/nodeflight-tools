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

//! Errors of module, unit, peripheral and board descriptions.
//!
//! The cases include every rejected description of the tests of `nodeflight-fw`.

mod common;

use common::descriptions::{BOARD, Case, MODULES, TYPES, UNITS, check, file, lines, replace};
use nf_core::catalog::read_board;

#[test]
fn invalid_units_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            "nodeflight-units version=1\n",
            "",
            &["1:1: [format error]: Expected nodeflight-units, found unit"],
        ),
        (
            "version=1",
            "version=2",
            &["1:18: [format error]: Unknown version 2, expected 1"],
        ),
        (
            "version=1",
            "version=1 x=1",
            &["1:28: [schema error]: Unknown property x"],
        ),
        (
            " version=1",
            "",
            &["1:1: [schema error]: Missing property version"],
        ),
        (
            "nodeflight-units version=1",
            "nodeflight-units 1 version=1",
            &["1:1: [schema error]: Expected 0 arguments, found 1"],
        ),
        (
            "version=1",
            "version=one",
            &["1:18: [schema error]: Invalid int one"],
        ),
        (
            r#" symbol="s""#,
            "",
            &["2:1: [schema error]: Missing property symbol"],
        ),
        (
            r#"symbol="s""#,
            r#"symbol="s" scale=1"#,
            &["2:22: [schema error]: Unknown property scale"],
        ),
        (
            r#"symbol="s""#,
            "symbol=1",
            &["2:11: [schema error]: Invalid text 1"],
        ),
        (
            r#"symbol="s""#,
            r#"symbol=" ""#,
            &["2:11: [schema error]: Missing text of symbol"],
        ),
        (
            r#"unit time symbol="s" {
    doc "Time."
}"#,
            r#"unit time symbol="s""#,
            &["2:1: [schema error]: Missing node doc"],
        ),
        (
            r#"doc "Time.""#,
            r#"doc "Time."
    doc "U.""#,
            &["4:5: [schema error]: Duplicate node doc"],
        ),
        (
            r#"doc "Time.""#,
            r#"doc "Time."
    range 1"#,
            &["4:5: [schema error]: Unknown node range"],
        ),
        (
            "unit time",
            r#"unit "a-b""#,
            &["2:6: [schema error]: Invalid name a-b"],
        ),
        (
            "unit time",
            "unit x",
            &["2:6: [name error]: Invalid unit name x, one letter is a variable"],
        ),
        (
            "unit time",
            "unit",
            &["2:1: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            "unit angle",
            "unit time",
            &["5:1: [name error]: Duplicate unit time"],
        ),
        (
            "unit time",
            "quantity time",
            &["2:1: [schema error]: Unknown node quantity"],
        ),
        (
            r#"unit time symbol="s" {
    doc "Time."
}
unit angle symbol="rad" {
    doc "Angle."
}
"#,
            "",
            &["1:1: [schema error]: Missing node unit"],
        ),
        (
            r#"doc "Time.""#,
            "doc",
            &["3:5: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            r#"doc "Time.""#,
            r#"doc """#,
            &["3:9: [schema error]: Missing text of doc"],
        ),
        (
            r#"doc "Time.""#,
            r#"doc "Time." x=1 {
        y
    }"#,
            &[
                "3:17: [schema error]: Unknown property x",
                "4:9: [schema error]: Unknown node y",
            ],
        ),
        (
            "unit time",
            "/* c */ unit time",
            &["2:1: [kdl error]: Unsupported KDL: block comment"],
        ),
        (
            r#""Time.""#,
            r#""Time."#,
            &["3:9: [kdl error]: Unterminated string"],
        ),
    ];
    check("units.nfunits", UNITS, cases);
}

#[test]
fn invalid_modules_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            "nodeflight-modules version=1\n",
            "",
            &["1:1: [format error]: Expected nodeflight-modules, found module"],
        ),
        (
            "version=1",
            "version=3",
            &["1:20: [format error]: Unknown version 3, expected 1 or 2"],
        ),
        (
            "nodeflight-modules",
            "nodeflight-peripherals",
            &["1:1: [format error]: Expected nodeflight-modules, found nodeflight-peripherals"],
        ),
        (
            r#"    doc "M."
"#,
            "",
            &["2:1: [schema error]: Missing node doc"],
        ),
        (
            r#" quantity="x/time""#,
            "",
            &["10:5: [schema error]: Missing property quantity"],
        ),
        (
            "type=bool",
            r#"type=bool quantity="1""#,
            &["22:24: [schema error]: Unexpected quantity on bool output b"],
        ),
        (
            "x/time",
            "speed*x/length",
            &[
                "10:32: [reference error]: Unknown quantity length",
                "10:32: [reference error]: Unknown quantity speed",
            ],
        ),
        (
            r#"quantity="x""#,
            r#"quantity="y*time""#,
            &["19:25: [quantity error]: Unbound variable y"],
        ),
        // An output that is the variable alone declares it for all outputs.
        (r#"quantity="x""#, r#"quantity="y""#, &[]),
        (
            r#"output o type=float quantity="x""#,
            r#"output v type=float quantity="y/time*z" { doc "V."; }
    output o type=float quantity="y""#,
            &["19:25: [quantity error]: Unbound variable z"],
        ),
        (
            r#"output b type=bool"#,
            r#"output b type=bool quantity="y" { doc "B."; }
    output v type=float quantity="y/time""#,
            &[
                "22:24: [schema error]: Unexpected quantity on bool output b",
                "23:25: [quantity error]: Unbound variable y",
            ],
        ),
        (
            "dir=in",
            "type=in",
            &[
                "7:5: [schema error]: Missing property dir",
                "7:26: [schema error]: Unknown property type",
            ],
        ),
        (
            "min=1 ",
            "min=0.5 ",
            &["13:44: [schema error]: Invalid int 0.5"],
        ),
        (
            "max=1 {",
            "max=1 default=1 {",
            &["10:63: [schema error]: Unknown property default"],
        ),
        (
            "default=5",
            "default=11",
            &["13:57: [range error]: Invalid value 11 of c, range 1 to 10"],
        ),
        (
            "min=1 max=10",
            "min=10 max=1",
            &["13:44: [range error]: Invalid range 10 to 1 of arg c"],
        ),
        (
            "min=-1 max=1",
            "min=2 max=1",
            &["10:50: [range error]: Invalid range 2 to 1 of arg a"],
        ),
        (
            "    arg s kind",
            r#"    output z type=bool {
        doc "Z."
    }
    arg s kind"#,
            &["10:5: [schema error]: Invalid order of arg, expected before output"],
        ),
        (
            "arg s kind=scheduler",
            "arg p kind=scheduler",
            &["7:5: [name error]: Duplicate arg p"],
        ),
        (
            "output b",
            "output o",
            &["22:5: [name error]: Duplicate output o"],
        ),
        (
            "module m",
            "thing m",
            &["2:1: [schema error]: Unknown node thing"],
        ),
        (
            "module m",
            "module",
            &["2:1: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            "module m",
            "module 1m",
            &["2:8: [kdl error]: Unsupported KDL: number 1m"],
        ),
        (
            "x/time",
            "x//time",
            &["10:32: [schema error]: Invalid quantity x//time"],
        ),
        (
            "x/time",
            "2",
            &["10:32: [schema error]: Invalid quantity 2"],
        ),
        (
            "x/time",
            "",
            &[r#"10:32: [schema error]: Invalid quantity """#],
        ),
        (
            "x/time",
            "x^y",
            &["10:32: [schema error]: Invalid quantity x^y"],
        ),
        (
            "kind=string",
            "kind=text",
            &[
                "16:11: [schema error]: Invalid keyword text, expected peripheral, scheduler, link, const, string",
            ],
        ),
        (
            "kind=string",
            "type=string",
            &["16:5: [schema error]: Missing property kind"],
        ),
        (
            "kind=string",
            "kind=string min=1",
            &["16:23: [schema error]: Unknown property min"],
        ),
        (
            "optional=#true",
            "optional=1",
            &["4:36: [schema error]: Invalid bool 1"],
        ),
        (
            "type=any",
            "type=can",
            &["4:27: [schema error]: Invalid keyword can, expected any, gpio, serial, pwm, spi"],
        ),
        (
            "dir=in",
            "dir=inout",
            &["7:26: [schema error]: Invalid keyword inout, expected in, out"],
        ),
        (
            "default=5",
            "default=5 optional=#true",
            &["13:57: [schema error]: Unexpected default on optional arg c"],
        ),
        (
            "max=10",
            "max=3000000000",
            &["13:50: [schema error]: Invalid int 3000000000"],
        ),
        (
            "max=1 {",
            "max=1e40 {",
            &["10:57: [schema error]: Invalid float 1e40"],
        ),
        (
            "module m {",
            r#"module n {
    doc "N."
}
module n {
    doc "N."
}
module m {"#,
            &["5:1: [name error]: Duplicate module n"],
        ),
        (
            r#"kind=string {
        doc "T."
    }"#,
            "kind=string",
            &["16:5: [schema error]: Missing node doc"],
        ),
        (
            "arg t kind=string",
            "arg 5 kind=string foo=1",
            &[
                "16:9: [schema error]: Invalid name 5",
                "16:23: [schema error]: Unknown property foo",
            ],
        ),
    ];
    check("m.nfmod", MODULES, cases);
}

#[test]
fn invalid_peripheral_types_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            "nodeflight-peripherals version=1\n",
            "",
            &["1:1: [format error]: Expected nodeflight-peripherals, found peripheral"],
        ),
        (
            "version=1",
            "version=2",
            &["1:24: [format error]: Unknown version 2, expected 1"],
        ),
        (
            "nodeflight-peripherals",
            "nodeflight-modules",
            &["1:1: [format error]: Expected nodeflight-peripherals, found nodeflight-modules"],
        ),
        (
            "usb_vcp type=serial",
            "usb_vcp",
            &["18:1: [schema error]: Missing property type"],
        ),
        (
            "usb_vcp type=serial",
            "usb_vcp type=any",
            &["18:20: [schema error]: Invalid keyword any, expected gpio, serial, pwm, spi"],
        ),
        (
            "usb_vcp type=serial",
            "usb_vcp type=serial other=1",
            &["18:32: [schema error]: Unknown property other"],
        ),
        (
            r#"    doc "USB."
"#,
            "",
            &["18:1: [schema error]: Missing node doc"],
        ),
        (
            r#"peripheral usb_vcp type=serial {
    doc "USB."
}
"#,
            r#"peripheral p type=gpio {
    arg pin kind=pin {
        doc "P."
    }
    doc "P."
}
"#,
            &["22:5: [schema error]: Invalid order of doc, expected before arg"],
        ),
        (
            "arg pin kind=pin",
            "arg pin",
            &["14:5: [schema error]: Missing property kind"],
        ),
        (
            "arg pin kind=pin",
            "arg pin kind=tim",
            &["14:13: [schema error]: Invalid keyword tim, expected pin, dma"],
        ),
        (
            "arg pin kind=pin",
            "arg pin kind=pin optional=#true",
            &["14:22: [schema error]: Unknown property optional"],
        ),
        (
            r#"arg pin kind=pin {
        doc "The pin."
    }"#,
            "arg pin kind=pin",
            &["14:5: [schema error]: Missing node doc"],
        ),
        (
            "arg dma_tx kind=dma",
            "arg pin_tx kind=dma",
            &["8:5: [name error]: Duplicate arg pin_tx"],
        ),
        (
            r#"doc "USB.""#,
            r#"doc "USB."
    output o"#,
            &["20:5: [schema error]: Unknown node output"],
        ),
        (
            r#"    unit storage=2 first=0
    arg pin_tx kind=pin {
        doc "TX."
    }
"#,
            r#"    arg pin_tx kind=pin {
        doc "TX."
    }
    unit storage=2 first=0
"#,
            &["7:5: [schema error]: Invalid order of unit, expected before arg"],
        ),
        (
            "    unit storage=2 first=0\n",
            "    unit storage=2 first=0\n    unit storage=2 first=0\n",
            &["5:5: [schema error]: Duplicate node unit"],
        ),
        (
            "storage=2",
            "storage=0",
            &["4:10: [range error]: Invalid value 0 of storage, range 1 to 2147483647"],
        ),
        (
            "first=0",
            "first=-1",
            &["4:20: [range error]: Invalid value -1 of first, range 0 to 2147483647"],
        ),
        (
            " first=0",
            "",
            &["4:5: [schema error]: Missing property first"],
        ),
        (
            "unit storage",
            "unit 1 storage",
            &["4:5: [schema error]: Expected 0 arguments, found 1"],
        ),
        (
            "peripheral usb_vcp",
            "peripheral uart",
            &["18:1: [name error]: Duplicate peripheral uart"],
        ),
        (
            "peripheral usb_vcp",
            "module usb_vcp",
            &["18:1: [schema error]: Unknown node module"],
        ),
        (
            r#"peripheral uart type=serial {
    doc "Serial."
    unit storage=2 first=0
    arg pin_tx kind=pin {
        doc "TX."
    }
    arg dma_tx kind=dma {
        doc "DMA."
    }
}
peripheral gpio type=gpio {
    doc "Pin."
    arg pin kind=pin {
        doc "The pin."
    }
}
peripheral usb_vcp type=serial {
    doc "USB."
}
"#,
            "",
            &["1:1: [schema error]: Missing node peripheral"],
        ),
    ];
    check("types.nfperiph", TYPES, cases);
}

#[test]
fn invalid_boards_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            "nodeflight-board",
            "nodeflight-modules",
            &["1:1: [format error]: Expected nodeflight-board, found nodeflight-modules"],
        ),
        (
            "version=1",
            "version=2",
            &["1:18: [format error]: Unknown version 2, expected 1"],
        ),
        (
            " version=1",
            "",
            &["1:1: [schema error]: Missing property version"],
        ),
        (
            r#"name "Test board""#,
            r#"name "x"#,
            &["2:6: [kdl error]: Unterminated string"],
        ),
        (
            r#"nfcp "ser_usb""#,
            r#"nfcp "ser_usb"
connector "J1""#,
            &["6:1: [schema error]: Unknown node connector"],
        ),
        (
            r#"kind="sdcard""#,
            r#"kind="tape""#,
            &["8:12: [schema error]: Invalid keyword tape, expected int, sdcard"],
        ),
        (
            r#"vendor "Vendor"
"#,
            "",
            &["1:1: [schema error]: Missing node vendor"],
        ),
        (
            r#"log "uart_st""#,
            r#"target "x""#,
            &["6:1: [schema error]: Duplicate node target"],
        ),
        (
            r#"chain "/ext/nf/main.nfnet""#,
            r#"chain "/ext/nf/main.nfnet"
chain "/ext/b.nfnet""#,
            &["12:1: [schema error]: Duplicate node chain"],
        ),
        (
            r#"disk "int" kind="int"
"#,
            "",
            &["1:1: [schema error]: Missing node disk int"],
        ),
        (
            r#"usb-msc "ext""#,
            r#"usb-msc "card""#,
            &["10:9: [reference error]: Unknown disk card"],
        ),
        (
            r#"disk "ext" kind="sdcard""#,
            r#"disk "ext" kind="int""#,
            &["8:12: [schema error]: Invalid kind int of disk ext, expected sdcard"],
        ),
        (
            r#"disk "int" kind="int""#,
            r#"disk "int" kind="sdcard""#,
            &["7:12: [schema error]: Invalid kind sdcard of disk int, expected int"],
        ),
        (
            r#"disk "ext" kind="sdcard""#,
            r#"disk "ext""#,
            &["8:1: [schema error]: Missing property kind"],
        ),
        (
            r#"disk "ext""#,
            r#"disk "int""#,
            &[
                "8:6: [name error]: Duplicate disk int",
                "10:9: [reference error]: Unknown disk ext",
            ],
        ),
        (
            r#"nfcp "ser_usb""#,
            r#"nfcp "ser_usb" x=1"#,
            &["5:16: [schema error]: Unknown property x"],
        ),
        (
            r#"nfcp "ser_usb""#,
            "nfcp 1",
            &["5:6: [schema error]: Invalid text 1"],
        ),
        (
            r#"nfcp "ser_usb""#,
            "nfcp",
            &["5:1: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            r#"nfcp "ser_usb""#,
            r#"nfcp "ser_usb" {
    x
}"#,
            &["6:5: [schema error]: Unknown node x"],
        ),
    ];
    let errors = |text: &str| {
        let result = read_board(&file("board.nfboard", text));
        lines("board.nfboard", &result.err().unwrap_or_default())
    };
    assert_eq!(errors(BOARD), [""; 0]);
    for (from, to, expected) in cases {
        assert_eq!(
            errors(&replace(BOARD, from, to)),
            *expected,
            "{from} => {to}"
        );
    }
}
