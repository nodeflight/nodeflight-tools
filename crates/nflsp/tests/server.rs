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

//! The server as a process: the protocol over its stdin and stdout.

mod common;
mod process;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::core::Random;
use process::{Directory, Server, position_of};
use serde_json::{Value, json};

/// Writes the flat project of the fixtures to a new directory.
fn flat() -> Directory {
    let directory = Directory::new();
    for (path, bytes) in common::core::flat::files() {
        directory.write(&path, &bytes);
    }
    directory
}

fn codes(diagnostics: &Value) -> Vec<String> {
    let list = diagnostics["diagnostics"]
        .as_array()
        .expect("diagnostics are a list");
    let code = |d: &Value| {
        d["code"]
            .as_str()
            .expect("diagnostic has a code")
            .to_owned()
    };
    list.iter().map(code).collect()
}

#[test]
fn a_session_answers_every_request() {
    let directory = flat();
    let mut server = Server::start(&directory);
    let capabilities = server.initialize(json!({}));
    assert_eq!(capabilities["textDocumentSync"]["change"], 2);
    let graph = "top.nfgraph";
    let text = directory.read(graph);
    server.open(graph, 1, &text);
    let published = server.diagnostics(graph, Some(1));
    assert_eq!(codes(&published), [""; 0]);

    // A mistake appears with its range and goes away.
    let start = position_of(&text, "gain {", 0);
    let end = position_of(&text, "gain {", 4);
    server.change(
        graph,
        2,
        json!([{ "range": { "start": start, "end": end }, "text": "𝄞" }]),
    );
    let published = server.diagnostics(graph, Some(2));
    let first = &published["diagnostics"][0];
    assert_eq!(first["source"], "nflsp");
    assert_eq!(first["severity"], 1);
    let key = position_of(&text, "module=gain", 0);
    assert_eq!(first["range"]["start"], key);
    // The character has two units.
    let end = start["character"].as_u64().expect("column is a number") + 2;
    let range = json!({ "start": start, "end": { "line": start["line"], "character": end } });
    assert_eq!(first["range"]["end"]["character"], end);
    server.change(graph, 3, json!([{ "range": range, "text": "gain" }]));
    assert_eq!(codes(&server.diagnostics(graph, Some(3))), [""; 0]);

    let at = |pattern: &str, inside: usize| {
        json!({
            "textDocument": { "uri": server_uri(&directory, graph) },
            "position": position_of(&text, pattern, inside),
        })
    };
    let hover = server.request("textDocument/hover", at("gain", 1));
    let content = hover["contents"]["value"]
        .as_str()
        .expect("hover has a text");
    assert!(content.contains("**module** `gain`"), "{content}");

    let definition = server.request("textDocument/definition", at("gain", 1));
    let uri = definition[0]["uri"]
        .as_str()
        .expect("definition has a file");
    assert!(uri.ends_with("/catalog/modules/m.nfmod"), "{uri}");

    let mut params = at("time.t", 1);
    params["context"] = json!({ "includeDeclaration": true });
    let references = server.request("textDocument/references", params);
    assert_eq!(references.as_array().map(Vec::len), Some(2));
    let highlights = server.request("textDocument/documentHighlight", at("time.t", 1));
    assert_eq!(highlights.as_array().map(Vec::len), Some(2));

    let items = server.request("textDocument/completion", at("gain", 2));
    let items = items.as_array().expect("completion is a list");
    let item = items.iter().find(|item| item["label"] == "elapsed");
    assert_eq!(
        item.expect("module is suggested")["textEdit"]["newText"],
        "elapsed"
    );

    let document = json!({ "textDocument": { "uri": server_uri(&directory, graph) } });
    let mut params = document.clone();
    let last = json!({ "line": 99, "character": 0 });
    params["range"] = json!({ "start": { "line": 0, "character": 0 }, "end": last });
    let hints = server.request("textDocument/inlayHint", params);
    let hints = hints.as_array().expect("hints are a list");
    assert!(
        hints.iter().any(|hint| hint["label"] == "time [s]"),
        "{hints:?}"
    );

    let tokens = server.request("textDocument/semanticTokens/full", document.clone());
    let data = tokens["data"].as_array().expect("tokens are a list");
    assert!(data.len() > 100 && data.len().is_multiple_of(5));

    let symbols = server.request("textDocument/documentSymbol", document.clone());
    assert_eq!(symbols[0]["name"], "fast");

    let mut params = document;
    params["options"] = json!({ "tabSize": 4, "insertSpaces": true });
    let edits = server.request("textDocument/formatting", params);
    assert!(!edits.as_array().expect("edits are a list").is_empty());

    let name = server.request("textDocument/prepareRename", at("time.t", 1));
    assert_eq!(name["placeholder"], "time");
    let mut params = at("time.t", 1);
    params["newName"] = json!("age");
    let edit = server.request("textDocument/rename", params.clone());
    let changes = &edit["documentChanges"][0];
    assert_eq!(changes["textDocument"]["version"], 3);
    assert_eq!(changes["edits"].as_array().map(Vec::len), Some(2));
    params["newName"] = json!("view");
    let error = server
        .try_request("textDocument/rename", params)
        .expect_err("name is taken");
    assert_eq!(error["message"], "[rename error]: Duplicate block view");

    assert_eq!(server.finish(), Some(0));
    // Nothing was written.
    assert_eq!(directory.read(graph), text);
}

fn server_uri(directory: &Directory, path: &str) -> String {
    directory.uri(path)
}

#[test]
fn unsaved_documents_of_a_project_count_together() {
    let directory = flat();
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    let graph = directory.read("top.nfgraph");
    // The project on disk has no schedule `slow`, and no peripheral `other`.
    let changed = graph.replace("port=ser", "port=other");
    server.open("top.nfgraph", 1, &changed);
    let published = server.diagnostics("top.nfgraph", Some(1));
    assert_eq!(codes(&published).len(), 1, "{published}");
    let hardware = directory.read("flat.nfhw").replace("ser", "other");
    server.open("flat.nfhw", 1, &hardware);
    assert_eq!(codes(&server.diagnostics("flat.nfhw", Some(1))), [""; 0]);
    server.wait_until("top.nfgraph", |d| codes(d).is_empty());
    // A file that is not open has findings, which go with their cause.
    let project = directory.read("flat.nfproj");
    server.close("flat.nfhw");
    let published = server.wait_until("top.nfgraph", |d| !codes(d).is_empty());
    assert_eq!(published["version"], 1);
    server.open("flat.nfproj", 1, &project.replace("a.nfvars", "b.nfvars"));
    let published = server.diagnostics("flat.nfproj", Some(1));
    assert!(!codes(&published).is_empty());
    server.close("flat.nfproj");
    server.wait_until("flat.nfproj", |d| codes(d).is_empty());
    assert_eq!(server.finish(), Some(0));
}

#[test]
fn changes_on_disk_and_settings_count_after_a_notification() {
    let directory = flat();
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    let text = "begin a 0.1\nmod - servo x\nend a\n";
    directory.write("../other/a.nfnet", text.as_bytes());
    let uri = directory.uri("../other/a.nfnet");
    let document =
        json!({ "uri": uri, "languageId": "nodeflight-netlist", "version": 1, "text": text });
    server.notify("textDocument/didOpen", json!({ "textDocument": document }));
    // Without a catalog, the module is not checked.
    assert_eq!(
        codes(&server.diagnostics("../other/a.nfnet", Some(1))),
        [""; 0]
    );
    let settings = json!({ "settings": { "nodeflight": { "catalog": "catalog" } } });
    server.notify("workspace/didChangeConfiguration", settings);
    server.wait_until("../other/a.nfnet", |d| codes(d) == ["config error"]);

    let graph = directory.read("top.nfgraph");
    server.open("top.nfgraph", 1, &graph);
    assert_eq!(codes(&server.diagnostics("top.nfgraph", Some(1))), [""; 0]);
    directory.write("flat.nfhw", b"nodeflight-hw version=1\n");
    let change = json!({ "uri": directory.uri("flat.nfhw"), "type": 2 });
    server.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [change] }),
    );
    server.wait_until("top.nfgraph", |d| !codes(d).is_empty());
    assert_eq!(server.finish(), Some(0));
}

#[test]
fn rapid_changes_give_the_result_of_the_last() {
    let directory = flat();
    let graph = "top.nfgraph";
    let base = directory.read(graph);
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    let mut text = base.clone();
    server.open(graph, 0, &text);
    let mut random = Random(0x1234_5678_9abc_def1);
    let pieces = ["x", "𝄞", "\n", "{", "}", "\"", "schedule a\n", "ä b"];
    let mut version = 0;
    for _ in 0..60 {
        version += 1;
        let mut ends = [0; 2].map(|_| random.next(text.len() + 1));
        ends.sort_unstable();
        let [start, end] = ends.map(|mut offset| {
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        });
        let end = if end - start > 20 { start } else { end };
        let piece = pieces[random.next(pieces.len())];
        let position = |offset: usize| position_of(&text, "", offset);
        let range = json!({ "start": position(start), "end": position(end) });
        server.change(graph, version, json!([{ "range": range, "text": piece }]));
        // A request that a change overtakes has an error or an answer.
        let document = json!({ "textDocument": { "uri": directory.uri(graph) } });
        let id = server.send("textDocument/semanticTokens/full", document);
        if version % 7 == 0 {
            server.notify("$/cancelRequest", json!({ "id": id }));
        }
        text.replace_range(start..end, piece);
    }
    let last = server.diagnostics(graph, Some(version));
    let document = json!({ "textDocument": { "uri": directory.uri(graph) } });
    let tokens = server.request("textDocument/semanticTokens/full", document.clone());

    // No result of an earlier version follows, and the text is that of a
    // client that sends it as a whole.
    let mut fresh = Server::start(&directory);
    fresh.initialize(json!({}));
    fresh.open(graph, version, &text);
    let expected = fresh.diagnostics(graph, Some(version));
    assert_eq!(last["diagnostics"], expected["diagnostics"]);
    assert_eq!(
        tokens,
        fresh.request("textDocument/semanticTokens/full", document)
    );
    server.settle(Duration::from_millis(400));
    let versions = server.versions(graph);
    assert!(versions.is_sorted(), "{versions:?}");
    assert_eq!(server.last_diagnostics(graph), last);
    assert_eq!(server.finish(), Some(0));
    assert_eq!(fresh.finish(), Some(0));
}

#[test]
fn bad_input_does_not_stop_the_server() {
    let directory = flat();
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    let graph = "top.nfgraph";
    server.open(graph, 1, &directory.read(graph));
    let position = json!({ "line": u32::MAX, "character": u32::MAX });
    for uri in [
        directory.uri(graph),
        directory.uri("missing.nfgraph"),
        "untitled:Untitled-1".to_owned(),
        "http://example.com/a.nfgraph".to_owned(),
    ] {
        let params = json!({ "textDocument": { "uri": uri }, "position": position });
        server.request("textDocument/hover", params.clone());
        server.request("textDocument/definition", params.clone());
        server.request("textDocument/completion", params);
    }
    // A change of a document that is not open, and of one outside of its text.
    server.change("missing.nfgraph", 4, json!([{ "text": "a" }]));
    let range = json!({ "start": position, "end": { "line": 0, "character": 0 } });
    server.change(graph, 2, json!([{ "range": range, "text": "x" }]));
    assert!(!codes(&server.diagnostics(graph, Some(2))).is_empty());
    let error = server.try_request("textDocument/hover", json!({ "line": 1 }));
    assert_eq!(error.expect_err("parameters are invalid")["code"], -32602);
    let error = server.try_request("nodeflight/unknown", json!({}));
    assert_eq!(error.expect_err("method is unknown")["code"], -32601);
    assert_eq!(server.finish(), Some(0));
}

#[test]
fn the_exit_code_tells_whether_a_shutdown_came_first() {
    let directory = flat();
    // `exit` without `shutdown`, while the client keeps the stream open.
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    server.notify("exit", Value::Null);
    assert_eq!(server.wait(), Some(1));
    // Messages after `exit`.
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    server.request("shutdown", Value::Null);
    server.notify("exit", Value::Null);
    server.notify("initialized", json!({}));
    assert_eq!(server.wait(), Some(0));
    // The client goes away.
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    server.disconnect();
    assert_eq!(server.wait(), Some(1));
}

#[test]
fn the_client_is_asked_for_settings_and_files() {
    let directory = flat();
    let mut server = Server::start(&directory);
    server.initialize(json!({
        "workspace": {
            "configuration": true,
            "didChangeWatchedFiles": { "dynamicRegistration": true },
            "inlayHint": { "refreshSupport": true },
        },
    }));
    let configuration = server.expect_request("workspace/configuration");
    assert_eq!(configuration["params"]["items"][0]["section"], "nodeflight");
    server.respond(&configuration, json!([{ "catalog": "catalog" }]));
    let registration = server.expect_request("client/registerCapability");
    let registration = &registration["params"]["registrations"][0];
    assert_eq!(registration["method"], "workspace/didChangeWatchedFiles");
    server.expect_request("workspace/inlayHint/refresh");
    // The answers that are missing do not keep the server alive.
    assert_eq!(server.finish(), Some(0));
}

#[test]
fn arguments_are_checked() {
    let run = |argument: &str| {
        let program = PathBuf::from(env!("CARGO_BIN_EXE_nflsp"));
        let output = std::process::Command::new(program).arg(argument).output();
        output.expect("nflsp starts")
    };
    let version = run("--version");
    assert!(version.status.success());
    assert_eq!(
        version.stdout,
        format!("nflsp {}\n", env!("CARGO_PKG_VERSION")).into_bytes()
    );
    assert!(run("--help").stdout.starts_with(b"Language server"));
    let unknown = run("--port");
    assert_eq!(unknown.status.code(), Some(2));
    assert_eq!(
        unknown.stderr,
        b"[usage error]: Unknown argument `--port`\n"
    );
    assert!(fs::exists(env!("CARGO_BIN_EXE_nflsp")).expect("program is there"));
}

#[test]
fn a_changed_execution_order_is_shown() {
    let directory = flat();
    let graph = "top.nfgraph";
    let mut text = directory.read(graph);
    text += "block aa module=elapsed { at 0 0; arg s=fast; }\n";
    text += "block bb module=elapsed { at 0 0; arg s=fast; }\n";
    let mut server = Server::start(&directory);
    server.initialize(json!({}));
    server.open(graph, 1, &text);
    let params = json!({
        "textDocument": { "uri": server_uri(&directory, graph) },
        "position": position_of(&text, "block aa", 6),
        "newName": "zz",
    });
    let edit = server.request("textDocument/rename", params);
    assert!(edit["documentChanges"].is_array(), "{edit}");
    let shown = server.expect_request("window/showMessage");
    assert_eq!(shown["params"]["type"], 2);
    assert_eq!(
        shown["params"]["message"],
        "[rename warning]: Changed execution order of schedule fast in flat.nfproj"
    );
    assert_eq!(server.finish(), Some(0));
}
