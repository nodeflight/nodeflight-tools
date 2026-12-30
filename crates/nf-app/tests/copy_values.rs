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

//! Values of the variables files on their way through a copy: none of them is lost
//! without a message.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use nf_app::command::Command;
use nf_app::{Basis, Copying, GraphCopy, GraphOwner, Origin, Paste, Snapshot};
use nf_core::model::{BlockKind, Name, Named, Point};
use support::{Files, Memory, all, flat, levels, open, projects, selection, text, texts};

const BENCH: &str = "bench-lib.nfproj";
const TOP: &str = "system.nfgraph";

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

/// Returns the bench of the library with another gain than the default.
fn tuned() -> Files {
    let mut files = projects::project("bench-lib");
    let (from, to) = ("\"lp/gain\" 10.0", "\"lp/gain\" 25.0");
    projects::edit(&mut files, "variables.nfvars", from, to);
    files
}

/// Returns [`levels`] with more values in its last variables file.
fn levels_with(values: &str) -> Files {
    let mut files = levels();
    let file = files.get_mut("b.nfvars").expect("file exists");
    file.extend(values.bytes());
    files
}

fn copy(workspace: &Memory, path: &str, blocks: &[&str]) -> Copying {
    let copying = snapshot(workspace).copy(path, &selection(blocks.iter().copied(), []));
    copying.expect("blocks exist")
}

fn remove(workspace: &mut Memory, path: &str, blocks: &[&str]) {
    let commands = blocks.iter().map(|name| Command::RemoveBlock {
        graph: path.to_owned(),
        name: Name::new(name).expect("name is valid"),
    });
    let commands: Vec<Command> = commands.collect();
    let applied = workspace.apply(Origin::User, "Remove", &commands);
    applied.expect("blocks can go");
}

fn paste(workspace: &mut Memory, path: &str, copy: &GraphCopy) -> Paste {
    let paste = snapshot(workspace).paste(path, copy, Point { x: 0, y: 0 });
    let paste = paste.unwrap_or_else(|error| panic!("{path}: {error}"));
    let basis = Basis::Complete(&paste.revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &paste.commands, basis);
    applied.unwrap_or_else(|error| panic!("{path}: {error}"));
    paste
}

/// Returns the effective value of every param of the netlist, as a file has it.
fn effective(workspace: &Memory) -> BTreeMap<String, String> {
    use nf_app::query::params::Origin::{Default, File};
    let view = workspace.view(Origin::User).expect("access is on");
    let params = view.query().params();
    let params = params.param.expect("top graph is known").into_iter();
    let values = params.map(|param| {
        let value = param.value.expect("variables files are known");
        let (File { value, .. } | Default { value }) = value;
        (param.name.to_string(), value.to_string())
    });
    values.collect()
}

/// Returns the lines `value` of a variables file.
fn values(workspace: &Memory, path: &str) -> Vec<String> {
    let text = text(workspace, path);
    let lines = text.lines().filter(|line| line.starts_with("value "));
    lines.map(str::to_owned).collect()
}

fn unset(paste: &Paste) -> Vec<String> {
    let unset = paste.unset.iter();
    let unset = unset.map(|v| format!("{} {} ({})", v.name, v.value, v.reason));
    unset.collect()
}

fn kept(paste: &Paste) -> Vec<String> {
    let kept = paste.kept.iter();
    let kept = kept.map(|v| format!("{} {}, not {}", v.name, v.present, v.copied));
    kept.collect()
}

fn omitted(copying: &Copying) -> Vec<&str> {
    copying.omitted.iter().map(|name| name.as_str()).collect()
}

#[test]
fn a_copy_has_the_values_of_its_instances() {
    let workspace = open(&tuned(), BENCH);
    let text = copy(&workspace, TOP, &["lp"]).copy.to_text();
    let expected = r#"nodeflight-copy version=1 project="bench_lib" graph="system.nfgraph" {
    value "lp/gain" 25.0 type=float quantity="1/time"
}
nodeflight-graph version=1

block lp"#;
    assert!(text.starts_with(expected), "{text}");
}

#[test]
fn a_duplicate_gets_the_values_in_the_same_step() {
    let mut workspace = open(&tuned(), BENCH);
    let before = texts(&workspace);
    for new in ["lp_2", "lp_3"] {
        let items = copy(&workspace, TOP, &["lp"]).copy;
        let pasted = paste(&mut workspace, TOP, &items);
        assert_eq!((pasted.unset, pasted.kept), (vec![], vec![]));
        let line = format!("value \"{new}/gain\" 25.0");
        assert!(values(&workspace, "variables.nfvars").contains(&line));
    }
    workspace.undo(Origin::User).expect("step exists");
    workspace.undo(Origin::User).expect("step exists");
    assert_eq!(texts(&workspace), before);
}

#[test]
fn a_cut_and_paste_in_place_keeps_every_value() {
    let mut count = 0;
    let tuned = levels_with(
        "value \"level\" 6\nvalue \"one/j/k\" 7\nvalue \"one/j/c\" 8\nvalue \"two/j/c\" 8.0\n",
    );
    for (name, files) in all().into_iter().chain([(flat::NAME, tuned)]) {
        let mut workspace = open(&files, name);
        let project = snapshot(&workspace);
        let before = (effective(&workspace), texts(&workspace));
        for file in project.graphs() {
            if matches!(file.owner, GraphOwner::Library { .. }) {
                continue;
            }
            let (_, graph) = project.graph(file.path).expect("graph exists");
            let blocks: Vec<&str> = graph.blocks.iter().map(Named::name).collect();
            let single = blocks.iter().map(|block| vec![*block]);
            for blocks in single.chain([blocks.clone()]) {
                if blocks.is_empty() {
                    continue;
                }
                let copying = copy(&workspace, file.path, &blocks);
                remove(&mut workspace, file.path, &blocks);
                let pasted = paste(&mut workspace, file.path, &copying.copy);
                assert_eq!((unset(&pasted), kept(&pasted)), (vec![], vec![]));
                let names: Vec<&str> = pasted.blocks.iter().map(|name| name.as_str()).collect();
                assert_eq!(names, blocks, "{name} {}", file.path);
                let mut after = effective(&workspace);
                assert_eq!(after.len(), before.0.len());
                after.retain(|param, value| before.0[param] != *value);
                let params = after.into_keys();
                let changed: BTreeSet<String> = params
                    .map(|param| {
                        let is_named = |own: &&str| {
                            param
                                .strip_suffix(own)
                                .is_some_and(|start| start.is_empty() || start.ends_with('/'))
                        };
                        let own = omitted(&copying).into_iter().find(is_named);
                        own.unwrap_or(&param).to_owned()
                    })
                    .collect();
                // The graph keeps its params with their values.
                let omitted = omitted(&copying).into_iter();
                let omitted = omitted.filter(|name| graph.params.get(name).is_none());
                let omitted = omitted.map(str::to_owned);
                let omitted: BTreeSet<String> = omitted.collect();
                assert_eq!(changed, omitted, "{name} {} {blocks:?}", file.path);
                workspace.undo(Origin::User).expect("step exists");
                workspace.undo(Origin::User).expect("step exists");
                assert_eq!(texts(&workspace), before.1);
                count += 1;
            }
        }
    }
    assert!(count > 40, "{count}");
}

#[test]
fn a_cut_and_paste_gives_the_file_its_lines_back() {
    let mut workspace = open(&tuned(), BENCH);
    let before = values(&workspace, "variables.nfvars");
    let items = copy(&workspace, TOP, &["gen", "lp"]).copy;
    remove(&mut workspace, TOP, &["gen", "lp"]);
    assert_eq!(values(&workspace, "variables.nfvars"), [""; 0]);
    paste(&mut workspace, TOP, &items);
    workspace.save(Origin::User).expect("files are writable");
    assert_eq!(values(&workspace, "variables.nfvars"), before);
}

#[test]
fn values_go_to_another_project() {
    let mut files = tuned();
    let (from, to) = ("\"gen/amp\" 1.0", "\"gen/amp\" 0.250");
    projects::edit(&mut files, "variables.nfvars", from, to);
    let items = copy(&open(&files, BENCH), TOP, &["gen", "lp"]).copy;
    let items = GraphCopy::parse(&items.to_text()).expect("text is a copy");
    let mut workspace = open(&projects::servo_wave(), "servo-wave.nfproj");
    let pasted = paste(&mut workspace, TOP, &items);
    assert_eq!((unset(&pasted), kept(&pasted)), (vec![], vec![]));
    let expected = [
        "value \"gen/amp\" 0.8",
        "value \"gen/omega\" 6.2831855",
        "value \"gen_2/amp\" 0.25",
        "value \"gen_2/omega\" 6.2831855",
        "value \"lp/gain\" 25.0",
    ];
    assert_eq!(values(&workspace, "variables.nfvars"), expected);
}

#[test]
fn values_of_nested_instances_follow() {
    let mut workspace = open(&levels(), flat::NAME);
    let items = copy(&workspace, "top.nfgraph", &["one", "two"]).copy;
    let pasted = paste(&mut workspace, "top.nfgraph", &items);
    // `level` has its default in both.
    assert_eq!((unset(&pasted), kept(&pasted)), (vec![], vec![]));
    let expected = [
        "value \"one_2/gain\" 4",
        "value \"one_2/i/c\" 1.5",
        "value \"two/j/k\" 7 // tuned",
        "value \"two_2/j/k\" 7",
    ];
    assert_eq!(values(&workspace, "b.nfvars"), expected);
}

#[test]
fn a_copy_leaves_out_what_differs_between_instances() {
    let files = levels_with("value \"one/j/c\" 6\nvalue \"two/j/c\" 6.0\n");
    let mut workspace = open(&files, flat::NAME);
    let copying = copy(&workspace, "outer.nfgraph", &["i", "j"]);
    assert_eq!(omitted(&copying), ["gain", "i/c", "j/k"]);
    let pasted = paste(&mut workspace, "outer.nfgraph", &copying.copy);
    assert_eq!((unset(&pasted), kept(&pasted)), (vec![], vec![]));
    let values = values(&workspace, "b.nfvars");
    let new = values.iter().filter(|line| line.contains("_2"));
    let expected = ["value \"one/j_2/c\" 6", "value \"two/j_2/c\" 6"];
    assert_eq!(new.collect::<Vec<_>>(), expected);
}

#[test]
fn a_value_that_one_instance_has_counts_against_the_default() {
    // The other instance has the same value by its declaration.
    let files = levels_with("value \"one/j/c\" 5.0\nvalue \"one/j/k\" 7\n");
    let workspace = open(&files, flat::NAME);
    let copying = copy(&workspace, "outer.nfgraph", &["j"]);
    assert_eq!(omitted(&copying), [""; 0]);
    let text = copying.copy.to_text();
    for value in ["\"j/c\" 5.0 type", "\"j/k\" 7 type"] {
        assert!(text.contains(value), "{value}: {text}");
    }
}

#[test]
fn a_param_of_an_instance_gets_its_value_through_the_binding() {
    // `gain` of `two` follows `level` of the top graph.
    let files = levels_with("value \"level\" 4\n");
    let workspace = open(&files, flat::NAME);
    let copying = copy(&workspace, "outer.nfgraph", &["i"]);
    assert_eq!(omitted(&copying), ["i/c"]);
    let text = copying.copy.to_text();
    assert!(text.contains("value \"gain\" 4\n"), "{text}");

    // The default of `level` counts, not the one of `gain`.
    let mut workspace = open(&levels(), flat::NAME);
    remove(&mut workspace, "top.nfgraph", &["one"]);
    let text = copy(&workspace, "outer.nfgraph", &["i"]).copy.to_text();
    assert!(text.contains("value \"gain\" 2\n"), "{text}");
}

#[test]
fn a_new_param_gets_the_value_under_its_name() {
    let mut files = projects::project("bench");
    let (from, to) = ("value lp_gain 10.0", "value lp_gain 25.0");
    projects::edit(&mut files, "variables.nfvars", from, to);
    let items = copy(&open(&files, "bench.nfproj"), TOP, &["lp_rate"]).copy;

    let mut other = projects::project("bench");
    projects::edit(&mut other, TOP, "max=500.0", "max=501.0");
    let mut workspace = open(&other, "bench.nfproj");
    let pasted = paste(&mut workspace, TOP, &items);
    assert_eq!((unset(&pasted), kept(&pasted)), (vec![], vec![]));
    let values = values(&workspace, "variables.nfvars");
    assert!(values.contains(&"value lp_gain_2 25.0".to_owned()));
    assert!(values.contains(&"value lp_gain 10.0".to_owned()));
}

#[test]
fn a_shared_param_keeps_its_value_and_the_paste_names_it() {
    let mut files = projects::project("bench");
    let (from, to) = ("value lp_gain 10.0", "value lp_gain 25.0");
    projects::edit(&mut files, "variables.nfvars", from, to);
    let mut workspace = open(&files, "bench.nfproj");
    let items = copy(&workspace, TOP, &["lp_rate"]).copy;
    assert_eq!(kept(&paste(&mut workspace, TOP, &items)), [""; 0]);

    let mut other = open(&projects::project("bench"), "bench.nfproj");
    let before = text(&other, "variables.nfvars");
    let pasted = paste(&mut other, TOP, &items);
    assert_eq!(pasted.params, []);
    assert_eq!(kept(&pasted), ["lp_gain 10.0, not 25.0"]);
    assert_eq!(text(&other, "variables.nfvars"), before);

    // The other way round, the copy has the default.
    projects::edit(&mut files, "variables.nfvars", "value gen_offset 0.0\n", "");
    let items = copy(&open(&files, "bench.nfproj"), TOP, &["gen"]).copy;
    let mut other = projects::project("bench");
    let (from, to) = ("value gen_offset 0.0", "value gen_offset 3.0");
    projects::edit(&mut other, "variables.nfvars", from, to);
    projects::edit(&mut other, "bench.nfproj", "name bench", "name other");
    let mut other = open(&other, "bench.nfproj");
    let pasted = paste(&mut other, TOP, &items);
    assert_eq!(kept(&pasted), ["gen_offset 3.0, not 0.0"]);
}

#[test]
fn a_value_that_does_not_fit_is_left_out_by_name() {
    let mut workspace = open(&levels(), flat::NAME);
    let text = copy(&workspace, "top.nfgraph", &["one"]).copy.to_text();
    let gain = "value \"one/gain\" 4 type=float quantity=\"1\"";
    assert!(text.contains(gain), "{text}");
    for (value, expected) in [
        (
            "\"one/gain\" 11 type=float quantity=\"1\"",
            "gain 11 (outside limits)",
        ),
        (
            "\"one/gain\" -1.5 type=float quantity=\"1\"",
            "gain -1.5 (outside limits)",
        ),
        (
            "\"one/gain\" 4 type=int quantity=\"1\"",
            "gain 4 (other type or quantity)",
        ),
        (
            "\"one/gain\" 4 type=float quantity=\"angle\"",
            "gain 4 (other type or quantity)",
        ),
        ("\"one/gain\" 4", "gain 4 (other type or quantity)"),
        (
            "\"one/gain\" #true type=bool",
            "gain true (other type or quantity)",
        ),
        (
            "\"one/gain\" #true type=float quantity=\"1\"",
            "gain true (other type or quantity)",
        ),
        (
            "\"one/other\" 4 type=float quantity=\"1\"",
            "other 4 (unknown param)",
        ),
        (
            "\"one/no/k\" 4 type=float quantity=\"1\"",
            "no/k 4 (unknown param)",
        ),
        (
            "\"one/end/k\" 4 type=float quantity=\"1\"",
            "end/k 4 (unknown param)",
        ),
        (
            "\"one/i/k\" 4 type=float quantity=\"1\"",
            "i/k 4 (bound param)",
        ),
    ] {
        let text = text.replace(gain, &format!("value {value}"));
        let items = GraphCopy::parse(&text).expect("text is a copy");
        let pasted = paste(&mut workspace, "top.nfgraph", &items);
        assert_eq!(unset(&pasted), [format!("one_2/{expected}")]);
        // The rest of the paste applies.
        let added: Vec<String> = values(&workspace, "b.nfvars");
        let expected = ["value \"one_2/i/c\" 1.5", "value \"two/j/k\" 7 // tuned"];
        assert_eq!(added, expected);
        workspace.undo(Origin::User).expect("step exists");
    }
}

#[test]
fn a_value_of_a_new_param_has_the_limits_of_its_declaration() {
    let mut workspace = open(&levels(), flat::NAME);
    let text = copy(&workspace, "top.nfgraph", &["two"]).copy.to_text();
    let text = text.replace("param level", "param high");
    let text = text.replace("=level", "=high");
    let text = text.replace("{\n    value", "{\n    value high 12\n    value");
    let items = GraphCopy::parse(&text).expect("text is a copy");
    let pasted = paste(&mut workspace, "top.nfgraph", &items);
    assert_eq!(unset(&pasted), ["high 12 (outside limits)"]);
}

#[test]
fn a_project_without_a_variables_file_names_the_values() {
    let items = copy(&open(&tuned(), BENCH), TOP, &["lp"]).copy;
    let mut files = tuned();
    projects::edit(&mut files, BENCH, "variables \"variables.nfvars\"\n", "");
    let mut workspace = open(&files, BENCH);
    let pasted = paste(&mut workspace, TOP, &items);
    assert_eq!(unset(&pasted), ["lp_2/gain 25.0 (no variables file)"]);
    assert_eq!(pasted.blocks.len(), 1);
}

#[test]
fn a_graph_without_an_instance_has_no_values() {
    let mut files = levels();
    let list = "graph outer \"outer.nfgraph\"";
    let more = format!("{list}\ngraph spare \"spare.nfgraph\"");
    projects::edit(&mut files, flat::NAME, list, &more);
    let spare = "nodeflight-graph version=1\nschedule a\n";
    files.insert("spare.nfgraph".to_owned(), spare.into());
    let mut workspace = open(&files, flat::NAME);
    let before = text(&workspace, "b.nfvars");
    let items = copy(&workspace, "top.nfgraph", &["solo", "two"]).copy;
    let pasted = paste(&mut workspace, "spare.nfgraph", &items);
    let expected = [
        "solo/k 1 (graph without instance)",
        "two/j/k 7 (graph without instance)",
    ];
    assert_eq!(unset(&pasted), expected);
    assert_eq!(text(&workspace, "b.nfvars"), before);
}

#[test]
fn a_changed_variables_file_refuses_the_paste() {
    let mut workspace = open(&tuned(), BENCH);
    let items = copy(&workspace, TOP, &["lp"]).copy;
    let pasted = snapshot(&workspace).paste(TOP, &items, Point { x: 0, y: 0 });
    let pasted = pasted.expect("parts are known");
    let other = r#"{"op":"set_value","name":"gen/amp","value":2}"#;
    let other = support::apply(&mut workspace, Origin::User, other);
    other.expect("param exists");
    let before = texts(&workspace);
    let basis = Basis::Complete(&pasted.revisions);
    let error = workspace.apply_from(Origin::User, "Paste", &pasted.commands, basis);
    let error = error
        .expect_err("file has changed")
        .into_error()
        .to_string();
    let expected = "[conflict error]: Changed file variables.nfvars";
    assert!(error.starts_with(expected), "{error}");
    assert_eq!(texts(&workspace), before);
}

#[test]
fn a_cut_depends_on_the_variables_files() {
    let workspace = open(&levels(), flat::NAME);
    let revisions = |path: &str, block: &str| -> Vec<String> {
        let copying = copy(&workspace, path, &[block]);
        copying.revisions.into_keys().collect()
    };
    assert_eq!(revisions("top.nfgraph", "one"), ["a.nfvars", "b.nfvars"]);
    assert_eq!(revisions("top.nfgraph", "sum"), [""; 0]);
    let inner = revisions("outer.nfgraph", "i");
    for path in ["a.nfvars", "b.nfvars", "top.nfgraph"] {
        assert!(inner.contains(&path.to_owned()), "{path}: {inner:?}");
    }
}

#[test]
fn a_locked_variables_file_refuses_the_whole_paste() {
    let ai = "ai default=read { level \"top.nfgraph\" edit; }";
    let mut workspace = support::open_for_ai(&levels(), flat::NAME, ai);
    let items = copy(&workspace, "top.nfgraph", &["one"]).copy;
    let pasted = snapshot(&workspace).paste("top.nfgraph", &items, Point { x: 0, y: 0 });
    let commands = pasted.expect("parts are known").commands;
    let before = texts(&workspace);
    let error = workspace.apply(Origin::Ai, "Paste", &commands);
    let error = error.expect_err("file is locked").into_error().to_string();
    assert!(error.contains("b.nfvars"), "{error}");
    assert_eq!(texts(&workspace), before);
}

#[test]
fn damaged_values_refuse_the_text() {
    let workspace = open(&tuned(), BENCH);
    let text = copy(&workspace, TOP, &["lp", "sine"]).copy.to_text();
    let present = "value \"lp/gain\" 25.0 type=float quantity=\"1/time\"";
    assert!(text.contains(present), "{text}");
    let other = |line: &str| GraphCopy::parse(&text.replace(present, line));
    for (line, expected) in [
        ("values \"lp/gain\" 25.0", "Unknown node values"),
        (
            "value \"lq/gain\" 25.0",
            "Unknown instance of value lq/gain",
        ),
        (
            "value \"sine/gain\" 25.0",
            "Unknown instance of value sine/gain",
        ),
        ("value gain 25.0", "Unknown param gain of value"),
        (
            "value \"lp/gain\" 1 type=real quantity=\"1\"",
            "Unknown type real",
        ),
        (
            "value \"lp/gain\" 1 type=float",
            "Missing property quantity",
        ),
        (
            "value \"lp/gain\" 1 quantity=\"1\"",
            "Unexpected property quantity",
        ),
        (
            "value \"lp/gain\" #true type=bool quantity=\"1\"",
            "Unexpected property quantity",
        ),
        (
            "value \"lp/gain\" 1 type=2 quantity=\"1\"",
            "Expected text for property type",
        ),
        (
            "value \"lp/gain\" 1 type=float quantity=\"/\"",
            "Invalid quantity /",
        ),
        ("value \"lp/gain\" 1 kind=float", ""),
        ("value \"lp/gain\" 1; value \"lp/gain\" 2", ""),
        ("value \"lp/gain\"", ""),
        ("value \"lp/gain\" 1 2", ""),
        ("value \"lp/gain\" text", ""),
        ("value \"lp//gain\" 1", ""),
        ("value \"lp/gain\" 1 { at 0 0; }", ""),
        ("value \"lp/gain\" 1e99", ""),
    ] {
        let error = other(line).expect_err(line).to_string();
        let reason = error.strip_prefix("[copy error]: Invalid copy, ");
        let reason = reason.unwrap_or_else(|| panic!("{line}: {error}"));
        assert!(!reason.is_empty(), "{line}");
        assert!(
            expected.is_empty() || reason == expected,
            "{line}: {reason}"
        );
    }
    assert!(other("value \"lp/gain\" 2.50").is_ok());
}

/// Checks that a subsystem of any block of the examples keeps every value, under the
/// name that it has then.
#[test]
fn a_subsystem_keeps_the_values() {
    let mut count = 0;
    for (name, files) in all() {
        let mut workspace = open(&files, name);
        let project = snapshot(&workspace);
        let before = effective(&workspace);
        let (_, graph) = project
            .graph(project.graphs()[0].path)
            .expect("graph exists");
        for block in &graph.blocks {
            if !matches!(block.kind, BlockKind::Graph { .. }) {
                continue;
            }
            let block = block.name();
            let command = format!(
                r#"{{"op":"create_subsystem","in":"{}","blocks":["{block}"],"name":"box","graph":"box"}}"#,
                project.graphs()[0].path
            );
            support::apply(&mut workspace, Origin::User, &command).expect("command applies");
            let after = effective(&workspace);
            for (param, value) in &before {
                let is_inner = param.starts_with(&format!("{block}/"));
                let now = if is_inner {
                    format!("box/{param}")
                } else {
                    param.clone()
                };
                let now = after.get(&now);
                assert_eq!(now, Some(value), "{name} {block} {param}");
            }
            workspace.undo(Origin::User).expect("step exists");
            count += 1;
        }
    }
    assert!(count >= 6, "{count}");
}
