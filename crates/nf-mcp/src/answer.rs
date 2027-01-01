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
//! Answers and errors of the tools.

use std::convert::Infallible;
use std::fmt;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use nf_app::query::{Diagnostics, Finding, Query, StepAnswer};
use nf_app::{
    Additions, BatchError, Revision, Revisions, ScenarioState, ScenarioUse, Storage, View,
};
use nf_core::diff;
use nf_core::digest::Digest;
use nf_core::format::FileKind;
use nf_core::model::SourceFile;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;

use crate::device::DeviceError;
use crate::editor::{Busy, Picture, PictureError, Sight, ViewError};
use crate::host::{EditError, Held, Unavailable};

/// Largest text of an answer in bytes, some 20000 tokens.
pub(crate) const LIMIT: usize = 60_000;

/// Diagnostics beside an answer at most. `get_diagnostics` has all.
const DIAGNOSTICS: usize = 50;

/// Reason why a call has no answer. The text is for the client.
#[derive(Debug)]
pub(crate) enum Failure {
    /// Headline about the arguments.
    Argument(String),
    Unavailable(Unavailable),
    Held(Held),
    Project(nf_app::Error),
    Refused(BatchError),
    /// The batch adds these blocks, and the editor asks the user about it.
    Asked(Additions),
    /// The edit did not reach the storage.
    NotSaved(nf_app::Error),
    /// The window of the editor is as before.
    View(ViewFailure),
    Picture(PictureFailure),
    Device(DeviceFailure),
    /// The answer has no JSON form.
    Internal,
    /// The program has panicked in the call. The reason is on stderr.
    Panic,
    /// The answer is beyond the limit.
    Large {
        size: usize,
        hint: &'static str,
    },
}

/// Reason why a window does not show what a client asks for.
#[derive(Debug)]
pub(crate) enum ViewFailure {
    Busy(Busy),
    Silent,
    Restless,
    /// The names are those of texts that the window does not show.
    Invalid,
    /// Error of the window.
    Unknown(String),
}

/// Reason why there is no picture of a window.
#[derive(Debug)]
pub(crate) enum PictureFailure {
    Hidden,
    Silent,
}

/// Reason why a client reads nothing of a device.
#[derive(Debug)]
pub(crate) enum DeviceFailure {
    Denied,
    Silent,
    Missing,
    Unread,
    Refused,
    Busy,
    Barred(&'static str),
    Failed(String),
}

impl fmt::Display for DeviceFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Denied => "[access error]: Cannot read device, not allowed in editor",
            Self::Silent => "[editor error]: Missing answer of window about device",
            Self::Missing => "[device error]: No connected device",
            Self::Unread => "[device error]: Params of device not known yet",
            Self::Refused => "[device error]: Cannot read params, refused by device",
            Self::Busy => "[device error]: Cannot read values, other read in progress",
            Self::Barred(reason) => {
                return write!(f, "[device error]: Cannot read values: {reason}");
            }
            Self::Failed(error) => error,
        })
    }
}

impl From<DeviceError> for Failure {
    fn from(error: DeviceError) -> Self {
        Self::Device(match error {
            DeviceError::Unavailable(reason) => return Self::Unavailable(reason),
            DeviceError::Denied => DeviceFailure::Denied,
            DeviceError::Silent => DeviceFailure::Silent,
            DeviceError::Missing => DeviceFailure::Missing,
            DeviceError::Unread => DeviceFailure::Unread,
            DeviceError::Refused => DeviceFailure::Refused,
            DeviceError::Source(name) => {
                let name = nf_core::Shown(&name);
                return Self::Argument(format!("Invalid source {name}"));
            }
            DeviceError::Busy => DeviceFailure::Busy,
            DeviceError::Barred(reason) => DeviceFailure::Barred(reason),
            DeviceError::Failed(error) => DeviceFailure::Failed(error),
        })
    }
}

impl fmt::Display for PictureFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hidden => "[view error]: Cannot take screenshot, window hidden",
            Self::Silent => "[editor error]: Missing picture of window",
        })
    }
}

impl From<PictureError> for Failure {
    fn from(error: PictureError) -> Self {
        Self::Picture(match error {
            PictureError::Unavailable(reason) => return Self::Unavailable(reason),
            PictureError::Hidden => PictureFailure::Hidden,
            PictureError::Silent => PictureFailure::Silent,
        })
    }
}

impl fmt::Display for ViewFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy(Busy::Dialog) => "[view error]: Cannot change view, dialog open in editor",
            Self::Busy(Busy::Text) => "[view error]: Cannot change view, text entry of user open",
            Self::Busy(Busy::Menu) => "[view error]: Cannot change view, menu open in editor",
            Self::Busy(Busy::Action) => {
                "[view error]: Cannot change view, action of user in progress"
            }
            Self::Silent => "[editor error]: Missing answer of window, view unchanged",
            Self::Restless => {
                "[conflict error]: Cannot change view, project changed during each attempt"
            }
            Self::Invalid => "[view error]: Cannot show items, project has errors",
            Self::Unknown(error) => error,
        })
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Argument(headline) => write!(f, "[argument error]: {headline}"),
            Self::Unavailable(Unavailable::Unreadable) => {
                f.write_str("[project error]: Cannot read project")
            }
            Self::Unavailable(Unavailable::Ended) => {
                f.write_str("[access error]: Cannot access project, access ended")
            }
            Self::Held(held) => f.write_str(match held {
                Held::ChangedFiles => {
                    "[conflict error]: Cannot edit, files changed on disk, choice of user in editor first"
                }
                Held::Question => {
                    "[conflict error]: Cannot edit, answer of user to question in editor first"
                }
                Held::Confirmation => {
                    "[conflict error]: Cannot ask user, another edit waits for answer in editor"
                }
                Held::Silent => "[editor error]: Missing answer of window, edit dropped",
                Held::Restless => {
                    "[conflict error]: Cannot edit, project changed during each attempt, edit dropped"
                }
            }),
            Self::Project(error) => error.fmt(f),
            Self::Refused(error) => error.fmt(f),
            Self::Asked(additions) => {
                write!(f, "[confirmation error]: {additions}, user asked in editor")
            }
            Self::NotSaved(error) => write!(f, "{error}, edit dropped, read the files again"),
            Self::View(failure) => failure.fmt(f),
            Self::Picture(failure) => failure.fmt(f),
            Self::Device(failure) => failure.fmt(f),
            Self::Internal => f.write_str("[internal error]: Cannot write answer"),
            Self::Panic => f.write_str("[internal error]: Fault in tool, read the files again"),
            Self::Large { size, hint } => {
                write!(
                    f,
                    "[size error]: Answer of {size} bytes, limit {LIMIT}: {hint}"
                )
            }
        }
    }
}

impl From<nf_app::Error> for Failure {
    fn from(error: nf_app::Error) -> Self {
        Self::Project(error)
    }
}

impl From<BatchError> for Failure {
    fn from(error: BatchError) -> Self {
        Self::Refused(error)
    }
}

impl From<Unavailable> for Failure {
    fn from(reason: Unavailable) -> Self {
        Self::Unavailable(reason)
    }
}

impl From<Infallible> for Failure {
    fn from(never: Infallible) -> Self {
        match never {}
    }
}

impl From<EditError<Self>> for Failure {
    fn from(error: EditError<Self>) -> Self {
        match error {
            EditError::Unavailable(reason) => Self::Unavailable(reason),
            EditError::Held(reason) => Self::Held(reason),
            EditError::Refused(error) => error,
            EditError::NotSaved(error) => Self::NotSaved(error),
        }
    }
}

impl<E: Into<Self>> From<ViewError<E>> for Failure {
    fn from(error: ViewError<E>) -> Self {
        Self::View(match error {
            ViewError::Unavailable(reason) => return Self::Unavailable(reason),
            ViewError::Refused(error) => return error.into(),
            ViewError::Busy(busy) => ViewFailure::Busy(busy),
            ViewError::Silent => ViewFailure::Silent,
            ViewError::Restless => ViewFailure::Restless,
            ViewError::Unknown(error) => ViewFailure::Unknown(error),
        })
    }
}

/// Answer of a tool, as its content blocks.
pub(crate) struct Answer(Vec<ContentBlock>);

impl Answer {
    pub(crate) fn text(text: String) -> Self {
        Self(vec![ContentBlock::text(text)])
    }

    pub(crate) fn json(value: &impl Serialize) -> Result<Self, Failure> {
        let text = serde_json::to_string(value);
        text.map(Self::text).map_err(|_| Failure::Internal)
    }

    /// Adds a text after the present ones.
    pub(crate) fn and(mut self, text: &str) -> Self {
        self.0.push(ContentBlock::text(text));
        self
    }

    /// Returns a picture after a text with its size.
    pub(crate) fn picture(picture: &Picture) -> Result<Self, Failure> {
        let mut answer = Self::json(&PictureHead::new(picture))?;
        let data = BASE64_STANDARD.encode(&picture.png);
        answer.0.push(ContentBlock::image(data, "image/png"));
        Ok(answer)
    }

    /// Refuses an answer that would fill the context of the client. `hint` says
    /// how to ask for less.
    pub(crate) fn limited(self, hint: &'static str) -> Result<Self, Failure> {
        let texts = self.0.iter().filter_map(ContentBlock::as_text);
        let size = texts.map(|block| block.text.len()).sum();
        if size > LIMIT {
            return Err(Failure::Large { size, hint });
        }
        Ok(self)
    }
}

/// Builds the result of a call. An error is a result as well, so that the
/// client reads its text.
pub(crate) fn result(answer: Result<Answer, Failure>) -> CallToolResult {
    match answer {
        Ok(Answer(blocks)) => CallToolResult::success(blocks),
        Err(failure) => CallToolResult::error(vec![ContentBlock::text(failure.to_string())]),
    }
}

/// Diagnostics of the project beside another answer, errors first.
#[derive(Serialize)]
struct Report {
    diagnostic: Vec<Finding>,
    /// Number of diagnostics that are left out.
    #[serde(skip_serializing_if = "is_zero")]
    omitted: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl From<Diagnostics> for Report {
    fn from(found: Diagnostics) -> Self {
        let mut diagnostic = found.diagnostic;
        diagnostic.sort_by_key(|finding| match finding.severity {
            "error" => 0,
            "warning" => 1,
            _ => 2,
        });
        let omitted = diagnostic.len().saturating_sub(DIAGNOSTICS);
        diagnostic.truncate(DIAGNOSTICS);
        Self {
            diagnostic,
            omitted,
        }
    }
}

/// Answer to an edit, an undo or a redo.
#[derive(Serialize)]
pub(crate) struct EditAnswer {
    /// `None` for an edit without effect.
    #[serde(flatten)]
    step: Option<StepAnswer>,
    #[serde(skip_serializing_if = "Revisions::is_empty")]
    revision: Revisions,
    /// `None` when no scenario has an old name since the edit.
    #[serde(skip_serializing_if = "Option::is_none")]
    scenarios: Option<ScenarioPaths>,
    #[serde(flatten)]
    report: Report,
}

/// Paths of the scenarios that have the old name of a renamed item, at least one.
#[derive(Serialize)]
struct ScenarioPaths {
    outdated: Vec<String>,
    unchecked: Vec<String>,
}

impl ScenarioPaths {
    fn of(scenarios: Vec<ScenarioUse>) -> Option<Self> {
        if scenarios.is_empty() {
            return None;
        }
        let is_outdated = |scenario: &ScenarioUse| scenario.state == ScenarioState::Outdated;
        let (outdated, unchecked): (Vec<_>, Vec<_>) = scenarios.into_iter().partition(is_outdated);
        let paths = |scenarios: Vec<ScenarioUse>| {
            let paths = scenarios.into_iter().map(|scenario| scenario.path);
            paths.collect()
        };
        Some(Self {
            outdated: paths(outdated),
            unchecked: paths(unchecked),
        })
    }
}

impl EditAnswer {
    pub(crate) fn new<S: Storage>(
        step: Option<StepAnswer>,
        revision: Revisions,
        query: &Query<'_, '_, S>,
    ) -> Self {
        Self {
            step,
            revision,
            scenarios: None,
            report: query.diagnostics().into(),
        }
    }

    /// Adds the scenarios that have an old name since the edit.
    pub(crate) fn with_scenarios(mut self, scenarios: Vec<ScenarioUse>) -> Self {
        self.scenarios = ScenarioPaths::of(scenarios);
        self
    }
}

/// What the window shows, with the revisions for its names.
#[derive(Serialize)]
pub(crate) struct ViewAnswer {
    #[serde(flatten)]
    sight: Sight,
    /// `None` while the project does not load, since the window shows an earlier state then.
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<Revisions>,
}

impl ViewAnswer {
    pub(crate) fn new<S: Storage>(view: &View<'_, S>, sight: Sight) -> Self {
        let revision = view.is_loaded().then(|| {
            let paths = sight.open.iter().map(|graph| &graph.path);
            let known = paths.filter_map(|path| Some((path.clone(), view.revision(path).ok()?)));
            known.collect()
        });
        Self { sight, revision }
    }
}

/// Text beside a picture of the window.
#[derive(Serialize)]
struct PictureHead {
    /// Width and height in pixels.
    size: [u32; 2],
    window: [u32; 2],
    /// Pixels of the picture per pixel of the window, 1 at most.
    scale: f64,
}

impl PictureHead {
    fn new(picture: &Picture) -> Self {
        let [longest, whole] = [picture.size, picture.window].map(|[w, h]| w.max(h));
        let scale = f64::from(longest) / f64::from(whole.max(1));
        Self {
            size: picture.size,
            window: picture.window,
            scale: (scale * 1000.0).round() / 1000.0,
        }
    }
}

/// Changes that a batch would make.
#[derive(Serialize)]
pub(crate) struct PreviewAnswer {
    file: Vec<FileChange>,
    #[serde(flatten)]
    report: Report,
}

#[derive(Serialize)]
struct FileChange {
    path: String,
    /// Lines as `nfutil edit --dry-run` prints them. None for a change of the
    /// spelling only.
    change: Vec<String>,
}

impl PreviewAnswer {
    pub(crate) fn new<S: Storage>(old: &View<'_, S>, new: &View<'_, S>) -> Self {
        // No command removes a file.
        let files = new.files().into_iter().filter_map(|file| {
            let read = |view: &View<'_, S>| {
                view.read(&file.path).ok().map(|bytes| SourceFile {
                    name: file.path.clone(),
                    bytes: bytes.to_vec(),
                })
            };
            let versions = [read(old), read(new)];
            if versions[0] == versions[1] {
                return None;
            }
            let kind = FileKind::of_path(&file.path)?;
            let changes = diff::file(kind, versions.each_ref().map(Option::as_ref));
            Some(FileChange {
                // Both versions are of a project that loads.
                change: changes.unwrap_or_default().lines(),
                path: file.path,
            })
        });
        Self {
            file: files.collect(),
            report: new.query().diagnostics().into(),
        }
    }
}

/// Output of the compiler, without the content.
#[derive(Serialize)]
struct OutputFile {
    name: String,
    size: usize,
    sha256: String,
}

/// Result of a build that writes nothing.
#[derive(Serialize)]
pub(crate) struct BuildAnswer {
    /// `None` for a project with errors.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<Vec<OutputFile>>,
    #[serde(flatten)]
    report: Report,
}

impl BuildAnswer {
    pub(crate) fn new<S: Storage>(view: &View<'_, S>) -> Self {
        let output = view.compile().ok().map(|compiled| {
            let files = compiled.files.into_iter().map(|file| OutputFile {
                size: file.bytes.len(),
                sha256: Digest::of(&file.bytes).to_string(),
                name: file.name,
            });
            files.collect()
        });
        Self {
            output,
            report: view.query().diagnostics().into(),
        }
    }
}

/// Place of a part of a file. The text is the next content block.
#[derive(Serialize)]
pub(crate) struct FilePart<'a> {
    path: &'a str,
    revision: Revision,
    /// First line of the part, counted from 1.
    line: usize,
    /// Number of lines of the file.
    lines: usize,
}

impl<'a> FilePart<'a> {
    /// Cuts lines out of a file. The end of a part beyond the file is that of
    /// the file.
    pub(crate) fn cut<S: Storage>(
        view: &View<'_, S>,
        path: &'a str,
        line: usize,
        count: Option<usize>,
    ) -> Result<(Self, String), Failure> {
        let text = String::from_utf8_lossy(view.read(path)?);
        let lines = text.split_inclusive('\n').count();
        if line == 0 || line > lines.max(1) {
            let headline = format!("Invalid line {line}, range 1 to {}", lines.max(1));
            return Err(Failure::Argument(headline));
        }
        let part = text.split_inclusive('\n').skip(line - 1);
        let part = part.take(count.unwrap_or(usize::MAX)).collect();
        let place = Self {
            path,
            revision: view.revision(path)?,
            line,
            lines,
        };
        Ok((place, part))
    }
}
