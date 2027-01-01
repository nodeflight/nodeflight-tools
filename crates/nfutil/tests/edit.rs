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

//! `nfutil edit`.

mod common;

use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};

use common::{Tree, edit, project, run, text, tree};

const RENAME: &str = r#"{"op": "rename_block", "in": "system.nfgraph", "name": "lp", "to": "low"}"#;
const VALUE: &str = r#"{"op": "set_value", "name": "gen_amp", "value": 2}"#;

/// Returns the paths of the files that differ.
fn changed(old: &Tree, new: &Tree) -> Vec<String> {
    let paths = old.keys().chain(new.keys());
    let mut paths: Vec<_> = paths
        .filter(|p| old.get(*p) != new.get(*p))
        .cloned()
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Runs a batch from stdin.
fn apply(root: &Path, options: &[&str], batch: &str) -> (Option<i32>, String, String) {
    let project = root.join("bench.nfproj");
    run(&[&["edit", text(&project), "-"], options].concat(), batch)
}

#[test]
fn a_batch_changes_the_files_and_prints_them() {
    let root = project("edit-stdin", "bench");
    let old = tree(&root);
    let (code, out, err) = apply(&root, &[], &format!("[{RENAME}, {VALUE}]"));
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "system.nfgraph\nvariables.nfvars\n")
    );
    // The usual form, with infos.
    let lines: Vec<_> = err.lines().collect();
    assert_eq!(lines.len(), 4, "{err}");
    assert!(
        lines.contains(
            &"system.nfgraph:36:5: info: [rate info]: filt.in reads low.out at 100 Hz from 1000 Hz"
        ),
        "{err}"
    );
    let new = tree(&root);
    assert_eq!(changed(&old, &new), ["system.nfgraph", "variables.nfvars"]);
    let variables = String::from_utf8_lossy(&new["variables.nfvars"]);
    assert!(variables.contains("\nvalue gen_amp 2\n"), "{variables}");
}

/// Runs the top graph of `bench` with its own catalog.
const SCENARIO: &str = r#"nodeflight-scenario version=1
project "../bench.nfproj"
catalog "../catalog"
duration 1.0
record "lp.out"
"#;

#[test]
fn a_rename_names_the_scenarios_with_the_old_name() {
    let root = project("edit-scenarios", "bench");
    fs::create_dir(root.join("scenarios")).expect("directory is new");
    let broken = format!("{SCENARIO}check {{\n");
    for (name, text) in [("a", &broken), ("b", &SCENARIO.to_owned())] {
        let path = root.join(format!("scenarios/{name}.nfscen"));
        fs::write(path, text).expect("file is written");
    }
    let old = tree(&root);
    let warnings = "\
[rename warning]: Cannot check scenario scenarios/a.nfscen, possibly old name
[rename warning]: Old name in scenario scenarios/b.nfscen, not changed
";
    let rename = format!("[{RENAME}]");
    let (code, _, dry) = apply(&root, &["--dry-run"], &rename);
    assert_eq!(code, Some(0), "{dry}");
    assert!(
        dry.starts_with(&format!("{warnings}system.nfgraph:")),
        "{dry}"
    );
    assert_eq!(tree(&root), old);

    // The command runs in the directory of the project, whose path is empty then.
    let commands = root.with_file_name("edit-scenarios.json");
    fs::write(&commands, &rename).expect("file is written");
    let output = Command::new(env!("CARGO_BIN_EXE_nfutil"))
        .args(["edit", "bench.nfproj", text(&commands)])
        .current_dir(&root)
        .output()
        .expect("nfutil runs");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "system.nfgraph\n");
    assert_eq!(String::from_utf8_lossy(&output.stderr), dry);
    assert_eq!(changed(&old, &tree(&root)), ["system.nfgraph"]);

    // Without a rename, there is no warning.
    let (code, _, err) = apply(&root, &[], &format!("[{VALUE}]"));
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("scenario"), "{err}");
}

#[test]
fn a_batch_comes_from_a_file_and_has_no_effect_twice() {
    let root = project("edit-file", "bench");
    let commands = root.with_file_name("edit-file.json");
    fs::write(&commands, format!("[{VALUE}]")).expect("file is written");
    let path = root.join("bench.nfproj");
    let arguments = ["edit", text(&path), text(&commands)];
    let (code, out, _) = run(&arguments, "");
    assert_eq!((code, out.as_str()), (Some(0), "variables.nfvars\n"));
    let files = tree(&root);
    let (code, out, _) = run(&arguments, "");
    assert_eq!((code, out.as_str()), (Some(0), ""));
    assert_eq!(tree(&root), files);
}

#[test]
fn a_dry_run_prints_the_changes_and_writes_nothing() {
    let root = project("edit-dry", "bench");
    let old = tree(&root);
    let subsystem = r#"{"op": "create_subsystem", "in": "system.nfgraph", "blocks": ["tf", "tf_us"], "name": "period", "graph": "period"}"#;
    let batch = format!("[{VALUE}, {subsystem}]");
    let (code, out, dry) = apply(&root, &["--dry-run"], &batch);
    assert_eq!(code, Some(0), "{dry}");
    assert_eq!(
        out,
        "bench.nfproj
  graph period: added period.nfgraph
period.nfgraph
  interface schedule fast: added
  interface param tf_scale: added float, quantity 1, default 1000000.0
  interface outport tf_us: added tf_us.out
  block tf: added time_diff_f(schedule=fast)
  block tf_us: added mul_f(schedule=fast, a=tf.out, b=@tf_scale)
system.nfgraph
  dt.in: tf_us.out -> period.tf_us
  block period: added graph period(fast=fast, param tf_scale=@tf_scale)
  block tf: removed time_diff_f(schedule=fast)
  block tf_us: removed mul_f(schedule=fast, a=tf.out, b=@tf_scale)
variables.nfvars
  value gen_amp: 1.0 -> 2
"
    );
    assert_eq!(tree(&root), old);
    // The run itself has the same files and diagnostics.
    let (code, out, err) = apply(&root, &[], &batch);
    assert_eq!((code, err), (Some(0), dry));
    let paths = [
        "bench.nfproj",
        "period.nfgraph",
        "system.nfgraph",
        "variables.nfvars",
    ];
    assert_eq!(out.lines().collect::<Vec<_>>(), paths);
    assert_eq!(changed(&old, &tree(&root)), paths);
    // A place is a change as well.
    let batch = r#"[{"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [0, 0]}]"#;
    let (_, out, _) = apply(&root, &["--dry-run"], batch);
    assert!(out.starts_with("system.nfgraph\n  layout "), "{out}");
}

#[test]
fn stages_change_from_the_command_line() {
    let root = project("edit-stage", "bench");
    // `dt` needs a schedule that goes to the other stage with it.
    let batch = r#"[{"op": "add_schedule", "in": "system.nfgraph", "name": "log", "priority": 1},
        {"op": "add_block", "in": "system.nfgraph", "name": "log_src", "module": "sch_decim", "at": [360, 380],
            "arg": {"schedule_in": "fast", "schedule_out": "log", "decimation_factor": 10}},
        {"op": "set_arg", "in": "system.nfgraph", "block": "dt", "arg": "schedule", "value": "log"}]"#;
    let (code, _, err) = apply(&root, &[], batch);
    assert_eq!(code, Some(0), "{err}");
    let batch = r#"[{"op": "add_stage", "name": "log", "blocks": ["dt", "log_src"]}]"#;
    let (code, out, _) = apply(&root, &["--dry-run"], batch);
    let expected = "bench.nfproj\n  stages: added bench, log\n  stage bench: added\n  stage log: added dt, log_src\n";
    assert_eq!((code, out.as_str()), (Some(0), expected));
    let (code, out, _) = apply(&root, &[], batch);
    assert_eq!((code, out.as_str()), (Some(0), "bench.nfproj\n"));
}

#[test]
fn a_refused_batch_writes_nothing() {
    let root = project("edit-refused", "bench");
    let old = tree(&root);
    for (batch, expected) in [
        (
            format!(
                r#"[{RENAME}, {{"op": "remove_block", "in": "system.nfgraph", "name": "none"}}]"#
            ),
            "[edit error]: Unknown block none, command 1\n",
        ),
        ("[]".to_owned(), "[edit error]: Missing command in batch\n"),
        (
            "{}".to_owned(),
            "[json error]: Invalid type: map, expected a sequence at line 1 column 0\n",
        ),
    ] {
        for options in [&[][..], &["--dry-run"]] {
            let expected = (Some(1), String::new(), expected.to_owned());
            assert_eq!(apply(&root, options, &batch), expected);
        }
    }
    assert_eq!(tree(&root), old);
}

#[test]
fn a_block_of_a_module_with_a_warning_is_refused() {
    let root = project("edit-warning", "bench");
    let module = "nodeflight-modules version=2\nmodule notice { doc \"Test.\"; warning \"Needs a fan.\"; }\n";
    fs::write(root.join("catalog/modules/notice.nfmod"), module).expect("file is writable");
    let old = tree(&root);
    let batch = r#"[{"op": "add_block", "in": "system.nfgraph", "name": "n", "module": "notice", "at": [0, 0]}]"#;
    let error = "[confirmation error]: Unconfirmed notice in block n of system.nfgraph, confirm in editor\n";
    for options in [&[][..], &["--dry-run"]] {
        let expected = (Some(1), String::new(), error.to_owned());
        assert_eq!(apply(&root, options, batch), expected);
    }
    assert_eq!(tree(&root), old);
}

#[test]
fn a_batch_from_an_outdated_view_writes_nothing() {
    let root = project("edit-revision", "bench");
    let answer = run(&["query", text(&root.join("bench.nfproj")), "params"], "").1;
    let answer: serde_json::Value = serde_json::from_str(&answer).expect("answer is JSON");
    let revision = answer["revision"]["variables.nfvars"].as_str();
    let option = format!(
        "--revision=variables.nfvars={}",
        revision.expect("file has a revision")
    );
    let batch = format!("[{VALUE}]");
    let (code, out, _) = apply(&root, &[&option], &batch);
    assert_eq!((code, out.as_str()), (Some(0), "variables.nfvars\n"));
    let old = tree(&root);
    let expected = "[conflict error]: Changed file variables.nfvars, read it again\n";
    for options in [&[option.as_str()][..], &[option.as_str(), "--dry-run"]] {
        let expected = (Some(1), String::new(), expected.to_owned());
        assert_eq!(apply(&root, options, &batch), expected);
    }
    assert_eq!(tree(&root), old);
    let (code, _, err) = apply(&root, &["--revision=variables.nfvars=12"], &batch);
    assert_eq!(code, Some(2));
    assert!(err.starts_with("[usage error]: "), "{err}");
}

/// `nf-app` allows an edit that leaves errors, so that a client can go on.
#[test]
fn an_edit_that_leaves_errors_is_written() {
    let root = project("edit-errors", "bench");
    let (code, out, err) = apply(&root, &[], &format!("[{}]", VALUE.replace('2', "1000")));
    assert_eq!((code, out.as_str()), (Some(1), "variables.nfvars\n"));
    let expected = "variables.nfvars:4:15: error: [range error]: Invalid value 1000 of gen_amp, range -100 to 100\n";
    assert_eq!(err, expected);
    // The next edit mends it.
    let (code, _, _) = apply(&root, &[], &format!("[{VALUE}]"));
    assert_eq!(code, Some(0));
}

#[test]
fn unreadable_input_is_an_error() {
    let root = project("edit-input", "bench");
    let path = root.join("bench.nfproj");
    let missing = root.join("none.nfproj");
    let graph = root.join("system.nfgraph");
    let commands = root.join("none.json");
    let batch = format!("[{VALUE}]");
    for (arguments, expected) in [
        (
            [text(&missing), "-"],
            "[io error]: Missing file none.nfproj\n".to_owned(),
        ),
        (
            [text(&graph), "-"],
            format!(
                "{}:1:1: error: [format error]: Unsupported suffix .nfgraph\n",
                text(&graph)
            ),
        ),
        (
            [text(&path), text(&commands)],
            format!(
                "{0}:1:1: error: [io error]: Cannot read {0}\n",
                text(&commands)
            ),
        ),
    ] {
        let (code, out, err) = run(&[&["edit"], &arguments[..]].concat(), &batch);
        assert_eq!((code, out.as_str(), err), (Some(1), "", expected));
    }
    edit(&graph, "schedule fast priority", "schedul fast priority");
    let old = tree(&root);
    let (code, _, err) = apply(&root, &[], &batch);
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        "[project error]: Cannot edit project with errors, Unknown node schedul in system.nfgraph\n"
    );
    assert_eq!(tree(&root), old);
}

/// The commands come through a named pipe: the command opens it after it has
/// read the project, and the test writes the file in between.
#[test]
#[cfg(unix)]
fn a_file_that_changed_meanwhile_stays() {
    let root = project("edit-meanwhile", "bench");
    let pipe = root.with_file_name("edit-meanwhile.json");
    let _ = fs::remove_file(&pipe);
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo starts").success());
    let child = Command::new(env!("CARGO_BIN_EXE_nfutil"))
        .args(["edit", text(&root.join("bench.nfproj")), text(&pipe)])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("nfutil starts");
    // Returns when the other end is open.
    let mut input = File::options().write(true).open(&pipe).expect("pipe opens");
    edit(
        &root.join("variables.nfvars"),
        "value gen_offset 0.0",
        "value gen_offset 0.5",
    );
    let old = tree(&root);
    let batch = format!("[{RENAME}, {VALUE}]");
    std::io::Write::write_all(&mut input, batch.as_bytes()).expect("pipe is read");
    drop(input);
    let output = child.wait_with_output().expect("nfutil ends");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "[save error]: Cannot save variables.nfvars, changed in storage\n"
    );
    // Neither the other file of the batch.
    assert_eq!(tree(&root), old);
}

/// Runs `nfutil` with a limit of 512 bytes for each file that it writes, as on a full
/// disk. The signal of the limit ends the program in the middle of the write, or the
/// write is an error when the shell `setup` ignores the signal.
fn apply_limited(root: &Path, setup: &str, batch: &str) -> std::process::Output {
    let commands = root.with_extension("json");
    fs::write(&commands, batch).expect("file is written");
    Command::new("sh")
        .args(["-c", &format!("{setup} ulimit -f 1; exec \"$0\" \"$@\"")])
        .arg(env!("CARGO_BIN_EXE_nfutil"))
        .args(["edit", text(&root.join("bench.nfproj")), text(&commands)])
        .output()
        .expect("sh runs")
}

#[test]
fn a_write_that_fails_leaves_the_files() {
    let root = project("edit-full-disk", "bench");
    let old = tree(&root);
    let output = apply_limited(&root, "trap '' XFSZ;", &format!("[{RENAME}]"));
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{error}");
    let expected = "[io error]: Cannot write system.nfgraph, file too large\n";
    assert_eq!(error, expected);
    assert_eq!(tree(&root), old);
}

#[test]
fn a_program_that_ends_during_the_write_leaves_the_files() {
    let root = project("edit-killed", "bench");
    let old = tree(&root);
    let output = apply_limited(&root, "", &format!("[{RENAME}]"));
    assert_eq!(output.status.code(), None);
    let new = tree(&root);
    // The part of the new content is in a file of its own, which the next edit ignores.
    let [left] = &changed(&old, &new)[..] else {
        panic!("one file is left");
    };
    assert!(left.starts_with(".system.nfgraph."), "{left}");
    assert!(new[left].len() <= 512);
    let (code, _, error) = apply(&root, &[], &format!("[{RENAME}]"));
    assert_eq!(code, Some(0), "{error}");
}
