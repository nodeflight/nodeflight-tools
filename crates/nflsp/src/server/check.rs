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

//! Diagnostics in the background.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::spawn_blocking;
use tokio::time::timeout;
use tower_lsp::Client;
use tower_lsp::lsp_types as lsp;

use super::convert;
use super::state::Shared;
use crate::language::diagnostics::check;

/// Pause after a change before a check. A further change restarts it.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// Diagnostics of a file as the client has them.
#[derive(Debug, Clone, PartialEq)]
struct Published {
    /// Version of an open document.
    version: Option<i32>,
    diagnostics: Vec<lsp::Diagnostic>,
}

/// Checks the open documents after each change and publishes what differs from
/// the last check. There is one worker, so results arrive in the order of the
/// changes, and a result that a change has overtaken is dropped.
pub async fn run(shared: Arc<Shared>, client: Client) {
    let mut published: BTreeMap<String, Published> = BTreeMap::new();
    loop {
        shared.changed.notified().await;
        while timeout(DEBOUNCE, shared.changed.notified()).await.is_ok() {}

        let (snapshot, revision) = {
            let state = shared.lock();
            (Arc::clone(&state.snapshot), state.revision)
        };
        let checked = Arc::clone(&snapshot);
        let result = spawn_blocking(move || {
            let findings = check(&checked).into_iter();
            let files = findings.map(|(path, findings)| {
                let document = checked.document(&path).ok();
                let diagnostics = convert::diagnostics(document.as_deref(), &findings);
                (path, diagnostics)
            });
            files.collect::<BTreeMap<_, _>>()
        });
        let mut found = match result.await {
            Ok(found) => found,
            Err(error) => {
                let message = format!("[internal error]: Failed check, {error}");
                client.log_message(lsp::MessageType::ERROR, message).await;
                continue;
            }
        };

        let (messages, abilities) = {
            let state = shared.lock();
            if state.revision != revision {
                // The change has started the next round.
                continue;
            }
            // Files without findings: those that are open or had some.
            let empty = state.open.keys().chain(published.keys()).cloned();
            for path in empty.collect::<Vec<_>>() {
                found.entry(path).or_default();
            }
            let mut messages = Vec::new();
            for (path, diagnostics) in found {
                let current = Published {
                    version: state.version(&path),
                    diagnostics,
                };
                if published.get(&path) == Some(&current) {
                    continue;
                }
                if let Some(uri) = state.uri(&path) {
                    messages.push((uri, current.diagnostics.clone(), current.version));
                }
                if current.version.is_none() && current.diagnostics.is_empty() {
                    published.remove(&path);
                } else {
                    published.insert(path, current);
                }
            }
            (messages, state.abilities)
        };
        for (uri, diagnostics, version) in messages {
            client.publish_diagnostics(uri, diagnostics, version).await;
        }
        // Hints and tokens of a file depend on other files, for which the
        // client does not ask again. Its answer is of no interest, and it may
        // never come.
        let client = client.clone();
        tokio::spawn(async move {
            if abilities.refreshes_hints {
                drop(client.inlay_hint_refresh().await);
            }
            if abilities.refreshes_tokens {
                drop(client.semantic_tokens_refresh().await);
            }
        });
    }
}
