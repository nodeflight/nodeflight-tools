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

//! Description files that the tests of the readers vary.

use std::collections::BTreeMap;

use nf_core::catalog::Descriptions;
use nf_core::diagnostic::Diagnostic;
use nf_core::netlist::SourceFile;

/// Quantities.
pub const UNITS: &str = r#"nodeflight-units version=1
unit time symbol="s" {
    doc "Time."
}
unit angle symbol="rad" {
    doc "Angle."
}
"#;

/// Module with every kind of argument.
pub const MODULES: &str = r#"nodeflight-modules version=1
module m {
    doc "M."
    arg p kind=peripheral type=any optional=#true {
        doc "P."
    }
    arg s kind=scheduler dir=in {
        doc "S."
    }
    arg a kind=link type=float quantity="x/time" min=-1 max=1 {
        doc "A."
    }
    arg c kind=const type=int quantity="1" min=1 max=10 default=5 {
        doc "C."
    }
    arg t kind=string {
        doc "T."
    }
    output o type=float quantity="x" {
        doc "O."
    }
    output b type=bool {
        doc "B."
    }
}
"#;

/// Peripheral types: numbered, with a pin group and without slots.
pub const TYPES: &str = r#"nodeflight-peripherals version=1
peripheral uart type=serial {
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
"#;

/// Family with variants and two chips.
pub const FAMILY: &str = r#"nodeflight-hardware version=1
family fam memory=host {
    pin name="pin_{unit}{member:02}" {
        units "a" "b" "c" members=16
    }
    dma name="dma_{unit}_{member}" {
        units "1" "2" members=4
    }
    gpio
    uart uart2 USART2 1 {
        pin_tx pin_none
        dma_tx dma_none
        pin_tx pin_a02 af=7
        dma_tx dma_1_3 channel=4
    }
    uart uart1 USART1 0 {
        pin_tx pin_a09 af=7
        pin_tx pin_c01 af=8 complementary=#true
        dma_tx dma_2_0 channel=4
    }
    uart uart4 UART4 3 variant=x {
        pin_tx pin_a00 af=8
        dma_tx dma_1_2 channel=4
    }
    uart uart4 UART4 3 variant=y {
        pin_tx pin_b01 af=8
        dma_tx dma_1_2 channel=4
    }
    usb_vcp usb_vcp
}
chip small family=fam {
    with pin a b
    with dma 1
    with gpio a
    with uart uart2 uart4=y
}
chip big family=fam {
    with pin a b c
    with dma 1 2
    with gpio a b
    with uart uart1 uart2 uart4=x
    with usb_vcp usb_vcp
}
"#;

/// Family with memory maps.
pub const FLASH: &str = r#"nodeflight-hardware version=1
family fam memory=flash {
    usb_vcp usb_vcp
}
chip one family=fam {
    with usb_vcp usb_vcp
    flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3"
    ram ram origin=0x20000000 size="256K"
}
chip two family=fam {
    flash origin=0x08000000 size="1M" sectors="32K*4 128K 256K*3"
    ram ram_tcm origin=0x20000000 size="64K"
    ram ram origin=0x20010000 size="240K"
    ram ram2 origin=0x2004c000 size="16K"
}
"#;

/// Board metadata.
pub const BOARD: &str = r#"nodeflight-board version=1
name "Test board"
vendor "Vendor"
target "stm32f722xe"
nfcp "ser_usb"
log "uart_st"
disk "int" kind="int"
disk "ext" kind="sdcard"
usb-msc "int"
usb-msc "ext"
chain "/ext/nf/main.nfnet"
"#;

/// Text to replace once, its replacement, and the errors as
/// `<line>:<column>: [<code>]: <headline>`.
pub type Case<'a> = (&'a str, &'a str, &'a [&'a str]);

/// Replaces the first `from` of `base`, which must be there.
pub fn replace(base: &str, from: &str, to: &str) -> String {
    assert!(base.contains(from), "{from}");
    base.replacen(from, to, 1)
}

/// Builds a file.
pub fn file(name: &str, text: &str) -> SourceFile {
    SourceFile {
        name: name.to_owned(),
        bytes: text.as_bytes().to_vec(),
    }
}

/// Returns the lines of diagnostics that are errors of the file `name`.
pub fn lines(name: &str, diagnostics: &[Diagnostic]) -> Vec<String> {
    let line = |diagnostic: &Diagnostic| {
        assert_eq!(diagnostic.path, name);
        let text = diagnostic.to_string();
        text[name.len() + 1..].replacen(" error: ", " ", 1)
    };
    diagnostics.iter().map(line).collect()
}

/// Reads valid files of every format with `text` in place of the file `name`.
/// Returns its errors.
pub fn errors(name: &str, text: &str) -> Vec<String> {
    let files = [
        ("units.nfunits", UNITS),
        ("m.nfmod", MODULES),
        ("types.nfperiph", TYPES),
        ("fam.nfchip", FAMILY),
    ];
    let files = files.map(|(path, valid)| file(path, if path == name { text } else { valid }));
    let result = Descriptions::read(&files);
    lines(name, &result.err().unwrap_or_default())
}

/// Checks that `base` is valid as the file `name`, and that every change of
/// `cases` gives its errors.
pub fn check(name: &str, base: &str, cases: &[Case<'_>]) {
    assert_eq!(errors(name, base), [""; 0]);
    for (from, to, expected) in cases {
        assert_eq!(
            errors(name, &replace(base, from, to)),
            *expected,
            "{from} => {to}"
        );
    }
}

/// Catalog index.
pub const INDEX: &str = r#"nodeflight-catalog version=1
deployment test-board
target big
format "0.1"
firmware commit="e059299000000000000000000000000000000000-dirty" build-id="5d0c9a1f3be8e2e6a0f4d1c27b8a90e3f1c4b2d7"
"#;

/// Returns the files of a valid catalog directory.
pub fn export_files() -> BTreeMap<String, Vec<u8>> {
    let board = replace(BOARD, "stm32f722xe", "big");
    let files = [
        ("catalog.nfcat", INDEX),
        ("board.nfboard", &board),
        ("int/boot.nfnet", "begin boot 0.1\nend boot\n"),
        ("int/defaults.nfnet", "begin defaults 0.1\nend defaults\n"),
        ("units.nfunits", UNITS),
        ("modules/m.nfmod", MODULES),
        ("hw/types.nfperiph", TYPES),
        ("hw/fam.nfchip", FAMILY),
    ];
    let bytes = |(path, text): (&str, &str)| (path.to_owned(), text.as_bytes().to_vec());
    files.into_iter().map(bytes).collect()
}
