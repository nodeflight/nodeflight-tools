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

//! What a device has after a deployment that did not end well.

use std::time::Duration;

use nf_device::build::{Build, BuildFile};
use nfcp::client::{Comparison, UptimeSample};
use nfcp::error::Failure as Refusal;
use nfcp::file::DevicePath;
use nfcp::identity::{Configuration, Identity, LoadEnd};
use nfcp::{Client, Clock, Error, Session, Transport};

use crate::console::Console;

/// Time for a device to return, and to load its configuration.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Number of times that the device is asked before its state counts as
/// unknown. A fault can hit the questions as well.
const ATTEMPTS: u32 = 3;

/// What a deployment knows of a file without asking the device again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The device had the content already.
    Current,
    /// The path has its old content, or no file.
    Old { exists: bool },
    /// As `Old`, and the temporary file may exist.
    Staged { exists: bool },
    /// The rename was sent, and its end is not known.
    Renaming,
    /// The path has the new content.
    Renamed,
}

/// Progress of a deployment, for the report after a failure.
#[derive(Debug, Default)]
pub struct Progress {
    /// Uptime before the first change.
    pub start: Option<UptimeSample>,
    /// In the order of [`Build::files`]; empty until every file is compared.
    pub steps: Vec<Step>,
    /// The restart was requested.
    pub restart_sent: bool,
}

impl Progress {
    /// Reports whether the deployment may have changed anything of the device.
    pub fn has_effects(&self) -> bool {
        let is_change = |step: &Step| !matches!(step, Step::Current | Step::Old { .. });
        self.restart_sent || self.steps.iter().any(is_change)
    }
}

/// Content of a path of the build on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    /// The one of the build.
    New,
    Old,
    Missing,
    Unknown,
}

impl Content {
    fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Old => "old",
            Self::Missing => "missing",
            Self::Unknown => "unknown",
        }
    }
}

/// Answers of the device after a failure.
struct Answers {
    contents: Vec<Content>,
    temporaries: Vec<DevicePath>,
    is_restarted: Option<bool>,
    identity: Identity,
}

/// Finds out what the device has, removes temporary files that are of no use,
/// and prints the result as messages.
pub fn report<T: Transport, C: Clock>(
    client: &mut Client<T, C>,
    build: &Build,
    progress: &Progress,
    console: &mut Console<'_>,
) {
    if !progress.has_effects() {
        console.message("device: no file written");
        return;
    }
    let mut answers = Err(Error::LinkLost);
    for _ in 0..ATTEMPTS {
        answers = client
            .reconnect(TIMEOUT)
            .and_then(|mut session| ask(&mut session, build, progress));
        if answers.is_ok() {
            break;
        }
    }
    match answers {
        Ok(answers) => {
            for (file, content) in build.files().zip(&answers.contents) {
                console.message(format!("device: {}: {}", file.path, content.as_str()));
            }
            for path in &answers.temporaries {
                console.message(format!("device: {path}: temporary file left"));
            }
            if is_mixture(build, progress, &answers.contents) {
                console.message("device: mixture of old and new files, loaded at every restart");
            }
            console.message(match answers.is_restarted {
                Some(true) => "device: restarted since start of deployment",
                Some(false) => "device: not restarted",
                None => "device: restart unknown",
            });
            console.message(configuration(&answers.identity, build));
        }
        Err(error) => {
            console.message(&error);
            console.message("device: out of reach, state before the failure:");
            let content = |step: &Step| match step {
                Step::Current | Step::Renamed => Content::New,
                Step::Old { exists: true } | Step::Staged { exists: true } => Content::Old,
                Step::Old { exists: false } | Step::Staged { exists: false } => Content::Missing,
                Step::Renaming => Content::Unknown,
            };
            let contents: Vec<Content> = progress.steps.iter().map(content).collect();
            for ((file, step), content) in build.files().zip(&progress.steps).zip(&contents) {
                console.message(format!("device: {}: {}", file.path, content.as_str()));
                if matches!(step, Step::Staged { .. } | Step::Renaming) {
                    let path = &file.temporary;
                    console.message(format!("device: {path}: temporary file possibly left"));
                }
            }
            if is_mixture(build, progress, &contents) {
                console.message("device: mixture of old and new files possible");
            }
            console.message(if progress.restart_sent {
                "device: restart requested, end unknown"
            } else {
                "device: restart unknown"
            });
        }
    }
    console.message("device: deploy can be repeated");
}

/// Reports whether the deployment gave some netlists their new content and not
/// all: neither build has these files together.
fn is_mixture(build: &Build, progress: &Progress, contents: &[Content]) -> bool {
    let files = build.files().zip(&progress.steps).zip(contents);
    let netlists: Vec<(Step, Content)> = files
        .filter(|((file, _), _)| build.is_netlist(file))
        .map(|((_, step), content)| (*step, *content))
        .collect();
    let is_replaced = |(step, content)| step != Step::Current && content == Content::New;
    netlists.iter().copied().any(is_replaced)
        && netlists.iter().any(|(_, content)| *content != Content::New)
}

fn ask<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &Progress,
) -> Result<Answers, Error> {
    match session.wait_loaded(TIMEOUT) {
        // The files can be read while the configuration loads.
        Ok(_) | Err(Error::LoadTimeout) => {}
        Err(error) => return Err(error),
    }
    let mut contents = Vec::new();
    let mut temporaries = Vec::new();
    for file in build.files() {
        let content = content(session, file)?;
        contents.push(content);
        if !exists(session, &file.temporary)? {
            continue;
        }
        // The file is the only one with the new content when its target is
        // missing, and of no use otherwise.
        if content != Content::Missing {
            match session.remove(&file.temporary) {
                Err(error) if error.failure().is_none() => return Err(error),
                _ => {}
            }
            if !exists(session, &file.temporary)? {
                continue;
            }
        }
        temporaries.push(file.temporary.clone());
    }
    let now = session.sample_uptime()?;
    Ok(Answers {
        contents,
        temporaries,
        is_restarted: progress.start.map(|start| start.is_before_restart(&now)),
        identity: session.identity()?,
    })
}

fn content<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    file: &BuildFile,
) -> Result<Content, Error> {
    match session.compare_file(&file.path, &file.bytes) {
        Ok(Comparison::Same) => Ok(Content::New),
        Ok(Comparison::Differs { .. }) => Ok(Content::Old),
        Err(error) if error.failure() == Some(Refusal::NotFound) => Ok(Content::Missing),
        Err(error) => Err(error),
    }
}

fn exists<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
) -> Result<bool, Error> {
    match session.stat(path) {
        Ok(_) => Ok(true),
        Err(error) if error.failure() == Some(Refusal::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Reports whether the device runs the configuration of the build, with its
/// values.
pub fn runs(identity: &Identity, build: &Build) -> bool {
    let manifest = &build.manifest;
    matches!(
        identity.configuration,
        Configuration::Loaded { end: LoadEnd::Complete, config_digest, param_digest }
            if config_digest.0 == *manifest.config_digest.as_bytes()
                && param_digest.is_some_and(|d| d.0 == *manifest.param_digest.as_bytes())
    )
}

fn configuration(identity: &Identity, build: &Build) -> String {
    match identity.configuration {
        Configuration::Loading => "device: configuration still loading".to_owned(),
        Configuration::Loaded { .. } if runs(identity, build) => {
            "device: runs configuration of build".to_owned()
        }
        Configuration::Loaded {
            end, config_digest, ..
        } => {
            let end = match end {
                LoadEnd::Complete => "complete",
                _ => "stopped",
            };
            format!("device: runs other configuration {config_digest}, load {end}")
        }
    }
}
