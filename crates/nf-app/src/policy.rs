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

//! What AI clients may change in a project.
//!
//! A client with the consent of the user reads every file of the project. It
//! changes a file only when both the consent and the level of the file are
//! `edit`. The level comes from the `ai` node of the project file
//! ([`Ai::access`]), and is `read` without one. While the project file has errors,
//! or a path of the node cannot be resolved, no file changes.
//!
//! A file can have several paths: through the name of the project directory,
//! through a symbolic link, or in another case on a file system that ignores
//! it. The rule is therefore applied to the path as the project spells it and
//! to the path that the storage resolves, each with and without regard to
//! case. The lowest result counts, so that another spelling never gives more
//! access than the one of the level. A file with several hard links counts as
//! several files.

use nf_core::model::{Access, Ai, Items, Level, Project, ProjectPath};

use crate::error::{ACCESS, Error};
use crate::storage::Storage;

/// Who edits or reads a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The user, whom no level restricts.
    User,
    /// An AI client.
    Ai,
}

/// Rules for one origin, for one state of the project file.
pub(crate) enum Policy {
    Unrestricted,
    /// The project file has errors, or its `ai` node has a path that the storage
    /// cannot resolve. A client changes nothing.
    Unknown,
    Ai(Rules),
}

pub(crate) struct Rules {
    consent: Access,
    views: Vec<View>,
}

/// Way to name a file.
#[derive(Clone, Copy)]
struct Naming {
    is_resolved: bool,
    ignores_case: bool,
}

const NAMINGS: [Naming; 4] = [
    Naming {
        is_resolved: false,
        ignores_case: false,
    },
    Naming {
        is_resolved: false,
        ignores_case: true,
    },
    Naming {
        is_resolved: true,
        ignores_case: false,
    },
    Naming {
        is_resolved: true,
        ignores_case: true,
    },
];

/// The `ai` node with the paths of one naming.
struct View {
    naming: Naming,
    ai: Ai,
    locks: Vec<ProjectPath>,
    /// Lowest level of a path that is the directory of the project file, for
    /// which there is no project path.
    root: Option<Access>,
}

/// What a path names.
enum Place {
    Root,
    Path(ProjectPath),
}

impl Naming {
    /// Returns the name of a file or directory; `None` when the storage cannot
    /// tell it, or it is no project path.
    fn place(self, original: &str, storage: &dyn Storage) -> Option<Place> {
        let fold = |path: String| {
            if self.ignores_case {
                path.to_lowercase()
            } else {
                path
            }
        };
        let mut path = fold(original.to_owned());
        if self.is_resolved {
            let root = fold(storage.resolve("").ok()?);
            path = relative(&root, &fold(storage.resolve(original).ok()?));
            if path.is_empty() {
                return Some(Place::Root);
            }
        }
        ProjectPath::new(&path).map(Place::Path)
    }
}

/// Returns the path that leads from the directory `root` to `path`, both
/// absolute.
fn relative(root: &str, path: &str) -> String {
    let parts = |path: &str| -> Vec<String> {
        let parts = path.split('/').filter(|part| !part.is_empty());
        parts.map(str::to_owned).collect()
    };
    let (root, path) = (parts(root), parts(path));
    let common = root.iter().zip(&path).take_while(|(a, b)| a == b).count();
    let up = root[common..].iter().map(|_| "..");
    let down = path[common..].iter().map(String::as_str);
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// Returns whether a path from a directory leads out of it. A name can begin
/// with two dots as well.
fn is_outside(path: &str) -> bool {
    path.split('/').next() == Some("..")
}

fn rank(access: Access) -> u8 {
    match access {
        Access::Off => 0,
        Access::Read => 1,
        Access::Edit => 2,
    }
}

fn lower(a: Access, b: Access) -> Access {
    if rank(a) <= rank(b) { a } else { b }
}

impl View {
    /// Names the paths of the `ai` node; `None` when one has no name, since it
    /// could cover any file.
    fn new(ai: &Ai, naming: Naming, storage: &dyn Storage) -> Option<Self> {
        let mut root = None;
        let mut levels: Vec<Level> = Vec::new();
        for level in &ai.levels {
            let access = level.access;
            match naming.place(&level.path.value, storage)? {
                Place::Root => root = Some(root.map_or(access, |root| lower(root, access))),
                Place::Path(path) => {
                    // Two levels can name one place.
                    match levels.iter_mut().find(|level| level.path.value == path) {
                        Some(level) => level.access = lower(level.access, access),
                        None => levels.push(Level {
                            path: path.into(),
                            access,
                        }),
                    }
                }
            }
        }
        let mut locks = Vec::new();
        for lock in &ai.locks {
            if let Place::Path(path) = naming.place(&lock.path.value, storage)? {
                locks.push(path);
            }
        }
        Some(Self {
            naming,
            ai: Ai {
                default: ai.default,
                levels: Items::new(levels)?,
                locks: Items::default(),
            },
            locks,
            root,
        })
    }

    /// Returns the name of a file; `None` for one that the storage cannot resolve.
    fn path(&self, path: &str, storage: &dyn Storage) -> Option<ProjectPath> {
        match self.naming.place(path, storage)? {
            Place::Path(path) => Some(path),
            // A directory is no file.
            Place::Root => None,
        }
    }

    fn access(&self, path: &str, storage: &dyn Storage) -> Access {
        let Some(path) = self.path(path, storage) else {
            return Access::Read;
        };
        let access = self.ai.access(&path);
        match self.root {
            Some(root) if !is_outside(&path) => lower(access, root),
            _ => access,
        }
    }

    fn is_locked(&self, path: &str, storage: &dyn Storage) -> bool {
        let path = self.path(path, storage);
        path.is_none_or(|path| self.locks.contains(&path))
    }
}

impl Policy {
    /// Reads the rules that a project has for AI clients; `None` for a project file
    /// with errors.
    pub(crate) fn of_client(
        project: Option<&Project>,
        consent: Access,
        storage: &dyn Storage,
    ) -> Self {
        let Some(project) = project else {
            return Self::Unknown;
        };
        let without = Ai::default();
        let ai = project.ai.as_ref().unwrap_or(&without);
        let views = NAMINGS.map(|naming| View::new(ai, naming, storage));
        let views: Option<Vec<View>> = views.into_iter().collect();
        views.map_or(Self::Unknown, |views| Self::Ai(Rules { consent, views }))
    }

    /// Returns the access to the file at `path`.
    pub(crate) fn access(&self, path: &str, storage: &dyn Storage) -> Access {
        match self {
            Self::Unrestricted => Access::Edit,
            Self::Unknown => Access::Read,
            Self::Ai(rules) => {
                let levels = rules.views.iter().map(|view| view.access(path, storage));
                levels.fold(rules.consent, lower)
            }
        }
    }

    /// Checks that the levels are known, before the check of each file. Without
    /// them, a batch, an undo or a save fails also when it changes nothing.
    pub(crate) fn check_known(&self) -> Result<(), Error> {
        match self {
            Self::Unrestricted | Self::Ai(_) => Ok(()),
            Self::Unknown => {
                let headline = "Cannot change project, levels unknown";
                Err(Error::new(ACCESS, headline.to_owned()))
            }
        }
    }

    /// Checks that the file at `path` may change.
    pub(crate) fn check_edit(
        &self,
        path: &ProjectPath,
        storage: &dyn Storage,
    ) -> Result<(), Error> {
        let reason = match self {
            Self::Unrestricted => return Ok(()),
            Self::Unknown => "level unknown",
            Self::Ai(Rules { views, .. }) => {
                if views.iter().any(|view| view.path(path, storage).is_none()) {
                    "path unresolved"
                } else if views.iter().any(|view| view.is_locked(path, storage)) {
                    "locked"
                } else if self.access(path, storage) == Access::Edit {
                    return Ok(());
                } else {
                    "level read"
                }
            }
        };
        Err(Error::new(
            ACCESS,
            format!("Cannot change {path}, {reason}"),
        ))
    }

    /// Checks that a new file may be written at `path`: with the level `edit`,
    /// and in the directory of the project file, also through links.
    pub(crate) fn check_create(
        &self,
        path: &ProjectPath,
        storage: &dyn Storage,
    ) -> Result<(), Error> {
        self.check_edit(path, storage)?;
        if matches!(self, Self::Unrestricted) {
            return Ok(());
        }
        let is_inside = match (storage.resolve(""), storage.resolve(path)) {
            (Ok(root), Ok(file)) => !is_outside(&relative(&root, &file)),
            _ => false,
        };
        if is_inside {
            return Ok(());
        }
        let headline = format!("Cannot create {path}, outside of project directory");
        Err(Error::new(ACCESS, headline))
    }
}
