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

//! Unsaved texts of a project, for a file outside the project.

use std::collections::BTreeMap;

use nf_core::digest::Digest;
use nf_core::model::ProjectPath;
use serde::{Deserialize, Serialize};

/// Unsaved texts with the content that each started from. The JSON form is for
/// the same version of the program.
///
/// [`Workspace::recovery`](crate::Workspace::recovery) makes one, and
/// [`Workspace::restore`](crate::Workspace::restore) applies it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    /// By project path. Never empty when a workspace has made it.
    pub(crate) files: BTreeMap<String, UnsavedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UnsavedFile {
    /// SHA-256 digest of the last known content in the storage; `None` for no
    /// file.
    pub(crate) base: Option<String>,
    pub(crate) text: UnsavedText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UnsavedText {
    Removed,
    Text(String),
    /// Content that is no UTF-8.
    Bytes(Vec<u8>),
}

impl UnsavedText {
    pub(crate) fn of(bytes: Option<&[u8]>) -> Self {
        match bytes {
            None => Self::Removed,
            Some(bytes) => match str::from_utf8(bytes) {
                Ok(text) => Self::Text(text.to_owned()),
                Err(_) => Self::Bytes(bytes.to_vec()),
            },
        }
    }

    pub(crate) fn bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Removed => None,
            Self::Text(text) => Some(text.clone().into_bytes()),
            Self::Bytes(bytes) => Some(bytes.clone()),
        }
    }
}

impl Recovery {
    /// Returns the paths of the files with unsaved texts, sorted.
    pub fn paths(&self) -> impl ExactSizeIterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
}

/// Returns the text form of the digest of a content.
pub(crate) fn digest(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(|bytes| Digest::of(bytes).to_string())
}

/// Reads the path of a file; `None` for a text that is no project path.
pub(crate) fn path(text: &str) -> Option<ProjectPath> {
    ProjectPath::new(text)
}
