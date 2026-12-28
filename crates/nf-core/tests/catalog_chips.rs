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

//! Errors of chip descriptions.
//!
//! The cases include every rejected description of the tests of `nodeflight-fw`.

mod common;

use common::descriptions::{Case, FAMILY, FLASH, TYPES, check, errors, file, replace};
use nf_core::catalog::{Descriptions, Hardware};

#[test]
fn invalid_families_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            "pin_tx pin_a02 af=7",
            "pin_tx dma_1_0 channel=1",
            &["13:16: [hardware error]: Invalid resource dma_1_0 in slot pin_tx of uart2"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_rx pin_a02 af=7",
            &["13:9: [hardware error]: Unknown slot pin_rx of uart"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_d02 af=7",
            &["13:16: [reference error]: Unknown resource pin_d02"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_a16 af=7",
            &["13:16: [reference error]: Unknown resource pin_a16"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_a2 af=7",
            &["13:16: [reference error]: Unknown resource pin_a2"],
        ),
        (
            "dma_tx dma_1_3 channel=4",
            "dma_tx dma_3_0 channel=4",
            &["14:16: [reference error]: Unknown resource dma_3_0"],
        ),
        (
            "dma_tx dma_1_3 channel=4",
            "dma_tx dma_1_3",
            &["14:9: [schema error]: Missing property channel"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_a02 af=16",
            &["13:24: [range error]: Invalid value 16 of af, range 0 to 15"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_a02 complementary=#true",
            &["13:9: [schema error]: Missing property af"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_a02 af=7 complementary=1",
            &["13:29: [schema error]: Invalid bool 1"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx af=7",
            &["13:9: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            "pin_tx pin_none",
            "pin_tx pin_none af=1",
            &["11:25: [schema error]: Unknown property af"],
        ),
        (
            "pin_tx pin_a02 af=7",
            "pin_tx pin_a02 af=7\n        pin_tx pin_a02 af=8",
            &["14:16: [hardware error]: Conflicting option pin_a02 of pin_tx"],
        ),
        (
            "        dma_tx dma_2_0 channel=4\n",
            "",
            &["16:5: [hardware error]: Missing option of slot dma_tx in uart1"],
        ),
        (
            "uart uart1 USART1",
            "uart uart2 USART1",
            &["16:5: [name error]: Duplicate instance uart2"],
        ),
        (
            "usb_vcp usb_vcp\n}",
            "usb_vcp uart1\n}",
            &["29:5: [name error]: Duplicate instance uart1"],
        ),
        (
            "usb_vcp usb_vcp\n}",
            "usb_vcp gpio_a01\n}",
            &["29:13: [name error]: Duplicate instance gpio_a01"],
        ),
        (
            "uart uart1 USART1 0",
            "uart uart1 USART1 0.5",
            &["16:23: [schema error]: Invalid storage argument 0.5"],
        ),
        (
            "USART1 0 {",
            "USART1 {",
            &["16:10: [hardware error]: Missing unit of uart1, expected storage argument 2"],
        ),
        (
            "UART4 3 variant=y",
            "UART4 UNIT variant=y",
            &["25:22: [hardware error]: Invalid unit UNIT of uart4, expected int from 0"],
        ),
        (
            "USART1 0 {",
            "USART1 -1 {",
            &["16:23: [schema error]: Invalid storage argument -1"],
        ),
        (
            "usb_vcp usb_vcp\n}",
            "spi spi1\n}",
            &["29:5: [reference error]: Unknown peripheral type spi"],
        ),
        (
            "    gpio\n",
            r#"    gpio ports="ab"
"#,
            &["9:10: [schema error]: Unknown property ports"],
        ),
        (
            "    gpio\n",
            "    uart\n",
            &["9:5: [hardware error]: Invalid pin group of uart, expected type with one pin slot"],
        ),
        (
            "    gpio\n",
            "    gpio\n    gpio gpio_x {\n        pin pin_a00\n    }\n",
            &["10:5: [hardware error]: Invalid instance of gpio, type has pin group"],
        ),
        (
            "    gpio\n",
            "    gpio\n    gpio\n",
            &["10:5: [name error]: Duplicate pin group gpio"],
        ),
        (
            "    dma name=",
            r#"    dma name="dma_{unit}_{member}" {
        units "1" members=4
    }
    dma name="#,
            &["9:5: [schema error]: Duplicate node dma"],
        ),
        (
            r#"member:02}""#,
            r#"member:02}" ref=GPIO_ID"#,
            &["3:38: [schema error]: Unknown property ref"],
        ),
        (
            r#"pin name="pin_{unit}{member:02}" {"#,
            r#"pin ports="abc" {"#,
            &[
                "3:5: [schema error]: Missing property name",
                "3:9: [schema error]: Unknown property ports",
            ],
        ),
        (
            r#"pin name="pin_{unit}{member:02}""#,
            "pin",
            &["3:5: [schema error]: Missing property name"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" "c" members=21845"#,
            &["3:5: [hardware error]: Invalid units of pin, 65535 members, expected at most 65534"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" "c" members=65535"#,
            &["4:27: [range error]: Invalid value 65535 of members, range 1 to 65534"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" "c" members=0"#,
            &["4:27: [range error]: Invalid value 0 of members, range 1 to 65534"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" "c""#,
            &["4:9: [schema error]: Missing property members"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            "units members=16",
            &["4:9: [schema error]: Expected 1 or more arguments, found 0"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" "a" members=16"#,
            &["4:23: [name error]: Duplicate unit a of pin"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" members=16
        units "b" members=8"#,
            &["5:15: [name error]: Duplicate unit b of pin"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "b" "cd" members=16"#,
            &["4:23: [schema error]: Invalid unit cd"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "B" "c" members=16"#,
            &["4:19: [schema error]: Invalid unit B"],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "" "c" members=16"#,
            &[r#"3:5: [hardware error]: Invalid unit "" of pin for name with {unit}"#],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"port "a" members=16"#,
            &["4:9: [schema error]: Unknown node port"],
        ),
        (
            r#"        units "a" "b" "c" members=16
"#,
            "",
            &["3:5: [schema error]: Missing node units"],
        ),
        (
            r#""pin_{unit}{member:02}""#,
            r#""pin_{member:02}""#,
            &[
                r#"3:5: [hardware error]: Invalid units of pin, expected one unit "" for name without {unit}"#,
            ],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""pin_{unit}_{member}""#,
            &["6:9: [schema error]: Invalid name template pin_{unit}_{member}"],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""dma_{unit}1{member}""#,
            &["6:9: [schema error]: Invalid name template dma_{unit}1{member}"],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""dma_{unit}__{member}""#,
            &["6:9: [schema error]: Invalid name template dma_{unit}__{member}"],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""dma_{member}_{unit}""#,
            &["6:9: [schema error]: Invalid name template dma_{member}_{unit}"],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""dma_{unit}_{member:2}""#,
            &["6:9: [schema error]: Invalid name template dma_{unit}_{member:2}"],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""dma_{unit}'{member}""#,
            &["6:9: [schema error]: Invalid name template dma_{unit}'{member}"],
        ),
        (
            r#""dma_{unit}_{member}""#,
            r#""dma_{unit} {member}""#,
            &["6:9: [schema error]: Invalid name template dma_{unit} {member}"],
        ),
        (
            "memory=host {",
            "memory=host {\n    usb_vcp usb_vcp2",
            &[
                "4:5: [schema error]: Invalid order of pin, expected before usb_vcp",
                "7:5: [schema error]: Invalid order of dma, expected before usb_vcp",
            ],
        ),
        (
            "chip small family=fam",
            "chip small family=other",
            &["31:12: [reference error]: Unknown family other"],
        ),
        (
            "chip small",
            "chip big",
            &["37:1: [name error]: Duplicate chip big"],
        ),
        (
            "version=1",
            "version=2",
            &["1:21: [format error]: Unknown version 2, expected 1"],
        ),
        (
            "nodeflight-hardware version=1\n",
            "",
            &["1:1: [format error]: Expected nodeflight-hardware, found family"],
        ),
        (
            "UART4 3 variant=y",
            "UART4 3 variant=x",
            &["25:5: [name error]: Duplicate variant x of uart4"],
        ),
        (
            "UART4 3 variant=y",
            "UART4 3",
            &["25:5: [hardware error]: Missing variant of uart4 in one of its declarations"],
        ),
        (
            "USART1 0 {",
            "USART1 0 variant=a {\n        pin_tx pin_none\n        dma_tx dma_none\n    }\n    uart uart1 USART1 0 {",
            &["20:5: [hardware error]: Missing variant of uart1 in one of its declarations"],
        ),
        (
            "family fam memory=host {",
            "family fam memory=host {\n    /- x",
            &["3:5: [kdl error]: Unsupported KDL: slashdash comment"],
        ),
        (
            "family fam memory=host",
            "family fam memory=rom",
            &["2:12: [schema error]: Invalid keyword rom, expected host, flash"],
        ),
        (
            "family fam memory=host",
            "family fam",
            &["2:1: [schema error]: Missing property memory"],
        ),
        (
            "chip small family=fam",
            "chip small",
            &["31:1: [schema error]: Missing property family"],
        ),
        (
            "chip small",
            "ship small",
            &["31:1: [schema error]: Unknown node ship"],
        ),
    ];
    check("fam.nfchip", FAMILY, cases);
}

#[test]
fn invalid_chips_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart1 uart3 uart4=x",
            &["41:21: [reference error]: Unknown instance uart3 of uart"],
        ),
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart1 usb_vcp",
            &["41:21: [reference error]: Unknown instance usb_vcp of uart"],
        ),
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart1 uart2 uart1",
            &["41:27: [name error]: Duplicate instance uart1"],
        ),
        (
            "with pin a b c",
            "with pin a b",
            &["18:16: [hardware error]: Unknown resource pin_c01 of uart1 on chip big"],
        ),
        (
            "with dma 1 2",
            "with dma 1",
            &["19:16: [hardware error]: Unknown resource dma_2_0 of uart1 on chip big"],
        ),
        (
            "with dma 1 2",
            "with dma 1 3",
            &["39:16: [reference error]: Unknown unit 3 of dma"],
        ),
        (
            "with pin a b c",
            "with pin a b d",
            &["38:18: [reference error]: Unknown unit d of pin"],
        ),
        (
            "with pin a b c",
            "with pin a b b",
            &["38:18: [name error]: Duplicate unit b of pin"],
        ),
        (
            "with pin a b c",
            "with pin a b\n    with pin b",
            &["39:14: [name error]: Duplicate unit b of pin"],
        ),
        (
            "with gpio a b",
            "with gpio a d",
            &["40:17: [reference error]: Unknown unit d of gpio"],
        ),
        (
            "with gpio a b",
            "with gpio a b a",
            &["40:19: [name error]: Duplicate unit a of gpio"],
        ),
        (
            "with pin a b c",
            "with pin a c",
            &["40:17: [hardware error]: Unknown unit b of gpio on chip big"],
        ),
        (
            "with gpio a b\n    with",
            "with gpio a b\n    sram x\n    with",
            &["41:5: [schema error]: Unknown node sram"],
        ),
        (
            "with usb_vcp usb_vcp",
            "with spi spi1",
            &["42:10: [reference error]: Unknown peripheral type spi"],
        ),
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart1 uart4",
            &["41:21: [hardware error]: Missing variant of uart4"],
        ),
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart4=z",
            &["41:15: [reference error]: Unknown variant z of uart4"],
        ),
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart1=x uart4=x",
            &["41:15: [hardware error]: Unexpected variant x of uart1"],
        ),
        (
            "uart2 uart4=y",
            "uart2 uart4",
            &["35:21: [hardware error]: Missing variant of uart4"],
        ),
        (
            "with dma 1 2",
            "",
            &["19:16: [hardware error]: Unknown resource dma_2_0 of uart1 on chip big"],
        ),
        (
            "with dma 1 2",
            "with",
            &["39:5: [schema error]: Expected 1 or more arguments, found 0"],
        ),
        (
            "with dma 1 2",
            "with dma 1 2 x=1",
            &["39:18: [schema error]: Unknown property x"],
        ),
        (
            "with dma 1 2",
            "with 5",
            &["39:10: [schema error]: Invalid name 5"],
        ),
        (
            r#"units "1" "2" members=4"#,
            r#"units "1" "2" members=12"#,
            &[
                "31:1: [hardware error]: Invalid resource order of chip small, dma_1_9 before dma_1_10",
                "37:1: [hardware error]: Invalid resource order of chip big, dma_1_9 before dma_1_10",
            ],
        ),
        (
            r#"units "a" "b" "c" members=16"#,
            r#"units "a" "c" "b" members=16"#,
            &["37:1: [hardware error]: Invalid resource order of chip big, pin_c15 before pin_b00"],
        ),
        (
            "    with uart uart2 uart4=y\n",
            r#"    ram ram origin=0x20000000 size="256K"
"#,
            &["35:5: [hardware error]: Unexpected ram in chip small with memory=host"],
        ),
    ];
    check("fam.nfchip", FAMILY, cases);
}

#[test]
fn invalid_memory_maps_are_errors() {
    let cases: &[Case<'_>] = &[
        (
            r#"sectors="16K*4 64K 128K*3""#,
            r#"sectors="16K*4 64K 128K*2""#,
            &["7:41: [hardware error]: Invalid sectors, 393216 bytes in all, expected 524288"],
        ),
        (
            r#"sectors="16K*4 64K 128K*3""#,
            r#"sectors="16K*4 64Q 128K*3""#,
            &["7:41: [schema error]: Invalid sectors 16K*4 64Q 128K*3"],
        ),
        (
            r#"sectors="16K*4 64K 128K*3""#,
            r#"sectors="16K*0 64K 128K*3""#,
            &["7:41: [schema error]: Invalid sectors 16K*0 64K 128K*3"],
        ),
        (
            r#"sectors="16K*4 64K 128K*3""#,
            r#"sectors="512K""#,
            &["7:41: [schema error]: Invalid sectors 512K"],
        ),
        (
            r#"sectors="16K*4 64K 128K*3""#,
            r#"sectors="16K* 496K""#,
            &["7:41: [schema error]: Invalid sectors 16K* 496K"],
        ),
        (
            r#"size="512K""#,
            "size=512",
            &["7:29: [schema error]: Invalid size 512"],
        ),
        (
            "ram2 origin=0x2004c000",
            "ram2 origin=0x2004b000",
            &["14:5: [hardware error]: Overlapping regions RAM and RAM2"],
        ),
        (
            r#"ram_tcm origin=0x20000000 size="64K""#,
            r#"ram_tcm origin=0x20000000 size="68K""#,
            &["13:5: [hardware error]: Overlapping regions RAM_TCM and RAM"],
        ),
        (
            r#"ram ram origin=0x20000000 size="256K""#,
            r#"ram ram origin=0x08070000 size="256K""#,
            &["8:5: [hardware error]: Overlapping regions FLASH_L1CONF and RAM"],
        ),
        (
            r#"ram ram origin=0x20000000 size="256K""#,
            r#"ram ram origin=0x20000000 size="256K"
    ram ram origin=0x30000000 size="1K""#,
            &["9:5: [name error]: Duplicate region RAM"],
        ),
        (
            r#"ram ram origin=0x20000000 size="256K""#,
            r#"ram ram origin=0x20000000 size="256K"
    ram flash_app origin=0x30000000 size="1K""#,
            &["9:5: [name error]: Duplicate region FLASH_APP"],
        ),
        (
            r#"flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3""#,
            r#"flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3"
    flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3""#,
            &["8:5: [schema error]: Duplicate node flash"],
        ),
        (
            r#"    flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3"
"#,
            "",
            &["5:1: [schema error]: Missing node flash"],
        ),
        (
            "ram ram origin=0x20000000",
            "ram ram1 origin=0x20000000",
            &["5:1: [schema error]: Missing node ram ram"],
        ),
        (
            "ram ram origin=0x20000000",
            "ram Ram origin=0x20000000",
            &["8:9: [schema error]: Invalid name Ram"],
        ),
        (
            "ram ram origin=0x20000000",
            "ram origin=0x20000000",
            &["8:5: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            "ram ram origin=0x20000000",
            r#"ram ram origin="0x20000000""#,
            &["8:13: [schema error]: Invalid address 0x20000000"],
        ),
        (
            r#"ram ram origin=0x20000000 size="256K""#,
            r#"ram ram origin=0xfffff000 size="8K""#,
            &["8:5: [hardware error]: Invalid region RAM, end 0x100001000 above 0x100000000"],
        ),
        (
            r#"ram ram origin=0x20000000 size="256K""#,
            "ram ram origin=0x20000000",
            &["8:5: [schema error]: Missing property size"],
        ),
        (
            r#"flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3""#,
            r#"flash main origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3""#,
            &["7:5: [schema error]: Expected 0 arguments, found 1"],
        ),
        (
            "memory=flash",
            "memory=rom",
            &["2:12: [schema error]: Invalid keyword rom, expected host, flash"],
        ),
        (
            " memory=flash",
            "",
            &["2:1: [schema error]: Missing property memory"],
        ),
        (
            r#"size="1M""#,
            r#"size="2M""#,
            &["11:39: [hardware error]: Invalid sectors, 1048576 bytes in all, expected 2097152"],
        ),
    ];
    check("fam.nfchip", FLASH, cases);
}

#[test]
fn the_flash_has_a_program_and_the_internal_disk() {
    let sectors = [(16 << 10, 4), (64 << 10, 1), (128 << 10, 3)];
    for (property, internal) in [("", 128 << 10), (" l1conf=\"256K\"", 256 << 10)] {
        let text = replace(FLASH, ONE_FLASH, &format!("{ONE_FLASH}{property}"));
        let hardware = hardware(&text, "one");
        let flash = hardware.flash().expect("chip has a flash");
        assert_eq!(flash.range(), 0x0800_0000..0x0808_0000);
        let split = 0x0808_0000 - internal;
        assert_eq!(flash.program(), 0x0800_0000..split);
        assert_eq!(flash.internal(), split..0x0808_0000);
        assert_eq!(flash.sectors().collect::<Vec<_>>(), sectors);
    }
}

/// Line of the flash of the chip `one` of [`FLASH`].
const ONE_FLASH: &str = r#"flash origin=0x08000000 size="512K" sectors="16K*4 64K 128K*3""#;

#[test]
fn a_disk_takes_whole_sectors_at_the_end() {
    // One sector, several, across runs of different sizes, all but the first.
    for size in ["128K", "131072", "384K", "448K", "464K", "496K"] {
        let flash = format!(r#"{ONE_FLASH} l1conf="{size}""#);
        let text = replace(FLASH, ONE_FLASH, &flash);
        assert_eq!(errors("fam.nfchip", &text), [""; 0], "{size}");
    }
    // A count that no list of sectors holds.
    let flash = r#"flash origin=0x08000000 size="256M" sectors="1*268435456" l1conf="3""#;
    let text = replace(FLASH, ONE_FLASH, flash);
    assert_eq!(errors("fam.nfchip", &text), [""; 0]);
}

#[test]
fn a_disk_of_the_size_moves_the_start_of_its_region() {
    // FLASH_APP is 0x08000000 to 0x08004000, the disk follows.
    let flash = format!(r#"{ONE_FLASH} l1conf="496K""#);
    let text = replace(FLASH, ONE_FLASH, &flash);
    let below = replace(
        &text,
        r#"ram ram origin=0x20000000 size="256K""#,
        r#"ram ram origin=0x20000000 size="256K"
    ram low origin=0x08003fff size="1""#,
    );
    assert_eq!(
        errors("fam.nfchip", &below),
        ["9:5: [hardware error]: Overlapping regions FLASH_APP and LOW"]
    );
    let above = replace(&below, "low origin=0x08003fff", "low origin=0x08004000");
    assert_eq!(
        errors("fam.nfchip", &above),
        ["9:5: [hardware error]: Overlapping regions FLASH_L1CONF and LOW"]
    );
}

#[test]
fn invalid_disk_sizes_are_errors() {
    let partial = |bytes: u64| {
        format!(
            "7:68: [hardware error]: Invalid l1conf, {bytes} bytes, \
             expected whole sectors at end of flash"
        )
    };
    let all = "7:68: [hardware error]: Invalid l1conf, 524288 bytes, \
               expected at least one sector left for program";
    for (value, expected) in [
        // Not on a sector boundary.
        (r#""64K""#, partial(64 * 1024)),
        (r#""192K""#, partial(192 * 1024)),
        (r#""1""#, partial(1)),
        // Larger than the flash.
        (r#""513K""#, partial(513 * 1024)),
        (r#""1M""#, partial(1024 * 1024)),
        // The whole flash.
        (r#""512K""#, all.to_owned()),
        (r#""0""#, "7:68: [schema error]: Invalid size 0".to_owned()),
        (
            r#""64Q""#,
            "7:68: [schema error]: Invalid size 64Q".to_owned(),
        ),
        (
            r#""""#,
            r#"7:68: [schema error]: Invalid size """#.to_owned(),
        ),
        (
            "131072",
            "7:68: [schema error]: Invalid size 131072".to_owned(),
        ),
    ] {
        let flash = format!("{ONE_FLASH} l1conf={value}");
        let text = replace(FLASH, ONE_FLASH, &flash);
        assert_eq!(errors("fam.nfchip", &text), [expected], "{value}");
    }
}

/// [`FAMILY`] with `channels` on its `dma` node and `channel` in the option of
/// the slot `dma_tx` of `uart2`.
fn dma(channels: &str, channel: &str) -> String {
    let text = replace(
        FAMILY,
        r#"dma name="dma_{unit}_{member}""#,
        &format!(r#"dma name="dma_{{unit}}_{{member}}"{channels}"#),
    );
    replace(
        &text,
        "dma_tx dma_1_3 channel=4",
        &format!("dma_tx dma_1_3 channel={channel}"),
    )
}

#[test]
fn channels_bound_the_channel_of_an_option() {
    for (channels, last) in [
        ("", 15),
        (" channels=1", 0),
        (" channels=16", 15),
        (" channels=256", 255),
    ] {
        // Every option of the family uses channel 4.
        let valid = dma(channels, &last.to_string()).replace("channel=4\n", "channel=0\n");
        assert_eq!(errors("fam.nfchip", &valid), [""; 0], "{channels}");
        let above = dma(channels, &(last + 1).to_string()).replace("channel=4\n", "channel=0\n");
        let expected = format!(
            "[range error]: Invalid value {} of channel, range 0 to {last}",
            last + 1
        );
        let found = errors("fam.nfchip", &above);
        assert!(
            matches!(&found[..], [error] if error.ends_with(&expected)),
            "{channels}: {found:?}"
        );
    }
}

#[test]
fn invalid_channel_counts_are_errors() {
    for (value, expected) in [
        (
            "0",
            "[range error]: Invalid value 0 of channels, range 1 to 256",
        ),
        (
            "257",
            "[range error]: Invalid value 257 of channels, range 1 to 256",
        ),
        ("#true", "[schema error]: Invalid int #true"),
        (r#""16""#, "[schema error]: Invalid int 16"),
    ] {
        let found = errors("fam.nfchip", &dma(&format!(" channels={value}"), "4"));
        assert!(
            matches!(&found[..], [error] if error.ends_with(expected)),
            "{value}: {found:?}"
        );
    }
    let pin = replace(
        FAMILY,
        r#"pin name="pin_{unit}{member:02}""#,
        r#"pin name="pin_{unit}{member:02}" channels=16"#,
    );
    let found = errors("fam.nfchip", &pin);
    assert!(
        matches!(&found[..], [error] if error.ends_with("[schema error]: Unknown property channels")),
        "{found:?}"
    );
}

/// Selection of the pins of the chip `big` of [`FAMILY`].
const BIG_PINS: &str = "with pin a b c";

/// Returns the peripherals of the chip `target` of a description.
fn hardware(text: &str, target: &str) -> Hardware {
    let files = [file("types.nfperiph", TYPES), file("fam.nfchip", text)];
    let descriptions = Descriptions::read(&files).expect("description is valid");
    let catalog = descriptions.into_catalog(Some(target));
    let catalog = catalog.expect("description has the chip");
    catalog.hardware().expect("target has hardware").clone()
}

/// Returns the resources that an instance accepts, slot by slot.
fn accepted(hardware: &Hardware, instance: &str) -> Vec<Vec<String>> {
    let instance = hardware.instance(instance).expect("chip has the instance");
    let slots = instance.slots();
    slots
        .map(|(_, resources)| resources.iter().map(ToString::to_string).collect())
        .collect()
}

/// Returns the names `<head><member>` of the first members of a port.
fn port(head: &str, members: u32) -> impl Iterator<Item = String> {
    (0..members).map(move |member| format!("{head}{member:02}"))
}

#[test]
fn a_limit_takes_the_last_pins_of_a_group() {
    let pins = "with pin a members=10\n    with pin b members=3\n    with pin c";
    let limited = hardware(&replace(FAMILY, BIG_PINS, pins), "big");
    let names = limited.instances().map(|(name, _)| name);
    let names: Vec<&str> = names.filter(|name| name.starts_with("gpio_")).collect();
    let expected: Vec<String> = port("gpio_a", 10).chain(port("gpio_b", 3)).collect();
    assert_eq!(names, expected);
    assert_eq!(accepted(&limited, "gpio_a09"), [["pin_a09"]]);
}

#[test]
fn a_limit_holds_for_every_unit_of_its_node() {
    let text = replace(FAMILY, "with gpio a b", "with gpio a b c");
    let pins = "with pin c a members=10\n    with pin b";
    let limited = hardware(&replace(&text, BIG_PINS, pins), "big");
    let names = limited.instances().map(|(name, _)| name);
    let names: Vec<&str> = names.filter(|name| name.starts_with("gpio_")).collect();
    let expected = port("gpio_a", 10)
        .chain(port("gpio_b", 16))
        .chain(port("gpio_c", 10));
    assert_eq!(names, expected.collect::<Vec<_>>());
}

#[test]
fn a_limit_of_all_members_changes_nothing() {
    let all = replace(FAMILY, BIG_PINS, "with pin a b c members=16");
    let all = replace(&all, "with dma 1 2", "with dma 1 2 members=4");
    assert_eq!(hardware(&all, "big"), hardware(FAMILY, "big"));
}

#[test]
fn a_limit_is_that_of_one_chip() {
    let limited = replace(FAMILY, BIG_PINS, "with pin a b c members=10");
    assert_eq!(hardware(&limited, "small"), hardware(FAMILY, "small"));
    assert_ne!(hardware(&limited, "big"), hardware(FAMILY, "big"));
}

#[test]
fn options_beyond_a_limit_are_left_out() {
    let text = replace(
        FAMILY,
        "        pin_tx pin_c01 af=8 complementary=#true\n",
        "        pin_tx pin_a10 af=7\n        pin_tx pin_c01 af=8\n        pin_tx pin_a03 af=7\n",
    );
    let text = replace(&text, BIG_PINS, "with pin a members=10\n    with pin b c");
    assert_eq!(
        accepted(&hardware(&text, "big"), "uart1"),
        [vec!["pin_a09", "pin_c01", "pin_a03"], vec!["dma_2_0"]]
    );
    // The option for no resource counts where the slot lists it.
    let text = replace(FAMILY, BIG_PINS, "with pin a members=2\n    with pin b c");
    let text = replace(
        &text,
        "with dma 1 2",
        "with dma 1 members=3\n    with dma 2",
    );
    assert_eq!(
        accepted(&hardware(&text, "big"), "uart2"),
        [["pin_none"], ["dma_none"]]
    );
}

#[test]
fn a_limit_shortens_the_order_of_names() {
    // The names of members without leading zeros are in order up to 9.
    let text = replace(
        FAMILY,
        r#"units "1" "2" members=4"#,
        r#"units "1" "2" members=12"#,
    );
    let text = replace(&text, "with dma 1 2", "with dma 1 2 members=10");
    let text = replace(&text, "with dma 1\n", "with dma 1 members=10\n");
    assert_eq!(errors("fam.nfchip", &text), [""; 0]);
    let above = replace(&text, "with dma 1 2 members=10", "with dma 1 2 members=11");
    assert_eq!(
        errors("fam.nfchip", &above),
        ["37:1: [hardware error]: Invalid resource order of chip big, dma_1_9 before dma_1_10"]
    );
}

#[test]
fn a_limit_keeps_the_claims_of_the_family() {
    let text = r#"nodeflight-hardware version=1
family fam memory=host {
    pin name="pin_{unit}{member:05}" {
        units "a" "b" members=32767
    }
    dma name="dma_{unit}_{member}" {
        units "1" members=8
    }
}
chip big family=fam {
    with pin a b members=8
    with dma 1 members=1
}
"#;
    assert_eq!(
        errors("fam.nfchip", text),
        [
            "10:1: [hardware error]: Invalid resources of chip big, 65542 claims, expected at most 65536"
        ]
    );
}

#[test]
fn invalid_limits_are_errors() {
    for (value, code) in [
        ("0", "range"),
        ("-1", "range"),
        ("17", "range"),
        ("4294967297", "range"),
        ("99999999999999999999", "range"),
        ("1.5", "schema"),
        (r#""8""#, "schema"),
        ("#true", "schema"),
    ] {
        let text = replace(FAMILY, BIG_PINS, &format!("{BIG_PINS} members={value}"));
        let shown = value.trim_matches('"');
        let expected = format!("38:20: [{code} error]: Invalid members {shown}, expected 1 to 16");
        assert_eq!(errors("fam.nfchip", &text), [expected], "{value}");
    }
    let cases: &[Case<'_>] = &[
        (
            "with dma 1 2",
            "with dma 1 2 members=5",
            &["39:18: [range error]: Invalid members 5, expected 1 to 4"],
        ),
        (
            BIG_PINS,
            "with pin a b c\n    with pin members=4",
            &["39:14: [schema error]: Missing unit names after with pin"],
        ),
        (
            BIG_PINS,
            "with pin a b c pins=4",
            &["38:20: [schema error]: Unknown property pins"],
        ),
        (
            BIG_PINS,
            "with pin a b c\n    with pin a members=4",
            &["39:14: [name error]: Duplicate unit a of pin"],
        ),
        (
            BIG_PINS,
            "with pin a b c a members=17",
            &[
                "38:20: [name error]: Duplicate unit a of pin",
                "38:22: [range error]: Invalid members 17, expected 1 to 16",
            ],
        ),
        // The bound is not known.
        (
            BIG_PINS,
            "with pin a b d members=17",
            &["38:18: [reference error]: Unknown unit d of pin"],
        ),
        (
            "with gpio a b",
            "with gpio a b members=4",
            &["40:19: [schema error]: Unknown property members"],
        ),
        (
            "with uart uart1 uart2 uart4=x",
            "with uart uart1 uart2 uart4=x members=4",
            &["41:35: [reference error]: Unknown instance members of uart"],
        ),
        // Every chip is checked.
        (
            "with pin a b\n",
            "with pin a b members=17\n",
            &["32:18: [range error]: Invalid members 17, expected 1 to 16"],
        ),
    ];
    check("fam.nfchip", FAMILY, cases);
    // The smallest unit of the node bounds the limit.
    let units = "units \"a\" \"b\" members=16\n        units \"c\" members=8";
    let text = replace(FAMILY, r#"units "a" "b" "c" members=16"#, units);
    let cases: &[Case<'_>] = &[
        (BIG_PINS, "with pin a b c members=8", &[]),
        (
            BIG_PINS,
            "with pin a b c members=9",
            &["39:20: [range error]: Invalid members 9, expected 1 to 8"],
        ),
    ];
    check("fam.nfchip", &text, cases);
}

#[test]
fn a_limit_leaves_an_option_for_every_slot() {
    let cases: &[Case<'_>] = &[
        // A unit that the chip lacks is no limit.
        (
            BIG_PINS,
            "with pin a b members=10",
            &["18:16: [hardware error]: Unknown resource pin_c01 of uart1 on chip big"],
        ),
        (
            BIG_PINS,
            "with pin a b members=1",
            &["18:16: [hardware error]: Unknown resource pin_c01 of uart1 on chip big"],
        ),
        (
            BIG_PINS,
            "with pin a b c members=1",
            &[
                "16:5: [hardware error]: Missing option of arg pin_tx in uart1 on chip big: every pin beyond members",
            ],
        ),
        (
            "with dma 1 2",
            "with dma 1 members=2\n    with dma 2",
            &[
                "21:5: [hardware error]: Missing option of arg dma_tx in uart4 on chip big: every dma beyond members",
            ],
        ),
        // The variant of the chip counts.
        (
            "with pin a b\n",
            "with pin a\n    with pin b members=1\n",
            &[
                "25:5: [hardware error]: Missing option of arg pin_tx in uart4 on chip small: every pin beyond members",
            ],
        ),
    ];
    check("fam.nfchip", FAMILY, cases);
    let outside = replace(FAMILY, "pin_tx pin_a02", "pin_tx pin_a16");
    assert_eq!(
        errors(
            "fam.nfchip",
            &replace(&outside, BIG_PINS, "with pin a b c members=10")
        ),
        ["13:16: [reference error]: Unknown resource pin_a16"]
    );
}

#[test]
fn a_family_needs_no_dma_node() {
    let text = r#"nodeflight-hardware version=1
family fam memory=host {
    pin name="pin_{unit}{member:02}" {
        units "a" members=16
    }
    gpio
    usb_vcp usb_vcp
}
chip one family=fam {
    with pin a
    with gpio a
    with usb_vcp usb_vcp
}
"#;
    assert_eq!(errors("fam.nfchip", text), [""; 0]);
}

#[test]
fn an_instance_has_at_most_255_options() {
    let option = "        dma_tx dma_2_0 channel=4\n";
    assert_eq!(
        errors("fam.nfchip", &replace(FAMILY, option, &option.repeat(253))),
        [""; 0]
    );
    assert_eq!(
        errors("fam.nfchip", &replace(FAMILY, option, &option.repeat(254))),
        ["16:5: [hardware error]: Invalid instance uart1, 256 options, expected at most 255"]
    );
}

#[test]
fn a_chip_has_at_most_65536_claims() {
    let text = r#"nodeflight-hardware version=1
family fam memory=host {
    pin name="pin_{unit}{member:05}" {
        units "a" "b" members=32764
    }
    dma name="dma_{unit}_{member}" {
        units "1" members=8
    }
}
chip big family=fam {
    with pin a b
    with dma 1
}
"#;
    assert_eq!(errors("fam.nfchip", text), [""; 0]);
    assert_eq!(
        errors("fam.nfchip", &replace(text, "32764", "32767")),
        [
            "10:1: [hardware error]: Invalid resources of chip big, 65542 claims, expected at most 65536"
        ]
    );
}
