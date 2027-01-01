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

//! Errors of the project formats in a single file.

mod common;

use common::descriptions::{Case, file, lines, replace};
use common::projects::format;
use nf_core::format::Format;
use nf_core::model::{canonical, check};

/// Checks a file, and that an error of its nodes prevents formatting.
fn errors(name: &str, text: &str) -> Vec<String> {
    let source = file(name, text);
    lines(name, &check(&source, format(&source)))
}

fn check_cases(name: &str, base: &str, cases: &[Case<'_>]) {
    assert_eq!(errors(name, base), [""; 0]);
    for (from, to, expected) in cases {
        assert_eq!(
            errors(name, &replace(base, from, to)),
            *expected,
            "{from} => {to}"
        );
    }
}

#[test]
fn labels_have_errors_of_their_own() {
    check_cases(
        "g.nfgraph",
        "nodeflight-graph version=1
label l from=\"b.out\" { at 0 0; via 1 2; tag t { at 0 0; }; }
block b module=m { at 0 0; input in from=\"l.t\"; }
",
        &[
            (
                "label l from=\"b.out\"",
                "label l",
                &["2:19: [schema error]: Unexpected via on label l"],
            ),
            (
                "tag t { at 0 0; }",
                "tag t { at 0 0; }; tag t { at 0 0; }",
                &["2:60: [name error]: Duplicate tag t"],
            ),
            (
                "block b",
                "label l { at 0 0; }\nblock b",
                &["3:1: [name error]: Duplicate label l"],
            ),
            (
                "at 0 0; via",
                "via",
                &["2:1: [schema error]: Missing node at"],
            ),
            (
                "tag t { at 0 0; }",
                "tag t",
                &["2:41: [schema error]: Missing node at"],
            ),
            (
                "from=\"b.out\"",
                "from=\"b.out\" side=top",
                &["2:22: [schema error]: Unknown property side"],
            ),
            (
                "from=\"b.out\"",
                "param=p",
                &["2:9: [schema error]: Unknown property param"],
            ),
            (
                "from=\"b.out\"",
                "from=\"b.\"",
                &["2:9: [schema error]: Invalid wire reference b."],
            ),
        ],
    );
}

const PROJECT: &str = r#"nodeflight-project version=1
name p
catalog "catalog"
top "system.nfgraph"
hardware "p.nfhw"
variables "a.nfvars"
library wave path="lib" version="0.1"
graph g "g.nfgraph"
output dir="/ext/nf" {
    stage one
    stage two {
        include a b
    }
}
ai default=read {
    level "lib" edit
    lock "a.nfvars" sha256="e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
}
"#;

#[test]
fn every_format_has_the_common_errors() {
    check_cases(
        "p.nfproj",
        PROJECT,
        &[
            (
                "nodeflight-project",
                "nodeflight-graph",
                &["1:1: [format error]: Expected nodeflight-project, found nodeflight-graph"],
            ),
            (
                PROJECT,
                "",
                &["1:1: [format error]: Expected nodeflight-project, found nothing"],
            ),
            (
                "version=1",
                "version=2",
                &["1:20: [format error]: Unknown version 2, expected 1"],
            ),
            (
                " version=1",
                "",
                &["1:1: [schema error]: Missing property version"],
            ),
            (
                "version=1",
                "version=1 x=1",
                &["1:30: [schema error]: Unknown property x"],
            ),
            (
                "name p",
                "name p\nfoo",
                &["3:1: [schema error]: Unknown node foo"],
            ),
            ("name p\n", "", &["1:1: [schema error]: Missing node name"]),
            (
                "name p",
                "name p\nname q",
                &["3:1: [schema error]: Duplicate node name"],
            ),
            (
                "name p",
                "name p\nnodeflight-project version=1",
                &["3:1: [schema error]: Duplicate node nodeflight-project"],
            ),
            (
                "name p",
                "name p x=1",
                &["2:8: [schema error]: Unknown property x"],
            ),
            (
                "name p",
                "name p { x; }",
                &["2:10: [schema error]: Unknown node x"],
            ),
            (
                "name p",
                "name",
                &["2:1: [schema error]: Expected 1 arguments, found 0"],
            ),
            (
                "graph g",
                "graph",
                &["8:1: [schema error]: Expected 2 arguments, found 1"],
            ),
            (
                " a b\n",
                "\n",
                &["12:9: [schema error]: Expected 1 or more arguments, found 0"],
            ),
            (
                " path=\"lib\"",
                "",
                &["7:1: [schema error]: Missing property path"],
            ),
            (
                "edit",
                "write",
                &["16:17: [schema error]: Invalid keyword write, expected read, edit"],
            ),
            (
                "default=read",
                "default=1",
                &["15:4: [schema error]: Invalid keyword 1, expected read, edit"],
            ),
            (
                "default=read",
                "default=off",
                &["15:4: [schema error]: Invalid keyword off, expected read, edit"],
            ),
            (
                "edit",
                "off",
                &["16:17: [schema error]: Invalid keyword off, expected read, edit"],
            ),
            (
                "stage two",
                "stage one",
                &["11:5: [name error]: Duplicate stage one"],
            ),
            (
                "level \"lib\" edit",
                "level lib read\n    level \"lib\" edit",
                &["17:5: [name error]: Duplicate level lib"],
            ),
            (
                "name p",
                "name \"p",
                &["2:6: [kdl error]: Unterminated string"],
            ),
            (
                "name p",
                "name \u{1}",
                &["2:6: [schema error]: Invalid name \\u{1}"],
            ),
        ],
    );
}

#[test]
fn every_type_rejects_other_values() {
    check_cases(
        "p.nfproj",
        PROJECT,
        &[
            (
                "name p",
                "name a-b",
                &["2:6: [schema error]: Invalid name a-b"],
            ),
            (
                "name p",
                "name \"\"",
                &["2:6: [schema error]: Invalid name \"\""],
            ),
            (
                "name p",
                "name p; doc 1",
                &["2:13: [schema error]: Invalid text 1"],
            ),
            (
                "\"catalog\"",
                "\"/catalog\"",
                &["3:9: [schema error]: Invalid path /catalog"],
            ),
            (
                "\"catalog\"",
                "\"a/../b\"",
                &["3:9: [schema error]: Invalid path a/../b"],
            ),
            (
                "\"0.1\"",
                "\"0.01\"",
                &["7:25: [schema error]: Invalid version 0.01"],
            ),
            (
                "\"0.1\"",
                "0.1",
                &["7:25: [schema error]: Invalid version 0.1"],
            ),
            (
                "/ext/nf",
                "ext/nf",
                &["9:8: [schema error]: Invalid device path ext/nf"],
            ),
            (
                "e3b0",
                "E3b0",
                &[
                    "17:21: [schema error]: Invalid hex E3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                ],
            ),
        ],
    );
    check_cases(
        "t.nfvars",
        "nodeflight-vars version=1\nvalue \"a/b\" 1.0\n",
        &[
            (
                "a/b",
                "a//b",
                &["2:7: [schema error]: Invalid hierarchical name a//b"],
            ),
            (
                "1.0",
                "x",
                &["2:13: [schema error]: Invalid int, float or bool x"],
            ),
            (
                "1.0",
                "1e39",
                &["2:13: [schema error]: Invalid int, float or bool 1e39"],
            ),
        ],
    );
    let library = "nodeflight-library version=1\nname l\nversion \"0.1.0\"\nlibrary k version=\"0.1\"\ngraph g \"g.nfgraph\"\n";
    check_cases(
        "l.nflib",
        library,
        &[
            (
                "0.1.0",
                "0.1",
                &["3:9: [schema error]: Invalid version 0.1"],
            ),
            (
                "g.nfgraph",
                "../g.nfgraph",
                &["5:9: [schema error]: Invalid path ../g.nfgraph"],
            ),
            (
                "g.nfgraph",
                "g.nfhw",
                &["5:9: [path error]: Expected suffix .nfgraph, found g.nfhw"],
            ),
            (
                "graph g",
                "graph f \"g.nfgraph\"\ngraph g",
                &["6:9: [path error]: Duplicate file g.nfgraph"],
            ),
            (
                "library k",
                "library l",
                &["4:9: [library error]: Invalid library l, names itself"],
            ),
        ],
    );
    check_cases(
        "h.nfhw",
        "nodeflight-hw version=1\nperipheral p instance=uart1 pin=pin_a\n",
        &[
            (
                " instance=uart1",
                "",
                &["2:1: [schema error]: Missing property instance"],
            ),
            ("pin_a", "1", &["2:29: [schema error]: Invalid name 1"]),
            (
                "peripheral",
                "peripheral p instance=x\nperipheral",
                &["3:1: [name error]: Duplicate peripheral p"],
            ),
        ],
    );
}

#[test]
fn manifests_and_indexes_have_checked_identities() {
    let root = common::root().join("examples/bench");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect("fixture");
    let manifest = read("build/main.nfman");
    let value = |text: &str, key: &str| {
        let (_, rest) = text.split_once(key).expect("key exists");
        let end = rest.find(|c: char| !c.is_ascii_hexdigit());
        rest[..end.expect("value ends")].to_owned()
    };
    let commit = value(&manifest, "firmware-commit=\"");
    let digest = value(&manifest, "config-digest \"sha256:");
    let index = read("catalog/catalog.nfcat");
    let build_id = value(&index, "build-id=\"");
    check_cases(
        "m.nfman",
        &manifest,
        &[
            (
                &format!("config-digest \"sha256:{digest}"),
                &format!("config-digest \"{digest}"),
                &[&format!("8:15: [schema error]: Invalid digest {digest}")],
            ),
            (
                "tool nfbuild",
                "tool \"a b\"",
                &["4:6: [schema error]: Invalid word a b"],
            ),
            (
                &commit,
                "e059",
                &["5:34: [schema error]: Invalid commit e059"],
            ),
            (&commit, "unknown", &[]),
            ("\"bench.nfhw\"", "\"../shared/bench.nfhw\"", &[]),
            (
                "file \"/ext/nf/main",
                "source \"ext/nf/main",
                &["2:1: [schema error]: Missing node file"],
            ),
        ],
    );
    check_cases(
        "c.nfcat",
        &index,
        &[
            (
                "\"0.1\"",
                "\"0.1.0\"",
                &["5:8: [schema error]: Invalid version 0.1.0"],
            ),
            (
                &build_id[..4],
                "",
                &[&format!(
                    "6:60: [schema error]: Invalid hex {}",
                    &build_id[4..]
                )],
            ),
        ],
    );
}

const GRAPH: &str = r#"nodeflight-graph version=1
schedule s priority=7
param f type=float quantity="1" default=1.0 min=0 max=2
param b type=bool default=#true
inport i { at 0 0; }
outport o from="m.out" { at 0 0; }
block m module=add {
    at 0 0
    size 1 1
    input a from="i" {
        via 0 0
    }
    input b param=f
}
block g graph="wave/g" {
    at 0 0
    arg loop=s
    param k from=f
}
"#;

#[test]
fn graphs_have_structural_errors() {
    check_cases(
        "g.nfgraph",
        GRAPH,
        &[
            (
                " module=add",
                "",
                &["7:1: [schema error]: Expected one of module, graph"],
            ),
            (
                "module=add",
                "module=add graph=h",
                &["7:1: [schema error]: Expected one of module, graph"],
            ),
            (
                "graph=\"wave/g\"",
                "module=h",
                &["18:5: [schema error]: Unexpected param on block g"],
            ),
            (
                "b param=f",
                "b param=f from=i",
                &["13:5: [schema error]: Expected at most one of from, param"],
            ),
            (
                "a from=\"i\"",
                "a param=f",
                &["11:9: [schema error]: Unexpected via on input a"],
            ),
            (
                "b param=f",
                "b param=f side=top",
                &["13:21: [schema error]: Unexpected side on input b"],
            ),
            // Also the default, since the input has no port.
            (
                "b param=f",
                "b side=left param=f",
                &["13:13: [schema error]: Unexpected side on input b"],
            ),
            (
                "b param=f",
                "b side=top",
                &["13:13: [schema error]: Unexpected side on input b"],
            ),
            (
                "a from=\"i\"",
                "a",
                &["11:9: [schema error]: Unexpected via on input a"],
            ),
            (
                "b param=f",
                "b from=i side=up",
                &["13:20: [schema error]: Invalid keyword up, expected left, right, top, bottom"],
            ),
            (
                "    input b param=f",
                "    output o side=top\n    output p\n    output o",
                &["15:5: [name error]: Duplicate output o"],
            ),
            (
                "    input b param=f",
                "    output o\n    output o",
                &["14:5: [name error]: Duplicate output o"],
            ),
            (
                "    input b param=f",
                "    output side=top",
                &["13:5: [schema error]: Expected 1 arguments, found 0"],
            ),
            (
                "    input b param=f",
                "    output o from=i {\n        via 0 0\n    }",
                &[
                    "13:14: [schema error]: Unknown property from",
                    "14:9: [schema error]: Unknown node via",
                ],
            ),
            (
                "type=bool",
                "type=bool quantity=\"1\"",
                &["4:19: [schema error]: Unexpected quantity on bool parameter b"],
            ),
            (
                "type=bool",
                "type=bool min=0 max=1",
                &[
                    "4:19: [schema error]: Unexpected min on bool parameter b",
                    "4:25: [schema error]: Unexpected max on bool parameter b",
                ],
            ),
            (
                " min=0",
                "",
                &["3:1: [schema error]: Expected both min and max"],
            ),
            (
                " quantity=\"1\"",
                "",
                &["3:1: [schema error]: Missing property quantity"],
            ),
            (
                "type=float",
                "type=real",
                &["3:9: [schema error]: Invalid keyword real, expected float, int, bool"],
            ),
            (
                "type=float",
                "x=1",
                &[
                    "3:1: [schema error]: Missing property type",
                    "3:9: [schema error]: Unknown property x",
                ],
            ),
            (
                "type=float",
                "type=int",
                &["3:31: [schema error]: Invalid int 1.0"],
            ),
            (
                "quantity=\"1\"",
                "quantity=\"2\"",
                &["3:20: [schema error]: Invalid quantity 2"],
            ),
            (
                "default=#true",
                "default=1",
                &["4:19: [schema error]: Invalid bool 1"],
            ),
            (
                "max=2",
                "max=1e39",
                &["3:51: [schema error]: Invalid float 1e39"],
            ),
            (
                "priority=7",
                "priority=8",
                &["2:12: [range error]: Invalid value 8 of priority, range 0 to 7"],
            ),
            (
                "priority=7",
                "priority=2.0",
                &["2:12: [schema error]: Invalid int 2.0"],
            ),
            (
                "size 1 1",
                "size 1 0",
                &["9:12: [range error]: Invalid value 0 of size, range 1 to 2147483647"],
            ),
            (
                "via 0 0",
                "via 0 2147483648",
                &["11:15: [schema error]: Invalid int 2147483648"],
            ),
            (
                "at 0 0\n    size",
                "at 0 0 orient=north\n    size",
                &["8:12: [schema error]: Invalid keyword north, expected right, left, up, down"],
            ),
            (
                "    at 0 0\n    size",
                "    size",
                &["7:1: [schema error]: Missing node at"],
            ),
            (
                "wave/g",
                "a/b/c",
                &["15:9: [schema error]: Invalid graph reference a/b/c"],
            ),
            (
                "\"m.out\"",
                "\"m.\"",
                &["6:11: [schema error]: Invalid wire reference m."],
            ),
            (
                "size 1 1",
                "show",
                &["9:5: [schema error]: Expected 1 or more arguments, found 0"],
            ),
            (
                "size 1 1",
                "show \"a b\"",
                &["9:10: [schema error]: Invalid name a b"],
            ),
            (
                "size 1 1",
                "show a; show b",
                &["9:13: [schema error]: Duplicate node show"],
            ),
            (
                "schedule s",
                "schedule s\nschedule s",
                &["3:1: [name error]: Duplicate schedule s"],
            ),
        ],
    );
}

#[test]
fn graphs_have_rules_of_their_own() {
    check_cases(
        "g.nfgraph",
        GRAPH,
        &[
            (
                "min=0 max=2",
                "min=3 max=2.5",
                &["3:45: [range error]: Invalid range 3 to 2.5 of f"],
            ),
            (
                "default=1.0",
                "default=2.5",
                &["3:33: [range error]: Invalid value 2.5 of f, range 0 to 2"],
            ),
            (
                "a from=\"i\"",
                "a from=\"j\"",
                &["10:13: [reference error]: Unknown source j"],
            ),
            (
                "m.out",
                "n.out",
                &["6:11: [reference error]: Unknown source n.out"],
            ),
            (
                "b param=f",
                "b param=g",
                &["13:13: [reference error]: Unknown parameter g"],
            ),
            (
                "k from=f",
                "k from=k",
                &["18:13: [reference error]: Unknown parameter k"],
            ),
            (
                "    size 1 1\n",
                "    show a k b a a\n",
                &[
                    "9:16: [name error]: Duplicate show a",
                    "9:18: [name error]: Duplicate show a",
                ],
            ),
            (
                "loop=s",
                "loop=t",
                &["17:9: [reference error]: Unknown schedule t"],
            ),
        ],
    );
}

#[test]
fn projects_have_rules_of_their_own() {
    let long = "s".repeat(32);
    let stages = |count: usize| {
        let stage = |n| format!("stage s{n} {{\n include b{n}\n}}\n");
        format!("stage one\n{}", (1..count).map(stage).collect::<String>())
    };
    let body = "stage one\n    stage two {\n        include a b\n    }\n";
    let invalid_name = format!("10:11: [stage error]: Invalid stage name {long}");
    check_cases(
        "p.nfproj",
        PROJECT,
        &[
            (
                "system.nfgraph",
                "system.nfnet",
                &["4:5: [path error]: Expected suffix .nfgraph, found system.nfnet"],
            ),
            (
                "p.nfhw",
                "p",
                &["5:10: [path error]: Expected suffix .nfhw, found p"],
            ),
            (
                "a.nfvars\"\n",
                "a.nfvars\"\nvariables \"a.nfvars\"\n",
                &["7:11: [path error]: Duplicate file a.nfvars"],
            ),
            (
                "g.nfgraph",
                "system.nfgraph",
                &["8:9: [path error]: Duplicate file system.nfgraph"],
            ),
            (
                "one",
                "Main",
                &["10:11: [stage error]: Invalid stage name Main"],
            ),
            ("one", &long, &[&invalid_name]),
            ("two", "ONE", &["11:11: [stage error]: Duplicate stage ONE"]),
            (
                "one\n",
                "one {\n include c\n }\n",
                &["11:2: [stage error]: Invalid include in first stage"],
            ),
            (
                " {\n        include a b\n    }\n",
                "\n",
                &["11:5: [stage error]: Missing include in stage two"],
            ),
            ("a b", "a b a", &["12:21: [stage error]: Duplicate block a"]),
            (body, &stages(13), &[]),
            (
                body,
                &stages(14),
                &["47:1: [stage error]: Expected at most 13 stages, found 14"],
            ),
            (body, "", &[]),
            (
                "level \"lib\"",
                "level \"a.nfvars\"",
                &["17:10: [ai error]: Invalid lock of a.nfvars, level edit"],
            ),
        ],
    );
    let unnamed = replace(PROJECT, body, "");
    assert_eq!(
        errors("p.nfproj", &replace(&unnamed, "name p", "name vars")),
        ["2:6: [stage error]: Invalid stage name vars"]
    );
}

#[test]
fn a_file_reports_all_errors_of_one_phase() {
    let text = "nodeflight-graph version=1
block a module=1 x=2 { at 0; size 0 0; }
block a { at 0 0; }
foo
param p type=float default=x quantity=\"1\" min=5 max=1
";
    let expected = [
        "2:9: [schema error]: Invalid name 1",
        "2:18: [schema error]: Unknown property x",
        "2:24: [schema error]: Expected 2 arguments, found 1",
        "2:35: [range error]: Invalid value 0 of size, range 1 to 2147483647",
        "2:37: [range error]: Invalid value 0 of size, range 1 to 2147483647",
        "3:1: [name error]: Duplicate block a",
        "3:1: [schema error]: Expected one of module, graph",
        "4:1: [schema error]: Unknown node foo",
        "5:20: [schema error]: Invalid float x",
    ];
    assert_eq!(errors("g.nfgraph", text), expected);
    let source = file("g.nfgraph", text);
    let formatted = canonical(&source, Format::Graph).expect_err("file has errors");
    assert_eq!(lines("g.nfgraph", &formatted), expected);
    // An error of the text hides those of the nodes.
    assert_eq!(
        errors("g.nfgraph", &format!("{text}}}")),
        ["6:1: [kdl error]: Expected node name"]
    );
}
