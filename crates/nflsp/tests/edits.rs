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

//! Renaming and formatting: the results are applied and checked with the
//! compiler.

mod common;

use std::collections::BTreeMap;

use common::{cursor, example, flat, opened, snapshot, text};
use nf_core::compile::compile;
use nf_core::format::Format;
use nf_core::model::{LoadedProject, SourceFile, canonical};
use nflsp::language::edit::{apply, format};
use nflsp::language::rename::{prepare, rename};
use nflsp::language::storage::Memory;

/// Compiles the project of `/w`. Returns the netlists by name.
fn build(memory: &Memory, project: &str) -> BTreeMap<String, String> {
    let files = memory.iter();
    let files: common::core::projects::Files = files
        .map(|(path, bytes)| (path["/w/".len()..].to_owned(), bytes.clone()))
        .collect();
    let project = SourceFile {
        name: project.to_owned(),
        bytes: files[project].clone(),
    };
    let project = LoadedProject::load(project, &files).expect("project loads");
    let compiled = compile(&project).expect("project compiles");
    let files = compiled.files.into_iter();
    let netlists = files.filter(|file| file.name.ends_with(".nfnet"));
    netlists
        .map(|file| {
            (
                file.name,
                String::from_utf8(file.bytes).expect("output is text"),
            )
        })
        .collect()
}

/// Renames the name at the cursor of `pattern` and writes the result.
fn renamed(memory: &Memory, path: &str, pattern: &str, new: &str) -> Result<Memory, String> {
    let state = snapshot(memory);
    let edits = rename(&state, path, cursor(memory, path, pattern), new);
    let mut result = memory.clone();
    for (path, edits) in edits.map_err(|refusal| refusal.to_string())?.edits {
        let text = apply(&text(memory, &path), &edits);
        result.insert(path, text.into_bytes());
    }
    Ok(result)
}

/// Replaces a name in the lines of a netlist; the names in the tests are not a
/// part of another word.
fn replaced(files: &BTreeMap<String, String>, old: &str, new: &str) -> BTreeMap<String, String> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let replace = |text: &String| {
        let mut result = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find(old) {
            let after = &rest[at + old.len()..];
            let is_word = !rest[..at].ends_with(is_name) && !after.starts_with(is_name);
            result += &rest[..at];
            result += if is_word { new } else { old };
            rest = after;
        }
        // The compiler sorts by name, so only the set of lines is the same.
        let mut lines: Vec<String> = (result + rest).lines().map(str::to_owned).collect();
        lines.sort();
        lines.join("\n")
    };
    files
        .iter()
        .map(|(name, text)| (name.clone(), replace(text)))
        .collect()
}

#[test]
fn a_rename_changes_every_use_and_nothing_else() {
    let memory = example("bench");
    let graph = "/w/system.nfgraph";
    let before = build(&memory, "bench.nfproj");
    for (path, pattern, old, new) in [
        (graph, "param gen_|amp type", "gen_amp", "gen_level"),
        (
            "/w/variables.nfvars",
            "value lp_g|ain",
            "lp_gain",
            "lp_factor",
        ),
        (graph, "from=\"gen_|sin.out", "gen_sin", "gen_wave"),
        (graph, "arg schedule=sl|ow", "slow", "sluggish"),
        (
            "/w/bench.nfhw",
            "peripheral bench_|tim",
            "bench_tim",
            "clock_tim",
        ),
    ] {
        let after = renamed(&memory, path, pattern, new).expect("name can change");
        let expected = replaced(&before, old, new);
        let found = replaced(&build(&after, "bench.nfproj"), new, new);
        assert_eq!(found, expected, "{old}");
        // Back again, every file is as before.
        let back = pattern.replace('|', "").replace(old, new);
        let at = back.find(new).expect("pattern has the name") + 1;
        let back = format!("{}|{}", &back[..at], &back[at..]);
        let back = renamed(&after, path, &back, old).expect("name can change back");
        assert_eq!(back, memory, "{old}");
    }
}

#[test]
fn a_rename_follows_instances_and_includes() {
    let memory = example("bench-lib");
    let after = renamed(&memory, "/w/system.nfgraph", "block g|en ", "source").expect("renames");
    let graph = text(&after, "/w/system.nfgraph");
    assert!(graph.contains("block source graph") && !graph.contains("gen.out"));
    assert!(text(&after, "/w/variables.nfvars").contains("\"source/amp\""));

    let mut memory = flat();
    let project = text(&memory, "/w/flat.nfproj").replace(
        "output dir=\"/ext/nf\"",
        "output dir=\"/ext/nf\" {\n  stage a\n  stage b { include view port; }\n}",
    );
    memory.insert("/w/flat.nfproj".to_owned(), project.into_bytes());
    let after = renamed(&memory, "/w/top.nfgraph", "block vi|ew", "screen").expect("renames");
    assert!(text(&after, "/w/flat.nfproj").contains("include screen port"));
}

/// Every node that names an outport changes with it, also one without a side.
#[test]
fn a_rename_of_an_outport_changes_output_nodes() {
    let mut memory = flat();
    let project = text(&memory, "/w/flat.nfproj").replace(
        "output dir=",
        "graph double \"double.nfgraph\"\noutput dir=",
    );
    memory.insert("/w/flat.nfproj".to_owned(), project.into_bytes());
    let double = "nodeflight-graph version=1\nschedule s\ninport in { at 0 0; }\n\
                  outport out from=\"m.out\" { at 0 0; }\n\
                  block m module=sum { at 0 0; arg s=s; input a from=in; output out side=top; }\n";
    memory.insert("/w/double.nfgraph".to_owned(), double.into());
    let top = text(&memory, "/w/top.nfgraph")
        + "block d graph=double { at 0 0; arg s=fast; input in from=\"scaled.out\"; output out side=top; }\n\
           block e graph=double { at 0 0; arg s=fast; input in from=\"d.out\"; output out; }\n";
    memory.insert("/w/top.nfgraph".to_owned(), top.clone().into_bytes());
    let before = build(&memory, "flat.nfproj");

    for (path, pattern) in [
        ("/w/double.nfgraph", "outport o|ut"),
        ("/w/top.nfgraph", "\"scaled.out\"; output o|ut"),
        ("/w/top.nfgraph", "from=\"d.o|ut"),
    ] {
        let after = renamed(&memory, path, pattern, "twice").expect("name can change");
        let expected = top
            .replace("output out side=top", "output twice side=top")
            .replace("\"d.out", "\"d.twice")
            .replace("output out;", "output twice;");
        assert_eq!(text(&after, "/w/top.nfgraph"), expected, "{pattern}");
        // The output of the module `sum` keeps its name.
        let expected = double.replace("outport out", "outport twice");
        assert_eq!(text(&after, "/w/double.nfgraph"), expected, "{pattern}");
        assert_eq!(build(&after, "flat.nfproj"), before, "{pattern}");
    }
}

#[test]
fn a_rename_uses_the_open_documents() {
    let memory = flat();
    let (state, cursor) = opened(&memory, "/w/top.nfgraph", "param level", "param l|evel");
    let values = "nodeflight-vars version=1\nvalue level 3\n";
    let state = state.with_texts([("/w/b.nfvars", values.to_owned())]);
    let renamed = rename(&state, "/w/top.nfgraph", cursor, "height").expect("name can change");
    let edits = renamed.edits;
    let edit = &edits["/w/b.nfvars"][0];
    assert_eq!(&values[edit.span.start..edit.span.end], "level");
}

#[test]
fn a_name_that_cannot_change_is_refused() {
    let mut memory = flat();
    let graph = "/w/top.nfgraph";
    let refusal = |memory: &Memory, path: &str, pattern: &str, new: &str| {
        renamed(memory, path, pattern, new).expect_err("rename is refused")
    };
    for (pattern, new, expected) in [
        (
            "block vi|ew",
            "2nd",
            "Invalid name 2nd, expected identifier of at most 64 bytes",
        ),
        ("block vi|ew", "", "Missing name"),
        (
            "block vi|ew",
            "a.b",
            "Invalid name a.b, expected identifier of at most 64 bytes",
        ),
        (
            "block vi|ew",
            "true",
            "Invalid name true, expected identifier of at most 64 bytes",
        ),
        ("block vi|ew", "time", "Duplicate block time"),
        (
            "module=ga|in",
            "other",
            "Cannot rename module gain, defined in catalog",
        ),
        (
            "time.|t",
            "other",
            "Cannot rename output t, defined in catalog",
        ),
        ("sched|ule fast", "other", "Missing name at position"),
    ] {
        let found = refusal(&memory, graph, pattern, new);
        assert_eq!(found, format!("[rename error]: {expected}"), "{pattern}");
    }
    // The boot file has the name.
    let boot = text(&memory, "/w/catalog/int/boot.nfnet");
    let boot = boot.replace("end boot", "var volume float 1\nend boot");
    memory.insert("/w/catalog/int/boot.nfnet".to_owned(), boot.into_bytes());
    let found = refusal(&memory, graph, "param le|vel", "volume");
    assert!(
        found.starts_with("[rename error]: Invalid name volume, "),
        "{found}"
    );

    let memory = example("bench-lib");
    let found = refusal(
        &memory,
        "/w/lib/nf-wave/lowpass1.nfgraph",
        "param g|ain",
        "factor",
    );
    let expected = "Cannot rename param gain, defined in library, lib/nf-wave/lowpass1.nfgraph";
    assert_eq!(found, format!("[rename error]: {expected}"));
    let state = snapshot(&memory);
    let path = "/w/lib/nf-wave/lowpass1.nfgraph";
    assert!(prepare(&state, path, cursor(&memory, path, "param g|ain")).is_err());
}

#[test]
fn an_uncertain_rename_is_refused() {
    let memory = flat();
    let graph = "/w/top.nfgraph";
    let (state, at) = opened(&memory, graph, "module=show", "module=sh|w");
    let schedule = state.document(graph).expect("file is open");
    let schedule = schedule.text().find("fast").expect("schedule is there");
    let found = rename(&state, graph, schedule, "quick").expect_err("rename is refused");
    let expected = "Cannot rename schedule fast, unknown module shw of block view in top.nfgraph";
    assert_eq!(found.to_string(), format!("[rename error]: {expected}"));
    assert!(at > 0);
    let state = snapshot(&memory).with_texts([("/w/a.nfvars", "value \"le".to_owned())]);
    let at = cursor(&memory, graph, "param le|vel");
    let found = rename(&state, graph, at, "height").expect_err("rename is refused");
    let expected = "Cannot rename param level, syntax error in a.nfvars";
    assert_eq!(found.to_string(), format!("[rename error]: {expected}"));
}

#[test]
fn formatting_gives_the_canonical_text() {
    let memory = flat();
    let path = "/w/top.nfgraph";
    let state = snapshot(&memory);
    let document = state.document(path).expect("file exists");
    let edits = format(&document);
    let result = apply(document.text(), &edits);
    let expected = canonical(&document.source(), Format::Graph).expect("graph is valid");
    assert_eq!(result, expected);
    let mut after = memory.clone();
    after.insert(path.to_owned(), result.into_bytes());
    assert_eq!(build(&after, "flat.nfproj"), build(&memory, "flat.nfproj"));
    let state = snapshot(&after);
    assert!(format(&state.document(path).expect("file exists")).is_empty());

    // One line out of form gives one edit of that line.
    let memory = example("bench");
    let path = "/w/system.nfgraph";
    let (state, _) = opened(&memory, path, "    at 360 280", "  at   360 280");
    let document = state.document(path).expect("file is open");
    let edits = format(&document);
    assert_eq!(edits.len(), 1);
    assert_eq!(document.slice(edits[0].span), "  at   360 280\n");
    // The layout form of a symbol file.
    let mut memory = Memory::new();
    let path = "/w/m.nfsym";
    memory.insert(path.to_owned(), common::core::symbols::SYMBOLS.into());
    let (state, _) = opened(&memory, path, "    circle", " circle");
    let edits = format(&state.document(path).expect("file is open"));
    assert_eq!(edits.len(), 1);
    // None for a file with an error.
    let memory = example("bench");
    let path = "/w/system.nfgraph";
    let (state, _) = opened(&memory, path, "    at 360 280", "  at   360");
    assert!(format(&state.document(path).expect("file is open")).is_empty());
}

#[test]
fn a_rename_reaches_the_source_of_a_label() {
    let mut memory = flat();
    let top = "/w/top.nfgraph";
    common::edit(
        &mut memory,
        top,
        "input in from=\"time.t\"",
        "input in from=\"now.a\"",
    );
    common::edit(
        &mut memory,
        top,
        "block clock",
        "label now from=\"time.t\" { at 0 0; tag a { at 0 0; }; }\nblock clock",
    );
    let before = build(&memory, "flat.nfproj");
    let after = renamed(&memory, top, "block ti|me ", "elapsed_time").expect("name can change");
    assert!(text(&after, top).contains("label now from=\"elapsed_time.t\""));
    let found = replaced(
        &build(&after, "flat.nfproj"),
        "elapsed_time",
        "elapsed_time",
    );
    assert_eq!(found, replaced(&before, "time", "elapsed_time"));
    // A label has the name already.
    assert!(renamed(&memory, top, "block ti|me ", "now").is_err());
    // The names of labels do not change here.
    for pattern in ["label n|ow", "from=\"n|ow.a"] {
        assert!(
            renamed(&memory, top, pattern, "other").is_err(),
            "{pattern}"
        );
    }
}
