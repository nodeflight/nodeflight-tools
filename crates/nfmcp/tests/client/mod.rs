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
//! Project on the disk, and a client of the real `nfmcp`.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

#[path = "../../../nf-core/tests/common/mod.rs"]
pub mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{JoinHandle, spawn};
use std::time::Duration;

use nf_core::compile::{Compiled, compile};
use nf_core::model::{LoadedProject, SourceFile};
use nf_core::netlist::Directory;
use serde_json::{Value, json};

use common::projects;
pub use common::projects::Files;

pub const NAME: &str = "bench-lib.nfproj";
pub const GRAPH: &str = "system.nfgraph";

/// Longest time for an answer. It ends a test of a server that hangs.
const PATIENCE: Duration = Duration::from_secs(60);

/// Directory with the files of a project, removed at the end of the test.
pub struct Project(PathBuf);

impl Project {
    /// Writes `bench-lib` with the `ai` node `ai`.
    pub fn new(name: &str, ai: &str) -> Self {
        Self::with(name, ai, projects::project("bench-lib"))
    }

    pub fn with(name: &str, ai: &str, mut files: Files) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-{name}"));
        if root.exists() {
            fs::remove_dir_all(&root).expect("old directory can go");
        }
        let text = files.get_mut(NAME).expect("project file exists");
        let lines = String::from_utf8(text.clone()).expect("project file is UTF-8");
        let end = lines.find("\nai ").expect("project has an ai node") + 1;
        *text = format!("{}{ai}\n", &lines[..end]).into_bytes();
        let project = Self(root);
        for (path, bytes) in files {
            let path = project.path(&path);
            let parent = path.parent().expect("file has a directory");
            fs::create_dir_all(parent).expect("directory is new");
            fs::write(path, bytes).expect("file is new");
        }
        project
    }

    pub fn root(&self) -> &Path {
        &self.0
    }

    /// Returns the path of a file of the project, which is a directory deeper,
    /// so that `..` is a place of the test as well.
    pub fn path(&self, path: &str) -> PathBuf {
        self.0.join("project").join(path)
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).expect("file is readable")
    }

    pub fn edit(&self, path: &str, from: &str, to: &str) {
        let text = self.read(path);
        assert!(text.contains(from), "{text}");
        fs::write(self.path(path), text.replace(from, to)).expect("file is writable");
    }

    /// Returns every file of the test by its path.
    pub fn tree(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn add(directory: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(directory).expect("directory is readable") {
                let path = entry.expect("entry is readable").path();
                if path.is_dir() {
                    add(&path, files);
                } else {
                    let bytes = fs::read(&path).expect("file is readable");
                    files.insert(path, bytes);
                }
            }
        }
        let mut files = BTreeMap::new();
        add(&self.0, &mut files);
        files
    }

    /// Compiles the files on the disk.
    pub fn compile(&self) -> Compiled {
        let file = SourceFile {
            name: NAME.to_owned(),
            bytes: self.read(NAME).into_bytes(),
        };
        let project = LoadedProject::load(file, &Directory(self.path("")));
        let project = project.unwrap_or_else(|e| panic!("{:?}", projects::texts(&e)));
        compile(&project).unwrap_or_else(|e| panic!("{:?}", projects::texts(&e)))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Client on the pipes of a server.
pub struct Client {
    server: Child,
    stdin: Option<ChildStdin>,
    /// Lines of stdout.
    lines: Receiver<String>,
    stderr: Option<JoinHandle<String>>,
    id: u64,
}

impl Client {
    /// Starts a server and opens a session.
    pub fn new(project: &Project, access: &str) -> Self {
        let mut client = Self::start(project, access);
        let answer = client.request(
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"},
            }),
        );
        assert_eq!(answer["result"]["serverInfo"]["name"], "nfmcp");
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
        client
    }

    /// Starts a server without a session.
    pub fn start(project: &Project, access: &str) -> Self {
        let mut server = Command::new(env!("CARGO_BIN_EXE_nfmcp"))
            .args(["--access", access])
            .arg(project.path(NAME))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("nfmcp starts");
        let stdout = server.stdout.take().expect("stdout is a pipe");
        let (sender, lines) = channel();
        spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line.expect("stdout is UTF-8")).is_err() {
                    break;
                }
            }
        });
        let mut stderr = server.stderr.take().expect("stderr is a pipe");
        let stderr = spawn(move || {
            let mut text = String::new();
            stderr.read_to_string(&mut text).expect("stderr is UTF-8");
            text
        });
        Self {
            stdin: server.stdin.take(),
            server,
            lines,
            stderr: Some(stderr),
            id: 0,
        }
    }

    pub fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{line}").expect("server reads");
    }

    /// Reads the next message. Stdout has nothing else.
    pub fn receive(&mut self) -> Value {
        let line = self.lines.recv_timeout(PATIENCE).expect("server answers");
        let message: Value = serde_json::from_str(&line).expect("line is JSON");
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        message
    }

    pub fn request(&mut self, method: &str, params: &Value) -> Value {
        self.id += 1;
        let id = self.id;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send(&request.to_string());
        let answer = self.receive();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    pub fn tools(&mut self) -> Vec<Value> {
        let answer = self.request("tools/list", &json!({}));
        let tools = answer["result"]["tools"].as_array();
        tools.expect("answer has tools").clone()
    }

    /// Calls a tool. Returns the texts of the answer, or the text of the error.
    pub fn call(&mut self, tool: &str, arguments: &Value) -> Result<Vec<String>, String> {
        let params = json!({"name": tool, "arguments": arguments});
        let answer = self.request("tools/call", &params);
        let result = &answer["result"];
        let blocks = result["content"].as_array();
        let blocks = blocks.unwrap_or_else(|| panic!("{tool}: {answer}")).iter();
        let texts = blocks.map(|block| block["text"].as_str().expect("block is text").to_owned());
        let mut texts: Vec<String> = texts.collect();
        if result["isError"] == true {
            assert_eq!(texts.len(), 1, "{texts:?}");
            let error = texts.remove(0);
            let is_error = error.starts_with('[') && error.contains(" error]: ");
            assert!(is_error && !error.ends_with('.'), "{error}");
            return Err(error);
        }
        Ok(texts)
    }

    /// Calls a tool that answers in JSON.
    #[track_caller]
    pub fn ask(&mut self, tool: &str, arguments: &Value) -> Value {
        let texts = self.call(tool, arguments);
        let texts = texts.unwrap_or_else(|error| panic!("{tool} {arguments}: {error}"));
        serde_json::from_str(&texts[0]).expect("answer is JSON")
    }

    /// Applies commands. Returns the answer or the error.
    pub fn apply(&mut self, commands: &Value, revision: &Value) -> Result<Value, String> {
        let arguments = json!({"label": "Test", "commands": commands, "revision": revision});
        let texts = self.call("apply_commands", &arguments)?;
        Ok(serde_json::from_str(&texts[0]).expect("answer is JSON"))
    }

    /// Reads the revision of each file that commands can be about.
    pub fn revisions(&mut self) -> Value {
        let mut all = serde_json::Map::new();
        for tool in ["get_project", "get_graph", "get_params", "get_peripherals"] {
            let answer = self.ask(tool, &json!({}));
            let revisions = answer["revision"].as_object().into_iter().flatten();
            all.extend(revisions.map(|(path, revision)| (path.clone(), revision.clone())));
        }
        all.into()
    }

    /// Ends the session. Returns the exit code and stderr.
    pub fn close(mut self) -> (Option<i32>, String) {
        drop(self.stdin.take());
        let left = self.lines.recv_timeout(PATIENCE);
        assert!(left.is_err(), "{left:?}");
        let status = self.server.wait().expect("server ends");
        let stderr = self.stderr.take().expect("server ends once");
        (status.code(), stderr.join().expect("stderr is read"))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Nothing is left to kill after `close`.
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}
