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

//! Handlers of the requests and notifications.

use std::sync::Arc;

use nf_core::Span;
use nf_core::format::FileKind;
use tokio::task::spawn_blocking;
use tower_lsp::jsonrpc::{Error, ErrorCode, Result};
use tower_lsp::lsp_types as lsp;
use tower_lsp::{Client, LanguageServer, async_trait};

use super::check;
use super::convert::{self, Positions};
use super::state::{Abilities, OpenDocument, Shared, State, read_settings};
use crate::language::document::Document;
use crate::language::navigate::Place;
use crate::language::snapshot::Snapshot;
use crate::language::storage::Storage;
use crate::language::symbol::Role;
use crate::language::{complete, edit, hint, hover, navigate, outline, rename, tokens};

pub struct Backend {
    client: Client,
    shared: Arc<Shared>,
}

/// Part of the state that must be the same at the end of a request for its
/// result to count.
enum Basis {
    /// Text of the document of the request.
    Document,
    /// Every document.
    Workspace,
}

impl Backend {
    pub fn new(client: Client, storage: Arc<dyn Storage>) -> Self {
        Self {
            client,
            shared: Arc::new(Shared::new(storage)),
        }
    }

    pub fn state(&self) -> Arc<Shared> {
        Arc::clone(&self.shared)
    }

    /// Computes the answer to a request about a document on another thread,
    /// from the state at the time of the request. Gives `None` for a document
    /// that cannot be read or is no file.
    async fn compute<T: Send + 'static>(
        &self,
        uri: &lsp::Url,
        basis: Basis,
        compute: impl FnOnce(&Snapshot, &Document) -> T + Send + 'static,
    ) -> Result<Option<T>> {
        let Some(path) = convert::to_path(uri) else {
            return Ok(None);
        };
        // Handlers start in the order of the messages, so the state before the
        // first `await` has every earlier change and no later one.
        let (snapshot, revision, version) = {
            let state = self.shared.lock();
            let snapshot = Arc::clone(&state.snapshot);
            (snapshot, state.revision, state.version(&path))
        };
        let of = path.clone();
        let result = spawn_blocking(move || {
            let document = snapshot.document(&of).ok()?;
            Some(compute(&snapshot, &document))
        });
        let result = result.await.map_err(|error| Error {
            message: format!("[internal error]: Failed request, {error}").into(),
            ..Error::internal_error()
        })?;
        let state = self.shared.lock();
        let is_stale = match basis {
            Basis::Document => state.version(&path) != version,
            Basis::Workspace => state.revision != revision,
        };
        if is_stale {
            return Err(Error {
                code: ErrorCode::ContentModified,
                message: "[content modified]: Document changed during request".into(),
                data: None,
            });
        }
        Ok(result)
    }

    fn locations(&self, snapshot: &[(Place, lsp::Range)]) -> Vec<lsp::Location> {
        let state = self.shared.lock();
        let locations = snapshot
            .iter()
            .filter_map(|(place, range)| Some(lsp::Location::new(state.uri(&place.path)?, *range)));
        locations.collect()
    }

    /// Asks the client for the settings.
    fn request_configuration(&self) {
        let (client, shared) = (self.client.clone(), self.state());
        // A handler that waits for the client would keep the server alive when
        // the answer never comes.
        tokio::spawn(async move {
            let item = lsp::ConfigurationItem {
                scope_uri: None,
                section: Some("nodeflight".to_owned()),
            };
            if let Ok(values) = client.configuration(vec![item]).await
                && let Some(value) = values.first()
                && value.is_object()
            {
                shared.configure(|settings| read_settings(value, settings));
            }
        });
    }
}

/// Adds the ranges of places, which can be in several files.
fn ranges(snapshot: &Snapshot, places: Vec<Place>) -> Vec<(Place, lsp::Range)> {
    let mut found = Vec::new();
    for places in places.chunk_by(|a, b| a.path == b.path) {
        let Ok(document) = snapshot.document(&places[0].path) else {
            continue;
        };
        let mut positions = Positions::new(&document);
        let ranges = places
            .iter()
            .map(|p| (p.clone(), positions.range(p.range())));
        found.extend(ranges);
    }
    found
}

fn offset(document: &Document, position: lsp::Position) -> usize {
    convert::offset(&document.lines(), position)
}

fn abilities(client: &lsp::ClientCapabilities) -> Abilities {
    let workspace = client.workspace.as_ref();
    let edit = workspace.and_then(|w| w.workspace_edit.as_ref());
    let watch = workspace.and_then(|w| w.did_change_watched_files.as_ref());
    let hints = workspace.and_then(|w| w.inlay_hint.as_ref());
    let tokens = workspace.and_then(|w| w.semantic_tokens.as_ref());
    Abilities {
        gives_configuration: workspace.and_then(|w| w.configuration) == Some(true),
        watches_files: watch.and_then(|w| w.dynamic_registration) == Some(true),
        has_document_changes: edit.and_then(|e| e.document_changes) == Some(true),
        refreshes_hints: hints.and_then(|h| h.refresh_support) == Some(true),
        refreshes_tokens: tokens.and_then(|t| t.refresh_support) == Some(true),
    }
}

fn capabilities() -> lsp::ServerCapabilities {
    lsp::ServerCapabilities {
        text_document_sync: Some(
            lsp::TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(lsp::TextDocumentSyncKind::INCREMENTAL),
                save: Some(lsp::TextDocumentSyncSaveOptions::Supported(true)),
                ..lsp::TextDocumentSyncOptions::default()
            }
            .into(),
        ),
        hover_provider: Some(true.into()),
        completion_provider: Some(lsp::CompletionOptions {
            trigger_characters: Some([" ", ".", "=", "\"", "@", "/"].map(str::to_owned).to_vec()),
            ..lsp::CompletionOptions::default()
        }),
        definition_provider: Some(lsp::OneOf::Left(true)),
        references_provider: Some(lsp::OneOf::Left(true)),
        document_highlight_provider: Some(lsp::OneOf::Left(true)),
        document_symbol_provider: Some(lsp::OneOf::Left(true)),
        document_formatting_provider: Some(lsp::OneOf::Left(true)),
        rename_provider: Some(lsp::OneOf::Right(lsp::RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
        })),
        inlay_hint_provider: Some(lsp::OneOf::Left(true)),
        semantic_tokens_provider: Some(
            lsp::SemanticTokensOptions {
                legend: lsp::SemanticTokensLegend {
                    token_types: convert::TOKEN_TYPES.to_vec(),
                    token_modifiers: convert::TOKEN_MODIFIERS.to_vec(),
                },
                full: Some(lsp::SemanticTokensFullOptions::Bool(true)),
                ..lsp::SemanticTokensOptions::default()
            }
            .into(),
        ),
        workspace: Some(lsp::WorkspaceServerCapabilities {
            workspace_folders: Some(lsp::WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(lsp::OneOf::Left(true)),
            }),
            file_operations: None,
        }),
        ..lsp::ServerCapabilities::default()
    }
}

/// Builds the request for the changes of files on disk.
fn watch_registration() -> lsp::Registration {
    let suffixes: Vec<&str> = FileKind::ALL.iter().map(|kind| kind.suffix()).collect();
    let patterns = [
        format!("**/*.{{{}}}", suffixes.join(",")),
        "**/.gitignore".to_owned(),
    ];
    let watchers = patterns.map(|pattern| lsp::FileSystemWatcher {
        glob_pattern: lsp::GlobPattern::String(pattern),
        kind: None,
    });
    let options = lsp::DidChangeWatchedFilesRegistrationOptions {
        watchers: watchers.to_vec(),
    };
    lsp::Registration {
        id: "nodeflight-files".to_owned(),
        method: "workspace/didChangeWatchedFiles".to_owned(),
        register_options: serde_json::to_value(options).ok(),
    }
}

#[async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: lsp::InitializeParams) -> Result<lsp::InitializeResult> {
        let folders = params.workspace_folders.unwrap_or_default();
        let mut folders: Vec<_> = folders.into_iter().map(|folder| folder.uri).collect();
        // Clients before the workspace folders send one root.
        #[allow(deprecated)]
        if folders.is_empty() {
            folders.extend(params.root_uri);
        }
        self.shared.lock().abilities = abilities(&params.capabilities);
        self.shared.configure(|settings| {
            settings.folders = folders.iter().filter_map(convert::to_path).collect();
            if let Some(options) = &params.initialization_options {
                read_settings(options, settings);
            }
        });
        Ok(lsp::InitializeResult {
            capabilities: capabilities(),
            server_info: Some(lsp::ServerInfo {
                name: env!("CARGO_PKG_NAME").to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        })
    }

    async fn initialized(&self, _: lsp::InitializedParams) {
        tokio::spawn(check::run(self.state(), self.client.clone()));
        let abilities = self.shared.lock().abilities;
        if abilities.gives_configuration {
            self.request_configuration();
        }
        if abilities.watches_files {
            let client = self.client.clone();
            tokio::spawn(async move {
                if let Err(error) = client.register_capability(vec![watch_registration()]).await {
                    let message = format!("[protocol error]: Cannot watch files, {error}");
                    client.log_message(lsp::MessageType::WARNING, message).await;
                }
            });
        }
    }

    async fn shutdown(&self) -> Result<()> {
        self.shared.lock().is_shut_down = true;
        Ok(())
    }

    async fn did_open(&self, params: lsp::DidOpenTextDocumentParams) {
        let document = params.text_document;
        let Some(path) = convert::to_path(&document.uri) else {
            return;
        };
        self.shared.update(|state| {
            let snapshot = state.snapshot.with_texts([(path.as_str(), document.text)]);
            let open = OpenDocument {
                uri: document.uri,
                version: document.version,
            };
            state.open.insert(path, open);
            snapshot
        });
    }

    async fn did_change(&self, params: lsp::DidChangeTextDocumentParams) {
        let Some(path) = convert::to_path(&params.text_document.uri) else {
            return;
        };
        if !self.shared.lock().open.contains_key(&path) {
            return;
        }
        self.shared.update(|state| {
            let document = state.snapshot.document(&path);
            let text = document.map_or_else(|_| String::new(), |d| d.text().to_owned());
            let text = convert::changed(text, params.content_changes);
            if let Some(open) = state.open.get_mut(&path) {
                open.version = params.text_document.version;
            }
            state.snapshot.with_texts([(path.as_str(), text)])
        });
    }

    async fn did_save(&self, _: lsp::DidSaveTextDocumentParams) {
        // Without reports of the client, a save is the best time to look at
        // the other files.
        if !self.shared.lock().abilities.watches_files {
            self.shared.refresh();
        }
    }

    async fn did_close(&self, params: lsp::DidCloseTextDocumentParams) {
        let Some(path) = convert::to_path(&params.text_document.uri) else {
            return;
        };
        self.shared.update(|state| {
            state.open.remove(&path);
            state.snapshot.without(&path)
        });
    }

    async fn did_change_watched_files(&self, _: lsp::DidChangeWatchedFilesParams) {
        self.shared.refresh();
    }

    async fn did_change_configuration(&self, params: lsp::DidChangeConfigurationParams) {
        if self.shared.lock().abilities.gives_configuration {
            self.request_configuration();
        } else if params.settings.is_object() {
            self.shared
                .configure(|settings| read_settings(&params.settings, settings));
        }
    }

    async fn did_change_workspace_folders(&self, params: lsp::DidChangeWorkspaceFoldersParams) {
        let paths = |folders: Vec<lsp::WorkspaceFolder>| -> Vec<String> {
            let paths = folders.iter().map(|folder| convert::to_path(&folder.uri));
            paths.flatten().collect()
        };
        let removed = paths(params.event.removed);
        let added = paths(params.event.added);
        self.shared.configure(|settings| {
            settings.folders.retain(|folder| !removed.contains(folder));
            settings.folders.extend(added);
        });
    }

    async fn hover(&self, params: lsp::HoverParams) -> Result<Option<lsp::Hover>> {
        let place = params.text_document_position_params;
        let hover = self.compute(
            &place.text_document.uri,
            Basis::Document,
            move |snapshot, d| {
                let hover = hover::hover(snapshot, d.path(), offset(d, place.position))?;
                Some(convert::hover(d, hover))
            },
        );
        Ok(hover.await?.flatten())
    }

    async fn goto_definition(
        &self,
        params: lsp::GotoDefinitionParams,
    ) -> Result<Option<lsp::GotoDefinitionResponse>> {
        let place = params.text_document_position_params;
        let places = self.compute(
            &place.text_document.uri,
            Basis::Document,
            move |snapshot, d| {
                let offset = offset(d, place.position);
                ranges(snapshot, navigate::definition(snapshot, d.path(), offset))
            },
        );
        let places = places.await?.filter(|places| !places.is_empty());
        Ok(places.map(|places| self.locations(&places).into()))
    }

    async fn references(&self, params: lsp::ReferenceParams) -> Result<Option<Vec<lsp::Location>>> {
        let place = params.text_document_position;
        let with_definition = params.context.include_declaration;
        let places = self.compute(
            &place.text_document.uri,
            Basis::Document,
            move |snapshot, d| {
                let offset = offset(d, place.position);
                let places = navigate::references(snapshot, d.path(), offset, with_definition);
                ranges(snapshot, places)
            },
        );
        Ok(places.await?.map(|places| self.locations(&places)))
    }

    async fn document_highlight(
        &self,
        params: lsp::DocumentHighlightParams,
    ) -> Result<Option<Vec<lsp::DocumentHighlight>>> {
        let place = params.text_document_position_params;
        self.compute(
            &place.text_document.uri,
            Basis::Document,
            move |snapshot, d| {
                let found = navigate::highlights(snapshot, d.path(), offset(d, place.position));
                let mut positions = Positions::new(d);
                let highlight = |(span, role): (Span, Role)| lsp::DocumentHighlight {
                    range: positions.range(span),
                    kind: Some(if role == Role::Definition {
                        lsp::DocumentHighlightKind::WRITE
                    } else {
                        lsp::DocumentHighlightKind::READ
                    }),
                };
                found.into_iter().map(highlight).collect()
            },
        )
        .await
    }

    async fn document_symbol(
        &self,
        params: lsp::DocumentSymbolParams,
    ) -> Result<Option<lsp::DocumentSymbolResponse>> {
        let symbols = self.compute(&params.text_document.uri, Basis::Document, |_, d| {
            convert::symbols(d, outline::outline(d))
        });
        Ok(symbols.await?.map(lsp::DocumentSymbolResponse::Nested))
    }

    async fn completion(
        &self,
        params: lsp::CompletionParams,
    ) -> Result<Option<lsp::CompletionResponse>> {
        let place = params.text_document_position;
        let items = self.compute(
            &place.text_document.uri,
            Basis::Document,
            move |snapshot, d| {
                let items = complete::complete(snapshot, d.path(), offset(d, place.position));
                let mut positions = Positions::new(d);
                let items = items.into_iter();
                items
                    .map(|item| convert::completion(&mut positions, item))
                    .collect::<Vec<_>>()
            },
        );
        Ok(items.await?.map(lsp::CompletionResponse::Array))
    }

    async fn prepare_rename(
        &self,
        params: lsp::TextDocumentPositionParams,
    ) -> Result<Option<lsp::PrepareRenameResponse>> {
        let uri = params.text_document.uri;
        let name = self.compute(&uri, Basis::Document, move |snapshot, d| {
            let name = rename::prepare(snapshot, d.path(), offset(d, params.position));
            name.map(
                |(span, placeholder)| lsp::PrepareRenameResponse::RangeWithPlaceholder {
                    range: Positions::new(d).range(span),
                    placeholder,
                },
            )
        });
        name.await?.transpose().map_err(refused)
    }

    async fn rename(&self, params: lsp::RenameParams) -> Result<Option<lsp::WorkspaceEdit>> {
        let place = params.text_document_position;
        let edits = self.compute(
            &place.text_document.uri,
            Basis::Workspace,
            move |snapshot, d| {
                let offset = offset(d, place.position);
                let renamed = rename::rename(snapshot, d.path(), offset, &params.new_name)?;
                let edits = renamed.edits.into_iter().filter_map(|(path, edits)| {
                    let document = snapshot.document(&path).ok()?;
                    Some((path, convert::text_edits(&document, edits)))
                });
                Ok((edits.collect::<Vec<_>>(), renamed.warnings))
            },
        );
        let Some((edits, warnings)) = edits.await?.transpose().map_err(refused)? else {
            return Ok(None);
        };
        for warning in warnings {
            let kind = lsp::MessageType::WARNING;
            self.client.show_message(kind, warning).await;
        }
        let state: &State = &self.shared.lock();
        let edits = edits
            .into_iter()
            .filter_map(|(path, edits)| Some((state.uri(&path)?, state.version(&path), edits)));
        let has_versions = state.abilities.has_document_changes;
        Ok(Some(convert::workspace_edit(edits.collect(), has_versions)))
    }

    async fn formatting(
        &self,
        params: lsp::DocumentFormattingParams,
    ) -> Result<Option<Vec<lsp::TextEdit>>> {
        self.compute(&params.text_document.uri, Basis::Document, |_, d| {
            convert::text_edits(d, edit::format(d))
        })
        .await
    }

    async fn inlay_hint(
        &self,
        params: lsp::InlayHintParams,
    ) -> Result<Option<Vec<lsp::InlayHint>>> {
        self.compute(
            &params.text_document.uri,
            Basis::Document,
            move |snapshot, d| {
                let range = convert::to_span(&d.lines(), params.range);
                let mut positions = Positions::new(d);
                let hints = hint::hints(snapshot, d.path(), range).into_iter();
                hints
                    .map(|hint| convert::hint(&mut positions, hint))
                    .collect()
            },
        )
        .await
    }

    async fn semantic_tokens_full(
        &self,
        params: lsp::SemanticTokensParams,
    ) -> Result<Option<lsp::SemanticTokensResult>> {
        let data = self.compute(&params.text_document.uri, Basis::Document, |snapshot, d| {
            convert::tokens(d, &tokens::tokens(snapshot, d))
        });
        Ok(data.await?.map(|data| {
            let tokens = lsp::SemanticTokens {
                result_id: None,
                data,
            };
            tokens.into()
        }))
    }
}

/// Builds the answer to a rename that is refused. The client shows the
/// message.
fn refused(refusal: rename::Refusal) -> Error {
    Error {
        code: ErrorCode::InvalidParams,
        message: refusal.to_string().into(),
        data: None,
    }
}
