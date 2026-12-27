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

//! Manifest of the output, and the check of the netlists that it identifies.

use super::device::{BOOT, Device, Internal};
use super::{TOOL, VERSION};
use crate::catalog::Catalog;
use crate::diagnostic::Severity;
use crate::model::{
    DevicePath, Digest, FileDigest, Firmware, LoadedProject, Manifest, ManifestComments, Release,
    Tool, Word,
};
use crate::netlist::Load;

/// Checks the netlists as the device loads them, and writes their manifest.
/// `netlists` holds path on the device and bytes, `main.nfnet` first.
///
/// Returns the findings for netlists that the device rejects.
pub(super) fn write(
    project: &LoadedProject,
    internal: &Internal<'_>,
    netlists: &[(String, Vec<u8>)],
    catalog: &Catalog,
) -> Result<String, Vec<String>> {
    let mut device = Device::new(internal);
    for (path, bytes) in netlists {
        device.insert(path.clone(), bytes.clone());
    }
    let mut findings = device.check(BOOT, catalog);
    // Without an `inc` line in the boot file, the load does not cover the
    // output.
    for (main, _) in netlists.iter().take(1) {
        if device.loads(BOOT, main) == Some(false) {
            findings.extend(device.check(main, catalog));
        }
    }
    findings.retain(|finding| finding.severity == Severity::Error);
    if !findings.is_empty() {
        return Err(findings.iter().map(ToString::to_string).collect());
    }
    let Some(Load::Complete(loaded)) = device.load(BOOT) else {
        return Err(vec!["incomplete load".to_owned()]);
    };

    let files = netlists.iter().map(|(path, bytes)| {
        Some(FileDigest {
            path: DevicePath::new(path)?,
            sha256: Digest::of(bytes),
        })
    });
    let index = &project.catalog().index;
    let manifest = || {
        Some(Manifest {
            project: project.project().content().name.value.clone(),
            tool: Tool {
                name: Word::new(TOOL)?,
                version: Release::parse(VERSION)?,
            },
            firmware: Firmware {
                deployment: index.deployment.clone(),
                commit: index.commit.clone(),
                build_id: index.build_id.clone(),
            },
            config_digest: loaded.config_digest(),
            param_digest: loaded.param_digest(),
            files: files.collect::<Option<_>>()?,
            sources: project.input_digests(),
        })
    };
    let Some(manifest) = manifest() else {
        return Err(vec!["invalid manifest".to_owned()]);
    };
    let internal = internal.paths().collect::<Vec<_>>().join(", ");
    Ok(manifest.to_text_with(&ManifestComments {
        header: &format!("Written by {TOOL}; do not edit"),
        digests: &format!("Over {internal} and the files below, as the firmware computes it"),
        sources: &format!(
            "Every input file, relative to {}, sorted by path; no commit, no time stamp.",
            project.project().path()
        ),
    }))
}
