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

//! Names, values and findings across instances of graphs, libraries and
//! projects that share files.

mod common;

use std::collections::BTreeMap;

use common::core::projects::{Files, load, servo_wave};
use common::{add, cursor, edit, example, flat, nested, opened, shown, snapshot, submodule, text};
use nf_core::Span;
use nf_core::compile::compile;
use nf_core::format::Format;
use nf_core::model::canonical;
use nflsp::language::complete::complete;
use nflsp::language::diagnostics::check;
use nflsp::language::edit::apply;
use nflsp::language::hint::hints;
use nflsp::language::hover::hover;
use nflsp::language::navigate::{definition, references};
use nflsp::language::rename::{prepare, rename};
use nflsp::language::snapshot::Snapshot;
use nflsp::language::storage::Memory;
use nflsp::language::symbol::{Role, Symbol};

const TOP: &str = "/w/top.nfgraph";
const MIDDLE: &str = "/w/middle.nfgraph";
const OFFSET: &str = "/w/offset.nfgraph";
const SINE: &str = "/w/lib/nf-wave/sine_gen.nfgraph";

/// Returns the findings as `<path>: <text of the range>: <headline>`.
fn findings(state: &Snapshot) -> Vec<String> {
    let mut lines = Vec::new();
    for (path, findings) in check(state) {
        let document = state.document(&path).expect("file exists");
        for finding in findings {
            let place = document.slice(finding.span);
            lines.push(format!("{path}: {place}: {}", finding.headline));
        }
    }
    lines
}

fn defined(memory: &Memory, path: &str, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    let at = cursor(memory, path, pattern);
    shown(&state, &definition(&state, path, at))
}

fn used(memory: &Memory, path: &str, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    let at = cursor(memory, path, pattern);
    shown(&state, &references(&state, path, at, true))
}

fn hovered(memory: &Memory, path: &str, pattern: &str) -> String {
    let state = snapshot(memory);
    let hover = hover(&state, path, cursor(memory, path, pattern));
    hover
        .unwrap_or_else(|| panic!("no hover at {pattern}"))
        .text
}

fn renamed(memory: &Memory, path: &str, at: usize, new: &str) -> Result<Memory, String> {
    let edits = rename(&snapshot(memory), path, at, new);
    let mut result = memory.clone();
    for (path, edits) in edits.map_err(|refusal| refusal.to_string())?.edits {
        let text = apply(&text(memory, &path), &edits);
        result.insert(path, text.into_bytes());
    }
    Ok(result)
}

fn refusal(memory: &Memory, path: &str, pattern: &str, new: &str) -> String {
    let at = cursor(memory, path, pattern);
    let refusal = renamed(memory, path, at, new).expect_err("rename is refused");
    let headline = refusal.strip_prefix("[rename error]: ");
    headline.expect("refusal has its code").to_owned()
}

/// Compiles a project of `/w`. Returns the sorted lines of its netlists, with
/// the word `name` as `*`.
fn build(memory: &Memory, project: &str, name: &str) -> Vec<String> {
    let files: Files = memory
        .iter()
        .map(|(path, bytes)| (path["/w/".len()..].to_owned(), bytes.clone()))
        .collect();
    let compiled = compile(&load(&files, project).expect("project loads"));
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut lines = Vec::new();
    for file in compiled.expect("project compiles").files {
        if !file.name.ends_with(".nfnet") {
            continue;
        }
        let place = if file.name == format!("{name}.nfnet") {
            "*.nfnet"
        } else {
            &file.name
        };
        let text = String::from_utf8(file.bytes).expect("output is text");
        for line in text.lines() {
            let mut result = format!("{place}: ");
            let mut rest = line;
            while let Some(start) = rest.find(is_name) {
                let word = &rest[start..];
                let end = word.find(|c| !is_name(c)).unwrap_or(word.len());
                result += &rest[..start];
                result += if &word[..end] == name {
                    "*"
                } else {
                    &word[..end]
                };
                rest = &word[end..];
            }
            lines.push(result + rest);
        }
    }
    lines.sort();
    lines
}

#[test]
fn findings_of_a_library_are_in_its_files_and_in_those_of_its_users() {
    for (memory, project) in [
        (example("bench-lib"), "/w"),
        // No directory above the library has the project.
        (submodule(), "/w/projects/a"),
    ] {
        // Only the graph of the library is open.
        let (state, _) = opened(&memory, SINE, "module=sin_f", "module=sine_f");
        assert_eq!(
            findings(&state),
            [format!("{SINE}: module=sine_f: Unknown module sine_f")]
        );
        let (state, _) = opened(&memory, SINE, "outport out ", "outport wave ");
        let place = format!("{project}/system.nfgraph: from=\"gen.out\"");
        let finding = format!("{place}: Unknown source gen.out");
        assert_eq!(findings(&state), [finding.clone(), finding]);
        let (state, _) = opened(&memory, SINE, "param amp ", "param level ");
        let found = findings(&state);
        let lost = format!("{project}/variables.nfvars: \"gen/amp\": Unknown parameter gen/amp");
        assert!(found.contains(&lost), "{found:?}");
        let library = "/w/lib/nf-wave/wave.nflib";
        let (state, _) = opened(&memory, library, "0.1.0", "0.2.0");
        assert_eq!(
            findings(&state),
            [format!(
                "{project}/bench-lib.nfproj: version=\"0.1\": Expected version 0.1, found 0.2.0"
            )]
        );
    }
}

#[test]
fn findings_of_a_graph_are_in_its_file_and_in_those_around_it() {
    let memory = nested();
    let (state, _) = opened(&memory, OFFSET, "param=shift", "param=shaft");
    assert_eq!(
        findings(&state),
        [format!("{OFFSET}: param=shaft: Unknown parameter shaft")]
    );
    let (state, _) = opened(&memory, OFFSET, "schedule loop", "schedule lap");
    let found = findings(&state);
    let expected = [
        format!("{MIDDLE}: block: Missing argument lap of first"),
        format!("{MIDDLE}: loop=run: Unknown argument loop of first"),
        format!("{OFFSET}: s=loop: Unknown schedule loop"),
    ];
    for line in &expected[1..] {
        assert!(found.contains(line), "{line} in {found:?}");
    }
}

#[test]
fn hierarchical_names_and_ports_lead_to_their_graphs() {
    let memory = nested();
    let (project, values) = ("/w/flat.nfproj", "/w/a.nfvars");
    for (path, pattern, expected) in [
        (values, "l|eft/second", "/w/top.nfgraph:8:7 left"),
        (values, "left/sec|ond", "/w/middle.nfgraph:7:7 second"),
        (values, "second/sh|ift", "/w/offset.nfgraph:3:7 shift"),
        (values, "left/bi|as", "/w/middle.nfgraph:3:7 bias"),
        (project, "include ri|ght", "/w/top.nfgraph:9:7 right"),
        (project, "stage la|te", "/w/flat.nfproj:8:7 late"),
        (TOP, "arg ru|n=fast", "/w/middle.nfgraph:2:10 run"),
        (TOP, "param bi|as", "/w/middle.nfgraph:3:7 bias"),
        (TOP, "from=ba|se", "/w/top.nfgraph:6:7 base"),
        (TOP, "input fe|ed from", "/w/middle.nfgraph:4:8 feed"),
        (TOP, "left.do|ne", "/w/middle.nfgraph:5:9 done"),
        (MIDDLE, "first.mo|ved", "/w/offset.nfgraph:5:9 moved"),
    ] {
        assert_eq!(defined(&memory, path, pattern), [expected], "{pattern}");
    }
    for (path, pattern, expected) in [
        (
            OFFSET,
            "param sh|ift",
            &[
                "/w/a.nfvars:4:20 shift",
                "/w/b.nfvars:2:21 shift",
                "/w/middle.nfgraph:6:56 shift",
                "/w/offset.nfgraph:3:7 shift",
                "/w/offset.nfgraph:6:80 shift",
            ][..],
        ),
        (
            MIDDLE,
            "block sec|ond",
            &[
                "/w/a.nfvars:4:13 second",
                "/w/b.nfvars:2:14 second",
                "/w/middle.nfgraph:5:20 second",
                "/w/middle.nfgraph:7:7 second",
            ],
        ),
        (
            MIDDLE,
            "schedule r|un",
            &[
                "/w/middle.nfgraph:2:10 run",
                "/w/middle.nfgraph:6:45 run",
                "/w/middle.nfgraph:7:46 run",
                "/w/top.nfgraph:8:39 run",
                "/w/top.nfgraph:9:40 run",
            ],
        ),
        (
            TOP,
            "block r|ight",
            &[
                "/w/b.nfvars:2:8 right",
                "/w/flat.nfproj:8:22 right",
                "/w/top.nfgraph:9:7 right",
            ],
        ),
    ] {
        assert_eq!(used(&memory, path, pattern), expected, "{pattern}");
    }
}

/// A name in `show` stands for a param before an inport.
#[test]
fn shown_names_lead_to_the_interface_and_follow_a_rename() {
    let mut memory = nested();
    let block = "block second graph=offset { at 0 0; arg loop=run; ";
    let shown = |names: &str| format!("{block}show {names}; ");
    edit(&mut memory, MIDDLE, block, &shown("raw shift"));
    let first = "block view module=show { at 0 0; arg s=fast; ";
    edit(&mut memory, TOP, first, &format!("{first}show in label; "));
    for (path, pattern, expected) in [
        (MIDDLE, "show r|aw", "/w/offset.nfgraph:4:8 raw"),
        (MIDDLE, "show raw sh|ift", "/w/offset.nfgraph:3:7 shift"),
        (
            TOP,
            "show in la|bel",
            "/w/catalog/modules/m.nfmod:43:9 label",
        ),
    ] {
        assert_eq!(defined(&memory, path, pattern), [expected], "{pattern}");
    }
    let at = cursor(&memory, OFFSET, "param sh|ift");
    let renamed = renamed(&memory, OFFSET, at, "moved_by").expect("name can change");
    assert!(text(&renamed, MIDDLE).contains(&shown("raw moved_by")));
    assert!(findings(&snapshot(&renamed)).is_empty());
}

/// Returns the nested project with an inport `both` in the graph `offset`, which
/// has a param of this name, and with `node` in its instance `second`.
fn showing(node: &str) -> Memory {
    let mut memory = nested();
    let ports =
        "param both type=float quantity=\"1\" default=1\ninport both { at 9 9; }\ninport raw";
    edit(&mut memory, OFFSET, "inport raw", ports);
    let block = "block second graph=offset { at 0 0; arg loop=run; ";
    edit(&mut memory, MIDDLE, block, &format!("{block}{node}"));
    let feed = "arg loop=run; param shift from=bias; input raw from=\"feed\"; ";
    edit(
        &mut memory,
        MIDDLE,
        feed,
        &format!("{feed}input both from=\"feed\"; "),
    );
    let feed = "input raw from=\"first.moved\"; ";
    edit(
        &mut memory,
        MIDDLE,
        feed,
        &format!("{feed}input both from=\"feed\"; "),
    );
    memory
}

/// A name of a param and an inport stands for the param, and `show` has it once.
#[test]
fn a_shown_name_stays_single_in_a_rename() {
    for (names, item, new, expected) in [
        ("raw shift", "param sh|ift", "raw", "show raw; "),
        ("shift raw", "param sh|ift", "raw", "show raw; "),
        ("shift", "param sh|ift", "raw", "show raw; "),
        (
            "raw shift both",
            "inport r|aw",
            "shift",
            "show shift both; ",
        ),
        ("both   raw", "inport r|aw", "shift", "show both; "),
        ("both raw", "inport r|aw", "new", "show both new; "),
        ("\"raw\"shift", "inport r|aw", "shift", "show shift; "),
        ("raw", "inport r|aw", "shift", ""),
        ("both", "inport bo|th", "new", "show both; "),
        ("both raw", "param bo|th", "new", "show new raw; "),
        ("both raw", "param bo|th", "raw", "show raw; "),
        // A name without a meaning gets one.
        ("shift lost", "param sh|ift", "lost", "show lost; "),
        ("lost raw", "inport r|aw", "lost", "show lost; "),
    ] {
        let case = format!("{names}: {item} => {new}");
        let memory = showing(&format!("show {names}; "));
        let at = cursor(&memory, OFFSET, item);
        let after = renamed(&memory, OFFSET, at, new);
        let after = after.unwrap_or_else(|error| panic!("{case}: {error}"));
        let block = format!("block second graph=offset {{ at 0 0; arg loop=run; {expected}input");
        let found = text(&after, MIDDLE);
        assert!(found.contains(&block), "{case}: {found}");
        assert!(
            findings(&snapshot(&after))
                .iter()
                .all(|f| f.contains("lost")),
            "{case}"
        );
    }
}

/// Returns the text of a graph in the form of `nfutil fmt`.
fn formatted(memory: &Memory, path: &str) -> String {
    let state = snapshot(memory);
    let document = state.document(path).expect("file exists");
    canonical(&document.source(), Format::Graph).expect("graph is valid")
}

#[test]
fn a_file_without_a_shown_name_stays_canonical() {
    for (names, item, new, expected) in [
        ("raw shift", "inport r|aw", "shift", &["    show shift"][..]),
        ("raw both", "param bo|th", "raw", &["    show raw"]),
        ("raw", "inport r|aw", "shift", &[]),
    ] {
        let mut memory = showing(&format!("show {names}; "));
        let canonical = formatted(&memory, MIDDLE);
        memory.insert(MIDDLE.to_owned(), canonical.clone().into_bytes());
        let at = cursor(&memory, OFFSET, item);
        let after = renamed(&memory, OFFSET, at, new).expect("name can change");
        let found = text(&after, MIDDLE);
        assert_eq!(formatted(&after, MIDDLE), found, "{names}");
        let is_shown = |line: &&str| line.contains("show");
        let shown: Vec<_> = found.lines().filter(is_shown).collect();
        assert_eq!(shown, expected, "{names}");
        let removed = canonical.lines().count() - found.lines().count();
        assert_eq!(removed, 1 - expected.len(), "{names}");
    }
}

/// The nodes around the one that goes keep their lines and comments.
#[test]
fn a_shown_node_goes_with_its_line() {
    for (node, expected) in [
        ("\n    show raw // Shown.\n    ", "\n    "),
        (
            "\n    // Above.\n    show raw;\r\n    ",
            "\n    // Above.\n    ",
        ),
        ("\n    show raw ; ", "\n    "),
        ("show raw // Shown.\n    ", "// Shown.\n    "),
        ("show raw\n    ", "\n    "),
    ] {
        let memory = showing(node);
        let at = cursor(&memory, OFFSET, "inport r|aw");
        let after = renamed(&memory, OFFSET, at, "shift").expect("name can change");
        let start = "block second graph=offset { at 0 0; arg loop=run;";
        let found = text(&after, MIDDLE);
        let (_, found) = found.split_once(start).expect("block exists");
        let (found, _) = found.split_once("input").expect("block has an input");
        assert_eq!(found.trim_start_matches(' '), expected, "{node:?}");
    }
}

/// Every name that the project defines can change, wherever it is used, and
/// changes nothing else.
#[test]
fn every_own_name_can_change() {
    for (memory, project, count) in [
        (nested(), "flat.nfproj", 22),
        (example("bench-lib"), "bench-lib.nfproj", 9),
    ] {
        let state = snapshot(&memory);
        let mut names = 0;
        for path in state.view(&format!("/w/{project}")).own_files() {
            for occurrence in state.occurrences(path).iter() {
                let Symbol::Local(local) = &occurrence.symbol else {
                    continue;
                };
                let is_library = local.scope.starts_with("/w/lib/");
                if occurrence.role == Role::Value || is_library {
                    continue;
                }
                let at = occurrence.span.start;
                let old = &local.name;
                let after = renamed(&memory, path, at, "zz_new");
                let after = after.unwrap_or_else(|error| panic!("{path} {old}: {error}"));
                assert!(findings(&snapshot(&after)).is_empty());
                let expected = build(&memory, project, old);
                assert_eq!(build(&after, project, "zz_new"), expected, "{path} {old}");
                // Earlier uses in the file have the new length.
                let same = state.occurrences(path);
                let same = same.iter().filter(|o| o.symbol == occurrence.symbol);
                let before = same.filter(|o| o.span.start < at).count();
                let at = at + before * "zz_new".len() - before * old.len();
                let back = renamed(&after, path, at, old).expect("name can change back");
                assert_eq!(back, memory, "{path} {old}");
                names += usize::from(occurrence.role == Role::Definition);
            }
        }
        assert_eq!(names, count, "{project}");
    }
}

#[test]
fn an_instance_in_a_stage_can_change() {
    let mut memory = Memory::new();
    add(&mut memory, "/w", servo_wave());
    let project = "/w/servo-wave.nfproj";
    let before = build(&memory, "servo-wave.nfproj", "gen");
    for (path, pattern) in [
        ("/w/system.nfgraph", "from=\"ge|n.out"),
        (project, "include decim ge|n"),
        ("/w/variables.nfvars", "\"ge|n/omega"),
    ] {
        let at = cursor(&memory, path, pattern);
        let after = renamed(&memory, path, at, "source").expect("name can change");
        assert!(text(&after, project).contains("include decim source servo_1"));
        assert_eq!(build(&after, "servo-wave.nfproj", "source"), before);
    }
}

#[test]
fn a_rename_must_not_change_a_library() {
    let memory = example("bench-lib");
    let system = "/w/system.nfgraph";
    for (path, pattern, expected) in [
        (system, "arg lo|op=slow", "schedule loop"),
        (
            system,
            "input i|n from=\"gen.out\"\n}\nblock sine",
            "inport in",
        ),
        (system, "from=\"gen.o|ut", "outport out"),
        ("/w/variables.nfvars", "gen/a|mp", "param amp"),
    ] {
        let file = if expected == "inport in" {
            "lowpass1"
        } else {
            "sine_gen"
        };
        assert_eq!(
            refusal(&memory, path, pattern, "other"),
            format!("Cannot rename {expected}, defined in library, lib/nf-wave/{file}.nfgraph")
        );
        let state = snapshot(&memory);
        assert!(prepare(&state, path, cursor(&memory, path, pattern)).is_err());
    }
    // The project of another repository counts as well.
    let mut memory = submodule();
    let lists = "nodeflight-project version=1\nname own\ncatalog \"c\"\ntop \"sine_gen.nfgraph\"\n\
                 output dir=\"/ext/nf\"\n";
    memory.insert("/w/lib/nf-wave/own.nfproj".to_owned(), lists.into());
    assert_eq!(
        refusal(&memory, SINE, "param a|mp type", "other"),
        "Cannot rename param amp, defined in library, ../../lib/nf-wave/sine_gen.nfgraph"
    );
}

/// Returns the small flat project with a second one, `other.nfproj`, that has
/// the same variables files and a top graph of its own.
fn sharing() -> Memory {
    let mut memory = flat();
    let project = text(&memory, "/w/flat.nfproj");
    let project = project.replace("name flat", "name other");
    let project = project.replace("top.nfgraph", "other.nfgraph");
    memory.insert("/w/other.nfproj".to_owned(), project.into_bytes());
    let graph = text(&memory, TOP).replace("param level", "param height");
    let graph = graph.replace("param=level", "param=height");
    memory.insert("/w/other.nfgraph".to_owned(), graph.into_bytes());
    let values = "nodeflight-vars version=1\nvalue height 3\nvalue level 4\n";
    memory.insert("/w/a.nfvars".to_owned(), values.into());
    memory
}

#[test]
fn projects_that_share_a_file_give_its_names_their_meaning() {
    let memory = sharing();
    let values = "/w/a.nfvars";
    // Each param has its value, whichever project comes first.
    for (path, name) in [(TOP, "level"), ("/w/other.nfgraph", "height")] {
        let pattern = format!("param {}|{}", &name[..1], &name[1..]);
        let uses = used(&memory, path, &pattern);
        assert_eq!(uses.len(), 3, "{uses:?}");
        assert!(uses[0].starts_with("/w/a.nfvars:"), "{uses:?}");
        let value = format!("value {}|{}", &name[..1], &name[1..]);
        assert_eq!(defined(&memory, values, &value).len(), 1);
        for (path, pattern) in [(path, &pattern), (values, &value)] {
            let at = cursor(&memory, path, pattern);
            let after = renamed(&memory, path, at, "zz_new").expect("name can change");
            assert!(text(&after, values).contains("value zz_new"), "{pattern}");
        }
    }
    // One value for both projects.
    let mut memory = memory;
    let graph = text(&memory, TOP);
    memory.insert("/w/other.nfgraph".to_owned(), graph.into_bytes());
    assert_eq!(
        defined(&memory, values, "value le|vel"),
        ["/w/other.nfgraph:3:7 level", "/w/top.nfgraph:3:7 level"]
    );
    assert_eq!(
        refusal(&memory, TOP, "param le|vel", "zz_new"),
        "Cannot rename param level, Unknown parameter zz_new in other.nfproj"
    );
    assert_eq!(
        refusal(&memory, "/w/other.nfgraph", "param le|vel", "zz_new"),
        "Cannot rename param level, Unknown parameter zz_new in flat.nfproj"
    );
    // A name without a value has one meaning.
    let at = cursor(&memory, TOP, "block vi|ew");
    let after = renamed(&memory, TOP, at, "screen").expect("name can change");
    assert_eq!(text(&after, "/w/other.nfgraph"), text(&memory, TOP));
}

#[test]
fn a_rename_must_not_change_a_locked_file() {
    let mut memory = nested();
    let digest = "0".repeat(64);
    let project = text(&memory, "/w/flat.nfproj")
        + &format!("ai default=read {{ lock \"b.nfvars\" sha256=\"{digest}\"; }}\n");
    memory.insert("/w/flat.nfproj".to_owned(), project.into_bytes());
    assert_eq!(
        refusal(&memory, OFFSET, "param sh|ift", "other"),
        "Cannot rename param shift, lock of b.nfvars in flat.nfproj"
    );
    // The lock covers one file.
    let at = cursor(&memory, MIDDLE, "param bi|as");
    assert!(renamed(&memory, MIDDLE, at, "other").is_ok());
}

#[test]
fn an_unknown_graph_makes_the_names_of_an_interface_uncertain() {
    let mut memory = nested();
    edit(
        &mut memory,
        MIDDLE,
        "block second graph=offset",
        "block second graph=ofset",
    );
    for (pattern, expected) in [
        ("schedule lo|op", "schedule loop"),
        ("inport ra|w", "inport raw"),
        ("outport mo|ved", "outport moved"),
    ] {
        assert_eq!(
            refusal(&memory, OFFSET, pattern, "other"),
            format!(
                "Cannot rename {expected}, unknown graph ofset of block second in middle.nfgraph"
            )
        );
    }
    // The graph has no binding of the param, the variables have a value.
    assert_eq!(
        refusal(&memory, OFFSET, "param sh|ift", "other"),
        "Cannot rename param shift, unknown graph ofset of block second in a.nfvars"
    );
    let at = cursor(&memory, OFFSET, "block ad|der");
    assert!(renamed(&memory, OFFSET, at, "other").is_ok());

    let mut memory = nested();
    edit(&mut memory, TOP, "left graph=middle", "left graph=midle");
    assert_eq!(
        refusal(&memory, MIDDLE, "block sec|ond", "other"),
        "Cannot rename block second, unknown graph midle of block left in a.nfvars"
    );
    assert_eq!(
        refusal(&memory, MIDDLE, "outport do|ne", "other"),
        "Cannot rename outport done, unknown graph midle of block left in top.nfgraph"
    );
}

#[test]
fn a_rename_that_breaks_an_instance_is_refused() {
    let memory = nested();
    // `right/<name>/adder` has 12 bytes more than the name.
    let at = cursor(&memory, MIDDLE, "block fi|rst");
    assert!(renamed(&memory, MIDDLE, at, &"n".repeat(52)).is_ok());
    let long = "n".repeat(53);
    assert_eq!(
        refusal(&memory, MIDDLE, "block fi|rst", &long),
        format!("Invalid name {long}, Expected at most 64 bytes, found 65 in right/{long}/adder")
    );
    for (path, pattern, new, expected) in [
        (
            "/w/flat.nfproj",
            "stage la|te",
            "vars",
            "Invalid name vars, Invalid stage name vars",
        ),
        (
            "/w/flat.nfproj",
            "stage la|te",
            "Early",
            "Invalid name Early, Duplicate stage Early",
        ),
        (
            "/w/a.nfvars",
            "left/sec|ond",
            "first",
            "Duplicate block first",
        ),
    ] {
        assert_eq!(refusal(&memory, path, pattern, new), expected);
    }
}

#[test]
fn a_library_without_a_project_has_names() {
    let mut memory: Memory = example("bench-lib")
        .into_iter()
        .filter(|(path, _)| path.starts_with("/w/lib/"))
        .collect();
    let both = "nodeflight-graph version=1\nschedule tick\n\
                outport out from=\"sine.out\" { at 0 0; }\n\
                block sine graph=sine_gen { at 0 0; arg loop=tick; }\n";
    let path = "/w/lib/nf-wave/both.nfgraph";
    memory.insert(path.to_owned(), both.into());
    edit(
        &mut memory,
        "/w/lib/nf-wave/wave.nflib",
        "graph lowpass1",
        "graph both \"both.nfgraph\"\ngraph lowpass1",
    );
    assert_eq!(
        defined(&memory, path, "arg lo|op"),
        [format!("{SINE}:5:10 loop")]
    );
    let at = cursor(&memory, SINE, "outport o|ut");
    let after = renamed(&memory, SINE, at, "wave").expect("name can change");
    assert_eq!(
        text(&after, path),
        both.replace("sine.out", "sine.wave"),
        "the outport of the other graph keeps its name"
    );
    let (state, at) = opened(&memory, path, "graph=sine_gen", "graph=|");
    let labels: Vec<String> = complete(&state, path, at)
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert_eq!(labels, ["lowpass1", "sine_gen"]);
}

fn labels(memory: &Memory, path: &str, from: &str, to: &str) -> Vec<String> {
    let (state, at) = opened(memory, path, from, to);
    let items = complete(&state, path, at).into_iter();
    items.map(|item| item.label).collect()
}

#[test]
fn suggestions_follow_instances() {
    let memory = nested();
    // The first instance of the second level binds its param, and so does the
    // second one of the first level.
    assert_eq!(
        labels(&memory, "/w/b.nfvars", "\"right/second/shift\" 5", "|"),
        [
            "base",
            "left/bias",
            "left/second/shift",
            "right/second/shift"
        ]
    );
    assert_eq!(
        labels(
            &memory,
            "/w/b.nfvars",
            "\"right/second/shift\" 5",
            "\"left/bias\" |"
        ),
        ["2"]
    );
    let block = "arg loop=run; input raw";
    for (to, expected) in [
        ("arg |; input raw", &["loop"][..]),
        ("arg loop=|; input raw", &["run"]),
        ("param |; input raw", &["shift"]),
        ("param shift from=bias; param |; input raw", &[]),
        ("param shift from=|; input raw", &["bias"]),
        ("show |; input raw", &["raw", "shift"]),
        ("show shift |; input raw", &["raw"]),
        ("input |; input raw", &["raw"]),
        ("output |; input raw", &["moved"]),
    ] {
        assert_eq!(labels(&memory, MIDDLE, block, to), expected, "{to}");
    }
    // A graph that contains the one of the file would close a loop.
    let add = |to: &str| format!("at 0 0; }}\nblock x graph={to} }}\nblock y module=sum {{");
    let suggested =
        |path, from: &str| labels(&memory, path, from, &from.replacen("at 0 0;", &add("|"), 1));
    assert_eq!(
        suggested(TOP, "block view module=show { at 0 0;"),
        ["middle", "offset"]
    );
    assert_eq!(
        suggested(MIDDLE, "block first graph=offset { at 0 0;"),
        ["offset"]
    );
    assert_eq!(
        suggested(OFFSET, "block adder module=sum { at 0 0;"),
        [""; 0]
    );
}

#[test]
fn a_library_suggests_the_libraries_that_it_lists() {
    let mut memory = example("bench-lib");
    edit(
        &mut memory,
        "/w/bench-lib.nfproj",
        "library wave path",
        "library extra path=\"lib/extra\" version=\"1.0\"\nlibrary wave path",
    );
    let library = "nodeflight-library version=1\nname extra\nversion \"1.0.0\"\n\
                   graph pass \"pass.nfgraph\"\n";
    memory.insert("/w/lib/extra/extra.nflib".to_owned(), library.into());
    let pass = "nodeflight-graph version=1\n";
    memory.insert("/w/lib/extra/pass.nfgraph".to_owned(), pass.into());
    let (from, to) = ("block sin module=sin_f", "block sin graph=|");
    assert_eq!(labels(&memory, SINE, from, to), ["lowpass1"]);
    let list = "library extra version=\"1.0\"\ngraph lowpass1";
    edit(
        &mut memory,
        "/w/lib/nf-wave/wave.nflib",
        "graph lowpass1",
        list,
    );
    assert_eq!(labels(&memory, SINE, from, to), ["lowpass1", "extra/pass"]);
}

/// Graphs that contain each other several times end in finite time.
#[test]
fn recursive_graphs_have_limits() {
    let mut memory = nested();
    let calls: String = (0..12)
        .map(|n| format!("block b{n} graph=offset {{ at 0 0; }}\n"))
        .collect();
    let graph = format!("nodeflight-graph version=1\nparam p type=int default=1\n{calls}");
    memory.insert(OFFSET.to_owned(), graph.into_bytes());
    let found = labels(&memory, "/w/b.nfvars", "\"right/second/shift\" 5", "|");
    assert!(found.len() > 1000, "{}", found.len());
}

/// Returns the lines of a graph that have hints, each with its hints.
fn hinted(memory: &Memory, path: &str) -> Vec<String> {
    let state = snapshot(memory);
    let all = Span {
        start: 0,
        end: usize::MAX,
    };
    let document = state.document(path).expect("file exists");
    let mut lines: BTreeMap<usize, String> = BTreeMap::new();
    for hint in hints(&state, path, all) {
        let before = &document.text()[..hint.offset];
        let word = before.rsplit([' ', '=', '\n']).next().expect("text");
        let line = before.lines().count();
        let shown = lines.entry(line).or_insert_with(|| format!("{line}:"));
        *shown += &format!(" {word} {}", hint.label);
    }
    lines.into_values().collect()
}

#[test]
fn hints_show_what_all_instances_have() {
    // One instance.
    assert_eq!(
        hinted(&example("bench-lib"), SINE),
        [
            "22: add slow #4",
            "25: \"amp.out\" 1",
            "26: offset 1",
            "28: amp slow #3",
            "31: \"sin.out\" 1",
            "32: amp 1",
            "34: ph slow #1",
            "37: omega angle/time [rad/s]",
            "39: sin slow #2",
            "42: \"ph.out\" angle [rad]",
        ]
    );
    // Two and four, on different schedules, with times and numbers.
    let mut memory = nested();
    assert_eq!(hinted(&memory, MIDDLE), [""; 0]);
    assert_eq!(hinted(&memory, OFFSET), [""; 0]);
    // The quantities agree and the places do not.
    edit(&mut memory, TOP, "param=base;", "from=\"watch.t\";");
    edit(&mut memory, TOP, "quantity=\"1\"", "quantity=\"time\"");
    assert_eq!(
        hinted(&memory, OFFSET),
        ["6: \"raw\" time [s] shift time [s]"]
    );
    // Every project counts.
    let mut memory = example("bench-lib");
    for file in ["system.nfgraph", "bench-lib.nfproj"] {
        let mut copy = text(&memory, &format!("/w/{file}"));
        copy = copy.replace("system.nfgraph", "z-system.nfgraph");
        copy = copy.replace("arg loop=slow", "arg loop=fast");
        memory.insert(format!("/w/z-{file}"), copy.into_bytes());
    }
    let found = hinted(&memory, SINE);
    assert_eq!(found[2], "31: \"sin.out\" 1", "{found:?}");
    assert_eq!(found.len(), 6);
}

#[test]
fn a_hover_lists_what_instances_have() {
    let memory = nested();
    let values = "**param** `shift`\n\nfloat, x, default 1, min -10, max 10\n\n\
                  Value per instance:\n\n\
                  - `left/first`: value 3 of `left/bias`\n\
                  - `left/second`: value 4\n\
                  - `right/first`: value 2 of `base`\n\
                  - `right/second`: value 5";
    assert_eq!(hovered(&memory, OFFSET, "param sh|ift"), values);
    assert_eq!(hovered(&memory, "/w/a.nfvars", "second/sh|ift"), values);
    assert_eq!(
        hovered(&memory, OFFSET, "schedule lo|op"),
        "**schedule** `loop`\n\nRate per instance:\n\n\
         - `left/first`: `fast`, rate 1000 Hz\n\
         - `left/second`: `fast`, rate 1000 Hz\n\
         - `right/first`: `slow`, rate 100 Hz\n\
         - `right/second`: `slow`, rate 100 Hz"
    );
    assert_eq!(
        hovered(&memory, MIDDLE, "inport fe|ed"),
        "**inport** `feed`\n\nQuantity per instance:\n\n\
         - `left`: reads time [s]\n\
         - `right`: reads 1\n\n\
         Range per instance:\n\n\
         - `left`: not known\n\
         - `right`: values -5 to 5"
    );
    let found = hovered(&memory, OFFSET, "block ad|der");
    let order = "**block** `adder`\n\nmodule `sum`\n\nExecution order per instance:\n\n\
                 - `left/first`: runs as number 2 of `fast`\n\
                 - `left/second`: runs as number 3 of `fast`\n\
                 - `right/first`: runs as number 1 of `slow`\n\
                 - `right/second`: runs as number 2 of `slow`\n\n---\n\n**module** `sum`";
    assert!(found.starts_with(order), "{found}");
    for pattern in ["input |a from", "from=\"ra|w"] {
        let found = hovered(&memory, OFFSET, pattern);
        let values = "\n\n---\n\n**input** `adder.a`\n\nQuantity per instance:\n\n\
                          - `left/first`: time [s]\n\
                          - `left/second`: time [s]\n\
                          - `right/first`: 1\n\
                          - `right/second`: 1\n\n\
                          Range per instance:\n\n\
                          - `left/first`: not known\n\
                          - `left/second`: not known\n\
                          - `right/first`: values -5 to 5\n\
                          - `right/second`: not known";
        assert!(found.ends_with(values), "{found}");
    }
    // Values that agree are facts.
    let memory = example("bench-lib");
    let found = hovered(&memory, SINE, "schedule l|oop");
    assert!(found.contains("\n\n`slow`, rate 100 Hz\n\n"), "{found}");
    let found = hovered(&memory, SINE, "param a|mp type");
    assert!(found.contains("max 100.0, value 1\n\n"), "{found}");
    let found = hovered(&memory, SINE, "input i|n param=omega");
    assert!(
        found.ends_with("**input** `ph.in`\n\nangle/time [rad/s], values -1000 to 1000"),
        "{found}"
    );
    // The reader of the sum has no limit, and the compiler still knows the values.
    let found = hovered(&memory, "/w/lib/nf-wave/lowpass1.nfgraph", "inport i|n");
    assert!(found.contains("values -200 to 200"), "{found}");
}

#[test]
fn a_long_list_of_values_ends() {
    let mut memory = nested();
    let more: String = (10..35)
        .map(|n| {
            format!(
                "block i{n} graph=middle {{ at 0 0; arg run=fast; input feed from=\"watch.t\"; }}\n"
            )
        })
        .collect();
    let graph = text(&memory, TOP) + &more;
    memory.insert(TOP.to_owned(), graph.into_bytes());
    let found = hovered(&memory, MIDDLE, "param bi|as");
    let lines: Vec<&str> = found.lines().filter(|line| line.starts_with('-')).collect();
    assert_eq!(lines.len(), 21);
    assert_eq!(lines[20], "- 7 more");
}

#[test]
fn a_rename_that_changes_the_execution_order_warns() {
    let mut memory = nested();
    // Two blocks that read nothing, so that their names order them.
    let mut middle = text(&memory, MIDDLE);
    middle += "block aa module=elapsed { at 0 0; arg s=run; }\n";
    middle += "block bb module=elapsed { at 0 0; arg s=run; }\n";
    memory.insert(MIDDLE.to_owned(), middle.into_bytes());
    let state = snapshot(&memory);
    let warnings = |path: &str, pattern: &str, new: &str| -> Vec<String> {
        let renamed = rename(&state, path, cursor(&memory, path, pattern), new);
        let renamed = renamed.expect("name can change");
        assert!(!renamed.edits.is_empty());
        renamed.warnings.iter().map(ToString::to_string).collect()
    };
    let changed = |schedule: &str| {
        format!("[rename warning]: Changed execution order of schedule {schedule} in flat.nfproj")
    };
    // One instance runs on each schedule.
    assert_eq!(
        warnings(MIDDLE, "block a|a", "cc"),
        [changed("fast"), changed("slow")]
    );
    assert_eq!(warnings(MIDDLE, "block a|a", "ab"), [""; 0]);
    // The instance is moved with its blocks, behind `watch`.
    assert_eq!(warnings(TOP, "block le|ft", "zz"), [changed("fast")]);
    assert_eq!(warnings(TOP, "block le|ft", "lefty"), [""; 0]);
    // Other names order no block.
    assert_eq!(warnings(MIDDLE, "param bi|as", "zz"), [""; 0]);
    assert_eq!(warnings(MIDDLE, "schedule r|un", "zz"), [""; 0]);
}
