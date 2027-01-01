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

//! Dialog from the question to the end.
//!
//! The place of the buttons does not depend on the content above them while something runs, and
//! each button waits after it has moved: the phases follow the device, not the user.

use std::ops::RangeInclusive;
use std::sync::Arc;

use eframe::egui::{
    Align, Button, Context, Id, Key, Label, Layout, Modal, Modifiers, ProgressBar, Rect, RichText,
    ScrollArea, Ui,
};
use nf_app::Snapshot;
use nf_device::difference::SinceStart;
use nf_device::show;
use nf_device::since_start::{ChangedParameter, InProject};
use nfcp::param::{ParameterName, Value};

use super::state::{Dropped, End, Failing, Looking, Outcome, Phase, Question, Returning, Working};
use super::{Present, Purpose, Subject, Wanted, text};
use crate::bars::{counted, keyed, name};
use crate::device::note::{Line, Tone, fact, line, lines, messages};
use crate::device::values::{Row, Seen};
use crate::device::worker::Run;
use crate::device::{Device, stop_warning};
use crate::document::Document;
use crate::{inspector, steady};

const WIDTH: f32 = 540.0;
/// Heights of the part that scrolls.
const HEIGHTS: RangeInclusive<f32> = 110.0..=320.0;
/// Height of the rest of the dialog, with a warning of three lines.
const REST: f32 = 270.0;
const KEEP_CONNECTED: &str = "Keep the device connected and powered";

/// What the user does with a button.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Starts what the question asks.
    Start,
    /// Asks the question for the present project and device.
    Ask(Wanted),
    /// Takes values of the device into the project.
    Keep(Vec<Row>),
    /// Stops the deployment.
    Cancel,
    Close,
}

/// What the keys and a click beside the dialog do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Closing {
    /// The work has to end first.
    Never,
    /// Escape closes. A click beside the dialog can be one for something before it.
    Key,
    Any,
}

pub fn show(ctx: &Context, device: &Device, document: Option<&Document>) -> (Option<Act>, Rect) {
    let height = ctx.content_rect().height() - REST;
    let height = height.clamp(*HEIGHTS.start(), *HEIGHTS.end());
    let modal = Modal::new(Id::unique("deployment")).show(ctx, |ui| {
        ui.set_width(WIDTH);
        // A place of its own for each phase, so that a press in one is no click in the next.
        match device.deployments().phase() {
            Phase::Looking(looking) => keyed(ui, "looking", |ui| self::looking(ui, looking)),
            Phase::Question(question) => keyed(ui, "question", |ui| {
                let view = View {
                    device,
                    document,
                    height,
                };
                self::question(ui, question, &view)
            }),
            Phase::Working(working) => keyed(ui, "working", |ui| {
                self::working(ui, working, device, height)
            }),
            Phase::Failing(failing) => {
                keyed(ui, "failing", |ui| self::failing(ui, failing, height))
            }
            Phase::Restarting(_) => keyed(ui, "restarting", restarting),
            Phase::Returning(returning) => {
                keyed(ui, "returning", |ui| self::returning(ui, returning, height))
            }
            Phase::Ended(end) => {
                keyed(ui, "end", |ui| self::end(ui, end, device, document, height))
            }
            Phase::Idle | Phase::Leaving(_) => (None, Closing::Any),
        }
    });
    let (act, closing) = modal.inner;
    let is_free = modal.is_top_modal && !modal.any_popup_open;
    let has_key = is_free && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    let is_beside = is_free && modal.backdrop_response.clicked();
    let is_closed = match closing {
        Closing::Never => false,
        Closing::Key => has_key,
        Closing::Any => has_key || is_beside,
    };
    (act.or(is_closed.then_some(Act::Close)), modal.response.rect)
}

/// State beside the question.
struct View<'a> {
    device: &'a Device,
    document: Option<&'a Document>,
    height: f32,
}

type Shown = (Option<Act>, Closing);

fn heading(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).heading()).wrap());
    ui.add_space(8.0);
}

/// Shows a button that waits after a move. `barrier` is the reason why it is dimmed.
fn button(ui: &mut Ui, label: &str, hint: &str, barrier: Option<&str>) -> bool {
    button_for(ui, label, hint, barrier, &String::new())
}

/// Shows a button that also waits after a change of `content`, which the user confirms with it.
fn button_for(
    ui: &mut Ui,
    label: &str,
    hint: &str,
    barrier: Option<&str>,
    content: &String,
) -> bool {
    let id = ui.scope_id().with(label);
    let held = steady::barrier(ui, id, content, |last, content| last == content);
    button_at_once(ui, label, hint, barrier.or(held))
}

/// Shows a button that takes a click from its first frame on.
fn button_at_once(ui: &mut Ui, label: &str, hint: &str, barrier: Option<&str>) -> bool {
    let id = ui.scope_id().with(label);
    let button = keyed(ui, id, |ui| {
        ui.add_enabled(barrier.is_none(), Button::new(label))
    });
    let button = button.on_hover_text(hint);
    let button = button.on_disabled_hover_text(barrier.unwrap_or_default());
    button.clicked()
}

/// Shows the button that ends the work. It needs no time at its place: the question before has no
/// button at the right edge, so a second click on its start button does not reach this one. A
/// small project is uploaded within that time.
fn cancel(ui: &mut Ui, hint: &str, barrier: Option<&str>) -> bool {
    let row = ui.horizontal(|ui| {
        let layout = Layout::right_to_left(Align::Center);
        ui.with_layout(layout, |ui| button_at_once(ui, "Cancel", hint, barrier))
            .inner
    });
    row.inner
}

/// Shows the part that scrolls, in a fixed height: its content comes and goes with the device.
fn scrolled<R>(ui: &mut Ui, id: usize, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let area = ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .min_scrolled_height(height);
    area.auto_shrink(false).show(ui, add).inner
}

/// Shows a line that keeps its place without a text.
fn status(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).weak()).truncate());
}

fn warn(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).color(ui.visuals().warn_fg_color);
    ui.add(Label::new(text).wrap());
}

fn looking(ui: &mut Ui, looking: &Looking) -> Shown {
    let purpose = looking.purpose();
    let title = text::question(purpose.wanted(), purpose.build().map(|own| &**own));
    heading(ui, &title);
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label("Reading the device. Nothing changes yet.");
    });
    ui.add_space(12.0);
    let is_cancelled = button(ui, "Cancel", "Escape", None);
    (is_cancelled.then_some(Act::Close), Closing::Any)
}

fn question(ui: &mut Ui, question: &Question, view: &View<'_>) -> Shown {
    let subject = question.subject();
    let purpose = subject.purpose();
    let wanted = purpose.wanted();
    heading(
        ui,
        &text::question(wanted, purpose.build().map(|own| &**own)),
    );
    let is_running = matches!(subject, Subject::Deployment { look, .. } if look.is_running());
    // Another question begins at its top.
    let id = match subject {
        Subject::Deployment { look, .. } => Arc::as_ptr(look).addr(),
        Subject::Restart { seen, .. } => Arc::as_ptr(seen).addr(),
    };
    let mut act = scrolled(ui, id, view.height, |ui| {
        let cause = text::cause(question.cause());
        if !cause.is_empty() {
            lines(ui, &cause);
            ui.separator();
        }
        facts(ui, subject, view.device);
        if let Subject::Deployment { source, look } = subject {
            ui.separator();
            ui.strong(text::files(look, &source.build));
            lines(ui, &text::file_list(look, &source.build));
        }
        if is_running {
            return None;
        }
        ui.separator();
        values(ui, question, wanted, view)
    });
    ui.add_space(6.0);
    if is_running {
        ui.label(text::RUNS_ALREADY);
    } else {
        lines(ui, &[text::loss(wanted, question.dropped())]);
        warn(
            ui,
            &stop_warning(match wanted {
                Wanted::Deployment => "the files of the project",
                Wanted::Restart => "the files that it has",
            }),
        );
    }
    ui.add_space(8.0);
    let barrier = view.device.confirm_barrier(Present::of(view.document));
    ui.horizontal(|ui| {
        if !is_running {
            let hint = "Click with the pointer. No key starts this";
            let loss = text::loss(wanted, question.dropped()).text;
            let is_clicked = button_for(ui, text::start(wanted), hint, barrier, &loss);
            // egui makes a click of these keys on the button with the focus.
            let is_key =
                ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Space));
            if is_clicked && !is_key {
                act = Some(Act::Start);
            }
        }
        let hint = "Compare the present project with the device again";
        let again = match wanted {
            Wanted::Deployment => view.device.deployment_barrier(view.document),
            Wanted::Restart => view.device.restart_barrier(),
        };
        if button(ui, "Look again", hint, again) {
            act = Some(Act::Ask(wanted));
        }
        if button(ui, "Cancel", "Escape", None) {
            act = Some(Act::Close);
        }
    });
    status(
        ui,
        if is_running {
            ""
        } else {
            barrier.unwrap_or_default()
        },
    );
    (act, Closing::Any)
}

/// Shows the device that is meant.
fn facts(ui: &mut Ui, subject: &Subject, device: &Device) {
    let board = match device.board_name() {
        None => "Reading name".to_owned(),
        Some(None) => "No name".to_owned(),
        Some(Some(name)) => text::escaped(name),
    };
    fact(ui, "Board", &board);
    let chip = match subject {
        Subject::Deployment { look, .. } => look.chip(),
        Subject::Restart { seen, .. } => seen.chip.as_ref(),
    };
    fact(
        ui,
        "Chip ID",
        &chip.map_or("none".to_owned(), ToString::to_string),
    );
    let Some((port, board)) = device.place() else {
        return;
    };
    fact(ui, "Port", &text::escaped(&port.path.display().to_string()));
    let target = text::escaped(&board.reading.state.target);
    let firmware = match subject {
        Subject::Deployment { look, .. } => text::firmware(&target, look.firmware()),
        Subject::Restart { .. } => target,
    };
    fact(ui, "Firmware", &firmware);
}

/// Shows what the restart loses.
fn values(ui: &mut Ui, question: &Question, wanted: Wanted, view: &View<'_>) -> Option<Act> {
    let changes = match question.dropped() {
        Dropped::Reading { .. } => {
            ui.weak("Comparing values with those from the start of the device");
            return None;
        }
        Dropped::Unknown { reasons, writes } => {
            ui.strong("Values since the start of the device");
            lines(ui, &text::unknown(reasons, *writes));
            return None;
        }
        Dropped::Known { changes, .. } => changes,
    };
    let mut act = None;
    let barrier = view.device.keep_barrier(view.document);
    let project = view.document.and_then(Document::shown);
    let rows = changes.changed.iter();
    let rows: Vec<Row> = rows.filter_map(|own| row(own, question.run())).collect();
    ui.strong(match changes.changed.len() {
        0 => "No value was set since the start of the device".to_owned(),
        count => format!(
            "{} set since the start of the device",
            counted(count, "value")
        ),
    });
    if rows.len() > 1 {
        let all = format!("Keep all {} in project", rows.len());
        let hint = "Write these values into the project, as one step for Undo";
        if keep(ui, &all, &all, hint, &rows, barrier) {
            act = Some(Act::Keep(rows.clone()));
        }
    }
    for own in &changes.changed {
        ui.add_space(4.0);
        ui.add(Label::new(RichText::new(text::escaped(&own.name)).strong()).wrap());
        ui.add(Label::new(described(own, project)).wrap());
        let write = |value| written(project, &own.name, value);
        if text::is_kept(own) {
            ui.weak("The project has this value");
        } else if let Some(reason) = text::obstacle(&own.project, write) {
            lines(ui, &[line(Tone::Warning, reason)]);
        } else if let Some(row) = row(own, question.run()) {
            let accessible = format!("Keep {} in project", own.name);
            let hint = "Write the value of the device into the project";
            let row = vec![row];
            if keep(ui, "Keep in project", &accessible, hint, &row, barrier) {
                act = Some(Act::Keep(row));
            }
        }
    }
    let mut changed = changes.changed.iter();
    if changed.any(|own| text::can_be_renamed(&own.project)) {
        ui.add_space(4.0);
        ui.weak(text::RENAMED);
    }
    if wanted == Wanted::Restart && !changes.changed.is_empty() {
        ui.add_space(4.0);
        ui.add(Label::new(RichText::new(text::KEPT_FOR_LATER).weak()).wrap());
    }
    lines(ui, &text::incomparable(changes));
    // The panel with these is behind the dialog.
    lines(ui, &messages(view.device.refusals()));
    act
}

/// Returns the row for a value that the project can keep and does not have.
fn row(own: &ChangedParameter, run: &Run) -> Option<Row> {
    let InProject::Keepable { value: project } = own.project else {
        return None;
    };
    if text::is_kept(own) {
        return None;
    }
    let seen = Seen {
        run: run.clone(),
        name: ParameterName::new(own.name.as_str()).ok()?,
        value: own.device,
    };
    let since_start = SinceStart::Changed { start: own.start };
    Some(Row {
        seen,
        project,
        since_start,
    })
}

/// Returns a value in the unit of the project, if it has a param of this name.
fn written(project: Option<&Snapshot>, name: &str, value: Value) -> String {
    match project.and_then(|project| inspector::declared(project, name)) {
        Some((kind, unit)) => {
            let text = inspector::text(kind, value);
            format!("{text} {unit}").trim_end().to_owned()
        }
        None => show::value(value),
    }
}

fn described(own: &ChangedParameter, project: Option<&Snapshot>) -> String {
    // The unit of the project is not one for the param of another module.
    let of = project.filter(|_| {
        matches!(
            own.project,
            InProject::Keepable { .. } | InProject::OutOfRange { .. }
        )
    });
    let write = |value| written(of, &own.name, value);
    let mut text = format!(
        "Device {}, at its start {}",
        write(own.device),
        write(own.start)
    );
    if let InProject::Keepable { value } = own.project {
        text += &format!(", project {}", write(value));
    }
    text
}

fn keep(
    ui: &mut Ui,
    label: &str,
    accessible: &str,
    hint: &str,
    rows: &Vec<Row>,
    barrier: Option<&str>,
) -> bool {
    let id = ui.scope_id().with(accessible);
    let is_same = |last: &Vec<Row>, rows: &Vec<Row>| {
        last.len() == rows.len() && last.iter().zip(rows).all(|(last, row)| last.is_same(row))
    };
    let barrier = barrier.or(steady::barrier(ui, id, rows, is_same));
    let button = keyed(ui, id, |ui| {
        ui.add_enabled(barrier.is_none(), Button::new(label))
    });
    name(&button, accessible);
    let button = button.on_hover_text(hint);
    let button = button.on_disabled_hover_text(barrier.unwrap_or_default());
    button.clicked()
}

fn working(ui: &mut Ui, working: &Working, device: &Device, height: f32) -> Shown {
    let build = &working.source().build;
    heading(ui, &format!("Deploying {}", build.manifest.project));
    if let Some((port, board)) = device.place() {
        let chip = &board.run.chip;
        let chip = chip.as_ref().map_or("none".to_owned(), ToString::to_string);
        fact(ui, "Chip ID", &chip);
        fact(ui, "Port", &text::escaped(&port.path.display().to_string()));
    }
    ui.add_space(4.0);
    let (step, uploads) = text::progress(working.events());
    ui.horizontal(|ui| {
        ui.spinner();
        ui.add(Label::new(text::escaped(&step)).truncate());
    });
    let (part, label) = match uploads {
        None => (0.0, "Files not compared yet".to_owned()),
        // Without a file to write, the uploads are complete.
        Some(own) if own.total == 0 => (1.0, "No file to upload".to_owned()),
        Some(own) => {
            let files = counted(own.total, "file");
            let part = own.done as f32 / own.total as f32;
            (part, format!("{} of {files} uploaded", own.done))
        }
    };
    ui.label(label);
    ui.add(ProgressBar::new(part));
    ui.add_space(4.0);
    let area = ScrollArea::vertical().max_height((height - 80.0).max(60.0));
    let area = area.auto_shrink(false).stick_to_bottom(true);
    area.show(ui, |ui| steps(ui, working.events()));
    ui.add_space(8.0);
    let (barrier, note) = if working.is_replacing() {
        let reason = "Files are being replaced";
        (Some(reason), format!("{reason}. {KEEP_CONNECTED}"))
    } else if working.can_cancel() {
        (None, String::new())
    } else if working.is_cancelling() {
        let reason = "Stops after the present file";
        (Some(reason), reason.to_owned())
    } else {
        let reason = "The restart follows";
        (Some(reason), format!("{reason}. {KEEP_CONNECTED}"))
    };
    let hint = "Stop, and leave the files of the device as they are";
    let is_cancelled = cancel(ui, hint, barrier);
    status(ui, &note);
    (is_cancelled.then_some(Act::Cancel), Closing::Never)
}

fn steps(ui: &mut Ui, events: &[nf_device::deploy::Event]) {
    for event in events {
        lines(ui, &text::event(event));
    }
}

fn failing(ui: &mut Ui, failing: &Failing, height: f32) -> Shown {
    heading(ui, "Deployment failed");
    let project = &failing.source().build.manifest.project;
    fact(ui, "Project", project.as_str());
    ui.add_space(4.0);
    scrolled(ui, 0, height, |ui| {
        lines(ui, &messages(&failing.fault().messages()));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.add(Label::new(text::EXAMINING).wrap());
        });
        ui.separator();
        steps(ui, failing.events());
    });
    ui.add_space(8.0);
    let hint = "The dialog then does not show what the device has";
    let is_closed = button(ui, "Close", hint, None);
    (is_closed.then_some(Act::Close), Closing::Key)
}

fn restarting(ui: &mut Ui) -> Shown {
    heading(ui, "Restarting device");
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label("The device restarts and loads its configuration.");
    });
    ui.add_space(12.0);
    cancel(ui, "", Some("The restart is requested"));
    (None, Closing::Never)
}

fn returning(ui: &mut Ui, returning: &Returning, height: f32) -> Shown {
    heading(ui, "Device changed since the question");
    let failure = nf_device::Failure::from(returning.changed().clone());
    scrolled(ui, 0, height, |ui| {
        lines(ui, &messages(&failure.messages()));
        lines(ui, &text::left(returning.left()));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.add(Label::new(text::RETURNING).wrap());
        });
    });
    ui.add_space(8.0);
    let is_closed = button(ui, "Close", "Escape", None);
    (is_closed.then_some(Act::Close), Closing::Key)
}

fn end(ui: &mut Ui, end: &End, device: &Device, document: Option<&Document>, height: f32) -> Shown {
    let (purpose, outcome) = (end.purpose(), end.outcome());
    let wanted = purpose.wanted();
    heading(ui, text::title(wanted, outcome));
    let area = ScrollArea::vertical().max_height(height + 60.0);
    area.auto_shrink([false, true]).show(ui, |ui| {
        if let Purpose::Deployment(source) = purpose {
            let manifest = &source.build.manifest;
            fact(ui, "Project", manifest.project.as_str());
            fact(ui, "Config", &manifest.config_digest.to_string());
            ui.add_space(4.0);
        }
        lines(ui, &text::outcome(outcome));
        let notes: Vec<Line> = match outcome {
            Outcome::Deployed { events, .. } | Outcome::Unfinished { events, .. } => {
                let notes = events.iter().flat_map(text::event);
                notes.filter(|line| line.tone != Tone::Plain).collect()
            }
            _ => Vec::new(),
        };
        lines(ui, &notes);
        let present = Present::of(document);
        if let (Outcome::Deployed { .. }, Purpose::Deployment(source)) = (outcome, purpose)
            && !matches!(present, Present::Closed)
            && present
                .build()
                .is_none_or(|build| !Arc::ptr_eq(build, &source.build))
        {
            lines(ui, &[line(Tone::Note, text::PROJECT_CHANGED)]);
        }
        let events = match outcome {
            Outcome::Deployed { events, .. }
            | Outcome::Unfinished { events, .. }
            | Outcome::Lost(events) => &events[..],
            Outcome::NoQuestion { .. } | Outcome::Restarted(_) | Outcome::NotRestarted(_) => &[],
        };
        if !events.is_empty() {
            ui.separator();
            ui.strong("Steps");
            steps(ui, events);
        }
    });
    ui.add_space(12.0);
    let is_done = matches!(outcome, Outcome::Deployed { .. } | Outcome::Restarted(_));
    let mut act = None;
    ui.horizontal(|ui| {
        if !is_done {
            let barrier = match wanted {
                Wanted::Deployment => device.deployment_barrier(document),
                Wanted::Restart => device.restart_barrier(),
            };
            let hint = "Read the device and ask again. Nothing starts before that";
            if button(ui, "Try again", hint, barrier) {
                act = Some(Act::Ask(wanted));
            }
        }
        if button(ui, "Close", "Escape", None) {
            act = Some(Act::Close);
        }
    });
    (act, Closing::Key)
}
