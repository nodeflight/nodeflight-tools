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

//! Readers and netlist checks on damaged descriptions and netlists.

mod common;

use std::fs;

use common::descriptions::{FAMILY, FLASH, INDEX, MODULES, TYPES, UNITS, export_files};
use common::{Random, mutate};
use nf_core::catalog::{Catalog, Descriptions, read_board};
use nf_core::diagnostic::Diagnostic;
use nf_core::netlist::{PathMap, SourceFile, check};

const PIECES: [&[u8]; 32] = [
    b"\"",
    b" ",
    b"\n",
    b"{",
    b"}\n",
    b"=",
    b";",
    b"\\",
    b"\xc3\xa5",
    b"\xff",
    b"-",
    b"0",
    b"1",
    b"99999999999999999999",
    b"1e30",
    b"0.5",
    b"#true",
    b"\"\"",
    b"{}",
    b"{unit}",
    b"{member:02}",
    b"units \"\" members=65534\n",
    b"variant=x",
    b"optional=#true",
    b"default=1",
    b"quantity=\"x^-2147483647*x^-2\"",
    b"pin_none",
    b"with pin a b c\n",
    b"with dma\n",
    b"size=\"4096M\"",
    b"sectors=\"1M*18446744073709551615 1\"",
    b"doc \"D\"\n",
];

fn check_diagnostics(diagnostics: &[Diagnostic]) {
    assert!(diagnostics.is_sorted());
    for diagnostic in diagnostics {
        assert!(!diagnostic.to_string().contains(char::is_control));
    }
}

fn read(path: &std::path::Path) -> Vec<u8> {
    fs::read(path).expect("fixture is readable")
}

#[test]
fn damaged_descriptions_do_not_panic() {
    let chip = common::root().join("firmware/src/platform/stm32f4xx/stm32f4xx.nfchip");
    let chip = String::from_utf8(read(&chip)).expect("fixture is UTF-8");
    let sets = [FAMILY, FLASH, &chip].map(|chip| {
        [
            ("units.nfunits", UNITS),
            ("m.nfmod", MODULES),
            ("types.nfperiph", TYPES),
            ("fam.nfchip", chip),
        ]
    });
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut valid, mut invalid) = (0, 0);
    for round in 0..6000 {
        // The large file takes most of the time.
        let set = if round % 50 == 0 { 2 } else { random.next(2) };
        let mut files = sets[set].map(|(name, text)| SourceFile {
            name: name.to_owned(),
            bytes: text.as_bytes().to_vec(),
        });
        let file = random.next(files.len());
        for _ in 0..=random.next(2) {
            mutate(&mut files[file].bytes, &PIECES, &mut random);
        }
        match Descriptions::read(&files) {
            Ok(descriptions) => {
                valid += 1;
                let target = descriptions.targets().first().map(|t| (*t).to_owned());
                assert!(descriptions.into_catalog(target.as_deref()).is_some());
            }
            Err(errors) => {
                assert!(!errors.is_empty());
                check_diagnostics(&errors);
                invalid += 1;
            }
        }
    }
    assert!(
        valid > 100 && invalid > 2000,
        "{valid} valid, {invalid} invalid"
    );
}

#[test]
fn damaged_boards_and_indexes_do_not_panic() {
    let board = read(&common::descriptions("nfboard")[0]);
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    for _ in 0..3000 {
        let mut damaged = SourceFile {
            name: "board.nfboard".to_owned(),
            bytes: board.clone(),
        };
        mutate(&mut damaged.bytes, &PIECES, &mut random);
        check_diagnostics(&read_board(&damaged).err().unwrap_or_default());

        let mut files = export_files();
        let mut index = INDEX.as_bytes().to_vec();
        mutate(&mut index, &PIECES, &mut random);
        files.insert("catalog.nfcat".to_owned(), index);
        check_diagnostics(&Catalog::export(&files).err().unwrap_or_default());
    }
}

#[test]
fn damaged_netlists_do_not_panic_with_a_catalog() {
    let files: Vec<SourceFile> = Descriptions::SUFFIXES
        .iter()
        .flat_map(|suffix| common::descriptions(suffix))
        .map(|path| SourceFile {
            name: path.display().to_string(),
            bytes: read(&path),
        })
        .collect();
    let descriptions = Descriptions::read(&files).expect("fixtures are valid");
    let catalog = descriptions.into_catalog(Some("stm32f746xg"));
    let catalog = catalog.expect("target exists");
    let netlists: Vec<_> = common::netlists().iter().map(|path| read(path)).collect();
    let words = netlists
        .iter()
        .flat_map(|text| text.split(|b| b" \n".contains(b)));
    let mut pieces: Vec<&[u8]> = words.collect();
    pieces.sort_unstable();
    pieces.dedup();
    pieces.extend([
        &b" "[..],
        b"\n",
        b" - ",
        b"@",
        b".",
        b"\nmod a add_f ",
        b"\nend x\n",
    ]);

    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut without_error = 0;
    for _ in 0..6000 {
        let mut text = netlists[random.next(netlists.len())].clone();
        for _ in 0..random.next(4) {
            mutate(&mut text, &pieces, &mut random);
        }
        let start = SourceFile {
            name: "main".to_owned(),
            bytes: text,
        };
        let plain = check(start.clone(), &PathMap::default(), None);
        let found = check(start, &PathMap::default(), Some(&catalog));
        check_diagnostics(&found);
        // The catalog adds errors and hides none.
        assert!(plain.iter().all(|error| found.contains(error)));
        without_error += usize::from(found.is_empty());
    }
    assert!(without_error > 100, "{without_error} without error");
}
