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

//! Client of the server on a port, on a plain connection.

// Every test program compiles the module and uses a part of it.
#![allow(dead_code)]

use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

/// Answer to a request.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    /// Lines with lowercase names.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(own, _)| own == name);
        found.next().map(|(_, value)| value.as_str())
    }

    /// Returns the last message of the protocol in the body.
    #[track_caller]
    pub fn message(&self) -> Value {
        let data = self
            .body
            .lines()
            .filter_map(|line| line.strip_prefix("data:"));
        let mut messages = data.filter_map(|data| serde_json::from_str(data.trim()).ok());
        let last = messages.next_back();
        last.unwrap_or_else(|| panic!("no message in {self:?}"))
    }
}

/// Sends a request with the given headers, and reads the answer to its end.
pub fn send(
    address: SocketAddr,
    line: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> io::Result<Reply> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut head = format!("{line} HTTP/1.1\r\nConnection: close\r\n");
    for (name, value) in headers {
        head += &format!("{name}: {value}\r\n");
    }
    stream.write_all(format!("{head}\r\n").as_bytes())?;
    // A server that refuses the headers does not read the body.
    let _ = stream.write_all(body.as_bytes());
    let mut bytes = Vec::new();
    let read = stream.read_to_end(&mut bytes);
    if bytes.is_empty() {
        read?;
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    parse(&bytes).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn parse(bytes: &[u8]) -> Option<Reply> {
    let end = bytes.windows(4).position(|part| part == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&bytes[..end]).ok()?;
    let mut lines = head.lines();
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let headers = lines.filter_map(|line| line.split_once(": "));
    let headers = headers.map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()));
    let mut reply = Reply {
        status,
        headers: headers.collect(),
        body: String::new(),
    };
    let body = &bytes[end + 4..];
    let is_chunked = reply.header("transfer-encoding") == Some("chunked");
    let body = if is_chunked {
        dechunk(body)?
    } else {
        body.to_vec()
    };
    reply.body = String::from_utf8(body).ok()?;
    Some(reply)
}

/// Joins the chunks of a body. One that is cut off ends with the last whole chunk.
fn dechunk(mut bytes: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(end) = bytes.windows(2).position(|part| part == b"\r\n") {
        let size = std::str::from_utf8(&bytes[..end]).ok()?;
        let size = usize::from_str_radix(size, 16).ok()?;
        let Some(chunk) = bytes.get(end + 2..end + 2 + size) else {
            break;
        };
        if size == 0 {
            break;
        }
        body.extend_from_slice(chunk);
        bytes = bytes.get(end + 4 + size..)?;
    }
    Some(body)
}

/// Client with a session.
#[derive(Debug, Clone)]
pub struct Client {
    pub address: SocketAddr,
    pub token: String,
    pub session: Option<String>,
}

impl Client {
    pub fn new(address: SocketAddr, token: &str) -> Self {
        Self {
            address,
            token: token.to_owned(),
            session: None,
        }
    }

    /// Sends a message.
    pub fn post(&self, message: &Value) -> io::Result<Reply> {
        let body = message.to_string();
        let host = self.address.to_string();
        let (length, token) = (body.len().to_string(), format!("Bearer {}", self.token));
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Authorization", &token),
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
            ("Content-Length", &length),
        ];
        if let Some(session) = &self.session {
            headers.push(("Mcp-Session-Id", session));
            headers.push(("MCP-Protocol-Version", "2025-06-18"));
        }
        send(self.address, "POST /mcp", &headers, &body)
    }

    /// Begins a session. Returns the answer of the server to the first message.
    pub fn open(&mut self) -> io::Result<Reply> {
        let reply = self.post(&json!({
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "0"},
            },
        }))?;
        if let Some(session) = reply.header("mcp-session-id") {
            self.session = Some(session.to_owned());
            self.post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        }
        Ok(reply)
    }

    /// Calls a tool and returns its result, with all blocks. The error is one of the
    /// connection.
    pub fn result(&self, tool: &str, arguments: &Value) -> io::Result<Value> {
        // The server tells the calls of a session that run at once apart by their numbers.
        static CALLS: AtomicU64 = AtomicU64::new(1);
        let id = CALLS.fetch_add(1, Ordering::Relaxed);
        let reply = self.post(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        }))?;
        if reply.status != 200 {
            let text = format!("status {}: {}", reply.status, reply.body);
            return Err(io::Error::other(text));
        }
        if !reply.body.contains("\"result\"") {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(reply.message()["result"].clone())
    }

    /// Calls a tool. The outer error is one of the connection, the inner one the text of
    /// the tool.
    pub fn call(&self, tool: &str, arguments: &Value) -> io::Result<Result<String, String>> {
        let result = self.result(tool, arguments)?;
        let blocks = result["content"].as_array().cloned().unwrap_or_default();
        let text: String = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
        Ok(if result["isError"] == true {
            Err(text)
        } else {
            Ok(text)
        })
    }

    /// Calls a tool and reads its answer.
    #[track_caller]
    pub fn json(&self, tool: &str, arguments: &Value) -> Value {
        let answer = self.call(tool, arguments).expect("server answers");
        let text = answer.expect("call has an answer");
        serde_json::from_str(&text).expect("answer is JSON")
    }
}
