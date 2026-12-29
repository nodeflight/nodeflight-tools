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

//! `nfutil new`.

use nf_app::create::{NewProjectError, new_project};

use crate::check::print_text;
use crate::cli::NewArgs;
use crate::{Failure, Status, input};

/// Creates the project, unless the catalog has errors or does not fit it.
pub fn run(arguments: &NewArgs) -> Result<Status, Failure> {
    match new_project(&arguments.name, &arguments.catalog, &arguments.out) {
        Ok(_) => Ok(Status::Success),
        Err(NewProjectError::Name(name)) => Err(input::invalid_name(&name)),
        Err(NewProjectError::Catalog(errors) | NewProjectError::Project(errors)) => {
            print_text(&errors)?;
            Ok(Status::Findings)
        }
        Err(NewProjectError::Create(error)) => Err(error.into()),
    }
}
