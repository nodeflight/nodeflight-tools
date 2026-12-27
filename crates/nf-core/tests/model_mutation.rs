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

//! Reading and formatting of damaged project files.

mod common;

use common::projects::{assert_same_model, format, model_text, sources};
use common::{Random, mutate};
use nf_core::model::{SourceFile, canonical, check};

/// Runs per file.
const RUNS: usize = 300;

const PIECES: [&[u8]; 35] = [
    b"\n",
    b";",
    b" ",
    b"{",
    b"}",
    b"\"",
    b"// c\n",
    b"\r\n",
    b"1",
    b"-0.0",
    b"1e2",
    b"0x1F",
    b"#true",
    b"at 1 2\n",
    b" orient=right",
    b" pin_rx=pin_none",
    b"block a module=b { at 0 0; }\n",
    b"doc \"x\"\n",
    b" from=\"a.b\"",
    b" param=p",
    b" priority=1",
    b" min=1 max=2",
    b"value a 1\n",
    b" side=left",
    b" side=top",
    b"output o\n",
    b"output o side=bottom\n",
    b"stimulus \"a.b\" { constant 1; }\n",
    b"sine frequency=1 amplitude=1\n",
    b"range min=0\n",
    b" from=0",
    b" after=0.0",
    b" override=#false",
    b"record x \"a/b.c\"\n",
    b"\xc3\xa5",
];

#[test]
fn formatting_keeps_the_model_of_damaged_files() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut valid = 0;
    for source in sources() {
        for _ in 0..RUNS {
            let mut bytes = source.bytes.clone();
            for _ in 0..=random.next(2) {
                mutate(&mut bytes, &PIECES, &mut random);
            }
            let file = SourceFile {
                name: source.name.clone(),
                bytes,
            };
            let format = format(&file);
            // The rules across nodes accept every model.
            let findings = check(&file, format);
            let Ok(text) = canonical(&file, format) else {
                assert!(!findings.is_empty());
                assert!(model_text(&file).is_err());
                continue;
            };
            valid += 1;
            let formatted = SourceFile {
                name: source.name.clone(),
                bytes: text.clone().into_bytes(),
            };
            assert_eq!(canonical(&formatted, format), Ok(text));
            assert_same_model(&file, &formatted);

            let written = SourceFile {
                name: source.name.clone(),
                bytes: model_text(&file).expect("file is valid").into_bytes(),
            };
            assert_same_model(&file, &written);
        }
    }
    assert!(valid > 1000, "{valid} valid files");
}
