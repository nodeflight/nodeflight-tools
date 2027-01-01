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

//! Words, checks, loads, digests and the writer of netlists.

mod common;

use std::collections::BTreeMap;
use std::fs;

use nf_core::digest::Digest;
use nf_core::netlist::{
    Content, DeviceDirectory, Directory, Instruction, Keyword, Load, Loaded, Netlist, PathMap,
    Range, SourceFile, VarValue, Version, WriteError, Writer, check, format_float, load,
};

fn source(name: &str, bytes: impl Into<Vec<u8>>) -> SourceFile {
    SourceFile {
        name: name.to_owned(),
        bytes: bytes.into(),
    }
}

/// Maps `/int` and `/ext` to files given as path and text.
fn map(int: &[(&str, &str)], ext: &[(&str, &str)]) -> PathMap<'static> {
    let files = |list: &[(&str, &str)]| -> BTreeMap<String, Vec<u8>> {
        let owned = list
            .iter()
            .map(|(p, t)| ((*p).to_owned(), t.as_bytes().to_vec()));
        owned.collect()
    };
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), files(int));
    map.insert(DeviceDirectory::external(), files(ext));
    map
}

/// Returns the diagnostics of one file as `<line>:<column>: <message>`.
fn findings(text: impl Into<Vec<u8>>) -> Vec<String> {
    let strip = |d: &nf_core::diagnostic::Diagnostic| {
        let text = d.to_string().replace("error: ", "");
        text.strip_prefix("f:").expect("path is `f`").to_owned()
    };
    let list = check(source("f", text), &PathMap::default(), None);
    list.iter().map(strip).collect()
}

fn words(line: &[u8]) -> Vec<String> {
    let netlist = Netlist::parse(line);
    assert_eq!(netlist.lines().len(), 1);
    match &netlist.lines()[0].content {
        Content::Statement(s) => s.words().map(|w| w.value.clone()).collect(),
        Content::Comment(_) | Content::Blank => Vec::new(),
    }
}

fn loaded(load: Load) -> Loaded {
    match load {
        Load::Complete(loaded) => loaded,
        other => panic!("load is not complete: {other:?}"),
    }
}

#[test]
fn words_split_as_in_the_firmware() {
    let cases: [(&[u8], &[&str]); 15] = [
        (b"per  a   b ", &["per", "a", "b"]),
        (b"   \n", &[]),
        (b"var \"a b\"", &["var", "a b"]),
        (b"key=\"a b\" next", &["key=a b", "next"]),
        (b"a\"b c\"d", &["ab cd"]),
        (b"\"a b\"c", &["a bc"]),
        (b"a \"\" b", &["a", "", "b"]),
        (b"a \"b c\n", &["a", "b c\n"]),
        (b"x=\"b c", &["x=b c"]),
        (
            b"per console host_stdio\n",
            &["per", "console", "host_stdio"],
        ),
        (
            b"   var  x   float   1.5   \n",
            &["var", "x", "float", "1.5"],
        ),
        (b"inc \"/ext/a b.nfnet\"\n", &["inc", "/ext/a b.nfnet"]),
        (b"# comment\n", &[]),
        (b"a\tb c\r\n", &["a\tb", "c\r"]),
        (b"\"", &[""]),
    ];
    for (line, expected) in cases {
        assert_eq!(words(line), expected, "{}", line.escape_ascii());
    }
}

#[test]
fn words_have_the_span_of_their_source() {
    let text = "# x\n  inc \"/ext/a b\" z";
    let netlist = Netlist::parse(text);
    let statement = netlist.statements().next().expect("line 2 is a statement");
    let spans = statement.words().map(|w| &text[w.span.start..w.span.end]);
    assert_eq!(spans.collect::<Vec<_>>(), ["inc", "\"/ext/a b\"", "z"]);
}

#[test]
fn annotations_are_comments() {
    let netlist = Netlist::parse("#@ origin a.nfgraph block=x\n# note\n#@x\n");
    let annotations = netlist.lines().iter().map(|line| match &line.content {
        Content::Comment(comment) => comment
            .annotation()
            .map(|words| words.iter().map(|w| w.value.as_str()).collect::<Vec<_>>()),
        other => panic!("line is a comment: {other:?}"),
    });
    assert_eq!(
        annotations.collect::<Vec<_>>(),
        [Some(vec!["origin", "a.nfgraph", "block=x"]), None, None]
    );
}

#[test]
fn instructions_are_typed() {
    let text = "begin s 0.12\nper t uart1 p q\nmod - m a\nmod n m\nsch f 7\n\
                var a float 1.5 0 2\nvar b int -3\nvar c bool true\nend s\ninc /int/x\n";
    let netlist = Netlist::parse(text);
    let mut shown = Vec::new();
    for statement in netlist.statements() {
        shown.push(match statement.instruction().expect("line is valid") {
            Instruction::Begin { name, version } => {
                assert_eq!(
                    version,
                    Version {
                        major: 0,
                        minor: 12
                    }
                );
                format!("begin {} {version}", name.value)
            }
            Instruction::End { name } => format!("end {}", name.value),
            Instruction::Per {
                tag,
                peripheral,
                resources,
            } => {
                format!("per {} {} {}", tag.value, peripheral.value, resources.len())
            }
            Instruction::Mod {
                name,
                module,
                arguments,
            } => {
                let name = name.map(|word| word.value.as_str());
                format!("mod {name:?} {} {}", module.value, arguments.len())
            }
            Instruction::Sch { name, priority } => format!("sch {} {priority}", name.value),
            Instruction::Var { name, value } => {
                let expected = match name.value.as_str() {
                    "a" => VarValue::Float {
                        value: 1.5,
                        range: Some(Range { min: 0.0, max: 2.0 }),
                    },
                    "b" => VarValue::Int {
                        value: -3,
                        range: None,
                    },
                    _ => VarValue::Bool(true),
                };
                assert_eq!(value, expected);
                format!("var {}", name.value)
            }
            Instruction::Inc { path } => format!("inc {}", path.value),
        });
    }
    assert_eq!(
        shown,
        [
            "begin s 0.12",
            "per t uart1 2",
            "mod None m 1",
            "mod Some(\"n\") m 0",
            "sch f 7",
            "var a",
            "var b",
            "var c",
            "end s",
            "inc /int/x"
        ]
    );
}

/// Checks `line` in a stage, below a `begin` line and `var v`, `sch s`.
fn in_stage(line: &str) -> Vec<String> {
    findings(format!(
        "begin b 0.1\nvar v int 1\nsch s 0\n{line}\nend b\n"
    ))
}

#[test]
fn lines_in_a_stage_have_the_messages_of_the_loader() {
    let name_65 = format!("var {} int 1", "n".repeat(65));
    let cases = [
        ("foo x", "4:1: [config error]: Unknown instr foo"),
        ("\"\"", "4:1: [config error]: Unknown instr "),
        ("Var x int 1", "4:1: [config error]: Unknown instr Var"),
        ("per", "4:1: [config error]: Args 0, need 2"),
        ("per a", "4:1: [config error]: Args 1, need 2"),
        ("mod -", "4:1: [config error]: Args 1, need 2"),
        ("sch a", "4:1: [config error]: Args 1, need 2"),
        ("sch a 1 2", "4:1: [config error]: Args 3, need 2"),
        ("sch a x", "4:7: [config error]: Bad int x"),
        ("sch a 8", "4:7: [config error]: Prio 8, 0<=x<8"),
        ("sch s -1", "4:7: [config error]: Prio -1, 0<=x<8"),
        ("sch s 1", "4:5: [config error]: Dup sch s"),
        ("var x int", "4:1: [config error]: Args 2, need 3"),
        ("var x text", "4:1: [config error]: Args 2, need 3"),
        ("var x text 1 2", "4:7: [config error]: Unknown type text"),
        ("var x int 1 2", "4:1: [config error]: Args 4, need 5"),
        ("var x float 1 2 3 4", "4:1: [config error]: Args 6, need 5"),
        (
            "var x bool true false true",
            "4:1: [config error]: Args 5, need 3",
        ),
        ("var \"\" int 1", "4:5: [config error]: Bad var name"),
        ("var \"a b\" int x", "4:5: [config error]: Bad var name"),
        (name_65.as_str(), "4:5: [config error]: Bad var name"),
        ("var v int 1", "4:5: [config error]: Dup var v"),
        ("var v int x", "4:5: [config error]: Dup var v"),
        ("var v int 1 2", "4:1: [config error]: Args 4, need 5"),
        ("var x int 1.5", "4:11: [config error]: Bad int 1.5"),
        (
            "var x int 1 0 2147483648",
            "4:15: [config error]: Bad int 2147483648",
        ),
        ("var x float 1e3", "4:13: [config error]: Bad float 1e3"),
        ("var x bool True", "4:12: [config error]: Bad bool True"),
        ("var x float 3 0 2", "4:13: [config error]: Range 3"),
        ("var x int 1 2 0", "4:11: [config error]: Range 1"),
        ("begin c 0.1", "4:1: [config error]: Begin in stage"),
        ("begin", "4:1: [config error]: Begin in stage"),
        ("inc", "4:1: [config error]: Inc in stage"),
    ];
    for (line, expected) in cases {
        let found = in_stage(line);
        assert_eq!(found.first().map(String::as_str), Some(expected), "{line}");
        // A nested stage leaves the `end` line without its stage.
        let more = usize::from(line == "begin c 0.1");
        assert_eq!(found.len(), 1 + more, "{found:?}");
    }
    assert!(in_stage(&format!("var {} int 1", "n".repeat(64))).is_empty());
    assert!(in_stage("per t a\nper t b").is_empty());
}

#[test]
fn stage_rules_have_the_messages_of_the_loader() {
    let name_32 = format!("begin {} 0.1", "a".repeat(32));
    let cases = [
        ("mod - m", "1:1: [config error]: Not in stage"),
        ("per", "1:1: [config error]: Not in stage"),
        ("sch s 0", "1:1: [config error]: Not in stage"),
        (
            "begin b 0.1\nend b\nvar k float 1",
            "3:1: [config error]: Not in stage",
        ),
        ("end x", "1:1: [config error]: Not in stage"),
        ("begin ab", "1:1: [config error]: Args 1, need 2"),
        ("begin", "1:1: [config error]: Args 0, need 2"),
        ("begin \"\" 0.1", "1:7: [config error]: Bad stage name"),
        ("begin \"a b\" 0.1", "1:7: [config error]: Bad stage name"),
        (name_32.as_str(), "1:7: [config error]: Bad stage name"),
        ("begin v 0", "1:9: [config error]: Bad version 0"),
        ("begin v 0.1.0", "1:9: [config error]: Bad version 0.1.0"),
        ("begin v a.b", "1:9: [config error]: Bad version a.b"),
        ("begin v -0.1", "1:9: [config error]: Bad version -0.1"),
        ("begin v 0.", "1:9: [config error]: Bad version 0."),
        ("begin v .1", "1:9: [config error]: Bad version .1"),
        (
            "begin v 0.2147483648",
            "1:9: [config error]: Bad version 0.2147483648",
        ),
        ("begin v 0.1\r", "1:9: [config error]: Bad version 0.1\\r"),
        (
            "begin d 0.1\nend d\nbegin d 0.1",
            "3:7: [config error]: Dup stage d",
        ),
        ("begin e 0.1\nend x", "2:5: [config error]: End x, open e"),
        ("begin e 0.1\nend", "2:1: [config error]: Args 0, need 1"),
        ("\nbegin e 0.1\nsch a 0", "2:1: [config error]: No end e"),
        ("inc", "1:1: [config error]: Args 0, need 1"),
        ("inc /ext/a b", "1:1: [config error]: Args 2, need 1"),
    ];
    for (text, expected) in cases {
        let found = findings(text);
        assert!(found.iter().any(|f| f == expected), "{text}: {found:?}");
        // A rejected `begin` line opens its stage, which has no end here.
        let is_open = text.lines().last().is_some_and(|l| l.starts_with("begin "));
        assert_eq!(found.len(), 1 + usize::from(is_open), "{found:?}");
    }
    assert!(findings(format!("begin {0} 0.1\nend {0}\n", "a".repeat(31))).is_empty());
}

#[test]
fn line_limits_are_those_of_the_reader() {
    let comment = |bytes: usize| format!("# {}", "x".repeat(bytes - 2));
    let too_long = ["1:510: [config error]: Line >509B"];
    assert!(findings(comment(509)).is_empty());
    assert!(findings(comment(509) + "\n").is_empty());
    assert_eq!(findings(comment(510)), too_long);
    assert_eq!(findings(comment(510) + "\n"), too_long);
    // The loader looks for a NUL only in the bytes that fit into its buffer.
    assert_eq!(findings(comment(509) + "\0\n"), too_long);
    assert_eq!(
        findings(comment(508) + "\0\n"),
        ["1:509: [config error]: NUL byte"]
    );

    let words = |count: usize| format!("#{}", " x".repeat(count - 1));
    assert!(findings(words(32)).is_empty());
    assert_eq!(findings(words(33)), ["1:65: [config error]: Words >32"]);
}

#[test]
fn nul_bytes_are_errors() {
    let cases = [
        ("\0\n", "1:1: [config error]: NUL byte"),
        ("# a\0b\0\n", "1:4: [config error]: NUL byte"),
        ("# a\nvar x\0 float 1\n", "2:6: [config error]: NUL byte"),
        ("# \0\u{e5}\n", "1:3: [config error]: NUL byte"),
    ];
    for (text, expected) in cases {
        assert_eq!(findings(text), [expected], "{}", text.escape_debug());
    }
}

#[test]
fn bytes_outside_ascii_are_errors() {
    let found = findings(&b"# \xc3\xa5\n# \xff\n"[..]);
    assert_eq!(
        found,
        [
            "1:3: [encoding error]: Invalid byte 0xc3, expected ASCII",
            "2:3: [encoding error]: Invalid byte 0xff, expected ASCII"
        ]
    );
}

#[test]
fn number_of_vars_is_limited() {
    let vars = |count: usize| -> String {
        let lines = (0..count).map(|i| format!("var v{i} bool true\n"));
        format!("begin b 0.1\n{}end b\n", lines.collect::<String>())
    };
    assert!(findings(vars(65535)).is_empty());
    assert_eq!(
        findings(vars(65536)),
        ["65537:1: [config error]: Vars >65535"]
    );
}

#[test]
fn check_reports_every_faulty_line_once() {
    let found = findings(
        "begin a 0.x\nvar k float z\nvar k float 1\nsch s 9\nfoo\nend a\n\
         begin b 0.1\nmod x\nend c\nbegin c 0.1\nvar n int 1\nend c\nvar n int 1\n",
    );
    assert_eq!(
        found,
        [
            "1:9: [config error]: Bad version 0.x",
            "2:13: [config error]: Bad float z",
            "3:5: [config error]: Dup var k",
            "4:7: [config error]: Prio 9, 0<=x<8",
            "5:1: [config error]: Unknown instr foo",
            "8:1: [config error]: Args 1, need 2",
            "9:5: [config error]: End c, open b",
            "13:1: [config error]: Not in stage",
        ]
    );
}

#[test]
fn included_files_load_first_in_first_out() {
    let boot = source("boot", "inc /int/a\ninc /ext//b\n");
    let map = map(
        &[
            ("a", "inc /int/c\nbegin a 0.1\nend a\n"),
            ("c", "begin c 0.1\nend c"),
        ],
        &[("b", "# b\nbegin b 0.1\nend b\n")],
    );
    assert_eq!(
        loaded(load(boot, &map)).canonical_stream(),
        "inc /int/a\ninc /ext//b\ninc /int/c\nbegin a 0.1\nend a\n\
         begin b 0.1\nend b\nbegin c 0.1\nend c\n"
    );
}

#[test]
fn load_stops_at_a_missing_external_file() {
    let boot = || source("boot", "inc /ext/x\ninc /int/y\n");
    let int = [("y", "begin y 0.1\nend y\n")];
    let mut unmapped = PathMap::default();
    unmapped.insert(DeviceDirectory::internal(), BTreeMap::new());
    for map in [map(&int, &[]), unmapped] {
        let Load::Stopped { loaded, path } = load(boot(), &map) else {
            panic!("load stops");
        };
        assert_eq!(path, "/ext/x");
        assert_eq!(loaded.canonical_stream(), "inc /ext/x\ninc /int/y\n");
    }
}

#[test]
fn load_fails_at_a_file_that_the_host_cannot_resolve() {
    for path in ["/int/none", "/int/", "/other/x", "x", "/x", "", "//x/y"] {
        let boot = source("boot", format!("inc \"{path}\"\n"));
        let Load::Failed(found) = load(boot, &map(&[], &[])) else {
            panic!("load fails: {path}");
        };
        let expected = format!("boot:1:5: error: [io error]: Cannot read {path}");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].to_string(), expected);
    }
}

#[test]
fn check_reports_missing_files_and_skips_unmapped_ones() {
    let mut map = PathMap::default();
    let files = BTreeMap::from([("bad".to_owned(), b"foo\n".to_vec())]);
    map.insert(DeviceDirectory::external(), files);
    let text = "inc /int/x\ninc /ext/none\ninc /ext/../x\ninc /ext/bad\n";
    let found = check(source("main", text), &map, None);
    let found: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_eq!(
        found,
        [
            "bad:1:1: error: [config error]: Unknown instr foo",
            "main:2:5: error: [io error]: Cannot read /ext/none",
            "main:3:5: error: [io error]: Cannot read /ext/../x",
        ]
    );
}

#[test]
fn names_are_unique_over_all_files() {
    let map = map(
        &[("a", "begin a 0.1\nvar k int 1\nsch s 0\nend a\n")],
        &[("b", "begin a 0.1\nvar k int 1\nsch s 0\nend a\n")],
    );
    let found = check(source("main", "inc /int/a\ninc /ext/b\n"), &map, None);
    let found: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_eq!(
        found,
        [
            "b:1:7: error: [config error]: Dup stage a",
            "b:2:5: error: [config error]: Dup var k",
            "b:3:5: error: [config error]: Dup sch s",
        ]
    );
}

#[test]
fn inc_queue_holds_15_files() {
    let boot = |count: usize| source("boot", "inc /int/a\n".repeat(count));
    let map = map(
        &[("a", "# empty\n"), ("two", "inc /int/a\ninc /int/a\n")],
        &[],
    );
    assert_eq!(loaded(load(boot(15), &map)).files().len(), 16);
    let Load::Failed(found) = load(boot(16), &map) else {
        panic!("load fails");
    };
    assert_eq!(
        found[0].to_string(),
        "boot:16:5: error: [config error]: Inc queue full"
    );
    // The file being loaded has left the queue: 14 wait beside it.
    let text = format!("inc /int/two\n{}", "inc /int/a\n".repeat(14));
    let Load::Failed(found) = load(source("boot", text), &map) else {
        panic!("load fails");
    };
    assert_eq!(
        found[0].to_string(),
        "two:2:5: error: [config error]: Inc queue full"
    );
}

#[test]
fn recursive_inc_is_an_error() {
    let map = map(&[("a", "inc /int/b\n"), ("b", "# b\ninc /int/a\n")], &[]);
    let Load::Failed(found) = load(source("boot", "inc /int/a\n"), &map) else {
        panic!("load fails");
    };
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].to_string(),
        "b:2:5: error: [config error]: Recursive inc /int/a"
    );
}

#[test]
fn config_digest_covers_the_canonical_stream() {
    let digest = |text: &str| Digest::of(Netlist::parse(text).canonical_stream()).to_string();
    let expected = digest("per console host_stdio\n");
    assert!(expected.starts_with("6bb40bca"), "{expected}");
    assert_eq!(digest("# c\n\n  per  \"console\" host_stdio"), expected);
}

#[test]
fn param_digest_is_that_of_the_nfcp_specification() {
    let boot = "begin b 0.1\nvar kp float 1.5\nvar count int 3\nvar armed bool false\nend b\n";
    let loaded_boot = loaded(load(source("boot", boot), &PathMap::default()));
    assert_eq!(
        loaded_boot.param_digest().to_string(),
        "e5e9f8ebae8be7563acab214e4591eb48e4381c646f8253764198a8274f3585b"
    );
    let empty = loaded(load(source("boot", ""), &PathMap::default()));
    assert_eq!(empty.param_digest(), Digest::of(""));
}

/// The digests are those of `tools/config_digest.py` of the firmware.
#[test]
fn digests_of_the_deployments_equal_those_of_the_firmware() {
    for (deployment, expected) in [
        (
            "native",
            "d78221f47d92c6faf7bed64f1f589c93bebf86708533075ffad436ee69c64495",
        ),
        (
            "nucleo-f722ze",
            "df5e0a51b6b6503198d270bbb4919695f3e9ad43944573de76d87d058edbd09a",
        ),
        (
            "nucleo-f746zg",
            "b031b2238a3b51726a0c6a71c1f6f4c79ca27c2226ee0e91a87dcbe15b8a68cc",
        ),
    ] {
        let int = common::root().join("firmware/deployments").join(deployment);
        let ext = common::root().join("cards").join(deployment).join("ext");
        let boot = fs::read(int.join("boot.nfnet")).expect("fixture is readable");
        let mut map = PathMap::default();
        map.insert(DeviceDirectory::internal(), Directory(int));
        map.insert(DeviceDirectory::external(), Directory(ext));
        let loaded = loaded(load(source("boot.nfnet", boot), &map));
        assert_eq!(loaded.config_digest().to_string(), expected, "{deployment}");
    }
}

#[test]
fn fixtures_are_valid_and_keep_their_bytes() {
    for path in common::netlists() {
        let bytes = fs::read(&path).expect("fixture is readable");
        let netlist = Netlist::parse(bytes.clone());
        assert_eq!(netlist.source(), bytes);
        for statement in netlist.statements() {
            statement.instruction().expect("line is valid");
        }
        let name = path.display().to_string();
        assert_eq!(check(source(&name, bytes), &PathMap::default(), None), []);
    }
}

/// Writes a netlist again from its words.
fn rewrite(netlist: &Netlist) -> String {
    let mut writer = Writer::default();
    for line in netlist.lines() {
        let text = &netlist.source()[line.span.start..line.span.end];
        match &line.content {
            Content::Blank => writer.blank(),
            Content::Comment(comment) => {
                if let Some(words) = comment.annotation() {
                    let words: Vec<_> = words.iter().map(|w| &w.value).collect();
                    writer.annotation(&words).expect("line is valid");
                } else {
                    let text = std::str::from_utf8(text).expect("fixture is ASCII");
                    let text = text.trim_end_matches('\n').trim_start_matches("# ");
                    writer.comment(text).expect("line is valid");
                }
            }
            Content::Statement(statement) => {
                let keyword = statement.keyword().expect("line is valid");
                let words: Vec<_> = statement.arguments.iter().map(|w| &w.value).collect();
                writer.instruction(keyword, &words).expect("line is valid");
            }
        }
    }
    writer.finish()
}

#[test]
fn writer_reproduces_compiled_netlists() {
    let mut count = 0;
    for path in common::netlists() {
        let bytes = fs::read(&path).expect("fixture is readable");
        if bytes.starts_with(b"# Compiled by") {
            let text = String::from_utf8(bytes).expect("fixture is ASCII");
            assert_eq!(rewrite(&Netlist::parse(text.clone())), text);
            count += 1;
        }
    }
    assert!(count >= 5, "{count} compiled netlists");
}

#[test]
fn writer_quotes_and_rejects_words() {
    let mut writer = Writer::default();
    writer
        .instruction(Keyword::Mod, &["-", "", "a b", "k=x"])
        .expect("line is valid");
    writer.comment("").expect("line is valid");
    let before = writer.clone();
    for (word, message) in [
        ("a\"b", "[config error]: Invalid character \" in netlist"),
        ("a\n", "[config error]: Invalid character \\n in netlist"),
        ("å", "[config error]: Invalid character å in netlist"),
        ("\0", "[config error]: Invalid character \\u{0} in netlist"),
    ] {
        let error = writer
            .instruction(Keyword::Inc, &[word])
            .expect_err("word is invalid");
        assert_eq!(error.to_string(), message);
    }
    let words = ["x"; 32];
    let error = writer.annotation(&words).expect_err("line has 33 words");
    assert_eq!(error.to_string(), "[config error]: Words >32");
    let error: WriteError = writer
        .comment(&"x".repeat(508))
        .expect_err("line is too long");
    assert_eq!(error.to_string(), "[config error]: Line >509B");
    assert!(writer.comment("two\nlines").is_err());
    assert_eq!(writer, before);
    assert_eq!(writer.finish(), "mod - \"\" \"a b\" k=x\n#\n");
}

#[test]
fn floats_are_written_shortest_without_exponent() {
    for (value, text) in [
        (10.0, "10"),
        (0.8, "0.8"),
        (1e6, "1000000"),
        (-0.0, "-0"),
        (std::f32::consts::TAU, "6.2831855"),
        (1e-7, "0.0000001"),
        (f32::MAX, "340282350000000000000000000000000000000"),
    ] {
        assert_eq!(format_float(value).as_deref(), Some(text));
    }
    assert_eq!(format_float(f32::INFINITY), None);
    assert_eq!(format_float(f32::NAN), None);
    // The loader reads back the same value.
    for bits in (0..0x7f80_0000_u32).step_by(0x000f_fff1) {
        let value = f32::from_bits(bits);
        let text = format_float(value).expect("value is finite");
        let line = Netlist::parse(format!("var x float {text}"));
        let statement = line.statements().next().expect("line is a statement");
        let Ok(Instruction::Var {
            value: VarValue::Float { value: read, .. },
            ..
        }) = statement.instruction()
        else {
            panic!("line is valid: {text}");
        };
        assert_eq!(read.to_bits(), bits, "{text}");
    }
}
