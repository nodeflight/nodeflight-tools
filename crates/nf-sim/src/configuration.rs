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

//! Compiled project on the disk of the simulation.

use std::error::Error;
use std::fmt;

use nf_core::compile::{MANIFEST_FILE, OutputFile, compile};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{DevicePath, LoadedProject, Manifest, SourceFile};

use crate::identity::Identity;
use crate::image::{Image, ImageError};

/// Directory of the output on the disk, below `/int`.
const DIRECTORY: &str = "nf";

/// Configuration for the native firmware, with what it reports for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Configuration {
    pub image: Image,
    /// Values that the records of a run have.
    pub identity: Identity,
    /// Warnings and infos of the compiler, sorted for output.
    pub diagnostics: Vec<Diagnostic>,
}

/// Reason why a project has no configuration for the native firmware.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigurationError {
    /// The project has errors, sorted for output.
    Project(Vec<Diagnostic>),
    Image(ImageError),
}

impl Configuration {
    /// Compiles a project whose catalog is the one of the native firmware.
    ///
    /// The native firmware has one disk, `/int`. The netlists go to `/int/nf`
    /// instead of the directory that the project names, and `/int/boot.nfnet`
    /// includes them and nothing else: it takes the place of the boot file of
    /// the catalog. Of the output of `nfbuild`, the `inc` lines alone differ, so
    /// the config digest is not the one of its manifest. The parameter digest is
    /// the same if the boot file of the catalog has no `var` lines.
    pub fn compile(project: LoadedProject) -> Result<Self, ConfigurationError> {
        let directory = DevicePath::new(&format!("/int/{DIRECTORY}"));
        let project = project.relocated(directory.expect("directory is a device path"));
        let compiled = compile(&project).map_err(ConfigurationError::Project)?;
        let is_manifest = |file: &&OutputFile| file.name == MANIFEST_FILE;
        let (manifests, netlists): (Vec<_>, Vec<_>) = compiled.files.iter().partition(is_manifest);
        let manifest = manifests.first().map_or(&[][..], |file| &file.bytes);
        let manifest = Manifest::parse(&SourceFile {
            name: MANIFEST_FILE.to_owned(),
            bytes: manifest.to_vec(),
        });
        let manifest = manifest.map_err(ConfigurationError::Project)?;

        let output: Vec<_> = netlists
            .iter()
            .map(|file| (format!("{DIRECTORY}/{}", file.name), &file.bytes[..]))
            .collect();
        let internal = project.catalog().loaded_netlists();
        let internal = internal
            .iter()
            .map(|(name, source)| (*name, &source.bytes[..]));
        let files = output.iter().map(|(path, bytes)| (path.as_str(), *bytes));
        let image = Image::new(internal.chain(files)).map_err(ConfigurationError::Image)?;
        Ok(Self {
            image,
            identity: Identity {
                build_id: manifest.firmware.build_id,
                config_digest: manifest.config_digest,
                parameter_digest: manifest.param_digest,
            },
            diagnostics: compiled.diagnostics,
        })
    }
}

impl fmt::Display for ConfigurationError {
    /// Writes one line per error.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Project(diagnostics) => {
                let lines: Vec<_> = diagnostics.iter().map(ToString::to_string).collect();
                f.write_str(&lines.join("\n"))
            }
            Self::Image(error) => error.fmt(f),
        }
    }
}

impl Error for ConfigurationError {}
