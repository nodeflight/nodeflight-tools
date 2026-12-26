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

//! End of a session at the `exit` notification.
//!
//! The transport of `tower-lsp` reads on after `exit`, until the client closes
//! the stream, and stops for good at a message after it. The types here end
//! the input at `exit` and drop such a message.

use std::future::{Future, ready};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use tokio::io::{AsyncRead, ReadBuf};
use tower_lsp::jsonrpc::{Request, Response};
use tower_service::Service;

/// Whether the client has sent `exit`.
#[derive(Debug, Default)]
pub struct ExitSignal {
    is_set: AtomicBool,
    /// Reader that waits for input.
    reader: Mutex<Option<Waker>>,
}

impl ExitSignal {
    fn set(&self) {
        self.is_set.store(true, Ordering::SeqCst);
        let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(waker) = reader.take() {
            waker.wake();
        }
    }

    fn is_set(&self) -> bool {
        self.is_set.load(Ordering::SeqCst)
    }
}

/// Input that ends at `exit`.
pub struct ExitReader<R> {
    inner: R,
    signal: Arc<ExitSignal>,
}

impl<R> ExitReader<R> {
    pub fn new(inner: R, signal: Arc<ExitSignal>) -> Self {
        Self { inner, signal }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for ExitReader<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        {
            let mut reader = self
                .signal
                .reader
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *reader = Some(context.waker().clone());
        }
        if self.signal.is_set() {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(context, buffer)
    }
}

/// Service that passes messages on up to `exit`.
pub struct ExitService<S> {
    inner: S,
    signal: Arc<ExitSignal>,
}

impl<S> ExitService<S> {
    pub fn new(inner: S, signal: Arc<ExitSignal>) -> Self {
        Self { inner, signal }
    }
}

type Reply<E> = Pin<Box<dyn Future<Output = Result<Option<Response>, E>> + Send>>;

impl<S> Service<Request> for ExitService<S>
where
    S: Service<Request, Response = Option<Response>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
{
    type Response = Option<Response>;
    type Error = S::Error;
    type Future = Reply<S::Error>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        if self.signal.is_set() {
            return Poll::Ready(Ok(()));
        }
        self.inner.poll_ready(context)
    }

    fn call(&mut self, request: Request) -> Self::Future {
        if self.signal.is_set() {
            return Box::pin(ready(Ok(None)));
        }
        let is_exit = request.method() == "exit";
        let reply = self.inner.call(request);
        if is_exit {
            self.signal.set();
        }
        Box::pin(reply)
    }
}
