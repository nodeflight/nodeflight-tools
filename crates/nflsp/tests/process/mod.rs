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

//! Client of a server process, and files for it.

// Every test binary compiles this file and uses a part of it.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Limit for an answer, far above the time that one takes.
const PATIENCE: Duration = Duration::from_secs(60);

/// Directory that exists as long as the value.
pub struct Directory {
    base: PathBuf,
    root: PathBuf,
}

impl Directory {
    pub fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}-{count}", std::process::id());
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        // A path that a URI has to escape.
        let root = base.join("work space ä");
        fs::create_dir_all(&root).expect("directory can be created");
        Self { base, root }
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    pub fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.resolve(path);
        fs::create_dir_all(path.parent().expect("file has a directory")).expect("is writable");
        fs::write(path, bytes).expect("file is writable");
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.resolve(path)).expect("file is readable")
    }

    fn resolve(&self, path: &str) -> PathBuf {
        match path.strip_prefix("../") {
            Some(path) => self.base.join(path),
            None => self.root.join(path),
        }
    }

    pub fn uri(&self, path: &str) -> String {
        let path = self.resolve(path);
        let uri = tower_lsp::lsp_types::Url::from_file_path(path);
        uri.expect("path is absolute").into()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // The directory of the tests is a part of the build output.
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// Returns the position `inside` bytes after the start of `pattern`.
pub fn position_of(text: &str, pattern: &str, inside: usize) -> Value {
    let offset = text.find(pattern).expect("text has the pattern") + inside;
    let before = &text[..offset];
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    let line = before.matches('\n').count();
    json!({ "line": line, "character": before[start..].encode_utf16().count() })
}

/// Server process with its client.
pub struct Server {
    child: Child,
    input: Option<ChildStdin>,
    messages: Receiver<Value>,
    /// Messages that no one has asked for yet.
    pending: VecDeque<Value>,
    /// Every `publishDiagnostics` so far.
    published: Vec<Value>,
    root: String,
    base: PathBuf,
    next_id: u64,
}

impl Server {
    pub fn start(directory: &Directory) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nflsp"))
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("nflsp starts");
        let output = child.stdout.take().expect("stdout is piped");
        let (sender, messages) = channel();
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Some(message) = read(&mut output) {
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        Self {
            input: child.stdin.take(),
            child,
            messages,
            pending: VecDeque::new(),
            published: Vec::new(),
            root: directory.uri(""),
            base: directory.base.clone(),
            next_id: 0,
        }
    }

    fn write(&mut self, message: &Value) {
        let text = message.to_string();
        if let Some(input) = &mut self.input {
            let sent = write!(input, "Content-Length: {}\r\n\r\n{text}", text.len());
            // After `exit` the server can be gone.
            let _ = sent.and_then(|()| input.flush());
        }
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        let mut message = json!({ "jsonrpc": "2.0", "method": method });
        if !params.is_null() {
            message["params"] = params;
        }
        self.write(&message);
    }

    /// Sends a request and returns its ID.
    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next_id += 1;
        let mut message = json!({ "jsonrpc": "2.0", "id": self.next_id, "method": method });
        if !params.is_null() {
            message["params"] = params;
        }
        self.write(&message);
        self.next_id
    }

    /// Returns the first message that `is_wanted` accepts.
    fn receive(&mut self, what: &str, is_wanted: impl Fn(&Value) -> bool) -> Value {
        if let Some(index) = self.pending.iter().position(&is_wanted) {
            return self.pending.remove(index).expect("message is pending");
        }
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let message = self.messages.recv_timeout(left);
            let message = message.unwrap_or_else(|error| panic!("no {what}: {error}"));
            self.note(&message);
            if is_wanted(&message) {
                return message;
            }
            self.pending.push_back(message);
        }
    }

    fn note(&mut self, message: &Value) {
        if message["method"] == "textDocument/publishDiagnostics" {
            self.published.push(message["params"].clone());
        }
    }

    /// Sends a request and waits for its result or its error.
    pub fn try_request(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.send(method, params);
        let mut answer = self.receive(method, |m| m["id"] == id && m.get("method").is_none());
        match answer.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(answer["result"].take()),
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let result = self.try_request(method, params);
        result.unwrap_or_else(|error| panic!("{method}: {error}"))
    }

    /// Waits for a request of the server.
    pub fn expect_request(&mut self, method: &str) -> Value {
        self.receive(method, |message| message["method"] == method)
    }

    pub fn respond(&mut self, request: &Value, result: Value) {
        let id = request["id"].clone();
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Starts the session and returns the capabilities of the server.
    pub fn initialize(&mut self, mut capabilities: Value) -> Value {
        capabilities["workspace"]["workspaceEdit"] = json!({ "documentChanges": true });
        let folder = json!({ "uri": self.root, "name": "test" });
        let mut result = self.request(
            "initialize",
            json!({ "processId": null, "capabilities": capabilities, "workspaceFolders": [folder] }),
        );
        self.notify("initialized", json!({}));
        result["capabilities"].take()
    }

    fn uri(&self, path: &str) -> String {
        let base = Directory {
            base: self.base.clone(),
            root: self.base.join("work space ä"),
        };
        let uri = base.uri(path);
        // The files belong to the caller.
        std::mem::forget(base);
        uri
    }

    pub fn open(&mut self, path: &str, version: i32, text: &str) {
        let uri = self.uri(path);
        let document =
            json!({ "uri": uri, "languageId": "nodeflight-kdl", "version": version, "text": text });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
    }

    pub fn change(&mut self, path: &str, version: i32, changes: Value) {
        let document = json!({ "uri": self.uri(path), "version": version });
        let params = json!({ "textDocument": document, "contentChanges": changes });
        self.notify("textDocument/didChange", params);
    }

    pub fn close(&mut self, path: &str) {
        let document = json!({ "uri": self.uri(path) });
        self.notify("textDocument/didClose", json!({ "textDocument": document }));
    }

    /// Waits for the diagnostics of a version of a file.
    pub fn diagnostics(&mut self, path: &str, version: Option<i32>) -> Value {
        self.wait_until(path, |d| d["version"] == json!(version))
    }

    /// Waits until the last diagnostics of a file fulfil a condition.
    pub fn wait_until(&mut self, path: &str, is_done: impl Fn(&Value) -> bool) -> Value {
        let uri = self.uri(path);
        let end = Instant::now() + PATIENCE;
        loop {
            let last = self.published.iter().rfind(|d| d["uri"] == uri);
            if let Some(last) = last.filter(|last| is_done(last)) {
                return last.clone();
            }
            let left = end.saturating_duration_since(Instant::now());
            let message = self.messages.recv_timeout(left);
            let message = message.unwrap_or_else(|error| panic!("no diagnostics: {error}"));
            self.note(&message);
            self.pending.push_back(message);
        }
    }

    pub fn last_diagnostics(&mut self, path: &str) -> Value {
        self.settle(Duration::ZERO);
        let uri = self.uri(path);
        let last = self.published.iter().rfind(|d| d["uri"] == uri);
        last.expect("file has diagnostics").clone()
    }

    /// Returns the versions of a file for which diagnostics came, in order.
    pub fn versions(&self, path: &str) -> Vec<i64> {
        let uri = self.uri(path);
        let of_file = self.published.iter().filter(|d| d["uri"] == uri);
        of_file.filter_map(|d| d["version"].as_i64()).collect()
    }

    /// Takes the messages of a time.
    pub fn settle(&mut self, time: Duration) {
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left) {
                Ok(message) => {
                    self.note(&message);
                    self.pending.push_back(message);
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Closes the input of the server.
    pub fn disconnect(&mut self) {
        self.input = None;
    }

    /// Waits for the end of the process and returns its exit code. The input
    /// stays open.
    pub fn wait(&mut self) -> Option<i32> {
        let end = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.child.try_wait().expect("process can be awaited") {
                return status.code();
            }
            assert!(Instant::now() < end, "server does not end");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ends the session as the protocol asks for.
    pub fn finish(&mut self) -> Option<i32> {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        self.wait()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // After a failed test the process is still there.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reads one message; `None` at the end of the output.
fn read(output: &mut impl BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if output.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.parse().expect("length is a number");
        }
    }
    let mut body = vec![0; length];
    output.read_exact(&mut body).ok()?;
    Some(serde_json::from_slice(&body).expect("message is JSON"))
}
