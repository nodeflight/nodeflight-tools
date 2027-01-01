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

//! Peripheral types of a source tree with several families of chips.

mod common;

use common::descriptions::{FAMILY, TYPES, file, replace};
use common::projects::texts;
use nf_core::catalog::{Catalog, Descriptions};

const F7: &str = "src/target/stm/f7/f7.nfchip";
const F4: &str = "src/target/stm/f4/f4.nfchip";
const NRF: &str = "src/target/nrf/nrf.nfchip";

/// Returns a family of its own, with the chips `<name>small` and `<name>big`.
fn family(name: &str) -> String {
    let text = FAMILY.replace("chip small", &format!("chip {name}small"));
    text.replace("chip big", &format!("chip {name}big"))
}

/// Returns the types with another documentation of `uart`.
fn types(doc: &str) -> String {
    replace(TYPES, "Serial.", doc)
}

/// Returns the types without `usb_vcp`, and the file with it alone.
fn without_usb(doc: &str) -> (String, String) {
    let text = types(doc);
    let (own, usb) = text.split_once("peripheral usb_vcp").expect("type exists");
    let header = TYPES.lines().next().expect("first line");
    (own.to_owned(), format!("{header}\nperipheral usb_vcp{usb}"))
}

fn read(files: &[(&str, &str)]) -> Result<Descriptions, Vec<String>> {
    let files: Vec<_> = files.iter().map(|(name, text)| file(name, text)).collect();
    Descriptions::read(&files).map_err(|errors| texts(&errors))
}

fn errors(files: &[(&str, &str)]) -> Vec<String> {
    read(files).err().unwrap_or_default()
}

/// Returns the path of the type of `uart2` on a chip.
fn place(files: &[(&str, &str)], chip: &str) -> String {
    let catalog = read(files)
        .expect("files are valid")
        .into_catalog(Some(chip));
    let catalog: Catalog = catalog.expect("chip exists");
    let hardware = catalog.hardware().expect("target has hardware");
    let instance = hardware.instance("uart2").expect("instance exists");
    instance.peripheral_type().location.path.to_string()
}

#[test]
fn each_family_has_its_own_types() {
    let (stm, usb) = without_usb("STM.");
    let (nrf, _) = without_usb("NRF.");
    let (f7, f4, other) = (family("f7"), family("f4"), family("nrf"));
    let files = [
        (F7, f7.as_str()),
        (F4, &f4),
        (NRF, &other),
        // One type for all chips, and one file for the two families of a directory.
        ("src/usb/usb.nfperiph", &usb),
        ("src/target/stm/peripheral/t.nfperiph", &stm),
        ("src/target/nrf/peripheral/t.nfperiph", &nrf),
    ];
    assert_eq!(errors(&files), [""; 0]);
    for (chip, family) in [("f7big", "stm"), ("f4big", "stm"), ("nrfbig", "nrf")] {
        let expected = format!("src/target/{family}/peripheral/t.nfperiph");
        assert_eq!(place(&files, chip), expected, "{chip}");
    }
}

#[test]
fn the_deepest_common_directory_counts() {
    let (near, far) = (types("Near."), types("Far."));
    let chips = family("f7");
    // More steps from the chip file, but more directories in common.
    let files = [
        ("src/target/stm/f7/f7.nfchip", chips.as_str()),
        ("src/target/stm/a/b/c/t.nfperiph", &near),
        ("src/t.nfperiph", &far),
    ];
    assert_eq!(place(&files, "f7big"), "src/target/stm/a/b/c/t.nfperiph");
}

#[test]
fn two_types_at_the_same_depth_are_one_error() {
    let types = types("Serial.");
    let (f7, f4) = (family("f7"), family("f4"));
    let found = errors(&[
        (F7, &f7),
        (F4, &f4),
        ("src/target/stm/a/t.nfperiph", &types),
        ("src/target/stm/b/t.nfperiph", &types),
    ]);
    let expected = [("2:12", "uart"), ("12:12", "gpio"), ("18:12", "usb_vcp")].map(|(at, name)| {
        format!(
            "src/target/stm/b/t.nfperiph:{at}: error: [catalog error]: Duplicate peripheral {name}, also src/target/stm/a/t.nfperiph"
        )
    });
    assert_eq!(found, expected);
}

#[test]
fn a_type_of_another_family_is_unknown() {
    let (stm, usb) = without_usb("STM.");
    let (f7, other) = (family("f7"), family("nrf"));
    let found = errors(&[
        (F7, &f7),
        (NRF, &other),
        ("src/usb/usb.nfperiph", &usb),
        ("src/target/stm/peripheral/t.nfperiph", &stm),
    ]);
    assert!(!found.is_empty());
    for error in found {
        assert!(error.starts_with(NRF), "{error}");
        assert!(error.contains("Unknown peripheral type "), "{error}");
    }
}
