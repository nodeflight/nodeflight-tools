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

//! Server on a port of the computer, for the project of a program with a window.
//!
//! Every program and every user of the computer reaches the port, and a web page does
//! through the browser. Each request therefore needs the [`Token`], and nothing of a request
//! is processed before these checks, in this order:
//!
//! | Part | Has to be | Else |
//! | - | - | - |
//! | `Host` | A name of the loopback interface with the port, against a web page whose name leads to this computer | 403 |
//! | `Origin` | Absent, or of the loopback interface | 403 |
//! | `Authorization` | `Bearer` with the token | 401 |
//!
//! The server has threads of its own. Dropping the [`HttpServer`] ends every session and
//! waits for nothing.

mod token;

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::thread;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, HOST, ORIGIN, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::serve::Listener;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

pub use token::Token;

use crate::host::Host;
use crate::server::Server;

/// Path of the server in its address.
pub const PATH: &str = "/mcp";
/// Bytes of the body of a request at most.
pub const MAX_BODY: usize = 1024 * 1024;
/// Sessions at the same time at most.
pub const MAX_SESSIONS: usize = 16;

/// Connections at the same time at most, so that no other user of the computer takes the
/// file descriptors of the program. A session has one or two.
const MAX_CONNECTIONS: usize = 64;
/// Time for the body of a request to arrive.
const BODY_TIME: Duration = Duration::from_secs(10);
/// Time without a request after which a session ends, unless the client listens.
const IDLE_TIME: Duration = Duration::from_secs(60 * 60);
/// Time for the port to become free. A server that ends gives it back a moment later.
const PORT_TIME: Duration = Duration::from_millis(500);
/// Time between two attempts to get the port.
const PORT_RETRY: Duration = Duration::from_millis(20);
/// Header with the identifier of the session.
const SESSION: HeaderName = HeaderName::from_static("mcp-session-id");

/// Reason why a server does not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    PortInUse(u16),
    /// Text of an error of the system.
    System(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PortInUse(port) => write!(f, "[io error]: Cannot listen, port {port} in use"),
            Self::System(reason) => write!(f, "[io error]: Cannot start server, {reason}"),
        }
    }
}

impl From<io::Error> for StartError {
    fn from(error: io::Error) -> Self {
        Self::System(error.to_string())
    }
}

/// Returns the address of a server for the configuration of a client.
pub fn url(address: SocketAddr) -> String {
    format!("http://{address}{PATH}")
}

/// Running server, which ends with the value.
#[derive(Debug)]
pub struct HttpServer(CancellationToken);

impl HttpServer {
    /// Starts a server on 127.0.0.1. The port 0 stands for any free one.
    ///
    /// `token` gives the present token for each request; without one, no client gets in.
    /// `started` gets the address, or the reason why there is no server.
    pub fn start<H: Host>(
        server: Server<H>,
        port: u16,
        token: impl Fn() -> Option<Token> + Send + Sync + 'static,
        started: impl FnOnce(Result<SocketAddr, StartError>) + Send + 'static,
    ) -> Result<Self, StartError> {
        let end = CancellationToken::new();
        let running = Self(end.clone());
        let thread = thread::Builder::new().name("clients".to_owned());
        thread.spawn(move || run(server, port, token, started, end))?;
        Ok(running)
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Serves until `end`.
fn run<H: Host>(
    server: Server<H>,
    port: u16,
    token: impl Fn() -> Option<Token> + Send + Sync + 'static,
    started: impl FnOnce(Result<SocketAddr, StartError>),
    end: CancellationToken,
) {
    // One worker: the calls take turns at the project anyway, and leave the other
    // processors to the window. This thread gives the port back while a call runs.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("client-calls")
        .enable_all()
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => return started(Err(error.into())),
    };
    runtime.block_on(async {
        let listener = match listen(port).await {
            Ok(listener) => listener,
            Err(error) => return started(Err(error)),
        };
        let address = match listener.local_addr() {
            Ok(address) => address,
            Err(error) => return started(Err(error.into())),
        };
        let site = Site::new(server, address.port(), token, &end);
        let router = Router::new()
            .fallback(answer::<H>)
            .with_state(Arc::new(site));
        let places = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        started(Ok(address));
        tokio::select! {
            () = end.cancelled() => {}
            _ = axum::serve(Door { listener, places }, router) => {}
        }
    });
    // A call that runs does not hold the thread up.
    runtime.shutdown_background();
}

async fn listen(port: u16) -> Result<TcpListener, StartError> {
    let last = Instant::now() + PORT_TIME;
    loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => return Ok(listener),
            Err(error) if error.kind() != io::ErrorKind::AddrInUse => return Err(error.into()),
            Err(_) if Instant::now() >= last => return Err(StartError::PortInUse(port)),
            Err(_) => sleep(PORT_RETRY).await,
        }
    }
}

/// Listener with a limited number of connections. The system keeps the others waiting.
struct Door {
    listener: TcpListener,
    places: Arc<Semaphore>,
}

/// Connection with its place among the others.
struct Connection {
    stream: TcpStream,
    _place: Option<OwnedSemaphorePermit>,
}

impl Listener for Door {
    type Io = Connection;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Connection, SocketAddr) {
        // Nobody closes the semaphore.
        let place = self.places.clone().acquire_owned().await.ok();
        let (stream, address) = Listener::accept(&mut self.listener).await;
        let connection = Connection {
            stream,
            _place: place,
        };
        (connection, address)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

impl AsyncRead for Connection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for Connection {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

/// What the requests share.
struct Site<H: Host> {
    port: u16,
    token: Box<dyn Fn() -> Option<Token> + Send + Sync>,
    service: StreamableHttpService<Server<H>, LocalSessionManager>,
    sessions: Arc<LocalSessionManager>,
    /// Lets one session begin after the other, so that each one counts the earlier ones.
    opening: Mutex<()>,
}

impl<H: Host> Site<H> {
    fn new(
        server: Server<H>,
        port: u16,
        token: impl Fn() -> Option<Token> + Send + Sync + 'static,
        end: &CancellationToken,
    ) -> Self {
        let mut sessions = LocalSessionManager::default();
        sessions.session_config.keep_alive = Some(IDLE_TIME);
        let sessions = Arc::new(sessions);
        let config = StreamableHttpServerConfig::default()
            .with_max_request_body_bytes(MAX_BODY)
            .with_cancellation_token(end.child_token());
        Self {
            port,
            token: Box::new(token),
            service: StreamableHttpService::new(
                move || Ok(server.clone()),
                sessions.clone(),
                config,
            ),
            sessions,
            opening: Mutex::new(()),
        }
    }

    /// Checks who sends a request.
    fn check(&self, request: &Request) -> Result<(), Refusal> {
        let headers = request.headers();
        let authority = request.uri().authority();
        let is_own = |host: &str| is_own_host(host, self.port);
        if !only(headers, &HOST).is_some_and(is_own)
            || authority.is_some_and(|authority| !is_own(authority.as_str()))
        {
            return Err(Refusal::Host);
        }
        if headers.contains_key(ORIGIN) && !only(headers, &ORIGIN).is_some_and(is_local_origin) {
            return Err(Refusal::Origin);
        }
        let given = only(headers, &AUTHORIZATION).and_then(bearer);
        let is_known = given
            .zip((self.token)())
            .is_some_and(|(a, b)| a.matches(&b));
        if is_known {
            Ok(())
        } else {
            Err(Refusal::Token)
        }
    }
}

/// Reason why a request goes no further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Host,
    Origin,
    Token,
    Path,
    Body,
    Slow,
    Sessions,
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let (status, text) = match self {
            Self::Host => (StatusCode::FORBIDDEN, "[access error]: Invalid host"),
            Self::Origin => (StatusCode::FORBIDDEN, "[access error]: Invalid origin"),
            Self::Token => (
                StatusCode::UNAUTHORIZED,
                "[access error]: Missing or invalid token",
            ),
            Self::Path => (
                StatusCode::NOT_FOUND,
                "[address error]: Unknown path, expected /mcp",
            ),
            Self::Body => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "[size error]: Request of more than 1048576 bytes",
            ),
            Self::Slow => (
                StatusCode::REQUEST_TIMEOUT,
                "[request error]: Incomplete request",
            ),
            Self::Sessions => (
                StatusCode::SERVICE_UNAVAILABLE,
                "[session error]: Cannot begin session, 16 others open",
            ),
        };
        let mut response = (status, text).into_response();
        if self == Self::Token {
            let scheme = HeaderValue::from_static("Bearer");
            response.headers_mut().insert(WWW_AUTHENTICATE, scheme);
        }
        response
    }
}

async fn answer<H: Host>(State(site): State<Arc<Site<H>>>, request: Request) -> Response {
    match process(&site, request).await {
        Ok(response) => response,
        Err(refusal) => refusal.into_response(),
    }
}

async fn process<H: Host>(site: &Site<H>, request: Request) -> Result<Response, Refusal> {
    site.check(&request)?;
    if request.uri().path() != PATH {
        return Err(Refusal::Path);
    }
    let (mut parts, body) = request.into_parts();
    // The library hands the headers on to the tools.
    parts.headers.remove(AUTHORIZATION);
    let length = only(&parts.headers, &CONTENT_LENGTH).and_then(|length| length.parse().ok());
    if length.is_some_and(|length: u64| length > MAX_BODY as u64) {
        return Err(Refusal::Body);
    }
    let body = timeout(BODY_TIME, to_bytes(body, MAX_BODY)).await;
    // The other error is a lost connection, which gets no answer.
    let body = body
        .map_err(|_| Refusal::Slow)?
        .map_err(|_| Refusal::Body)?;
    let is_new = parts.method == Method::POST
        && !parts.headers.contains_key(SESSION)
        && is_initialization(&body);
    let request = Request::from_parts(parts, Body::from(body));
    if !is_new {
        return Ok(site.service.handle(request).await.map(Body::new));
    }
    let _turn = site.opening.lock().await;
    if site.sessions.sessions.read().await.len() >= MAX_SESSIONS {
        return Err(Refusal::Sessions);
    }
    Ok(site.service.handle(request).await.map(Body::new))
}

/// Returns whether a message begins a session.
fn is_initialization(body: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Message<'a> {
        #[serde(borrow)]
        method: std::borrow::Cow<'a, str>,
    }
    serde_json::from_slice(body).is_ok_and(|Message { method }| method == "initialize")
}

/// Returns the value of a header; `None` when there are several.
fn only<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    values.next().is_none().then(|| value.to_str().ok())?
}

/// Names of the loopback interface.
const LOOPBACK: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// Splits a host from its port; `None` for the port when there is none, and for both when
/// the port is no number.
fn split_port(authority: &str) -> Option<(&str, Option<u16>)> {
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => {
            let is_number = port.bytes().all(|byte| byte.is_ascii_digit());
            Some((host, Some(port.parse().ok().filter(|_| is_number)?)))
        }
        _ => Some((authority, None)),
    }
}

fn is_loopback(host: &str) -> bool {
    LOOPBACK.iter().any(|name| host.eq_ignore_ascii_case(name))
}

fn is_own_host(authority: &str, port: u16) -> bool {
    split_port(authority).is_some_and(|(host, given)| is_loopback(host) && given == Some(port))
}

/// Returns whether a page comes from a server on this computer, at any port.
fn is_local_origin(origin: &str) -> bool {
    let schemes = ["http://", "https://"];
    let authority = schemes
        .iter()
        .find_map(|scheme| origin.strip_prefix(scheme));
    authority
        .and_then(split_port)
        .is_some_and(|(host, _)| is_loopback(host))
}

fn bearer(authorization: &str) -> Option<Token> {
    let (scheme, token) = authorization.split_once(' ')?;
    let is_bearer = scheme.eq_ignore_ascii_case("bearer");
    Token::parse(token.trim_ascii()).filter(|_| is_bearer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_the_loopback_interface_with_the_port() {
        for host in ["127.0.0.1:80", "localhost:80", "LOCALHOST:80", "[::1]:80"] {
            assert!(is_own_host(host, 80), "{host}");
        }
        for host in [
            "",
            "127.0.0.1",
            "[::1]",
            "127.0.0.1:81",
            "127.0.0.1:+80",
            "127.0.0.1:",
            "127.0.0.2:80",
            "example.org:80",
            "127.0.0.1.example.org:80",
            "localhost.:80",
            "a@127.0.0.1:80",
            "127.0.0.1:80@example.org:80",
        ] {
            assert!(!is_own_host(host, 80), "{host}");
        }
    }

    #[test]
    fn an_origin_is_the_loopback_interface() {
        for origin in [
            "http://127.0.0.1",
            "http://localhost:3000",
            "https://[::1]:1",
        ] {
            assert!(is_local_origin(origin), "{origin}");
        }
        for origin in [
            "",
            "null",
            "http://example.org",
            "http://localhost.example.org",
            "http://localhost:3000/page",
            "http://localhost@example.org",
            "file://localhost",
            "localhost",
        ] {
            assert!(!is_local_origin(origin), "{origin}");
        }
    }
}
