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

//! New projects without blocks.

use std::fmt;
use std::path::{Path, PathBuf};

use nf_core::Shown;
use nf_core::compile::compile;
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::model::{Graph, Hardware, Items, Name};

use super::{CreateError, Files, catalog, check_free, create, project};
use crate::error::PROJECT;

const NAME: &str = "name error";
const CATALOG: &str = "catalog error";

/// Reason why a project is not created. `Display` writes `[<code>]: <headline>`, with the
/// first one of several errors.
#[derive(Debug)]
pub enum NewProjectError {
    /// The text is not the name of a project.
    Name(String),
    /// The catalog has these errors: at least one, sorted.
    Catalog(Vec<Diagnostic>),
    /// The catalog has no errors by itself, and the project with it has these: at least
    /// one, sorted. Their paths are those that the files would have.
    Project(Vec<Diagnostic>),
    Create(CreateError),
}

impl From<CreateError> for NewProjectError {
    fn from(error: CreateError) -> Self {
        Self::Create(error)
    }
}

impl fmt::Display for NewProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(text) => {
                let (text, rule) = (Shown(text), project::name_rule());
                write!(f, "[{NAME}]: Invalid project name {text}, expected {rule}")
            }
            Self::Catalog(errors) => {
                let first = errors.first();
                let reason = first.map(|e| format!(", {} in {}", e.headline, Shown(&e.path)));
                write!(
                    f,
                    "[{CATALOG}]: Invalid catalog{}",
                    reason.unwrap_or_default()
                )
            }
            Self::Project(errors) => {
                let reason = errors.first().map(|e| format!(", {}", e.headline));
                let reason = reason.unwrap_or_default();
                write!(f, "[{PROJECT}]: Cannot use catalog for project{reason}")
            }
            Self::Create(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for NewProjectError {}

/// Creates a project without blocks in `directory`, which is missing or empty, with a
/// copy of `catalog`. Returns the path of the project file. After an error, nothing is
/// written.
pub fn new_project(
    name: &str,
    catalog: &Path,
    directory: &Path,
) -> Result<PathBuf, NewProjectError> {
    let name = project::parse_name(name).ok_or_else(|| NewProjectError::Name(name.to_owned()))?;
    check_free(directory)?;
    let source = catalog::read(catalog)?.map_err(NewProjectError::Catalog)?;
    let hardware = Hardware {
        doc: None,
        peripherals: Items::default(),
    };
    let files = project::files(&name, &Graph::default(), &hardware, &source.files);
    check(&name, &files).map_err(|errors| {
        NewProjectError::Project(project::locate_errors(directory, errors).collect())
    })?;
    create(directory, &files)?;
    Ok(directory.join(project::project_path(&name)))
}

/// Compiles the project, since the netlists of a valid catalog can define its stage or
/// include files that it does not have.
fn check(name: &Name, files: &Files) -> Result<(), Vec<Diagnostic>> {
    let project = project::load(name, files)?;
    compile(&project).map(drop).map_err(|mut found| {
        found.retain(|diagnostic| diagnostic.severity == Severity::Error);
        found
    })
}

#[cfg(test)]
mod tests {
    use super::NewProjectError;
    use nf_core::diagnostic::at_start;

    #[test]
    fn errors_have_a_code_and_the_first_reason() {
        let errors = || {
            let error = |headline: &str| {
                at_start("a/b.nfnet".to_owned(), "stage error", headline.to_owned())
            };
            vec![error("Duplicate stage x"), error("Duplicate stage y")]
        };
        for (error, expected) in [
            (
                NewProjectError::Name("a b".to_owned()),
                "[name error]: Invalid project name a b, expected identifier of at most \
                 31 bytes other than main and vars",
            ),
            (
                NewProjectError::Catalog(errors()),
                "[catalog error]: Invalid catalog, Duplicate stage x in a/b.nfnet",
            ),
            (
                NewProjectError::Project(errors()),
                "[project error]: Cannot use catalog for project, Duplicate stage x",
            ),
        ] {
            assert_eq!(error.to_string(), expected);
        }
    }
}
