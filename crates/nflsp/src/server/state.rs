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

//! Documents and settings of the client.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::Value;
use tokio::sync::Notify;
use tower_lsp::lsp_types as lsp;

use super::convert;
use crate::language::path;
use crate::language::snapshot::{Settings, Snapshot};
use crate::language::storage::Storage;

/// Abilities of the client that the server depends on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Abilities {
    /// Answers `workspace/configuration`.
    pub gives_configuration: bool,
    /// Reports changes of files on request.
    pub watches_files: bool,
    /// Applies edits with versions.
    pub has_document_changes: bool,
    /// Asks for inlay hints again on request.
    pub refreshes_hints: bool,
    /// Asks for semantic tokens again on request.
    pub refreshes_tokens: bool,
}

/// State at one time.
pub struct State {
    pub snapshot: Arc<Snapshot>,
    /// Counts the changes of `snapshot`.
    pub revision: u64,
    pub open: BTreeMap<String, OpenDocument>,
    pub abilities: Abilities,
    /// Whether the client has sent `shutdown`.
    pub is_shut_down: bool,
}

/// Identity of an open document.
#[derive(Debug, Clone)]
pub struct OpenDocument {
    /// URI as the client spells it.
    pub uri: lsp::Url,
    pub version: i32,
}

/// State that the handlers share, with the signal of a change.
pub struct Shared {
    state: Mutex<State>,
    pub changed: Notify,
}

impl Shared {
    pub fn new(storage: Arc<dyn Storage>) -> Self {
        let state = State {
            snapshot: Arc::new(Snapshot::new(storage, Settings::default())),
            revision: 0,
            open: BTreeMap::new(),
            abilities: Abilities::default(),
            is_shut_down: false,
        };
        Self {
            state: Mutex::new(state),
            changed: Notify::new(),
        }
    }

    /// Locks the state. The holder must not wait for anything.
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the snapshot and starts a check.
    pub fn update(&self, change: impl FnOnce(&mut State) -> Snapshot) {
        let mut state = self.lock();
        state.snapshot = Arc::new(change(&mut state));
        state.revision += 1;
        drop(state);
        self.changed.notify_one();
    }

    /// Drops what is known of the files on disk.
    pub fn refresh(&self) {
        self.update(|state| {
            let settings = state.snapshot.settings().clone();
            state.snapshot.refreshed(settings)
        });
    }

    /// Changes the settings. Unchanged ones cause no check.
    pub fn configure(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.lock().snapshot.settings().clone();
        let before = settings.clone();
        change(&mut settings);
        if settings != before {
            self.update(|state| state.snapshot.refreshed(settings));
        }
    }
}

impl State {
    /// Returns the URI of a path, as the client spells it for an open
    /// document.
    pub fn uri(&self, path: &str) -> Option<lsp::Url> {
        match self.open.get(path) {
            Some(document) => Some(document.uri.clone()),
            None => convert::to_uri(path),
        }
    }

    pub fn version(&self, path: &str) -> Option<i32> {
        self.open.get(path).map(|document| document.version)
    }
}

/// Reads the settings `catalog` and `target` of the section `nodeflight`. The
/// section can be the value itself or a member of it. A relative path counts
/// from the first workspace folder.
pub fn read_settings(value: &Value, settings: &mut Settings) {
    let section = value.get("nodeflight").unwrap_or(value);
    let text = |key: &str| {
        let text = section.get(key)?.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    settings.target = text("target");
    settings.catalog = text("catalog").map(|catalog| {
        let is_absolute = std::path::Path::new(&catalog).is_absolute();
        match settings.folders.first() {
            Some(folder) if !is_absolute => path::join(folder, &catalog),
            _ => path::normalize(&catalog),
        }
    });
}
