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

use nf_app::{Access, Origin, Workspace};
use support::{Files, Memory, apply, commands, flat, levels, open_for_ai, projects, text, texts};

const HIDDEN: &str = "[access error]: Cannot apply command, hidden file involved";

#[track_caller]
fn assert_refused(workspace: &mut Memory, json: &str, expected: &str) {
    let before = texts(workspace);
    let error = apply(workspace, Origin::Ai, json).expect_err(json);
    assert_eq!(error, expected, "{json}");
    assert_eq!(texts(workspace), before, "{json}");
    assert_eq!(workspace.unsaved().count(), 0);
}

fn three(ai: &str) -> Memory {
    open_for_ai(&levels(), flat::NAME, ai)
}

const MOVE: &str = r#"{"op": "move_block", "in": "outer.nfgraph", "name": "i", "at": [1, 1]}"#;

#[test]
fn consent_and_ai_node_are_both_needed() {
    let off = "[access error]: Cannot access project, access off";
    let mut w = support::open(&levels(), flat::NAME);
    assert_refused(&mut w, MOVE, off);
    w.set_ai_consent(Some(Access::Edit));
    assert_refused(&mut w, MOVE, off);
    assert!(w.view(Origin::Ai).is_err());

    let mut w = three("ai default=edit");
    w.set_ai_consent(None);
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
    assert_refused(
        &mut w,
        MOVE,
        "[access error]: Cannot change outer.nfgraph, level read",
    );
    assert!(
        w.view(Origin::Ai)
            .expect("access is on")
            .files()
            .iter()
            .all(|file| file.access == Access::Read)
    );
    w.set_ai_consent(Some(Access::Edit));
    apply(&mut w, Origin::Ai, MOVE).expect("level is edit");
    let step = w.undo_steps().next().expect("step exists");
    assert_eq!((step.origin(), step.label()), (Origin::Ai, "Test"));
}

#[test]
fn the_innermost_level_counts() {
    let inner = r#"{"op": "set_graph_doc", "in": "sub/inner.nfgraph", "doc": "x"}"#;
    let read = "[access error]: Cannot change sub/inner.nfgraph, level read";
    let unknown = "[edit error]: Unknown graph sub/inner.nfgraph";
    for (ai, expected) in [
        ("ai default=off { level \"sub\" edit; }", None),
        ("ai default=edit { level \"sub\" read; }", Some(read)),
        ("ai default=edit { level \"sub\" off; }", Some(unknown)),
        (
            "ai default=edit { level \"sub\" off; level \"sub/inner.nfgraph\" edit; }",
            None,
        ),
        (
            "ai default=edit { level \"sub\" edit; level \"sub/inner.nfgraph\" read; }",
            Some(read),
        ),
        ("ai default=off { level \"..\" edit; }", None),
        // A name that only starts like the path is no directory of it.
        (
            "ai default=edit { level \"su\" off; level \"sub/inner\" off; }",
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
        ("\"top.nfgraph\" off", rename, HIDDEN),
        (
            "\"a.nfvars\" read",
            rename_block,
            "[access error]: Cannot change a.nfvars, level read",
        ),
        ("\"a.nfvars\" off", rename_block, HIDDEN),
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
        ("\"a.nfvars\" off", subsystem, HIDDEN),
        (
            "\"new.nfgraph\" read",
            subsystem,
            "[access error]: Cannot change new.nfgraph, level read",
        ),
        ("\"new.nfgraph\" off", subsystem, HIDDEN),
        // The references of the command are content of the project file.
        (
            "\"flat.nfproj\" off",
            rename,
            "[edit error]: Unknown graph inner",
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
        let mut w = three(&format!("ai default=edit {{ level \"{level}\" off; }}"));
        assert_refused(&mut w, MOVE, "[edit error]: Unknown graph outer.nfgraph");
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
        for (level, expected) in [
            (
                "read",
                format!("[access error]: Cannot change {path}, level read"),
            ),
            ("off", format!("[edit error]: Unknown graph {path}")),
        ] {
            let ai = format!("ai default=edit {{ level \"../project\" {level}; }}");
            let mut w = open_for_ai(&files, flat::NAME, &ai);
            assert_refused(&mut w, &json, &expected);
            let is_visible = w.view(Origin::Ai).expect("access is on").read(path).is_ok();
            assert_eq!(is_visible, level == "read", "{path}");
        }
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

/// One file under two paths has the more restrictive level, for reads too.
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
        "ai default=edit { level \"sub/inner.nfgraph\" off; level \"../project/sub/inner.nfgraph\" edit; }",
        "ai default=edit { level \"sub/inner.nfgraph\" edit; level \"../project/sub/inner.nfgraph\" off; }",
    ] {
        let mut w = open_for_ai(&files, flat::NAME, ai);
        for path in ["sub/inner.nfgraph", "../project/sub/inner.nfgraph"] {
            let error = w
                .view(Origin::Ai)
                .expect("access is on")
                .read(path)
                .map_err(|e| e.to_string());
            assert_eq!(
                error,
                Err(format!("[access error]: Unknown file {path}")),
                "{ai}"
            );
        }
        assert_refused(&mut w, MOVE, HIDDEN);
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
            "ai default=edit { level \"flat.nfproj\" off; }",
            Some(HIDDEN),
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

/// A command gives the same error for a hidden item and for none at all.
#[test]
fn hidden_files_look_like_missing_ones() {
    let mut w = three("ai default=edit { level \"sub\" off; level \"b.nfvars\" off; }");
    let view = w.view(Origin::Ai).expect("access is on");
    assert!(
        view.files()
            .iter()
            .all(|f| f.path != "sub/inner.nfgraph" && f.path != "b.nfvars")
    );
    for path in ["sub/inner.nfgraph", "sub/none.nfgraph", "b.nfvars"] {
        let error = view.read(path).map_err(|e| e.to_string());
        assert_eq!(error, Err(format!("[access error]: Unknown file {path}")));
    }
    let error = view.compile().map_err(|e| e.to_string());
    let expected = "[access error]: Cannot compile project, hidden file involved";
    assert_eq!(error.err().as_deref(), Some(expected));
    for (hidden, none) in [("inner", "none"), ("sub/inner.nfgraph", "sub/none.nfgraph")] {
        for name in [hidden, none] {
            let json = format!(r#"{{"op": "set_graph_doc", "in": "{name}", "doc": "x"}}"#);
            assert_refused(
                &mut w,
                &json,
                &format!("[edit error]: Unknown graph {name}"),
            );
        }
    }
    for name in ["inner", "none"] {
        let json = format!(
            r#"{{"op": "add_block", "in": "outer", "name": "x", "graph": "{name}", "at": [0, 0]}}"#
        );
        assert_refused(
            &mut w,
            &json,
            &format!("[edit error]: Unknown graph {name}"),
        );
    }
    assert_refused(
        &mut w,
        r#"{"op": "remove_value", "in": "b.nfvars", "name": "two/j/k"}"#,
        "[edit error]: Unknown variables file b.nfvars",
    );
    assert_refused(
        &mut w,
        r#"{"op": "remove_value", "name": "two/j/k"}"#,
        "[edit error]: Unknown value two/j/k",
    );
    // An input of a hidden graph is neither confirmed nor denied.
    let wire = |input: &str| {
        format!(
            r#"{{"op": "connect", "in": "outer", "block": "i", "input": "{input}", "from": "j.guess"}}"#
        )
    };
    for input in ["u", "guess"] {
        apply(&mut w, Origin::Ai, &wire(input)).expect("graph is unknown");
        w.undo(Origin::Ai).expect("step can be undone");
    }
}

/// The content of a hidden file changes nothing that an AI client gets.
#[test]
fn results_do_not_depend_on_hidden_files() {
    let ai = "ai default=edit { level \"sub\" off; level \"b.nfvars\" off; }";
    let batches = [
        MOVE,
        r#"{"op": "connect", "in": "outer", "block": "i", "input": "guess", "from": "j.y"}"#,
        r#"{"op": "connect", "in": "outer", "block": "j", "input": "a", "from": "x"}"#,
        r#"{"op": "bind_param", "in": "outer", "block": "j", "param": "k", "from": "gain"}"#,
        r#"{"op": "bind_param", "in": "outer", "block": "j", "param": "c", "from": "gain"}"#,
        r#"{"op": "set_output_side", "in": "outer", "block": "j", "output": "z", "side": "top"}"#,
        r#"{"op": "set_arg", "in": "outer", "block": "j", "arg": "tick", "value": "a"}"#,
        r#"{"op": "remove_param", "in": "outer", "name": "gain"}"#,
        r#"{"op": "remove_schedule", "in": "outer", "name": "a"}"#,
        r#"{"op": "remove_inport", "in": "outer", "name": "x"}"#,
        r#"{"op": "remove_block", "in": "outer", "name": "end"}"#,
        r#"{"op": "set_value", "name": "two/j/c", "value": 3}"#,
        r#"{"op": "set_value", "name": "one/i/c", "value": 3}"#,
        r#"{"op": "add_param", "in": "outer", "name": "new", "type": "bool", "default": true}"#,
        r#"{"op": "rename_param", "in": "inner", "name": "k", "to": "z"}"#,
    ];
    // Each a valid file with another content.
    let edits: [&[flat::Edit<'_>]; 6] = [
        &[],
        &[(
            "sub/inner.nfgraph",
            "inport u quantity=\"1\"",
            "inport u quantity=\"time\"",
        )],
        &[(
            "sub/inner.nfgraph",
            "param c type=float",
            "param c2 type=float",
        )],
        &[("sub/inner.nfgraph", "outport z", "outport other")],
        &[
            ("sub/inner.nfgraph", "module=gain", "module=missing"),
            ("sub/inner.nfgraph", "schedule run", "schedule stop"),
        ],
        &[("b.nfvars", "two/j/k\" 7", "two/none\" #true")],
    ];
    let mut expected: Option<Vec<String>> = None;
    for edits in edits {
        let mut files: Files = levels();
        for (path, from, to) in edits {
            projects::edit(&mut files, path, from, to);
        }
        let mut results = Vec::new();
        let observe = |w: &Memory| {
            let view = w.view(Origin::Ai).expect("access is on");
            format!("{:?} {:?}", view.files(), view.diagnostics())
        };
        let mut w = open_for_ai(&files, flat::NAME, ai);
        results.push(observe(&w));
        for json in batches {
            let result = apply(&mut w, Origin::Ai, json);
            results.push(observe(&w));
            let undone = result.is_ok().then(|| w.undo(Origin::Ai).is_ok());
            results.push(format!("{json} {result:?} {undone:?}"));
            let visible = ["outer.nfgraph", "a.nfvars", flat::NAME, "top.nfgraph"];
            results.extend(visible.map(|path| text(&w, path)));
            w = open_for_ai(&files, flat::NAME, ai);
        }
        let expected = expected.get_or_insert_with(|| results.clone());
        for (found, expected) in results.iter().zip(expected.iter()) {
            assert_eq!(found, expected, "{edits:?}");
        }
    }
}

/// An error in visible files is reported beside hidden ones.
#[test]
fn visible_errors_are_reported() {
    let mut files = levels();
    projects::edit(
        &mut files,
        "sub/inner.nfgraph",
        "module=sum",
        "module=secret",
    );
    projects::edit(&mut files, "sub/inner.nfgraph", "param=k", "param=secret");
    let found = |ai: &str| {
        let w = open_for_ai(&files, flat::NAME, ai);
        let findings = w.view(Origin::Ai).expect("access is on").diagnostics();
        let paths: Vec<_> = findings.diagnostics.into_iter().map(|d| d.path).collect();
        (findings.has_hidden_files, paths)
    };
    let (has_hidden, paths) = found("ai default=read");
    assert!(!has_hidden);
    assert_eq!(
        paths
            .iter()
            .filter(|path| *path == "sub/inner.nfgraph")
            .count(),
        2
    );
    let (has_hidden, paths) = found("ai default=read { level \"top.nfgraph\" off; }");
    assert!(has_hidden);
    assert_eq!(
        paths
            .iter()
            .filter(|path| *path == "sub/inner.nfgraph")
            .count(),
        2,
        "{paths:?}"
    );
    let (has_hidden, paths) = found("ai default=read { level \"sub\" off; }");
    assert!(has_hidden);
    assert_eq!(paths, Vec::<String>::new());
}

#[test]
fn a_project_with_errors_tells_an_ai_client_nothing_hidden() {
    let mut files = levels();
    projects::edit(
        &mut files,
        "sub/inner.nfgraph",
        "schedule run",
        "secret run",
    );
    let mut w = open_for_ai(&files, flat::NAME, "ai default=edit { level \"sub\" off; }");
    assert!(w.loaded().is_none());
    assert_refused(
        &mut w,
        MOVE,
        "[project error]: Cannot edit project with errors",
    );
    assert_eq!(
        w.view(Origin::Ai)
            .expect("access is on")
            .diagnostics()
            .diagnostics,
        []
    );
    let error = apply(&mut w, Origin::User, MOVE).expect_err("file has an error");
    assert_eq!(
        error,
        "[project error]: Cannot edit project with errors, Unknown node secret in sub/inner.nfgraph"
    );
    let paths: Vec<_> = w
        .view(Origin::Ai)
        .expect("access is on")
        .files()
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(
        paths,
        [
            "a.nfvars",
            "b.nfvars",
            "flat.nfproj",
            "outer.nfgraph",
            "top.nfgraph"
        ]
    );

    // Without a readable project file, no level is known.
    projects::edit(&mut files, flat::NAME, "name flat", "name");
    let mut w = Workspace::open(files, flat::NAME).expect("file is readable");
    w.set_ai_consent(Some(Access::Edit));
    assert!(w.view(Origin::Ai).is_err());
    assert_refused(
        &mut w,
        MOVE,
        "[access error]: Cannot access project, access unknown",
    );
    // Without consent, the state of the file stays with the user.
    w.set_ai_consent(None);
    assert_refused(
        &mut w,
        MOVE,
        "[access error]: Cannot access project, access off",
    );
}
