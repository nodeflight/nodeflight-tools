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

//! Access of AI clients, with attempts to get around it.

mod support;

use nf_app::{Access, Origin};
use support::{Files, Memory, apply, commands, flat, levels, open_for_ai, projects, text, texts};

#[track_caller]
fn assert_refused(workspace: &mut Memory, json: &str, expected: &str) {
    let before = texts(workspace);
    let error = apply(workspace, Origin::Ai, json).expect_err(json);
    assert_eq!(error, expected, "{json}");
    assert_eq!(texts(workspace), before, "{json}");
    assert_eq!(workspace.unsaved().count(), 0);
}

/// Checks that a client reads what the user reads, and that only the files `editable`
/// have the level `edit` for it.
#[track_caller]
fn assert_reads_all(workspace: &Memory, editable: &[&str]) {
    let [user, ai] = [Origin::User, Origin::Ai].map(|o| workspace.view(o).expect("access is on"));
    let paths = |view: &nf_app::View<'_, Files>| -> Vec<String> {
        view.files().into_iter().map(|file| file.path).collect()
    };
    assert_eq!(paths(&ai), paths(&user));
    for path in paths(&user) {
        assert!(user.read(&path).is_ok(), "{path}");
        assert_eq!(ai.read(&path), user.read(&path));
        assert_eq!(ai.revision(&path), user.revision(&path));
    }
    assert_eq!(ai.diagnostics(), user.diagnostics());
    assert_eq!(ai.compile().is_ok(), user.compile().is_ok());
    let files = ai.files().into_iter();
    // The level of a file of the catalog is `edit` as well, and no command changes it.
    let files = files.filter(|file| !file.path.starts_with("catalog/"));
    let files = files.filter(|file| file.access == Access::Edit);
    let found: Vec<_> = files.map(|file| file.path).collect();
    assert_eq!(found, editable);
}

/// Checks that a client changes nothing in any way while no level is known.
#[track_caller]
fn assert_nothing_changes(workspace: &mut Memory) {
    let unknown = "[access error]: Cannot change project, levels unknown";
    assert_refused(workspace, MOVE, unknown);
    let edits = workspace.check_ai_edits().map_err(|e| e.to_string());
    assert_eq!(edits, Err(unknown.to_owned()));
    assert_refused(workspace, r#"{"op": "add_graph", "name": "new"}"#, unknown);
    for result in [
        workspace.undo(Origin::Ai).map(drop),
        workspace.redo(Origin::Ai).map(drop),
        workspace.save(Origin::Ai).map(drop),
    ] {
        assert_eq!(result.map_err(|e| e.to_string()), Err(unknown.to_owned()));
    }
}

fn three(ai: &str) -> Memory {
    open_for_ai(&levels(), flat::NAME, ai)
}

const MOVE: &str = r#"{"op": "move_block", "in": "outer.nfgraph", "name": "i", "at": [1, 1]}"#;

#[test]
fn a_change_needs_consent_and_level() {
    let off = "[access error]: Cannot access project, access off";
    let read = "[access error]: Cannot change outer.nfgraph, level read";
    let mut w = support::open(&levels(), flat::NAME);
    assert_refused(&mut w, MOVE, off);
    assert!(w.view(Origin::Ai).is_err());
    // Without a node, the level is `read`.
    w.set_ai_consent(Some(Access::Edit));
    assert_refused(&mut w, MOVE, read);
    assert_reads_all(&w, &[]);
    let edits = |w: &Memory| w.check_ai_edits().map_err(|e| e.to_string());
    let error = edits(&w).expect_err("no file has the level edit");
    assert!(
        error.starts_with("[access error]: Cannot change "),
        "{error}"
    );
    assert!(error.ends_with(", level read"), "{error}");

    let mut w = three("ai default=edit");
    w.set_ai_consent(None);
    // The question about the levels gives no consent.
    assert_eq!(edits(&w), Ok(()));
    let one = three("ai default=read { level \"outer.nfgraph\" edit; }");
    assert_eq!(edits(&one), Ok(()));
    assert_refused(&mut w, MOVE, off);
    assert!(w.view(Origin::Ai).is_err());
    assert_eq!(
        w.undo(Origin::Ai).map_err(|e| e.to_string()),
        Err(off.to_owned())
    );
    assert_eq!(
        w.redo(Origin::Ai).map_err(|e| e.to_string()),
        Err(off.to_owned())
    );
    assert_eq!(
        w.save(Origin::Ai).map_err(|e| e.to_string()),
        Err(off.to_owned())
    );
    w.set_ai_consent(Some(Access::Read));
    assert_eq!(w.ai_consent(), Some(Access::Read));
    assert_refused(&mut w, MOVE, read);
    assert_reads_all(&w, &[]);
    w.set_ai_consent(Some(Access::Edit));
    apply(&mut w, Origin::Ai, MOVE).expect("level is edit");
    let step = w.undo_steps().next().expect("step exists");
    assert_eq!((step.origin(), step.label()), (Origin::Ai, "Test"));
}

#[test]
fn the_innermost_level_counts() {
    let inner = r#"{"op": "set_graph_doc", "in": "sub/inner.nfgraph", "doc": "x"}"#;
    let read = "[access error]: Cannot change sub/inner.nfgraph, level read";
    for (ai, expected) in [
        ("ai default=read { level \"sub\" edit; }", None),
        ("ai default=edit { level \"sub\" read; }", Some(read)),
        (
            "ai default=edit { level \"sub\" read; level \"sub/inner.nfgraph\" edit; }",
            None,
        ),
        (
            "ai default=edit { level \"sub\" edit; level \"sub/inner.nfgraph\" read; }",
            Some(read),
        ),
        ("ai default=read { level \"..\" edit; }", None),
        // A name that only starts like the path is no directory of it.
        (
            "ai default=edit { level \"su\" read; level \"sub/inner\" read; }",
            None,
        ),
    ] {
        let result = apply(&mut three(ai), Origin::Ai, inner).err();
        assert_eq!(result.as_deref(), expected, "{ai}");
    }
}

/// Files that a command does not name count as well.
#[test]
fn every_touched_file_needs_the_level() {
    let rename = r#"{"op": "rename_outport", "in": "inner", "name": "y", "to": "out"}"#;
    let rename_block = r#"{"op": "rename_block", "in": "outer", "name": "i", "to": "first"}"#;
    let remove = r#"{"op": "remove_block", "in": "top.nfgraph", "name": "solo"}"#;
    let subsystem = r#"{"op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "new"}"#;
    for (level, json, expected) in [
        (
            "\"outer.nfgraph\" read",
            rename,
            "[access error]: Cannot change outer.nfgraph, level read",
        ),
        (
            "\"top.nfgraph\" read",
            rename,
            "[access error]: Cannot change top.nfgraph, level read",
        ),
        (
            "\"a.nfvars\" read",
            rename_block,
            "[access error]: Cannot change a.nfvars, level read",
        ),
        (
            "\"a.nfvars\" read",
            remove,
            "[access error]: Cannot change a.nfvars, level read",
        ),
        (
            "\"flat.nfproj\" read",
            subsystem,
            "[access error]: Cannot change flat.nfproj, level read",
        ),
        (
            "\"a.nfvars\" read",
            subsystem,
            "[access error]: Cannot change a.nfvars, level read",
        ),
        (
            "\"new.nfgraph\" read",
            subsystem,
            "[access error]: Cannot change new.nfgraph, level read",
        ),
    ] {
        let mut w = three(&format!("ai default=edit {{ level {level}; }}"));
        assert_refused(&mut w, json, expected);
        // The user is not restricted.
        apply(&mut w, Origin::User, json).expect("user may edit");
    }
}

/// A batch that is allowed up to its last command leaves nothing behind.
#[test]
fn a_batch_is_refused_as_a_whole() {
    let mut w = three("ai default=edit { level \"sub\" read; }");
    let before = texts(&w);
    let batch = commands(&format!(
        r#"[{MOVE}, {{"op": "set_graph_doc", "in": "inner", "doc": "x"}}]"#
    ));
    let error = w
        .apply(Origin::Ai, "Test", &batch)
        .expect_err("level is read");
    assert_eq!(
        error.to_string(),
        "[access error]: Cannot change sub/inner.nfgraph, level read, command 1"
    );
    assert_eq!(texts(&w), before);
    assert_eq!(w.undo_steps().count(), 0);
}

#[test]
fn a_locked_file_does_not_change() {
    let files = levels();
    let digest = nf_core::digest::Digest::of(&files["outer.nfgraph"]);
    let ai = format!(
        "ai default=edit {{ level \"outer.nfgraph\" read; lock \"outer.nfgraph\" sha256=\"{digest}\"; }}"
    );
    let mut w = open_for_ai(&files, flat::NAME, &ai);
    assert!(w.compile().is_ok(), "{:?}", w.diagnostics());
    let locked = "[access error]: Cannot change outer.nfgraph, locked";
    assert_refused(&mut w, MOVE, locked);
    assert_refused(
        &mut w,
        r#"{"op": "rename_outport", "in": "inner", "name": "y", "to": "out"}"#,
        locked,
    );
    // An invalid lock, beside the level edit, is still a lock.
    let mut w = open_for_ai(&files, flat::NAME, &ai.replace("read", "edit"));
    assert_refused(&mut w, MOVE, locked);
    // In another case, for a file system that ignores it.
    let other = ai.replace("lock \"outer", "lock \"OUTER");
    let mut w = open_for_ai(&files, flat::NAME, &other);
    assert_refused(&mut w, MOVE, locked);
    // The user can change the file, and learns that the lock is broken.
    apply(&mut w, Origin::User, MOVE).expect("user may edit");
    let mut w = open_for_ai(&files, flat::NAME, &ai);
    apply(&mut w, Origin::User, MOVE).expect("user may edit");
    assert_eq!(
        w.diagnostics()[0].headline,
        "Changed file outer.nfgraph, differs from lock"
    );
}

/// The names that an instance shows go with their items as sides do, so an AI client
/// needs its file.
#[test]
fn a_shown_name_needs_the_file_of_its_instance() {
    let mut files = levels();
    let gain = "param k from=gain";
    projects::edit(
        &mut files,
        "outer.nfgraph",
        gain,
        &format!("{gain}; show spare;"),
    );
    let param = "param c type=float";
    let spare = format!("param spare type=bool default=#true\n{param}");
    projects::edit(&mut files, "sub/inner.nfgraph", param, &spare);
    let remove = r#"{"op": "remove_param", "in": "inner", "name": "spare"}"#;
    let rename = r#"{"op": "rename_param", "in": "inner", "name": "spare", "to": "other"}"#;
    let refused = "[access error]: Cannot change outer.nfgraph, level read";
    for json in [remove, rename] {
        let ai = "ai default=edit { level \"outer.nfgraph\" read; }";
        let mut w = open_for_ai(&files, flat::NAME, ai);
        assert_refused(&mut w, json, refused);
        apply(&mut w, Origin::User, json).expect("user may edit");
        assert!(!texts(&w)["outer.nfgraph"].contains("spare"));
    }
}

/// Another spelling of a path never gives more access.
#[test]
fn other_spellings_of_a_path_do_not_help() {
    // Of a level.
    for level in [
        "Outer.nfgraph",
        "OUTER.NFGRAPH",
        "../project/outer.nfgraph",
        "../project",
        "../PROJECT/Outer.nfgraph",
    ] {
        let mut w = three(&format!("ai default=edit {{ level \"{level}\" read; }}"));
        assert_refused(
            &mut w,
            MOVE,
            "[access error]: Cannot change outer.nfgraph, level read",
        );
        // It does not grant anything either.
        let mut w = three(&format!("ai default=read {{ level \"{level}\" edit; }}"));
        assert_refused(
            &mut w,
            MOVE,
            "[access error]: Cannot change outer.nfgraph, level read",
        );
    }
    // Of a graph in a command.
    let mut w = three("ai default=edit { level \"outer.nfgraph\" read; }");
    for target in [
        "./outer.nfgraph",
        "sub/../outer.nfgraph",
        "../project/outer.nfgraph",
        "OUTER.nfgraph",
        "/project/outer.nfgraph",
        "Outer",
    ] {
        assert_refused(
            &mut w,
            &format!(r#"{{"op": "move_block", "in": "{target}", "name": "i", "at": [1, 1]}}"#),
            &format!("[edit error]: Unknown graph {target}"),
        );
    }
    // Of a new file.
    let subsystem = |path: &str| {
        format!(
            r#"{{"op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "new", "path": "{path}"}}"#
        )
    };
    let empty = |path: &str| format!(r#"{{"op": "add_graph", "name": "new", "path": "{path}"}}"#);
    let mut w = three("ai default=edit { level \"sub\" read; }");
    for path in ["sub/new.nfgraph", "SUB/new.nfgraph"] {
        for json in [subsystem(path), empty(path)] {
            let expected = format!("[access error]: Cannot change {path}, level read");
            assert_refused(&mut w, &json, &expected);
        }
    }
    for path in [
        "../new.nfgraph",
        "sub/../new.nfgraph",
        "./new.nfgraph",
        "/new.nfgraph",
    ] {
        for json in [subsystem(path), empty(path)] {
            let error = nf_app::command::from_json(&format!("[{json}]"));
            let error = error.expect_err("path leads elsewhere").to_string();
            assert!(
                error.starts_with(&format!("[json error]: Invalid path {path} at")),
                "{error}"
            );
        }
    }
}

/// A name that begins with two dots leads to no parent directory.
#[test]
fn names_with_leading_dots_are_inside_the_project() {
    for path in ["..x.nfgraph", "..dir/a.nfgraph"] {
        let mut files = levels();
        let outer = files.remove("outer.nfgraph").expect("file exists");
        files.insert(path.to_owned(), outer);
        projects::edit(&mut files, flat::NAME, "outer.nfgraph", path);
        let json = format!(r#"{{"op": "set_graph_doc", "in": "{path}", "doc": "x"}}"#);
        let ai = "ai default=edit { level \"../project\" read; }";
        let mut w = open_for_ai(&files, flat::NAME, ai);
        let expected = format!("[access error]: Cannot change {path}, level read");
        assert_refused(&mut w, &json, &expected);
        // A new file with such a name is inside as well.
        let mut w = three("ai default=edit");
        let new = format!(
            r#"{{"op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "new", "path": "{path}"}}"#
        );
        apply(&mut w, Origin::Ai, &new).expect("file is in the project directory");
        // One in the parent directory still is not covered by the level.
        let mut files = levels();
        let outer = files.remove("outer.nfgraph").expect("file exists");
        files.insert("../b.nfgraph".to_owned(), outer);
        projects::edit(&mut files, flat::NAME, "outer.nfgraph", "../b.nfgraph");
        let ai = "ai default=edit { level \"../project\" read; }";
        let mut w = open_for_ai(&files, flat::NAME, ai);
        let json = r#"{"op": "set_graph_doc", "in": "../b.nfgraph", "doc": "x"}"#;
        apply(&mut w, Origin::Ai, json).expect("level is edit");
    }
}

/// One file under two paths has the lower level. No edit reaches it anyway, since the
/// text would have to change twice.
#[test]
fn an_alias_has_the_lower_level() {
    let mut files = levels();
    let alias = files["sub/inner.nfgraph"].clone();
    files.insert("../project/sub/inner.nfgraph".to_owned(), alias);
    projects::edit(
        &mut files,
        flat::NAME,
        "graph outer",
        "graph twin \"../project/sub/inner.nfgraph\"\ngraph outer",
    );
    for ai in [
        "ai default=edit { level \"sub/inner.nfgraph\" read; level \"../project/sub/inner.nfgraph\" edit; }",
        "ai default=edit { level \"sub/inner.nfgraph\" edit; level \"../project/sub/inner.nfgraph\" read; }",
    ] {
        let mut w = open_for_ai(&files, flat::NAME, ai);
        let view = w.view(Origin::Ai).expect("access is on");
        let twins = view.files().into_iter();
        let twins = twins.filter(|file| file.path.ends_with("sub/inner.nfgraph"));
        let access: Vec<_> = twins.map(|file| file.access).collect();
        assert_eq!(access, [Access::Read; 2], "{ai}");
        let inner = r#"{"op": "set_graph_doc", "in": "sub/inner.nfgraph", "doc": "x"}"#;
        for json in [MOVE, inner] {
            assert_refused(
                &mut w,
                json,
                "[edit error]: Cannot edit project, ../project/sub/inner.nfgraph and sub/inner.nfgraph name one file",
            );
        }
    }
}

/// A new graph changes the project file, and creates one file.
#[test]
fn a_new_graph_needs_the_level_of_both_files() {
    let json = r#"{"op": "add_graph", "name": "new"}"#;
    for (ai, expected) in [
        ("ai default=edit", None),
        (
            "ai default=edit { level \"flat.nfproj\" read; }",
            Some("[access error]: Cannot change flat.nfproj, level read"),
        ),
        (
            "",
            Some("[access error]: Cannot change new.nfgraph, level read"),
        ),
        (
            "ai default=read { level \"flat.nfproj\" edit; }",
            Some("[access error]: Cannot change new.nfgraph, level read"),
        ),
    ] {
        let mut w = three(ai);
        match expected {
            Some(expected) => assert_refused(&mut w, json, expected),
            None => {
                apply(&mut w, Origin::Ai, json).expect("level is edit");
            }
        }
        apply(
            &mut three(ai),
            Origin::User,
            r#"{"op": "add_graph", "name": "own"}"#,
        )
        .expect("levels are for AI clients");
    }
}

#[test]
fn the_ai_node_does_not_change() {
    let ai = "// Kept by the user\nai default=edit { level \"flat.nfproj\" edit; } // end";
    let mut w = three(ai);
    let json =
        r#"{"op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "ai"}"#;
    apply(&mut w, Origin::Ai, json).expect("project file has the level edit");
    let project = text(&w, flat::NAME);
    assert!(project.contains(ai), "{project}");
    // No command names the node.
    let error =
        nf_app::command::from_json(r#"[{"op": "set_level", "path": ".", "access": "edit"}]"#);
    assert!(error.is_err());
}

#[test]
fn an_ai_client_undoes_its_own_steps_only() {
    let mut w = three("ai default=edit { level \"sub\" read; }");
    let user = r#"{"op": "set_graph_doc", "in": "inner", "doc": "x"}"#;
    let undo = |w: &mut Memory| w.undo(Origin::Ai).map(|_| ()).map_err(|e| e.to_string());
    let redo = |w: &mut Memory| w.redo(Origin::Ai).map(|_| ()).map_err(|e| e.to_string());
    assert_eq!(
        undo(&mut w),
        Err("[history error]: Missing step to undo".to_owned())
    );
    assert_eq!(
        redo(&mut w),
        Err("[history error]: Missing step to redo".to_owned())
    );
    apply(&mut w, Origin::User, user).expect("user may edit");
    apply(&mut w, Origin::Ai, MOVE).expect("level is edit");
    assert_eq!(
        w.view(Origin::Ai)
            .expect("access is on")
            .undo_steps()
            .count(),
        1
    );
    assert_eq!(
        w.view(Origin::User)
            .expect("access is on")
            .undo_steps()
            .count(),
        2
    );
    assert_eq!(undo(&mut w), Ok(()));
    assert_eq!(
        w.view(Origin::Ai)
            .expect("access is on")
            .redo_steps()
            .count(),
        1
    );
    assert_eq!(
        undo(&mut w),
        Err("[history error]: Cannot undo step of user".to_owned())
    );
    // With a lower consent, its own steps stay as well.
    w.set_ai_consent(Some(Access::Read));
    let read = "[access error]: Cannot change outer.nfgraph, level read".to_owned();
    assert_eq!(redo(&mut w), Err(read.clone()));
    w.set_ai_consent(Some(Access::Edit));
    assert_eq!(redo(&mut w), Ok(()));
    w.set_ai_consent(Some(Access::Read));
    assert_eq!(undo(&mut w), Err(read));
    w.undo(Origin::User).expect("user may undo");
    w.undo(Origin::User).expect("user may undo");
    w.set_ai_consent(Some(Access::Edit));
    assert_eq!(
        redo(&mut w),
        Err("[history error]: Cannot redo step of user".to_owned())
    );
}

#[test]
fn an_ai_client_saves_only_what_it_may_change() {
    let mut w = three("ai default=edit { level \"sub\" read; }");
    apply(&mut w, Origin::Ai, MOVE).expect("level is edit");
    let saved = w.save(Origin::Ai).expect("level is edit");
    assert_eq!(saved.len(), 1);
    let user = r#"{"op": "set_graph_doc", "in": "inner", "doc": "x"}"#;
    apply(&mut w, Origin::User, user).expect("user may edit");
    let error = w.save(Origin::Ai).map_err(|error| error.to_string());
    let read = "[access error]: Cannot change sub/inner.nfgraph, level read";
    assert_eq!(error, Err(read.to_owned()));
    assert_eq!(w.unsaved().count(), 1);
}

/// A command can name what a file has that it may not change.
#[test]
fn a_file_with_the_level_read_is_known() {
    let mut w = three("ai default=edit { level \"sub\" read; level \"b.nfvars\" read; }");
    assert_reads_all(
        &w,
        &["a.nfvars", "flat.nfproj", "outer.nfgraph", "top.nfgraph"],
    );
    let inner = "[access error]: Cannot change sub/inner.nfgraph, level read";
    for name in ["inner", "sub/inner.nfgraph"] {
        let json = format!(r#"{{"op": "set_graph_doc", "in": "{name}", "doc": "x"}}"#);
        assert_refused(&mut w, &json, inner);
    }
    let variables = "[access error]: Cannot change b.nfvars, level read";
    for file in ["", r#""in": "b.nfvars", "#] {
        for (op, value) in [("remove_value", ""), ("set_value", r#", "value": 8"#)] {
            let json = format!(r#"{{"op": "{op}", {file}"name": "two/j/k"{value}}}"#);
            assert_refused(&mut w, &json, variables);
        }
    }
    let wire = |input: &str| {
        format!(
            r#"{{"op": "connect", "in": "outer", "block": "i", "input": "{input}", "from": "j.y"}}"#
        )
    };
    apply(&mut w, Origin::Ai, &wire("u")).expect("outer.nfgraph has the level edit");
    w.undo(Origin::Ai).expect("step can be undone");
    assert_refused(
        &mut w,
        &wire("guess"),
        "[edit error]: Unknown input guess of inner",
    );
}

/// The inputs are those that the project names. Any other file stays unknown.
#[test]
fn a_file_outside_of_the_project_is_unknown() {
    let mut files = levels();
    files.insert("notes.txt".to_owned(), b"private".to_vec());
    files.insert("../other.nfgraph".to_owned(), b"private".to_vec());
    let w = open_for_ai(&files, flat::NAME, "ai default=edit");
    let view = w.view(Origin::Ai).expect("access is on");
    for path in [
        "notes.txt",
        "../other.nfgraph",
        "sub/none.nfgraph",
        "../project/outer.nfgraph",
        "OUTER.nfgraph",
        "/etc/passwd",
    ] {
        let error = view.read(path).map_err(|error| error.to_string());
        assert_eq!(error, Err(format!("[access error]: Unknown file {path}")));
    }
}

/// Neither an error in the project file nor one in another file keeps a client from
/// reading, and no file changes meanwhile.
#[test]
fn a_client_reads_a_project_with_errors() {
    let mut files = levels();
    projects::edit(
        &mut files,
        "sub/inner.nfgraph",
        "schedule run",
        "secret run",
    );
    let mut w = open_for_ai(&files, flat::NAME, "ai default=edit");
    assert!(w.loaded().is_none());
    let error = "[project error]: Cannot edit project with errors, Unknown node secret in sub/inner.nfgraph";
    assert_refused(&mut w, MOVE, error);
    let own = [
        "a.nfvars",
        "b.nfvars",
        "flat.nfproj",
        "outer.nfgraph",
        "sub/inner.nfgraph",
        "top.nfgraph",
    ];
    assert_reads_all(&w, &own);

    // Without a readable project file, no level is known.
    projects::edit(&mut files, flat::NAME, "name flat", "name");
    let mut w = open_for_ai(&files, flat::NAME, "ai default=edit");
    assert_reads_all(&w, &[]);
    let view = w.view(Origin::Ai).expect("access is on");
    assert!(view.diagnostics().iter().any(|d| d.path == flat::NAME));
    assert_nothing_changes(&mut w);
    // Without consent, a client gets nothing.
    w.set_ai_consent(None);
    let off = "[access error]: Cannot access project, access off";
    assert_refused(&mut w, MOVE, off);
    assert!(w.view(Origin::Ai).is_err());
}
