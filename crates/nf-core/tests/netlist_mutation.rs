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

//! Parser, checks and load on damaged netlists.

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::{Random, mutate};
use nf_core::netlist::{
    Content, DeviceDirectory, Load, Netlist, PathMap, SourceFile, Word, check, load,
};

const PIECES: [&[u8]; 30] = [
    b"\"",
    b" ",
    b"\n",
    b"\r\n",
    b"\t",
    b"\0",
    b"#",
    b"#@ ",
    b"\xc3\xa5",
    b"\xff",
    b"-",
    b".",
    b"1",
    b"9999999999",
    b"a",
    b"\"\"",
    b"begin a 0.1\n",
    b"end a\n",
    b"inc /int/boot.nfnet\n",
    b"inc /int/a.nfnet\n",
    b"inc /ext/b.nfnet\n",
    b"inc /ext/none\n",
    b"var v float 1.5 0 2\n",
    b"var v bool true\n",
    b"sch s 1\n",
    b"mod - m\n",
    b"per t p\n",
    b"x x x x x x x x x x x x x x x x x x x x",
    b"@",
    b"  ",
];

/// Returns the text that `words` and the bytes between them stand for, and
/// checks that these bytes have no content.
fn check_words(text: &[u8], start: usize, words: &[&Word]) {
    let mut at = start;
    for word in words {
        let gap = &text[at..word.span.start];
        assert!(gap.iter().all(|byte| matches!(byte, b' ' | 0)), "{gap:?}");
        let raw = &text[word.span.start..word.span.end];
        let kept = raw.iter().copied().filter(|byte| !matches!(byte, b'"' | 0));
        let kept = kept.collect::<Vec<u8>>();
        assert_eq!(word.value, String::from_utf8_lossy(&kept));
        at = word.span.end;
    }
}

fn check_text(bytes: &[u8]) {
    let netlist = Netlist::parse(bytes);
    assert_eq!(netlist.source(), bytes);
    let mut end = 0;
    for line in netlist.lines() {
        assert_eq!(line.span.start, end);
        end = line.span.end;
        let words: Vec<&Word> = match &line.content {
            Content::Blank => Vec::new(),
            Content::Comment(c) => std::iter::once(&c.marker).chain(&c.words).collect(),
            Content::Statement(s) => s.words().collect(),
        };
        check_words(bytes, line.span.start, &words);
        let rest = words.last().map_or(line.span.start, |word| word.span.end);
        let rest = &bytes[rest..line.span.end];
        assert!(
            rest.iter().all(|b| matches!(b, b' ' | b'\n' | 0)),
            "{rest:?}"
        );
    }
    assert_eq!(end, bytes.len());
}

#[test]
fn damaged_netlists_neither_panic_nor_lose_text() {
    let fixtures: Vec<Vec<u8>> = common::netlists()
        .iter()
        .map(|path| fs::read(path).expect("fixture is readable"))
        .collect();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut complete, mut stopped, mut failed) = (0, 0, 0);
    for _ in 0..6000 {
        let mut texts = Vec::new();
        for _ in 0..3 {
            // Small files leave more loads without an error.
            let mut text = if random.next(2) == 0 {
                fixtures[random.next(fixtures.len())].clone()
            } else {
                Vec::new()
            };
            for _ in 0..random.next(4) {
                mutate(&mut text, &PIECES, &mut random);
            }
            check_text(&text);
            texts.push(text);
        }
        let mut file = |name: &str| (name.to_owned(), texts.pop().expect("three texts"));
        let start = file("boot.nfnet");
        let mut map = PathMap::default();
        let int = BTreeMap::from([start.clone(), file("a.nfnet")]);
        map.insert(DeviceDirectory::internal(), int);
        map.insert(
            DeviceDirectory::external(),
            BTreeMap::from([file("b.nfnet")]),
        );
        let start = SourceFile {
            name: start.0,
            bytes: start.1,
        };
        for diagnostic in check(start.clone(), &map, None) {
            assert!(!diagnostic.to_string().contains(char::is_control));
        }
        match load(start, &map) {
            Load::Complete(loaded) => {
                loaded.param_digest();
                complete += 1;
            }
            Load::Stopped { .. } => stopped += 1,
            Load::Failed(found) => {
                assert!(found.is_sorted());
                failed += 1;
            }
        }
    }
    assert!(
        complete > 200 && stopped > 100 && failed > 1000,
        "{complete} complete, {stopped} stopped, {failed} failed"
    );
}
