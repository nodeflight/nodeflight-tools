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
//! Tools on a project that a user edits at the same time.

#[path = "../../../nf-core/tests/common/mod.rs"]
mod common;

use std::convert::Infallible;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use common::projects::{self, Files};
use nf_app::command::from_json;
use nf_app::{Access, Origin, Revision, Workspace};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

use super::{GraphField, Server};
use crate::answer::LIMIT;
use crate::arguments::{Parameters, ValuesArguments};
use crate::device::{
    DeviceAnswer, DeviceError, DeviceLog, DeviceParam, DeviceParams, DeviceQuestion, DeviceState,
    DeviceValue, DeviceValues, GapCause, LogContent, LogLine, LogRange, PendingValues, ValueGap,
    ValueSample, ValueSource, ValuesQuestion,
};
use crate::editor::{
    ActiveGraph, Busy, Editor, Item, OpenGraph, Panel, Picture, PictureError, Question, Sight,
    Target, ViewError,
};
use crate::host::{EditError, Held, Host, Unavailable};

const GRAPH: &str = "system.nfgraph";

/// Host like a window: the user sees each edit and saves it.
#[derive(Clone)]
struct Window(
    Arc<Mutex<Workspace<Files>>>,
    Arc<Mutex<Sight>>,
    /// The user has not answered it.
    Arc<Mutex<Option<Question>>>,
    /// The user lets clients read the device.
    Arc<Mutex<bool>>,
);

impl Window {
    fn new(files: &Files) -> Self {
        let workspace = Workspace::open(files.clone(), "bench-lib.nfproj");
        let mut workspace = workspace.expect("project opens");
        workspace.set_ai_consent(Some(Access::Edit));
        Self(
            Arc::new(Mutex::new(workspace)),
            Arc::default(),
            Arc::default(),
            Arc::default(),
        )
    }

    fn workspace(&self) -> MutexGuard<'_, Workspace<Files>> {
        self.0.lock().expect("no test panics with the lock")
    }

    /// Returns the present revision of the top graph.
    fn revision(&self) -> Revision {
        let workspace = self.workspace();
        let view = workspace.view(Origin::Ai).expect("client has access");
        view.revision(GRAPH).expect("file is there")
    }

    /// Edits the project as the user.
    fn edit(&self, batch: &str) {
        let batch = from_json(batch).expect("batch is valid");
        let applied = self.workspace().apply(Origin::User, "User", &batch);
        applied.expect("batch applies");
    }
}

impl Host for Window {
    type Storage = Files;

    fn read<T>(&mut self, visit: impl FnOnce(&Workspace<Files>) -> T) -> Result<T, Unavailable> {
        Ok(visit(&self.workspace()))
    }

    fn edit<T, E>(
        &mut self,
        edit: impl Fn(&mut Workspace<Files>) -> Result<T, E>,
    ) -> Result<T, EditError<E>> {
        edit(&mut self.workspace()).map_err(EditError::Refused)
    }
}

/// Shows one graph at a time. The panel Pins stands for one that a dialog covers.
impl Editor for Window {
    fn sight<T>(
        &mut self,
        visit: impl FnOnce(&Workspace<Files>, &Sight) -> T,
    ) -> Result<T, Unavailable> {
        let sight = self.1.lock().expect("no test panics with the lock");
        Ok(visit(&self.workspace(), &sight))
    }

    fn show<E>(
        &mut self,
        find: impl Fn(&Workspace<Files>) -> Result<Target, E>,
    ) -> Result<(), ViewError<E>> {
        let target = find(&self.workspace()).map_err(ViewError::Refused)?;
        let mut sight = self.1.lock().expect("no test panics with the lock");
        sight.open = vec![OpenGraph {
            path: target.graph,
            instance: None,
        }];
        sight.active = Some(ActiveGraph {
            open: 0,
            selection: target.items,
        });
        Ok(())
    }

    fn set_panel(&mut self, panel: Panel, is_open: bool) -> Result<(), ViewError<Infallible>> {
        if panel == Panel::Pins {
            return Err(ViewError::Busy(Busy::Dialog));
        }
        let mut sight = self.1.lock().expect("no test panics with the lock");
        sight.panel.retain(|own| *own != panel);
        sight.panel.extend(is_open.then_some(panel));
        Ok(())
    }

    fn ask<E>(
        &mut self,
        find: impl Fn(&Workspace<Files>) -> Result<Question, E>,
    ) -> Result<(), EditError<E>> {
        let mut open = self.2.lock().expect("no test panics with the lock");
        if open.is_some() {
            return Err(EditError::Held(Held::Confirmation));
        }
        *open = Some(find(&self.workspace()).map_err(EditError::Refused)?);
        Ok(())
    }

    /// The device has two params, and a log that tells which lines were asked for.
    fn read_device(&mut self, question: DeviceQuestion) -> Result<DeviceAnswer, DeviceError> {
        if !*self.3.lock().expect("no test panics with the lock") {
            return Err(DeviceError::Denied);
        }
        let param = |name: &str, value, project| DeviceParam {
            name: name.to_owned(),
            value_type: "float",
            value: DeviceValue::Float(value),
            project,
        };
        Ok(match question {
            DeviceQuestion::State => DeviceAnswer::State(DeviceState::None),
            DeviceQuestion::Params => DeviceAnswer::Params(DeviceParams {
                run: 1,
                compared: true,
                param: vec![
                    param("lp/gain", 0.1, Some(DeviceValue::Float(2.0))),
                    param("lpx/gain", 1.0, None),
                ],
            }),
            DeviceQuestion::Log(range) => {
                let (number, count) = match range {
                    LogRange::Last(count) => (0, count),
                    LogRange::After { number, count } => (number + 1, count),
                };
                let line = |number| LogLine {
                    number,
                    at: 0.5,
                    content: LogContent::Text("x".repeat(200)),
                };
                DeviceAnswer::Log(DeviceLog {
                    run: 1,
                    last: Some(999),
                    missed: 0,
                    line: (number..).map(line).take(count).collect(),
                })
            }
        })
    }

    /// Everything in the answer has the longest text that it can have.
    fn begin_values(&mut self, question: ValuesQuestion) -> Result<PendingValues, DeviceError> {
        if !*self.3.lock().expect("no test panics with the lock") {
            return Err(DeviceError::Denied);
        }
        let host = self.0.clone();
        Ok(Box::new(move || {
            // Another call can have the host while this one waits.
            drop(host.try_lock().expect("host is free"));
            let ValuesQuestion {
                sources, samples, ..
            } = question;
            let at = |index: usize| Duration::from_micros(9_000_001 + index as u64);
            let sample = (0..samples).map(|index| ValueSample {
                at: at(index),
                values: vec![DeviceValue::Float(-f32::MIN_POSITIVE); sources.len()],
            });
            let gap = (0..DeviceValues::GAPS).map(|index| ValueGap {
                at: at(index),
                missing: u32::MAX,
                cause: GapCause::Device,
            });
            Ok(DeviceValues {
                run: u64::MAX,
                schedule: "s".repeat(123),
                period_us: Some(u64::MAX),
                decimation: u16::MAX,
                refused: Vec::new(),
                sample: sample.collect(),
                missing: u64::MAX,
                gap: gap.collect(),
                source: sources
                    .into_iter()
                    .map(|name| ValueSource {
                        name,
                        value_type: "float",
                    })
                    .collect(),
            })
        }))
    }

    /// The window is hidden while it has no graph open.
    fn screenshot(&mut self) -> Result<Picture, PictureError> {
        let sight = self.1.lock().expect("no test panics with the lock");
        if sight.open.is_empty() {
            return Err(PictureError::Hidden);
        }
        Ok(Picture {
            png: b"picture".to_vec(),
            size: [1568, 882],
            window: [3840, 2160],
        })
    }
}

fn files() -> Files {
    let mut files = projects::project("bench-lib");
    projects::edit(
        &mut files,
        "bench-lib.nfproj",
        "default=read",
        "default=edit",
    );
    files
}

/// Returns the text of an answer, or of an error.
fn text_of(result: CallToolResult) -> Result<String, String> {
    let blocks = result.content.iter().filter_map(|block| block.as_text());
    let text = blocks.map(|block| block.text.clone()).collect();
    if result.is_error == Some(true) {
        Err(text)
    } else {
        Ok(text)
    }
}

fn json(result: CallToolResult) -> Value {
    let text = text_of(result).expect("call has an answer");
    serde_json::from_str(&text).expect("answer is JSON")
}

#[test]
fn an_edit_is_a_step_of_the_user_history_and_not_saved() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let graph = json(server.get_graph(Parameters::new(json!({}))));
    let edit = json!({
        "label": "Move low-pass",
        "commands": [{"op": "move_block", "in": GRAPH, "name": "lp", "at": [1, 1]}],
        "revision": graph["revision"],
    });
    let answer = json(server.apply_or_ask(Parameters::new(edit.clone())));
    {
        let workspace = window.workspace();
        assert_eq!(workspace.unsaved().count(), 1);
        let step = workspace.undo_steps().next().expect("edit is a step");
        assert_eq!((step.label(), step.origin()), ("Move low-pass", Origin::Ai));
    }
    // An unsaved change of the user counts as well.
    window.edit(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [2, 2]}]"#);
    let mut next = edit;
    next["revision"] = answer["revision"].clone();
    let error = "[conflict error]: Changed file system.nfgraph, read it again".to_owned();
    let result = server.apply_or_ask(Parameters::new(next));
    assert_eq!(text_of(result), Err(error));
    let step = answer["step"].as_str().expect("edit is a step");
    let undo = || text_of(server.undo(Parameters::new(json!({"step": step}))));
    let error = format!("[history error]: Cannot undo step {step}, other step first");
    assert_eq!(undo(), Err(error));
    window
        .workspace()
        .undo(Origin::User)
        .expect("step can be undone");
    assert!(undo().is_ok());
    assert_eq!(window.workspace().unsaved().count(), 0);
}

#[test]
fn an_edit_names_the_scenarios_with_an_old_name() {
    let scenario = "nodeflight-scenario version=1
project \"../bench-lib.nfproj\"
catalog \"../catalog\"
duration 1.0
record \"lp.out\"
";
    let mut files = files();
    files.insert("scenarios/a.nfscen".to_owned(), scenario.into());
    let broken = format!("{scenario}check {{\n");
    files.insert("scenarios/b.nfscen".to_owned(), broken.into());
    let window = Window::new(&files);
    let server = Server::of_editor(window.clone());
    let edit = |command: Value| {
        let paths = [GRAPH, "variables.nfvars"];
        let workspace = window.workspace();
        let view = workspace.view(Origin::Ai).expect("client has access");
        let revisions = paths.map(|path| (path, view.revision(path).expect("file is there")));
        let revisions: std::collections::BTreeMap<_, _> = revisions.into();
        drop(workspace);
        let edit = json!({"label": "Edit", "commands": [command], "revision": revisions});
        json(server.apply_or_ask(Parameters::new(edit)))
    };
    let renamed = edit(json!({"op": "rename_block", "in": GRAPH, "name": "lp", "to": "low"}));
    let expected = json!({
        "outdated": ["scenarios/a.nfscen"],
        "unchecked": ["scenarios/b.nfscen"],
    });
    assert_eq!(renamed["scenarios"], expected);
    // Neither another edit nor an undo has the field, nor a rename that no scenario uses.
    let moved = edit(json!({"op": "move_block", "in": GRAPH, "name": "low", "at": [1, 1]}));
    assert_eq!(moved.get("scenarios"), None);
    let step = json!({"step": moved["step"]});
    let undone = json(server.undo(Parameters::new(step)));
    assert_eq!(undone.get("scenarios"), None);
    let other = edit(json!({"op": "rename_block", "in": GRAPH, "name": "low", "to": "last"}));
    assert!(other["step"].is_string());
    assert_eq!(other.get("scenarios"), None);
}

/// Returns the edit that adds a block of a module with a warning.
fn dangerous(window: &Window, name: &str) -> Value {
    json!({
        "label": "Add",
        "commands": [{"op": "add_block", "in": GRAPH, "name": name, "module": "arming_always", "at": [0, 0]}],
        "revision": {GRAPH: window.revision()},
    })
}

#[test]
fn a_block_of_a_module_with_a_warning_is_a_question_to_the_user() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let apply = |edit: &Value| text_of(server.apply_or_ask(Parameters::new(edit.clone())));
    let open = || window.2.lock().expect("no test panics with the lock");
    let edit = dangerous(&window, "n");
    let error = "[confirmation error]: Unconfirmed arming_always in block n of system.nfgraph, user asked in editor";
    assert_eq!(apply(&edit), Err(error.to_owned()));
    let question = open().clone().expect("user is asked");
    assert_eq!(question.label, "Add");
    assert_eq!(question.commands.len(), 1);
    assert_eq!(question.additions.iter().count(), 1);
    assert_eq!(
        question.revisions,
        [(GRAPH.to_owned(), window.revision())].into()
    );
    assert_eq!(window.workspace().undo_steps().count(), 0);

    // One question at a time. The first one stays.
    let error = "[conflict error]: Cannot ask user, another edit waits for answer in editor";
    assert_eq!(apply(&dangerous(&window, "m")), Err(error.to_owned()));
    assert_eq!(open().as_ref(), Some(&question));
    *open() = None;

    // An edit that the client may not make is no question.
    window.workspace().set_ai_consent(Some(Access::Read));
    let error = apply(&edit).expect_err("client can only read");
    assert!(!error.starts_with("[confirmation error]"), "{error}");
    window.workspace().set_ai_consent(Some(Access::Edit));
    window.edit(&format!(
        r#"[{{"op": "move_block", "in": "{GRAPH}", "name": "gen", "at": [7, 7]}}]"#
    ));
    let error = apply(&edit).expect_err("file has changed");
    assert!(!error.starts_with("[confirmation error]"), "{error}");
    assert!(open().is_none());
}

/// Nobody is there to answer.
#[test]
fn a_server_without_a_window_asks_nobody() {
    let window = Window::new(&files());
    let server = Server::headless(window.clone());
    let result = server.apply_commands(Parameters::new(dangerous(&window, "n")));
    let error = "[confirmation error]: Unconfirmed arming_always in block n of system.nfgraph, confirm in editor";
    assert_eq!(text_of(result), Err(error.to_owned()));
    assert!(
        window
            .2
            .lock()
            .expect("no test panics with the lock")
            .is_none()
    );
}

/// The consent is an answer in the window. Neither a tool nor a field of a tool gives it.
#[test]
fn no_tool_confirms() {
    let server = Server::of_editor(Window::new(&files()));
    let tools = server.tools.list_all();
    let mut names: Vec<_> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    names.retain(|name| !name.starts_with("get_"));
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "apply_commands",
            "check_build",
            "preview_commands",
            "read_file",
            "redo",
            "render_graph",
            "set_panel",
            "show",
            "undo",
        ]
    );
    let apply = tools.iter().find(|tool| tool.name == "apply_commands");
    let schema = &apply.expect("tool is there").input_schema;
    let fields = schema["properties"].as_object().expect("tool has fields");
    let mut fields: Vec<_> = fields.keys().collect();
    fields.sort_unstable();
    assert_eq!(fields, ["commands", "label", "revision"]);
}

/// A label of a permit follows the rules of its wires, which need no confirmation.
#[test]
fn a_label_of_a_permit_needs_no_confirmation() {
    let server = Server::of_editor(Window::new(&files()));
    let graph = json(server.get_graph(Parameters::new(json!({}))));
    let block = |name: &str, module: &str| json!({"op": "add_block", "in": GRAPH, "name": name, "module": module, "at": [0, 900], "arg": {"schedule": "fast"}});
    let tag = json!({"front": {"at": [200, 900]}});
    let edit = json!({
        "label": "Name the permit",
        "commands": [
            block("gate", "arming_gate"),
            block("state", "arming_to_bool"),
            {"op": "add_label", "in": GRAPH, "name": "armed", "from": "gate.out", "at": [100, 900], "tag": tag},
            {"op": "connect", "in": GRAPH, "block": "state", "input": "in", "from": "armed.front"},
        ],
        "revision": graph["revision"],
    });
    let answer = json(server.apply_or_ask(Parameters::new(edit)));
    assert_eq!(answer["changed"], json!([GRAPH]), "{answer}");
    let graph = json(server.get_graph(Parameters::new(json!({"fields": ["reader"]}))));
    assert_eq!(graph["reader"], json!({"armed": {"front": ["state.in"]}}));
    let block = json(server.get_block(Parameters::new(json!({"graph": GRAPH, "block": "gate"}))));
    assert_eq!(block["reader"], json!({"out": ["state.in"]}));
}

/// Texts that a client reads before it asks for the format.
#[test]
fn the_texts_name_labels() {
    use rmcp::ServerHandler;

    let server = Server::of_editor(Window::new(&files()));
    let instructions = server.get_info().instructions.expect("server has some");
    assert!(instructions.contains("`<label>.<tag>`"), "{instructions}");
    for tool in ["get_graph", "get_block"] {
        let tool = server.tools.get(tool).expect("tool exists");
        let text = tool.description.as_ref().expect("tool has a text");
        assert!(text.contains("label"), "{text}");
    }
}

/// The identifier of a step of the user is not known to a client, and does not
/// help one that has it.
#[test]
fn a_step_of_the_user_is_unknown() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    window.edit(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [2, 2]}]"#);
    let step = window.workspace().undo_steps().next().map(|step| step.id());
    let step = step.expect("edit is a step");
    let arguments = json!({"step": step});
    let error = format!("[history error]: Unknown step {step} to undo");
    let result = server.undo(Parameters::new(arguments.clone()));
    assert_eq!(text_of(result), Err(error));
    let undone = window.workspace().undo(Origin::User);
    undone.expect("step can be undone");
    let error = format!("[history error]: Unknown step {step} to redo");
    let result = server.redo(Parameters::new(arguments));
    assert_eq!(text_of(result), Err(error));
    let steps = json(server.get_steps(Parameters::new(json!({}))));
    assert_eq!(steps, json!({"undo": [], "redo": []}));
}

#[test]
fn a_preview_leaves_the_project_as_it_is() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let graph = json(server.get_graph(Parameters::new(json!({}))));
    let preview = json!({
        "commands": [
            {"op": "create_subsystem", "in": GRAPH, "blocks": ["filt"], "name": "part", "graph": "part"},
        ],
        "revision": graph["revision"],
    });
    let answer = json(server.preview_commands(Parameters::new(preview)));
    let changes = answer["file"].as_array().expect("answer has files").iter();
    let paths: Vec<_> = changes.map(|change| change["path"].clone()).collect();
    assert_eq!(paths, ["bench-lib.nfproj", "part.nfgraph", GRAPH]);
    let workspace = window.workspace();
    assert_eq!(workspace.unsaved().count(), 0);
    assert_eq!(workspace.undo_steps().count(), 0);
}

/// Each field is one of the answer, and all of them are the whole answer.
#[test]
fn fields_choose_parts_of_a_graph() {
    let mut files = files();
    projects::edit(
        &mut files,
        "lib/nf-wave/lowpass1.nfgraph",
        "block err",
        "note \"Note\" { at 0 0; }\nlabel l from=\"in\" { at 0 0; tag t { at 0 0; }; }\nblock err",
    );
    projects::edit(
        &mut files,
        "lib/nf-wave/lowpass1.nfgraph",
        "input pos from=\"in\"",
        "input pos from=\"l.t\"",
    );
    let server = Server::of_editor(Window::new(&files));
    let ask = |fields: Value| {
        let arguments = json!({"graph": "wave/lowpass1", "fields": fields});
        json(server.get_graph(Parameters::new(arguments)))
    };
    let whole = ask(Value::Null);
    let names = GraphField::ALL.map(GraphField::as_str);
    assert_eq!(ask(json!(names)), whole);
    let head = ask(json!([]));
    let keys: Vec<_> = head.as_object().expect("answer is a map").keys().collect();
    assert_eq!(keys, ["doc", "in", "revision"]);
    for name in names {
        let part = ask(json!([name]));
        assert_eq!(
            part.as_object().map(serde_json::Map::len),
            Some(4),
            "{name}"
        );
        assert_eq!(part[name], whole[name]);
    }
}

#[test]
fn a_large_answer_is_an_error_with_a_hint() {
    let mut files = files();
    let line = "// A comment that fills the file with text\n";
    let graph = files.get_mut(GRAPH).expect("graph exists");
    let lines = LIMIT / line.len() + 1;
    graph.extend(line.repeat(lines).as_bytes());
    let blocks = |index: usize| format!("block b{index} module=missing {{ at 0 {index}; }}\n");
    graph.extend((0..200).map(blocks).collect::<String>().as_bytes());
    let server = Server::of_editor(Window::new(&files));
    let read = |arguments: Value| text_of(server.read_file(Parameters::new(arguments)));
    let error = read(json!({"path": GRAPH})).expect_err("file is large");
    assert!(error.starts_with("[size error]: Answer of "), "{error}");
    assert!(
        error.ends_with(", limit 60000: use line and count"),
        "{error}"
    );
    let part = read(json!({"path": GRAPH, "line": 40, "count": 2}));
    assert!(part.expect("part is small").ends_with(&line.repeat(2)));

    // The answer to an edit has a part of the diagnostics, errors first.
    let graph = json(server.get_graph(Parameters::new(json!({"fields": []}))));
    let edit = json!({
        "label": "Move",
        "commands": [{"op": "move_block", "in": GRAPH, "name": "gen", "at": [1, 1]}],
        "revision": graph["revision"],
    });
    let answer = json(server.apply_or_ask(Parameters::new(edit)));
    assert_eq!(answer["diagnostic"].as_array().map(Vec::len), Some(50));
    assert!(answer["omitted"].as_u64() >= Some(150), "{answer}");
    let all = json(server.get_diagnostics(Parameters::new(json!({"severity": "error"}))));
    assert_eq!(all["diagnostic"].as_array().map(Vec::len), Some(200));
}

/// A schema of the whole batch is an answer too.
#[test]
fn the_schema_of_all_commands_is_within_the_limit() {
    let server = Server::of_editor(Window::new(&files()));
    let whole = text_of(server.get_command_schema(Parameters::new(json!({}))));
    let size = whole.expect("schema is an answer").len();
    assert!(size < LIMIT / 2, "{size} bytes");
}

const VIEW_TOOLS: [&str; 8] = [
    "get_device",
    "get_device_log",
    "get_device_params",
    "get_device_values",
    "get_screenshot",
    "get_view",
    "set_panel",
    "show",
];

#[test]
fn only_an_editor_has_tools_for_the_window() {
    use rmcp::ServerHandler;

    let window = Window::new(&files());
    let (editor, headless) = (
        Server::of_editor(window.clone()),
        Server::headless(window.clone()),
    );
    let names = |server: &Server<Window>| {
        let tools = server.tools.list_all().into_iter();
        let mut names: Vec<_> = tools.map(|tool| tool.name.to_string()).collect();
        names.sort_unstable();
        names
    };
    let mut others = names(&editor);
    others.retain(|name| !VIEW_TOOLS.contains(&name.as_str()));
    assert_eq!(others.len() + VIEW_TOOLS.len(), names(&editor).len());
    assert_eq!(names(&headless), others);
    let text = |server: &Server<Window>| server.get_info().instructions.expect("server has some");
    for tool in [
        "get_view",
        "get_screenshot",
        "set_panel",
        "show points",
        "get_device",
    ] {
        assert!(text(&editor).contains(tool) && !text(&headless).contains(tool));
    }
    // None of them needs the right to edit, and none changes the project.
    window.workspace().set_ai_consent(Some(Access::Read));
    let revision = window.revision();
    let shown = json(editor.show(Parameters::new(
        json!({"graph": GRAPH, "items": [{"block": "lp"}], "revision": {GRAPH: revision}}),
    )));
    assert_eq!(
        shown,
        json!({
            "open": [{"in": GRAPH}],
            "active": {"open": 0, "selection": [{"block": "lp"}]},
            "panel": [],
            "revision": {GRAPH: revision},
        })
    );
    let opened = editor.set_panel(Parameters::new(json!({"panel": "stages", "open": true})));
    assert_eq!(json(opened)["panel"], json!(["stages"]));
    let refused = editor.set_panel(Parameters::new(json!({"panel": "pins", "open": true})));
    let error = "[view error]: Cannot change view, dialog open in editor".to_owned();
    assert_eq!(text_of(refused), Err(error));
    assert_eq!(window.workspace().unsaved().count(), 0);
    assert_eq!(window.workspace().undo_steps().count(), 0);
}

#[test]
fn a_screenshot_needs_the_right_to_read_only() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let take = || server.get_screenshot(Parameters::new(json!({})));
    let error = "[view error]: Cannot take screenshot, window hidden";
    assert_eq!(text_of(take()), Err(error.to_owned()));

    window.workspace().set_ai_consent(Some(Access::Read));
    let mut sight = window.1.lock().expect("no test panics with the lock");
    sight.open = vec![OpenGraph {
        path: GRAPH.to_owned(),
        instance: None,
    }];
    drop(sight);
    let answer = take();
    assert_ne!(answer.is_error, Some(true));
    let answer = serde_json::to_value(&answer.content).expect("content has a JSON form");
    let head = r#"{"size":[1568,882],"window":[3840,2160],"scale":0.408}"#;
    assert_eq!(answer[0], json!({"type": "text", "text": head}));
    assert_eq!(
        answer[1],
        json!({"type": "image", "data": "cGljdHVyZQ==", "mimeType": "image/png"})
    );
    assert_eq!(answer.as_array().map(Vec::len), Some(2));

    window.workspace().set_ai_consent(None);
    let error = text_of(take()).expect_err("client has no access");
    assert!(error.starts_with("[access error]"), "{error}");
}

/// A name means the item that the client has read, or nothing.
#[test]
fn items_belong_to_the_revision_that_a_client_has_read() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let show = |revision: Value| {
        let arguments = json!({"graph": GRAPH, "items": [{"note": 0}], "revision": revision});
        text_of(server.show(Parameters::new(arguments)))
    };
    let old = window.revision();
    assert!(show(json!({GRAPH: old})).is_ok());
    let error = format!("[argument error]: Missing revision of {GRAPH}");
    assert_eq!(show(json!({})), Err(error));
    window.edit(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [2, 2]}]"#);
    let error = format!("[conflict error]: Changed file {GRAPH}, read it again");
    assert_eq!(show(json!({GRAPH: old})), Err(error));
    assert!(show(json!({GRAPH: window.revision()})).is_ok());

    let show = |arguments: Value| text_of(server.show(Parameters::new(arguments)));
    let items = vec![Item::Note(0); 201];
    let many = json!({"graph": GRAPH, "items": items, "revision": {}});
    let error = "[argument error]: Invalid number of items, limit 200".to_owned();
    assert_eq!(show(many), Err(error));
    let unknown = show(json!({"graph": "none", "revision": {}}));
    assert_eq!(unknown, Err("[query error]: Unknown graph none".to_owned()));
}

#[test]
fn the_device_needs_a_permission_of_its_own() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let no_arguments = || Parameters::new(json!({}));
    let denied = "[access error]: Cannot read device, not allowed in editor".to_owned();
    assert_eq!(
        text_of(server.get_device(no_arguments())),
        Err(denied.clone())
    );
    let params = server.get_device_params(Parameters::new(json!({})));
    assert_eq!(text_of(params), Err(denied.clone()));
    let log = server.get_device_log(Parameters::new(json!({})));
    assert_eq!(text_of(log), Err(denied));

    *window.3.lock().expect("no test panics with the lock") = true;
    window.workspace().set_ai_consent(Some(Access::Read));
    assert_eq!(
        json(server.get_device(no_arguments())),
        json!({"link": "none"})
    );
    window.workspace().set_ai_consent(None);
    let error = text_of(server.get_device(no_arguments())).expect_err("client has no access");
    assert!(error.starts_with("[access error]"), "{error}");
}

#[test]
fn the_reads_of_the_device_have_limits() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    *window.3.lock().expect("no test panics with the lock") = true;
    let below = server.get_device_params(Parameters::new(json!({"below": "lp"})));
    // A number is the shortest text of its own type.
    let expected = r#"{"run":1,"compared":true,"param":[{"name":"lp/gain","type":"float","value":0.1,"project":2.0}]}"#;
    assert_eq!(text_of(below), Ok(expected.to_owned()));

    let log = |arguments: Value| text_of(server.get_device_log(Parameters::new(arguments)));
    let lines = |arguments: Value| {
        let text = log(arguments).expect("call has an answer");
        let answer: Value = serde_json::from_str(&text).expect("answer is JSON");
        answer["line"].as_array().expect("answer has lines").len()
    };
    assert_eq!(lines(json!({})), 100);
    assert_eq!(lines(json!({"after": 7, "count": 3})), 3);
    for count in [0, 501] {
        let error = format!("[argument error]: Invalid count {count}, range 1 to 500");
        assert_eq!(log(json!({"count": count})), Err(error));
    }
    let error = log(json!({"count": 500})).expect_err("answer is too large");
    assert!(
        error.ends_with("limit 60000: use a smaller count"),
        "{error}"
    );
}

fn values(server: &Server<Window>, arguments: Value) -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    let runtime = runtime.expect("system has a runtime");
    text_of(runtime.block_on(server.get_device_values(Parameters::new(arguments))))
}

#[test]
fn a_read_of_live_values_has_limits() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    let denied = "[access error]: Cannot read device, not allowed in editor".to_owned();
    assert_eq!(values(&server, json!({"sources": ["a.out"]})), Err(denied));
    *window.3.lock().expect("no test panics with the lock") = true;

    let names = |count: usize| (0..count).map(|own| format!("b{own}.out")).collect();
    for (sources, seconds, rate, headline) in [
        (
            names(0),
            1.0,
            1,
            "Invalid number of sources 0, range 1 to 16",
        ),
        (
            names(17),
            1.0,
            1,
            "Invalid number of sources 17, range 1 to 16",
        ),
        (vec!["a.out".to_owned(); 2], 1.0, 1, "Repeated source a.out"),
        (names(1), 0.0, 1, "Invalid seconds 0, range above 0 to 10"),
        (
            names(1),
            10.5,
            1,
            "Invalid seconds 10.5, range above 0 to 10",
        ),
        (names(1), 1.0, 0, "Invalid rate, range 1 to 500"),
        (names(1), 1.0, 501, "Invalid rate, range 1 to 500"),
        (
            names(1),
            3.01,
            500,
            "Too many numbers, 1505 samples of 1 values and time: 3010 of 3000",
        ),
    ] {
        let arguments = json!({"sources": sources, "seconds": seconds, "rate": rate});
        let error = format!("[argument error]: {headline}");
        assert_eq!(values(&server, arguments), Err(error));
    }
}

/// No choice within the limits of the arguments is refused for its size after the read.
#[test]
fn the_largest_read_of_live_values_is_an_answer() {
    let window = Window::new(&files());
    let server = Server::of_editor(window.clone());
    *window.3.lock().expect("no test panics with the lock") = true;
    for count in 1..=16 {
        // The longest name of a source, with characters that JSON writes as two.
        let sources: Vec<_> = (0..count)
            .map(|own| format!("{own:02}{}", "\"".repeat(121)))
            .collect();
        let samples = ValuesArguments::NUMBERS / (count + 1);
        // At most 500 samples per second.
        let seconds = if samples > 300 { 10.0 } else { 1.0 };
        let rate = samples as u32 / seconds as u32;
        let arguments = json!({"sources": sources, "seconds": seconds, "rate": rate});
        let text = values(&server, arguments).expect("read is an answer");
        assert!(
            text.len() > LIMIT / 2 && text.len() < LIMIT,
            "{count}: {}",
            text.len()
        );
    }
}

#[test]
fn a_sample_is_a_row_with_its_time() {
    let row = ValueSample {
        at: Duration::from_nanos(2_000_400),
        values: vec![
            DeviceValue::Float(0.1),
            DeviceValue::Bool(true),
            DeviceValue::Int(-7),
            DeviceValue::Float(f32::NAN),
            DeviceValue::Float(f32::INFINITY),
            DeviceValue::Float(f32::NEG_INFINITY),
        ],
    };
    let text = serde_json::to_string(&row).expect("row has a JSON form");
    assert_eq!(text, r#"[0.002,0.1,true,-7,"NaN","inf","-inf"]"#);
}
