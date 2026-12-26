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

//! Language server protocol on a pair of byte streams.

mod backend;
mod check;
mod convert;
mod exit;
mod state;

use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};
use tower_lsp::{LspService, Server};

use crate::language::storage::Storage;
use backend::Backend;
use exit::{ExitReader, ExitService, ExitSignal};

/// Limit of the requests in progress. Notifications count, so a small limit
/// would let slow requests delay the changes of documents.
const MAX_REQUESTS: usize = 256;

/// Outcome of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The client asked for the shutdown before the end.
    Shutdown,
    /// The client left without a shutdown.
    Aborted,
}

/// Serves one client until it sends `exit` or closes `input`. Files that the
/// client has not opened come from `storage`.
pub async fn serve(
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite,
    storage: Arc<dyn Storage>,
) -> Outcome {
    let signal = Arc::new(ExitSignal::default());
    let (service, socket) = LspService::new(|client| Backend::new(client, storage));
    let state = service.inner().state();
    let service = ExitService::new(service, Arc::clone(&signal));
    Server::new(ExitReader::new(input, signal), output, socket)
        .concurrency_level(MAX_REQUESTS)
        .serve(service)
        .await;
    if state.lock().is_shut_down {
        Outcome::Shutdown
    } else {
        Outcome::Aborted
    }
}
