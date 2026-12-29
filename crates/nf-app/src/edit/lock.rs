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

//! Locks of the `ai` node, the contents that the user accepts.

use std::fmt;

use nf_core::digest::Digest;
use nf_core::model::{Access, LoadedProject, Named, ProjectPath};
use nf_kdl::Document;

use super::source::{Kind, Source};
use super::tree::{self, Slot};
use super::{Outcome, invalid_result};
use crate::error::{AI, EDIT, Error, Refusal};

/// Present locks to write again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relock<'a> {
    /// Those of the files with these project paths.
    Files(&'a [String]),
    All,
}

/// Lock with the content that it stands for now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub path: ProjectPath,
    pub digest: Digest,
    pub change: LockChange,
}

/// What became of a lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockChange {
    Added,
    /// The lock had another digest.
    Replaced {
        old: Digest,
    },
    Unchanged,
}

/// Reason why no lock was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// The file has no lock to write again.
    Missing(ProjectPath),
    Refused(Error),
}

impl From<Error> for LockError {
    fn from(error: Error) -> Self {
        Self::Refused(error)
    }
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "[{AI}]: Missing lock of {path}"),
            Self::Refused(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LockError {}

/// Project file with other locks.
pub(crate) struct Relocked {
    pub(crate) project: ProjectPath,
    pub(crate) text: Vec<u8>,
    /// Sorted by path.
    pub(crate) locks: Vec<Locked>,
}

/// Writes the digests of the present contents into locks, and adds the locks of the
/// files `added`, all or none.
pub(crate) fn lock(
    base: &LoadedProject,
    present: Relock<'_>,
    added: &[String],
) -> Result<Relocked, LockError> {
    let file = base.project();
    let error = |headline: String| LockError::Refused(Error::new(AI, headline));
    let content = |name: &str| {
        let mut inputs = base.inputs();
        let input = inputs.find(|input| input.name == name);
        let path = ProjectPath::new(name);
        let (Some(input), Some(path)) = (input, path) else {
            return Err(error(format!("Unknown path {}", nf_core::Shown(name))));
        };
        if name == file.path() {
            return Err(error(format!("Invalid lock of {path}, project file")));
        }
        if file.content().access(&path) == Access::Edit {
            return Err(error(format!("Invalid lock of {path}, level edit")));
        }
        Ok((path, Digest::of(&input.bytes)))
    };

    let ai = file.content().ai.as_ref();
    // A lock keeps AI clients from a change. Without the node they change no file, and
    // whether they get a level is up to the user.
    if ai.is_none() && !added.is_empty() {
        return Err(error(format!("Missing ai node in {}", file.path())));
    }
    let locks = || ai.into_iter().flat_map(|ai| &ai.locks);
    let mut names: Vec<&str> = match present {
        Relock::Files(names) => names.iter().map(String::as_str).collect(),
        Relock::All => locks().map(Named::name).collect(),
    };
    names.sort_unstable();
    names.dedup();
    let mut result = Vec::new();
    for name in names {
        let (path, digest) = content(name)?;
        let Some(old) = locks().find(|lock| lock.name() == name) else {
            return Err(LockError::Missing(path));
        };
        let old = old.sha256.value;
        let change = if old == digest {
            LockChange::Unchanged
        } else {
            LockChange::Replaced { old }
        };
        result.push(Locked {
            path,
            digest,
            change,
        });
    }
    for name in added {
        let (path, digest) = content(name)?;
        let is_new = |lock: &Locked| lock.path == path && lock.change == LockChange::Added;
        if locks().any(|lock| lock.name() == name) || result.iter().any(is_new) {
            return Err(error(format!("Duplicate lock of {path}")));
        }
        result.push(Locked {
            path,
            digest,
            change: LockChange::Added,
        });
    }
    result.sort_by(|a, b| a.path.cmp(&b.path));

    let unreadable = || Error::new(EDIT, format!("Cannot read {}", file.path()));
    let project = ProjectPath::new(file.path()).ok_or_else(unreadable)?;
    let input = base.inputs().find(|input| input.name == file.path());
    let input = input.ok_or_else(unreadable)?;
    let source = Source::parse(&project, input.bytes.clone(), Kind::Project);
    let source = source.map_err(|_| unreadable())?;
    let mut document = source.document.clone();
    for lock in &result {
        write(&mut document, lock).map_err(|refusal| refusal.error)?;
    }
    let text = if document == source.document {
        input.bytes.clone()
    } else {
        let changed = source.with(&project, &document);
        let changed = changed.map_err(|errors| invalid_result(&project, &errors).error)?;
        changed.file.bytes.clone()
    };
    Ok(Relocked {
        project,
        text,
        locks: result,
    })
}

/// Writes a lock into the tree of the project file.
fn write(document: &mut Document, lock: &Locked) -> Outcome {
    let digest = lock.digest.to_string();
    let missing = || Refusal::new(format!("Cannot change lock of {}", lock.path));
    let ai = tree::child(document.nodes_mut(), "ai").ok_or_else(missing)?;
    match lock.change {
        LockChange::Unchanged => Ok(()),
        LockChange::Replaced { .. } => {
            let node = tree::find(ai.children_mut(), "lock", &lock.path);
            tree::respell_property(node.ok_or_else(missing)?, "sha256", &digest)
        }
        LockChange::Added => {
            let mut node = tree::node("lock")?;
            node.push_arg(tree::quoted(&lock.path));
            node.set_prop(tree::word("sha256")?, tree::quoted(&digest));
            tree::insert(ai.children_mut(), tree::AI, node, Slot::Sorted)
        }
    }
}
