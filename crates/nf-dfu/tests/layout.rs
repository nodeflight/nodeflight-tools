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

//! Layouts of a flash and their texts.

use nf_dfu::Layout;

const K: u64 = 1024;

#[test]
fn descriptions_of_the_boot_loader() {
    for (description, text) in [
        (
            "@Internal Flash  /0x08000000/04*032Kg,01*128Kg,03*256Kg",
            "0x08000000 32K*4 128K 256K*3",
        ),
        (
            "@Internal Flash   /0x08000000/04*016Kg,01*64Kg,03*128Kg",
            "0x08000000 16K*4 64K 128K*3",
        ),
        // Runs of the same size are one run.
        (
            "@Internal Flash /0x08000000/1*1Mg,1*1Mg",
            "0x08000000 1024K*2",
        ),
        ("@X/0x00000000/2*100Bg,1*7 g,1*9g", "0x00000000 100*2 7 9"),
    ] {
        let layout = Layout::from_description(description).unwrap();
        assert_eq!(layout.to_string(), text);
        assert_eq!(text.parse(), Ok(layout));
    }
}

#[test]
fn unknown_descriptions() {
    for description in [
        "",
        "@Internal Flash",
        "@Internal Flash  /0x08000000",
        "@Internal Flash  /0x08000000/",
        "@Internal Flash  /08000000/04*032Kg",
        "@Internal Flash  /0x/04*032Kg",
        "@Internal Flash  /0x+8000000/04*032Kg",
        "@Internal Flash  /0x08000000/04*032K",
        // Read only.
        "@Internal Flash  /0x08000000/04*032Ka",
        "@Internal Flash  /0x08000000/00*032Kg",
        "@Internal Flash  /0x08000000/04*000Kg",
        "@Internal Flash  /0x08000000/+4*032Kg",
        "@Internal Flash  /0x08000000/4*32Kg,",
        "@Internal Flash  /0x08000000/99999999999*1Kg",
        "@Internal Flash  /0x08000000/1*99999999999999999Mg",
        "@Internal Flash  /0xffff0000/04*032Kg",
        "@Internal Flash  /0x08000000/04*032Kg/0x08100000/04*032Kg",
        "@Internal Flash  /0x08000000/04*032Kg/",
    ] {
        assert!(
            Layout::from_description(description).is_err(),
            "{description}"
        );
    }
}

#[test]
fn unknown_texts() {
    for text in [
        "",
        "0x08000000",
        "08000000 1K",
        "0x08000000 ",
        "0x08000000 1K*0",
        "0x0 1K  2K",
    ] {
        assert!(text.parse::<Layout>().is_err(), "{text}");
    }
}

#[test]
fn sectors_have_addresses_and_offsets() {
    let layout = Layout::new(0x0800_0000, [(16 * K, 4), (64 * K, 1), (128 * K, 3)]).unwrap();
    assert_eq!(layout.size(), 512 << 10);
    let sectors: Vec<_> = layout.sectors().collect();
    assert_eq!(sectors.len(), 8);
    assert_eq!(sectors[5].index(), 5);
    assert_eq!(sectors[5].start(), 0x0802_0000);
    assert_eq!(sectors[5].offsets(&layout), 0x20000..0x40000);
    assert_eq!(layout.address(0x20000), 0x0802_0000);
}
