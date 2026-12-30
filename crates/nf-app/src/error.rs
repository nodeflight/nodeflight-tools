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

//! Errors.

use std::borrow::Cow;
use std::fmt;

use nf_core::model::{Name, ProjectPath, WireReference};

use crate::additions::Additions;
use crate::problem::{GraphItem, Site};

/// Code of the compiler for the same findings.
pub(crate) const AI: &str = "ai error";
const EDIT: &str = "edit error";
pub(crate) const CONFIRMATION: &str = "confirmation error";
pub(crate) const COPY: &str = "copy error";
pub(crate) const CONFLICT: &str = "conflict error";
pub(crate) const ACCESS: &str = "access error";
pub(crate) const HISTORY: &str = "history error";
pub(crate) const SAVE: &str = "save error";
pub(crate) const RECOVERY: &str = "recovery error";
pub(crate) const IO: &str = "io error";
pub(crate) const QUERY: &str = "query error";
pub(crate) const PROJECT: &str = "project error";

/// Reason why nothing happened. `Display` writes `[<code>]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(Cause);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Cause {
    Other {
        code: &'static str,
        headline: String,
    },
    /// A graph has the name already.
    NameTaken {
        /// What would get the name.
        wanted: NameKind,
        name: Name,
        graph: ProjectPath,
        /// What has the name.
        holder: NameKind,
    },
    /// The signal of a source has a label already.
    SignalNamed(Box<SecondLabel>),
}

/// Refused label of a signal. It is in a box, since every result of a command would have
/// its size.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SecondLabel {
    wanted: Name,
    source: WireReference,
    graph: ProjectPath,
    /// Label that the signal has.
    holder: Name,
}

/// Items of a graph that share their names: a wire could mean either of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameKind {
    Block,
    Label,
}

impl NameKind {
    fn word(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Label => "label",
        }
    }
}

impl Error {
    pub(crate) fn new(code: &'static str, headline: String) -> Self {
        Self(Cause::Other { code, headline })
    }

    /// Builds the error of a name that a block or a label of the graph has.
    pub(crate) fn name_taken(
        wanted: NameKind,
        name: &Name,
        graph: &ProjectPath,
        holder: NameKind,
    ) -> Self {
        Self(Cause::NameTaken {
            wanted,
            name: name.clone(),
            graph: graph.clone(),
            holder,
        })
    }

    /// Builds the error of a second label for the signal of a source.
    pub(crate) fn signal_named(
        wanted: &Name,
        source: &WireReference,
        graph: &ProjectPath,
        holder: &Name,
    ) -> Self {
        Self(Cause::SignalNamed(Box::new(SecondLabel {
            wanted: wanted.clone(),
            source: source.clone(),
            graph: graph.clone(),
            holder: holder.clone(),
        })))
    }

    /// Builds the error of a command that does not apply.
    pub(crate) fn edit(headline: String) -> Self {
        Self::new(EDIT, headline)
    }

    /// Returns the code without brackets, such as `edit error`.
    pub fn code(&self) -> &'static str {
        match &self.0 {
            Cause::Other { code, .. } => code,
            Cause::NameTaken { .. } | Cause::SignalNamed(_) => EDIT,
        }
    }

    /// Returns whether a query names something that the project does not have.
    pub fn is_unknown_name(&self) -> bool {
        self.code() == QUERY
    }

    pub fn headline(&self) -> Cow<'_, str> {
        match &self.0 {
            Cause::Other { headline, .. } => headline.into(),
            Cause::NameTaken {
                wanted,
                name,
                holder,
                ..
            } => {
                let (wanted, holder) = (wanted.word(), holder.word());
                format!("Duplicate {wanted} {name}, used by {holder} {name}").into()
            }
            Cause::SignalNamed(second) => {
                let SecondLabel {
                    wanted,
                    source,
                    holder,
                    ..
                } = &**second;
                format!("Duplicate label {wanted} of {source}, has label {holder}").into()
            }
        }
    }

    /// Returns the item that has the refused name, or the label that the signal of a
    /// refused label has; `None` for every other error.
    pub fn name_holder(&self) -> Option<Site> {
        let (graph, item) = match &self.0 {
            Cause::Other { .. } => return None,
            Cause::NameTaken {
                name,
                graph,
                holder,
                ..
            } => match holder {
                NameKind::Block => (graph, GraphItem::Block(name.clone())),
                NameKind::Label => (graph, GraphItem::Label(name.clone())),
            },
            Cause::SignalNamed(second) => (&second.graph, GraphItem::Label(second.holder.clone())),
        };
        Some(Site::Graph {
            graph: graph.to_string(),
            item,
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]: {}", self.code(), self.headline())
    }
}

impl std::error::Error for Error {}

/// Reason why a batch does not apply. `Display` adds the index of the command to the
/// error: `[edit error]: Unknown block a in b.nfgraph, command 2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchError {
    /// The command with this index, counted from 0, is at fault.
    Command { index: usize, error: Error },
    /// The batch as a whole does not apply, or its only command.
    Batch(Error),
    /// The batch adds blocks of modules with a warning, and the user has not confirmed
    /// this list.
    Unconfirmed(Additions),
}

impl BatchError {
    /// Builds the error of the command `index` in a batch of `count` commands.
    pub(crate) fn at(index: usize, count: usize, error: Error) -> Self {
        if count > 1 {
            Self::Command { index, error }
        } else {
            Self::Batch(error)
        }
    }

    /// Returns the error without the index of the command, for an edit that is one
    /// change to the user.
    pub fn into_error(self) -> Error {
        match self {
            Self::Command { error, .. } | Self::Batch(error) => error,
            Self::Unconfirmed(additions) => Error::new(CONFIRMATION, confirm(&additions)),
        }
    }
}

/// Returns the headline for a program that does not ask the user.
fn confirm(additions: &Additions) -> String {
    format!("{additions}, confirm in editor")
}

impl From<Error> for BatchError {
    fn from(error: Error) -> Self {
        Self::Batch(error)
    }
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Command { index, error } => write!(f, "{error}, command {index}"),
            Self::Batch(error) => error.fmt(f),
            Self::Unconfirmed(additions) => {
                write!(f, "[{CONFIRMATION}]: {}", confirm(additions))
            }
        }
    }
}

impl std::error::Error for BatchError {}
