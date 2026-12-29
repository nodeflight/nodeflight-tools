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

//! Locks of the `ai` node.

mod support;

use nf_app::command::from_json;
use nf_app::{Access, LockChange, LockError, Origin, Relock};
use nf_core::digest::Digest;
use support::{Files, Memory, apply, open, projects, text};

const NAME: &str = "bench-lib.nfproj";
const VARIABLES: &str = "variables.nfvars";
const LIBRARY: &str = "lib/nf-wave/lowpass1.nfgraph";
const HARDWARE: &str = "bench.nfhw";

/// Text of the `ai` node with a comment at each place, and with two outdated locks.
fn locked() -> (Files, String) {
    let mut files = projects::project("bench-lib");
    let zeros = "0".repeat(64);
    let nodes = format!(
        "level \"system.nfgraph\" edit // for the client
    // Seen by the user
    lock \"bench.nfhw\" sha256=\"{zeros}\" // first
    lock   \"variables.nfvars\"   sha256=\"{zeros}\" // second"
    );
    projects::edit(&mut files, NAME, "level \"system.nfgraph\" edit", &nodes);
    let text = String::from_utf8(files[NAME].clone()).expect("file is UTF-8");
    (files, text)
}

fn digest(files: &Files, path: &str) -> String {
    Digest::of(&files[path]).to_string()
}

fn paths(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn refusal(workspace: &mut Memory, named: &[&str], added: &[&str]) -> String {
    let before = text(workspace, NAME);
    let result = workspace.lock(Relock::Files(&paths(named)), &paths(added));
    let error = result.expect_err("lock is refused").to_string();
    assert_eq!(text(workspace, NAME), before, "{error}");
    assert_eq!(workspace.undo_steps().count(), 0, "{error}");
    error
}

#[test]
fn a_lock_changes_nothing_but_the_digests_of_the_named_files() {
    let (files, old) = locked();
    let mut workspace = open(&files, NAME);
    let zeros = "0".repeat(64);
    let names = paths(&[VARIABLES]);
    let locks = workspace
        .lock(Relock::Files(&names), &[])
        .expect("file has a lock");
    let [lock] = &locks[..] else {
        panic!("{locks:?}")
    };
    assert_eq!(lock.path.as_str(), VARIABLES);
    let zero = Digest::parse(&zeros).expect("digest is valid");
    assert_eq!(lock.change, LockChange::Replaced { old: zero });
    let at = old.rfind(&zeros).expect("file has the digest");
    let mut expected = old.clone();
    expected.replace_range(at..at + 64, &digest(&files, VARIABLES));
    assert_eq!(text(&workspace, NAME), expected);

    // The other lock is still the one of an outdated content.
    let diagnostics = workspace.diagnostics();
    let headlines: Vec<_> = diagnostics.iter().map(|d| d.headline.as_str()).collect();
    assert!(headlines.contains(&"Changed file bench.nfhw, differs from lock"));
    assert!(!headlines.contains(&"Changed file variables.nfvars, differs from lock"));

    let locks = workspace.lock(Relock::All, &[]).expect("locks are valid");
    let changes: Vec<_> = locks.iter().map(|lock| lock.change).collect();
    let replaced = LockChange::Replaced { old: zero };
    assert_eq!(changes, [replaced, LockChange::Unchanged]);
    let expected = expected.replacen(&zeros, &digest(&files, HARDWARE), 1);
    assert_eq!(text(&workspace, NAME), expected);
    assert_eq!(workspace.undo_steps().count(), 2);

    // A second run has no effect, and an undo restores every byte.
    workspace.lock(Relock::All, &[]).expect("locks are valid");
    assert_eq!(workspace.undo_steps().count(), 2);
    for _ in 0..2 {
        workspace.undo(Origin::User).expect("step can be undone");
    }
    assert_eq!(text(&workspace, NAME), old);
}

#[test]
fn a_new_lock_goes_to_its_canonical_place() {
    let files = projects::project("bench-lib");
    let mut workspace = open(&files, NAME);
    let catalog = "catalog/units.nfunits";
    let added = paths(&[VARIABLES, LIBRARY, catalog]);
    let locks = workspace
        .lock(Relock::Files(&[]), &added)
        .expect("files are inputs");
    assert!(locks.iter().all(|lock| lock.change == LockChange::Added));
    let line = |path| format!("    lock \"{path}\" sha256=\"{}\"\n", digest(&files, path));
    let level = "    level \"system.nfgraph\" edit\n";
    let lines = [catalog, LIBRARY, VARIABLES].map(line).concat();
    let old = String::from_utf8(files[NAME].clone()).expect("file is UTF-8");
    assert_eq!(
        text(&workspace, NAME),
        old.replacen(level, &format!("{level}{lines}"), 1)
    );
    assert!(workspace.compile().is_ok());
}

#[test]
fn one_error_keeps_every_lock() {
    let (files, _) = locked();
    let mut workspace = open(&files, NAME);
    for (named, added, expected) in [
        (
            &[VARIABLES, LIBRARY][..],
            &[][..],
            "[ai error]: Missing lock of lib/nf-wave/lowpass1.nfgraph",
        ),
        (
            &[VARIABLES],
            &[HARDWARE],
            "[ai error]: Duplicate lock of bench.nfhw",
        ),
        (
            &[],
            &[LIBRARY, LIBRARY],
            "[ai error]: Duplicate lock of lib/nf-wave/lowpass1.nfgraph",
        ),
        (
            &[VARIABLES],
            &[NAME],
            "[ai error]: Invalid lock of bench-lib.nfproj, project file",
        ),
        (
            &[NAME],
            &[],
            "[ai error]: Invalid lock of bench-lib.nfproj, project file",
        ),
        (
            &[VARIABLES],
            &["system.nfgraph"],
            "[ai error]: Invalid lock of system.nfgraph, level edit",
        ),
        (&[VARIABLES], &["none"], "[ai error]: Unknown path none"),
        // Another spelling would be a lock without effect.
        (
            &[],
            &["./variables.nfvars"],
            "[ai error]: Unknown path ./variables.nfvars",
        ),
    ] {
        assert_eq!(refusal(&mut workspace, named, added), expected);
    }
}

#[test]
fn every_lock_has_to_be_valid_for_all() {
    let (mut files, _) = locked();
    let zeros = "0".repeat(64);
    let first = "    lock \"bench.nfhw\"";
    let wrong = format!("    lock \"{NAME}\" sha256=\"{zeros}\"\n{first}");
    projects::edit(&mut files, NAME, first, &wrong);
    let mut workspace = open(&files, NAME);
    let error = workspace.lock(Relock::All, &[]).expect_err("lock is wrong");
    let expected = "[ai error]: Invalid lock of bench-lib.nfproj, project file";
    assert_eq!(error.to_string(), expected);
    assert_eq!(text(&workspace, NAME).matches(&zeros).count(), 3);
}

#[test]
fn a_project_without_access_or_with_errors_takes_no_lock() {
    let mut files = projects::project("bench");
    let mut workspace = open(&files, "bench.nfproj");
    let added = paths(&[VARIABLES]);
    let error = workspace.lock(Relock::Files(&[]), &added);
    let error = error.expect_err("project has no ai node").to_string();
    assert_eq!(error, "[ai error]: Missing ai node in bench.nfproj");
    let locks = workspace.lock(Relock::All, &[]);
    assert_eq!(locks.map(|locks| locks.len()), Ok(0));

    projects::edit(&mut files, HARDWARE, "\nperipheral", "\nperipheal");
    let mut workspace = open(&files, "bench.nfproj");
    let error = workspace.lock(Relock::All, &[]);
    let expected = "[project error]: Cannot edit project with errors, \
                    Unknown node peripheal in bench.nfhw";
    assert_eq!(error.map_err(|e| e.to_string()), Err(expected.to_owned()));
}

/// The digest is that of a content that the user has accepted.
#[test]
fn an_ai_client_cannot_change_a_lock() {
    let error = from_json(r#"[{"op": "lock", "path": "variables.nfvars"}]"#);
    let error = error.expect_err("no command locks").to_string();
    assert!(
        error.starts_with("[json error]: Unknown variant `lock`"),
        "{error}"
    );

    let files = projects::project("bench-lib");
    let mut workspace = open(&files, NAME);
    workspace.set_ai_consent(Some(Access::Edit));
    let added = paths(&[VARIABLES]);
    workspace
        .lock(Relock::Files(&[]), &added)
        .expect("file is an input");
    let error = workspace.undo(Origin::Ai).map_err(|e| e.to_string());
    let expected = "[history error]: Cannot undo step of user";
    assert_eq!(error, Err(expected.to_owned()));
    let set = r#"{"op": "set_value", "name": "lp/gain", "value": 2}"#;
    let error = apply(&mut workspace, Origin::Ai, set);
    let expected = "[access error]: Cannot change variables.nfvars, locked";
    assert_eq!(error, Err(expected.to_owned()));
}

#[test]
fn a_missing_lock_is_told_apart() {
    let mut workspace = open(&projects::project("bench-lib"), NAME);
    let error = workspace.lock(Relock::Files(&paths(&[VARIABLES])), &[]);
    assert!(matches!(error, Err(LockError::Missing(path)) if path.as_str() == VARIABLES));
}
