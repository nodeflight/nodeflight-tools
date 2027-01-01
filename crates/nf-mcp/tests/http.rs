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

//! The server on a port, asked by a plain connection.

#[path = "../../nf-core/tests/common/mod.rs"]
mod common;

mod client;

use std::convert::Infallible;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use client::{Client, Reply, send};
use common::projects::{self, Files};
use nf_app::{Access, Workspace};
use nf_mcp::http::{HttpServer, MAX_BODY, MAX_SESSIONS, StartError, Token};
use nf_mcp::{
    DeviceAnswer, DeviceError, DeviceQuestion, EditError, Editor, Held, Host, Panel, PendingValues,
    Picture, PictureError, Question, Server, Sight, Target, Unavailable, ValuesQuestion, ViewError,
};
use serde_json::json;

/// Project in the memory of the program.
struct Memory(Workspace<Files>);

impl Host for Memory {
    type Storage = Files;

    fn read<T>(&mut self, visit: impl FnOnce(&Workspace<Files>) -> T) -> Result<T, Unavailable> {
        Ok(visit(&self.0))
    }

    fn edit<T, E>(
        &mut self,
        edit: impl Fn(&mut Workspace<Files>) -> Result<T, E>,
    ) -> Result<T, EditError<E>> {
        edit(&mut self.0).map_err(EditError::Refused)
    }
}

/// Window without content.
impl Editor for Memory {
    fn sight<T>(
        &mut self,
        visit: impl FnOnce(&Workspace<Files>, &Sight) -> T,
    ) -> Result<T, Unavailable> {
        Ok(visit(&self.0, &Sight::default()))
    }

    fn show<E>(
        &mut self,
        _find: impl Fn(&Workspace<Files>) -> Result<Target, E>,
    ) -> Result<(), ViewError<E>> {
        Err(ViewError::Silent)
    }

    fn set_panel(&mut self, _panel: Panel, _is_open: bool) -> Result<(), ViewError<Infallible>> {
        Err(ViewError::Silent)
    }

    fn ask<E>(
        &mut self,
        _find: impl Fn(&Workspace<Files>) -> Result<Question, E>,
    ) -> Result<(), EditError<E>> {
        Err(EditError::Held(Held::Silent))
    }

    /// Stands for a fault of the program.
    fn screenshot(&mut self) -> Result<Picture, PictureError> {
        panic!("fault of the test");
    }

    fn read_device(&mut self, _question: DeviceQuestion) -> Result<DeviceAnswer, DeviceError> {
        Err(DeviceError::Silent)
    }

    fn begin_values(&mut self, _question: ValuesQuestion) -> Result<PendingValues, DeviceError> {
        Err(DeviceError::Silent)
    }
}

/// Text of a token.
fn secret(digit: char) -> String {
    digit.to_string().repeat(64)
}

struct Running {
    server: HttpServer,
    address: SocketAddr,
    /// Token that the server takes.
    token: Arc<Mutex<Option<String>>>,
}

fn start_at(port: u16) -> Result<Running, StartError> {
    let mut files = projects::project("bench-lib");
    projects::edit(
        &mut files,
        "bench-lib.nfproj",
        "default=read",
        "default=edit",
    );
    let workspace = Workspace::open(files, "bench-lib.nfproj");
    let mut workspace = workspace.expect("project opens");
    workspace.set_ai_consent(Some(Access::Edit));
    let token = Arc::new(Mutex::new(Some(secret('a'))));
    let given = token.clone();
    let given = move || Token::parse(given.lock().expect("no test panics here").as_ref()?);
    let (sender, started) = mpsc::channel();
    let started_at = move |result| sender.send(result).expect("test waits");
    let server = HttpServer::start(
        Server::of_editor(Memory(workspace)),
        port,
        given,
        started_at,
    )?;
    let address = started.recv().expect("server tells its start")?;
    Ok(Running {
        server,
        address,
        token,
    })
}

fn start() -> Running {
    start_at(0).expect("a port is free")
}

/// Sends a request that is right but for the given headers.
fn ask(address: SocketAddr, line: &str, changed: &[(&str, Option<&str>)]) -> Reply {
    let (host, token) = (address.to_string(), format!("Bearer {}", secret('a')));
    let mut headers = vec![
        ("Host", host.as_str()),
        ("Authorization", &token),
        ("Content-Type", "application/json"),
        ("Accept", "application/json, text/event-stream"),
    ];
    for (name, value) in changed {
        headers.retain(|(own, _)| own != name);
        headers.extend(value.map(|value| (*name, value)));
    }
    send(address, line, &headers, "").expect("server answers")
}

#[test]
fn a_session_reads_and_edits() {
    let running = start();
    assert!(running.address.ip().is_loopback());
    let mut client = Client::new(running.address, &secret('a'));
    let first = client.open().expect("server answers");
    let answer = &first.message()["result"];
    assert_eq!(answer["serverInfo"]["name"], "nfgui");
    let instructions = answer["instructions"].as_str().expect("server has some");
    assert!(
        instructions.contains("Your edits stay unsaved."),
        "{instructions}"
    );
    let graph = client.json("get_graph", &json!({"fields": ["block"]}));
    let edit = client.json(
        "apply_commands",
        &json!({
            "label": "Move low-pass",
            "commands": [{"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [1, 1]}],
            "revision": graph["revision"],
        }),
    );
    assert_eq!(edit["changed"], json!(["system.nfgraph"]));
    let steps = client.json("get_steps", &json!({}));
    assert_eq!(steps["undo"][0]["label"], "Move low-pass");
    let view = client.json("get_view", &json!({}));
    assert_eq!(view, json!({"open": [], "panel": [], "revision": {}}));
    // The next session finds the same project.
    let mut other = Client::new(running.address, &secret('a'));
    other.open().expect("server answers");
    assert_eq!(other.json("get_steps", &json!({})), steps);
}

#[test]
fn a_panic_in_a_tool_is_an_error_of_the_call() {
    let running = start();
    let mut client = Client::new(running.address, &secret('a'));
    client.open().expect("server answers");
    let before = client.json("get_graph", &json!({}));
    for _ in 0..2 {
        let answer = client.call("get_screenshot", &json!({}));
        let error = "[internal error]: Fault in tool, read the files again";
        assert_eq!(answer.expect("server answers"), Err(error.to_owned()));
    }
    assert_eq!(client.json("get_graph", &json!({})), before);
}

#[test]
fn a_request_without_the_token_is_refused() {
    let running = start();
    let bare = secret('a');
    let wrong = format!("Bearer {}", secret('b'));
    let basic = format!("Basic {}", secret('a'));
    for token in [
        None,
        Some(&wrong),
        Some(&basic),
        Some(&bare),
        Some(&"Bearer".to_owned()),
    ] {
        for line in [
            "POST /mcp",
            "GET /mcp",
            "DELETE /mcp",
            "OPTIONS /mcp",
            "GET /",
        ] {
            let changed = [("Authorization", token.map(String::as_str))];
            let reply = ask(running.address, line, &changed);
            assert_eq!(reply.status, 401, "{line} {token:?}");
            assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
            assert!(!format!("{reply:?}").contains(&secret('a')));
        }
    }
    let token = format!("Bearer {}", secret('a'));
    let host = running.address.to_string();
    let twice = [
        ("Host", &*host),
        ("Authorization", &token),
        ("Authorization", &token),
    ];
    let reply = send(running.address, "POST /mcp", &twice, "").expect("server answers");
    assert_eq!(reply.status, 401);
    assert_eq!(ask(running.address, "GET /", &[]).status, 404);
}

#[test]
fn the_present_token_counts() {
    let running = start();
    let mut client = Client::new(running.address, &secret('a'));
    client.open().expect("server answers");
    for token in [Some(secret('b')), None] {
        *running.token.lock().expect("no test panics here") = token;
        let error = client.call("get_project", &json!({}));
        let error = error.expect_err("token is old").to_string();
        assert!(error.starts_with("status 401"), "{error}");
    }
}

#[test]
fn foreign_hosts_and_origins_are_refused_before_the_token() {
    let running = start();
    let port = running.address.port();
    let own = format!("localhost:{port}");
    assert_eq!(
        ask(running.address, "GET /", &[("Host", Some(&own))]).status,
        404
    );
    let foreign = format!("example.org:{port}");
    for host in [
        None,
        Some(&*foreign),
        Some("127.0.0.1"),
        Some("127.0.0.1:1"),
    ] {
        let changed = [("Host", host), ("Authorization", None)];
        let reply = ask(running.address, "POST /mcp", &changed);
        // A request without a host is no valid one, and a library can refuse it.
        assert!([400, 403].contains(&reply.status), "{host:?} {reply:?}");
        assert_ne!(reply.header("www-authenticate"), Some("Bearer"));
    }
    // The host of the request line counts as well.
    let reply = ask(running.address, "GET http://example.org/", &[]);
    assert_eq!(reply.status, 403);
    for (origin, expected) in [
        ("http://localhost:3000", 404),
        ("http://127.0.0.1", 404),
        ("https://example.org", 403),
        ("http://localhost.example.org", 403),
        ("null", 403),
    ] {
        let reply = ask(running.address, "GET /", &[("Origin", Some(origin))]);
        assert_eq!(reply.status, expected, "{origin}");
        // A page that is let through cannot read the answer.
        assert_eq!(reply.header("access-control-allow-origin"), None);
    }
}

#[test]
fn a_large_body_is_refused() {
    let running = start();
    let client = Client::new(running.address, &secret('a'));
    let mut message = json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": {"a": ""}});
    message["params"]["a"] = "x".repeat(MAX_BODY).into();
    // The length is known before the body.
    let length = (MAX_BODY + 1).to_string();
    let changed = [("Content-Length", Some(&*length))];
    assert_eq!(ask(running.address, "POST /mcp", &changed).status, 413);
    // The server can close the connection while the rest is still on its way.
    match client.post(&message) {
        Ok(reply) => assert_eq!(reply.status, 413),
        Err(error) => assert_eq!(error.kind(), io::ErrorKind::ConnectionReset),
    }
    // Without the length, the server counts.
    let mut stream = TcpStream::connect(running.address).expect("server listens");
    let head = format!(
        "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nTransfer-Encoding: chunked\r\n\r\n",
        running.address,
        secret('a')
    );
    stream.write_all(head.as_bytes()).expect("server reads");
    let size = MAX_BODY + 1;
    let chunk = format!("{size:x}\r\n{}", "x".repeat(size));
    stream.write_all(chunk.as_bytes()).expect("server reads");
    let mut start = [0; 12];
    stream.read_exact(&mut start).expect("server answers");
    assert_eq!(&start, b"HTTP/1.1 413");
}

#[test]
fn the_number_of_sessions_is_limited() {
    let running = start();
    // Several at once do not get past the limit.
    let threads: Vec<_> = (0..MAX_SESSIONS + 4)
        .map(|_| {
            let mut client = Client::new(running.address, &secret('a'));
            std::thread::spawn(move || (client.open().expect("server answers").status, client))
        })
        .collect();
    let results = threads.into_iter().map(|t| t.join().expect("thread ends"));
    let (open, refused): (Vec<_>, Vec<_>) = results.partition(|(status, _)| *status == 200);
    assert_eq!(open.len(), MAX_SESSIONS);
    assert!(refused.iter().all(|(status, _)| *status == 503));
    // One that ends makes room.
    let session = open[0].1.session.clone().expect("session is open");
    let changed = [("Mcp-Session-Id", Some(&*session))];
    let status = ask(running.address, "DELETE /mcp", &changed).status;
    assert!((200..300).contains(&status), "{status}");
    let mut client = Client::new(running.address, &secret('a'));
    assert_eq!(client.open().expect("server answers").status, 200);
}

#[test]
fn a_server_that_ends_closes_its_sessions_and_its_port() {
    let running = start();
    let address = running.address;
    let mut client = Client::new(address, &secret('a'));
    client.open().expect("server answers");
    // The client listens for messages of the server, which never ends by itself.
    let session = client.session.clone().expect("session is open");
    let mut stream = TcpStream::connect(address).expect("server listens");
    let head = format!(
        "GET /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {}\r\nAccept: text/event-stream\r\nMcp-Session-Id: {session}\r\n\r\n",
        secret('a')
    );
    stream.write_all(head.as_bytes()).expect("server reads");
    let mut start = [0; 12];
    stream.read_exact(&mut start).expect("server answers");
    assert_eq!(&start, b"HTTP/1.1 200");
    let begin = Instant::now();
    drop(running.server);
    assert!(begin.elapsed() < Duration::from_millis(50));
    let wait = stream.set_read_timeout(Some(Duration::from_secs(5)));
    wait.expect("stream has a timeout");
    let end = stream.read_to_end(&mut Vec::new());
    // Not a timeout.
    assert!(end.is_ok() || end.is_err_and(|error| error.kind() == io::ErrorKind::ConnectionReset));
    assert!(client.call("get_project", &json!({})).is_err());
    // The next server gets the same port at once, and does not know the session.
    let _next = start_at(address.port()).expect("port is free");
    let error = client.call("get_project", &json!({}));
    let error = error.expect_err("session has ended").to_string();
    assert!(error.starts_with("status 404"), "{error}");
}

#[test]
fn a_port_in_use_is_an_error() {
    let other = TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let port = other.local_addr().expect("listener has an address").port();
    let error = start_at(port).err().expect("port is in use");
    assert_eq!(error, StartError::PortInUse(port));
    let text = format!("[io error]: Cannot listen, port {port} in use");
    assert_eq!(error.to_string(), text);
}
