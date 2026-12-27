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

//! Description of a project in the names of the file formats and the commands.
//!
//! The answers are types with a JSON form, which `docs/queries.md` defines. A
//! node of a file has the fields of the command that adds it, so that an
//! answer can go into a command.
//!
//! An answer for an AI client is made in two ways, neither of which discloses
//! hidden files:
//!
//! - What files store is read again through a filter that knows no hidden
//!   file. A hidden file and one that does not exist therefore give the same
//!   answer.
//! - What the compiler computes is given only when every file that it depends
//!   on is visible.
//!
//! ```
//! use nf_app::{Error, Origin, Storage, Workspace};
//!
//! fn sources<S: Storage>(workspace: &Workspace<S>) -> Result<String, Error> {
//!     let graph = workspace.view(Origin::Ai).query()?.graph(None)?;
//!     Ok(serde_json::to_string(&graph).expect("answers have a JSON form"))
//! }
//! ```

mod drawing;
pub mod graph;
pub mod hardware;
pub mod params;
pub mod project;
mod sources;

use nf_core::Shown;
use nf_core::diagnostic::Diagnostic;
use serde::{Serialize, Serializer};

use crate::error::{Error, QUERY};
use crate::revision::StepId;
use crate::storage::Storage;
use crate::view::View;
use crate::workspace::Step;
use sources::Sources;

/// Questions about one state of a project.
pub struct Query<'v, 'w, S> {
    view: &'v View<'w, S>,
    sources: Sources,
}

impl<'w, S: Storage> View<'w, S> {
    /// Reads what the viewer may know of the project. Fails for a viewer
    /// without access.
    pub fn query(&self) -> Result<Query<'_, 'w, S>, Error> {
        self.check_access()?;
        Ok(Query {
            view: self,
            sources: Sources::read(self),
        })
    }
}

/// Diagnostics of a project.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnostics {
    pub diagnostic: Vec<Finding>,
    /// Whether these are all. A project with hidden files can have more.
    pub complete: bool,
}

/// Diagnostic with the fields of `nfutil check --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub severity: &'static str,
    pub code: &'static str,
    pub headline: String,
}

impl From<Diagnostic> for Finding {
    fn from(diagnostic: Diagnostic) -> Self {
        Self {
            path: diagnostic.path,
            line: diagnostic.position.line,
            column: diagnostic.position.column,
            severity: diagnostic.severity.as_str(),
            code: diagnostic.code,
            headline: diagnostic.headline,
        }
    }
}

/// Steps of the undo history. An AI client gets its own ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Steps {
    /// The last step first.
    pub undo: Vec<StepAnswer>,
    /// The next step first.
    pub redo: Vec<StepAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepAnswer {
    #[serde(rename = "step")]
    pub id: StepId,
    pub label: String,
    /// Files that the step changes and that the viewer may read at present.
    pub changed: Vec<String>,
}

impl<S: Storage> Query<'_, '_, S> {
    /// Returns the steps that can be undone and redone.
    pub fn steps(&self) -> Steps {
        let answer = |step: &Step| {
            let files = step.files().filter(|path| !self.view.is_hidden(path));
            StepAnswer {
                id: step.id(),
                label: step.label().to_owned(),
                changed: files.map(ToString::to_string).collect(),
            }
        };
        Steps {
            undo: self.view.undo_steps().map(answer).collect(),
            redo: self.view.redo_steps().map(answer).collect(),
        }
    }

    /// Returns the diagnostics of the compiler.
    pub fn diagnostics(&self) -> Diagnostics {
        let findings = self.view.diagnostics();
        let diagnostics = findings.diagnostics.into_iter();
        Diagnostics {
            diagnostic: diagnostics.map(Finding::from).collect(),
            complete: !findings.has_hidden_files,
        }
    }
}

/// Builds the error for a name that the viewer's part of the project does not
/// have.
fn unknown(kind: &str, name: &str) -> Error {
    Error::new(QUERY, format!("Unknown {kind} {}", Shown(name)))
}

/// Writes a value as a string.
fn shown<T: ToString, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

fn is_false(value: &bool) -> bool {
    !value
}
