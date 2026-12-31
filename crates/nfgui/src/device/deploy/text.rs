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

//! Texts of the dialog.

use nf_core::Shown;
use nf_device::Failure;
use nf_device::build::Build;
use nf_device::compatibility::Firmware;
use nf_device::deploy::{
    Content, Deployed, Event, FileState, Known, Left, Look, Running, Step, Unreachable,
};
use nf_device::observer::Reason;
use nf_device::show;
use nf_device::since_start::{ChangedParameter, Changes, InProject, Use};
use nf_device::values::{is_same, limits};
use nfcp::file::EntryName;
use nfcp::identity::LoadEnd;
use nfcp::state::LoadStatus;

use super::state::{Cause, Dropped, Outcome};
use super::{Unfinished, Wanted};
use crate::bars::counted;
use crate::device::note::{Line, Tone, line, loaded, messages};

pub const RUNS_ALREADY: &str = "Device runs this project already. There is nothing to deploy.";
pub const NO_LOSS: &str = "The restart loses no value.";
pub const RENAMED: &str = "A renamed block counts as another one.";
pub const KEPT_FOR_LATER: &str = "The restart loads the values from the files of the device. A \
                                  value that is kept in the project comes back with a deployment.";
/// Text while the thread asks the device after a failure.
pub const EXAMINING: &str = "The device is asked for what it has. This can take minutes.";
pub const RETURNING: &str = "The question comes again when the device is back.";
pub const VALUES_GONE: &str = "Values that were set on the device before the restart are gone.";
pub const LOG_GAP: &str = "Log lines from the time of the restart can be missing.";
pub const PROJECT_CHANGED: &str = "The project has changed since this deployment.";
const NOT_ANSWERED: &str = "Whether the device has new files is not known";

/// Returns the title before the start.
pub fn question(wanted: Wanted, project: Option<&Build>) -> String {
    match (wanted, project) {
        (Wanted::Deployment, Some(build)) => {
            format!("Deploy {} to device?", build.manifest.project)
        }
        (Wanted::Deployment, None) => "Deploy to device?".to_owned(),
        (Wanted::Restart, _) => "Restart device?".to_owned(),
    }
}

/// Returns the button that starts the work.
pub fn start(wanted: Wanted) -> &'static str {
    match wanted {
        Wanted::Deployment => "Deploy and restart",
        Wanted::Restart => "Restart device",
    }
}

pub fn firmware(target: &str, firmware: &Firmware) -> String {
    match firmware {
        Firmware::Same => format!("{target}, as in project"),
        Firmware::Other { build_id, modules } => {
            let modules = counted(*modules, "module");
            format!("{target}, build {build_id}, other than in project, {modules} compatible")
        }
    }
}

/// Returns why the question comes again; none for one that the user has asked for.
pub fn cause(cause: &Cause) -> Vec<Line> {
    match cause {
        Cause::User => Vec::new(),
        Cause::Outdated => vec![line(
            Tone::Warning,
            "Nothing has started: the device or the project was no longer as in the last question.",
        )],
        Cause::Changed { changed, left } => {
            let text = "The device was no longer as in the last question:";
            let mut lines = vec![line(Tone::Warning, text)];
            lines.extend(messages(&Failure::from(changed.clone()).messages()));
            lines.extend(self::left(left));
            lines
        }
    }
}

/// Returns the number of the files that change, with their size.
pub fn files(look: &Look, build: &Build) -> String {
    let sizes = changed(look, build).map(|(_, _, bytes)| bytes);
    let (count, bytes) = sizes.fold((0, 0), |(count, sum), bytes| (count + 1, sum + bytes));
    let all = build.files().count();
    match count {
        0 => format!("None of {} changes", counted(all, "file")),
        _ => format!("{count} of {} change, {bytes} bytes", counted(all, "file")),
    }
}

fn changed<'a>(
    look: &'a Look,
    build: &'a Build,
) -> impl Iterator<Item = (&'a str, &'static str, usize)> {
    // Both are in the order of the renames.
    look.files().zip(build.files()).filter_map(|(file, own)| {
        let state = match file.state {
            FileState::New => "new",
            FileState::Differs => "changed",
            FileState::Unchanged => return None,
        };
        Some((file.path.as_str(), state, own.bytes.len()))
    })
}

/// Returns the files that change, and those that stay.
pub fn file_list(look: &Look, build: &Build) -> Vec<Line> {
    let changed = changed(look, build);
    let changed = changed.map(|(path, state, bytes)| format!("{path}: {state}, {bytes} bytes"));
    let mut lines: Vec<Line> = changed.map(|text| line(Tone::Plain, text)).collect();
    let same = look
        .files()
        .filter(|file| file.state == FileState::Unchanged);
    lines.extend(same.map(|file| line(Tone::Plain, format!("{}: unchanged", file.path))));
    let unused = look.unused_files().map(|name| {
        let (EntryName::Whole(name) | EntryName::Cut(name)) = name;
        let text = format!("{}/{name}: not used by project, stays", build.directory);
        line(Tone::Plain, text)
    });
    lines.extend(unused);
    lines
}

/// Returns whether a value is lost: a deployment brings the values of the project.
fn is_lost(wanted: Wanted, parameter: &ChangedParameter) -> bool {
    wanted == Wanted::Restart || !is_kept(parameter)
}

/// Returns whether the project has the value of the device.
pub fn is_kept(parameter: &ChangedParameter) -> bool {
    matches!(&parameter.project, InProject::Keepable { value } if is_same(*value, parameter.device))
}

/// Returns what the restart loses, in one line.
pub fn loss(wanted: Wanted, dropped: &Dropped) -> Line {
    match dropped {
        Dropped::Reading { .. } => line(Tone::Plain, "The values of the device are compared."),
        Dropped::Unknown {
            writes: Some(0), ..
        } => line(Tone::Plain, NO_LOSS),
        Dropped::Unknown { .. } => line(
            Tone::Warning,
            "Which values the restart loses is not known.",
        ),
        Dropped::Known { changes, .. } => {
            let changed = changes.changed.iter();
            let count = changed.filter(|own| is_lost(wanted, own)).count();
            let is_open = !changes.missing.is_empty() || !changes.unknown.is_empty();
            match (count, is_open) {
                (0, false) => line(Tone::Plain, NO_LOSS),
                (0, true) => line(Tone::Warning, "The restart can lose values."),
                (_, false) => {
                    let text = format!("The restart loses {}.", counted(count, "value"));
                    line(Tone::Warning, text)
                }
                (_, true) => {
                    let text = format!("The restart loses at least {}.", counted(count, "value"));
                    line(Tone::Warning, text)
                }
            }
        }
    }
}

/// Returns why the values are not known, and what the device tells.
pub fn unknown(reasons: &[String], writes: Option<u32>) -> Vec<Line> {
    let text = match writes {
        Some(0) => "No value was set since the start of the device".to_owned(),
        Some(writes) => {
            let writes = counted(writes as usize, "write");
            format!("{writes} of values since the start of the device")
        }
        None => "Number of writes since the start of the device not known".to_owned(),
    };
    let mut lines = messages(reasons);
    lines.push(line(Tone::Note, text));
    lines
}

/// Returns the params whose values cannot be compared.
pub fn incomparable(changes: &Changes) -> Vec<Line> {
    let mut lines = Vec::new();
    if !changes.missing.is_empty() {
        let names = changes.missing.join(", ");
        let text = format!("Not reported by the device, a change is not known: {names}");
        lines.push(line(Tone::Warning, text));
    }
    if !changes.unknown.is_empty() {
        let names = changes.unknown.join(", ");
        let text = format!("Not in the files of the device, a change is not known: {names}");
        lines.push(line(Tone::Warning, text));
    }
    lines
}

/// Returns why the project cannot keep a value; `None` when it can. `text` writes a value in
/// the unit of the project.
pub fn obstacle(
    project: &InProject,
    text: impl Fn(nfcp::param::Value) -> String,
) -> Option<String> {
    let reason = match project {
        InProject::Keepable { .. } => return None,
        InProject::Firmware => "belongs to the firmware, not to the project".to_owned(),
        InProject::MissingParam => "the project has no param of this name".to_owned(),
        InProject::OtherType { value } => {
            format!(
                "the param has another type in the project, value {}",
                text(*value)
            )
        }
        InProject::UnknownModule => "the module that uses it is not known".to_owned(),
        InProject::OtherUse { device, project } => format!(
            "used by {} on the device, by {} in the project",
            uses(device),
            uses(project)
        ),
        InProject::OutOfRange { project } => match limits(*project) {
            (None, None) => "no param of a project can have this value".to_owned(),
            (min, max) => {
                let limit = |limit: Option<_>| limit.map_or_else(|| show::limit(None), &text);
                format!(
                    "outside of the range in the project, {} to {}",
                    limit(min),
                    limit(max)
                )
            }
        },
    };
    Some(format!("Cannot be kept: {reason}"))
}

fn uses(uses: &[Use]) -> String {
    if uses.is_empty() {
        return "no module".to_owned();
    }
    let uses = uses.iter().map(|own| {
        let Use {
            instance,
            module,
            argument,
        } = own;
        format!("{instance} ({module}, argument {argument})")
    });
    uses.collect::<Vec<_>>().join(" and ")
}

/// Returns whether a renamed block can be the reason of [`obstacle`].
pub fn can_be_renamed(project: &InProject) -> bool {
    matches!(
        project,
        InProject::MissingParam | InProject::UnknownModule | InProject::OtherUse { .. }
    )
}

/// Returns the lines of a step; none for one that shows elsewhere.
pub fn event(event: &Event) -> Vec<Line> {
    let one = |tone, text: &str| vec![line(tone, text)];
    match event {
        Event::DeviceLoad(LoadStatus::Complete) | Event::RestartLog(_) => Vec::new(),
        Event::DeviceLoad(load) => {
            let load = show::load(load);
            one(Tone::Plain, &format!("Load of former configuration {load}"))
        }
        Event::Firmware(Firmware::Same) => one(Tone::Plain, "Firmware as in project"),
        Event::Firmware(Firmware::Other { build_id, modules }) => {
            let modules = counted(*modules, "module");
            let text = format!("Firmware {build_id}, {modules} compatible");
            one(Tone::Plain, &text)
        }
        Event::Compared { different } => {
            let files = counted(*different, "file");
            one(Tone::Plain, &format!("Files compared, {files} to write"))
        }
        Event::UnusedFile { directory, name } => {
            let (EntryName::Whole(name) | EntryName::Cut(name)) = name;
            one(Tone::Plain, &format!("Unused file {directory}/{name}"))
        }
        Event::TemporaryRemoved(path) => {
            one(Tone::Plain, &format!("Temporary file {path} removed"))
        }
        Event::AlreadyRunning => one(Tone::Plain, "Device runs this project already"),
        Event::Uploading { path, bytes } => {
            one(Tone::Plain, &format!("Upload of {path}, {bytes} bytes"))
        }
        Event::Renaming { files } => {
            let files = counted(*files, "file");
            one(Tone::Plain, &format!("Replacement of {files}"))
        }
        Event::RenameUnconfirmed(path) => {
            let text = format!("Replacement of {path} not confirmed, content as in project");
            one(Tone::Warning, &text)
        }
        Event::RestartedMeanwhile => one(
            Tone::Warning,
            "Device restarted by itself during the deployment",
        ),
        Event::Stored(_) => one(Tone::Plain, "All files on the device"),
        Event::WritesDropped { writes } => {
            let writes = counted(*writes as usize, "write");
            one(Tone::Plain, &format!("Restart drops {writes} of values"))
        }
        Event::Restarting => one(Tone::Plain, "Restart of device"),
        Event::Verified => one(Tone::Plain, "Device runs this project"),
    }
}

/// Files that a deployment has uploaded, of those that differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uploads {
    pub done: usize,
    pub total: usize,
}

/// Returns the present step, and the uploads once their number is known.
pub fn progress(events: &[Event]) -> (String, Option<Uploads>) {
    let mut total = None;
    let mut begun = 0;
    for event in events {
        match event {
            Event::Compared { different } => total = Some(*different),
            Event::Uploading { .. } => begun += 1,
            _ => {}
        }
    }
    // The end of an upload shows with the next event.
    let is_uploading = matches!(events.last(), Some(Event::Uploading { .. }));
    let done = begun - usize::from(is_uploading);
    let text = match events.last() {
        Some(Event::Uploading { path, bytes }) => {
            let total = total.unwrap_or(begun);
            format!("Uploading file {begun} of {total}: {path}, {bytes} bytes")
        }
        Some(Event::Renaming { files }) => format!("Replacing {}", counted(*files, "file")),
        Some(Event::RenameUnconfirmed(_)) => "Replacing files".to_owned(),
        Some(Event::Restarting) => "Restarting device".to_owned(),
        Some(Event::RestartLog(_)) => "Checking what the device runs".to_owned(),
        Some(Event::Stored(_) | Event::WritesDropped { .. } | Event::RestartedMeanwhile) => {
            "Preparing restart".to_owned()
        }
        Some(Event::Verified | Event::AlreadyRunning) => "Ending".to_owned(),
        None
        | Some(
            Event::DeviceLoad(_)
            | Event::Firmware(_)
            | Event::Compared { .. }
            | Event::UnusedFile { .. }
            | Event::TemporaryRemoved(_),
        ) => "Comparing device".to_owned(),
    };
    let uploads = total.map(|total| Uploads { done, total });
    (text, uploads)
}

pub fn title(wanted: Wanted, outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::NoQuestion { .. } => match wanted {
            Wanted::Deployment => "No deployment possible",
            Wanted::Restart => "No restart possible",
        },
        Outcome::Deployed { .. } => "Device runs this project",
        Outcome::Unfinished { unfinished, .. } => match unfinished {
            Unfinished::Unstarted(own) => match own.message() {
                None => "Deployment cancelled",
                Some(_) => "Deployment not started",
            },
            Unfinished::Failed(failed) => match failed.reason {
                Reason::Failed(_) => "Deployment failed",
                Reason::Stopped(_) => "Deployment cancelled",
            },
        },
        Outcome::Lost(_) => "Deployment ended without result",
        Outcome::Restarted(_) => "Device restarted",
        Outcome::NotRestarted(_) => "Restart failed",
    }
}

pub fn outcome(outcome: &Outcome) -> Vec<Line> {
    match outcome {
        Outcome::NoQuestion { cause, reasons } => {
            let mut lines = messages(reasons);
            if let Cause::Changed { left, .. } = cause {
                lines.extend(self::left(left));
            }
            lines
        }
        Outcome::Deployed { deployed, .. } => match deployed {
            Deployed::AlreadyRunning => {
                let text = "It did before. No file was written, and there was no restart.";
                vec![line(Tone::Note, text)]
            }
            Deployed::Restarted => vec![line(Tone::Note, VALUES_GONE), line(Tone::Note, LOG_GAP)],
        },
        Outcome::Unfinished { unfinished, .. } => match unfinished {
            Unfinished::Unstarted(unstarted) => {
                let reason = unstarted.message().map(|text| line(Tone::Error, text));
                reason.into_iter().chain(left(&Left::Unchanged)).collect()
            }
            Unfinished::Failed(failed) => {
                let mut lines = match &failed.reason {
                    Reason::Failed(failure) => messages(&failure.messages()),
                    Reason::Stopped(_) => Vec::new(),
                };
                lines.extend(left(&failed.left));
                lines
            }
        },
        Outcome::Lost(_) => vec![line(Tone::Error, NOT_ANSWERED)],
        Outcome::Restarted(load) => {
            let mut lines = loaded(load);
            lines.push(line(Tone::Note, VALUES_GONE));
            lines.push(line(Tone::Note, LOG_GAP));
            lines
        }
        Outcome::NotRestarted(reasons) => messages(reasons),
    }
}

/// Returns what the device has after a deployment that did not end well.
pub fn left(left: &Left) -> Vec<Line> {
    match left {
        Left::Unchanged => vec![line(
            Tone::Note,
            "Device: no file written, no restart requested",
        )],
        Left::Known(known) => self::known(known),
        Left::Unreachable(last) => unreachable(last),
    }
}

fn known(known: &Known) -> Vec<Line> {
    let mut lines = vec![line(Tone::Note, "The device has now:")];
    if known.is_mixture() {
        let text = "Mixture of old and new files, loaded at every restart";
        lines.push(line(Tone::Warning, text));
    }
    lines.push(match known.restarted {
        true => line(Tone::Warning, "Restarted since start of deployment"),
        false => line(Tone::Note, "Not restarted"),
    });
    lines.push(match known.configuration {
        Running::Loading => line(Tone::Warning, "Configuration still loads"),
        Running::Build => line(Tone::Note, "Runs configuration of this project"),
        Running::Other { config_digest, end } => {
            let end = match end {
                LoadEnd::Complete => "complete",
                _ => "stopped",
            };
            let text = format!("Runs other configuration {config_digest}, load {end}");
            line(Tone::Note, text)
        }
    });
    for file in &known.files {
        let content = match file.content {
            Content::Kept => "unchanged",
            Content::New => "new",
            Content::Old => "old",
            Content::Missing => "missing",
        };
        lines.push(line(Tone::Note, format!("{}: {content}", file.path)));
    }
    let temporary = known.files.iter().filter_map(|own| own.temporary.as_ref());
    lines.extend(temporary.map(|path| {
        let text = format!("{path}: temporary file left");
        line(Tone::Note, text)
    }));
    lines
}

fn unreachable(last: &Unreachable) -> Vec<Line> {
    let text = "Device out of reach. State before the failure:";
    let mut lines = vec![
        line(Tone::Error, last.error.to_string()),
        line(Tone::Warning, text),
    ];
    if last.is_mixture_possible() {
        let text = "Mixture of old and new files possible";
        lines.push(line(Tone::Warning, text));
    }
    lines.push(match last.restart_possibly_requested {
        true => line(Tone::Warning, "Restart possibly requested, end unknown"),
        false => line(Tone::Warning, "Restart unknown"),
    });
    for file in &last.files {
        let content = match file.step {
            Step::Current => "unchanged",
            Step::Renamed => "new",
            Step::Old { exists: true } | Step::Staged { exists: true } => "old",
            Step::Old { exists: false } | Step::Staged { exists: false } => "missing",
            Step::Renaming => "unknown",
        };
        lines.push(line(Tone::Note, format!("{}: {content}", file.path)));
        if let Some(path) = file.possible_temporary() {
            let text = format!("{path}: temporary file possibly left");
            lines.push(line(Tone::Note, text));
        }
    }
    lines
}

/// Returns a text of the device with its control characters escaped.
pub fn escaped(text: &str) -> String {
    Shown(text).to_string()
}
