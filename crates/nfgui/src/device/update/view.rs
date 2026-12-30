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

//! Content of the window.

use std::path::PathBuf;

use eframe::egui::{
    Button, CollapsingHeader, Key, Label, ProgressBar, RadioButton, Response, RichText, ScrollArea,
    TextEdit, Ui,
};
use nf_device::update::{Event, InternalFiles};

use super::job::{Board, Source};
use super::state::{Act, Choice, Contents, End, Phase, Question, Update, Way, Working};
use super::text::{self, Line, Tone};
use crate::bars::{keyed, name};
use crate::device::{start_warning, stop_warning};

/// Width of the names of the facts.
const NAMES: f32 = 64.0;
/// Room for the button beside a field.
const CHOOSE: f32 = 80.0;

/// Change of an answer in the question.
enum Change {
    Source(Source),
    Path(PathBuf),
}

/// Shows the window. `backups` is the directory for the backups, which the user can change.
/// Returns what the user does with a button.
pub fn show(ui: &mut Ui, update: &mut Update, backups: &mut PathBuf) -> Option<Act> {
    let now = ui.input(|input| input.time);
    let is_seen = update.begin(now);
    let mut change = None;
    let area = ScrollArea::vertical().auto_shrink([false, true]);
    let shown = area.show(ui, |ui| match update.phase() {
        // A place of its own for each phase, so that a press in one is no click in the next.
        Phase::Question(_) => keyed(ui, "question", |ui| {
            let question = update.question_mut()?;
            self::question(ui, question, backups, is_seen, &mut change)
        }),
        Phase::Working(working) => keyed(ui, "working", |ui| self::working(ui, working)),
        Phase::End(end) => keyed(ui, "end", |ui| self::end(ui, end)),
    });
    match change {
        Some(Change::Source(source)) => update.set_source(source),
        Some(Change::Path(path)) => update.enter(path),
        None => {}
    }
    let is_held = ui.input(|input| input.pointer.any_down());
    if let Some(rest) = update.end(now, is_held) {
        let rest = std::time::Duration::from_secs_f64(rest);
        ui.ctx().request_repaint_after(rest);
    }
    shown.inner
}

fn question(
    ui: &mut Ui,
    question: &mut Question,
    backups: &mut PathBuf,
    is_seen: bool,
    change: &mut Option<Change>,
) -> Option<Act> {
    let mut act = board(ui, question.board());
    ui.separator();
    source(ui, question, change, &mut act);
    exceptions(ui, question);
    ui.separator();
    backup(ui, question, backups, &mut act);
    ui.add_space(12.0);

    let obstacle = question.job(backups).err();
    if let Contents::Read(summary) = question.contents() {
        ui.strong("Gets written:");
        ui.add(Label::new(text::content(question.source(), summary)).wrap());
        ui.add_space(4.0);
    }
    let label = text::start(question.board());
    let button = keyed(ui, ("start", &label), |ui| {
        ui.add_enabled(obstacle.is_none(), Button::new(&label).wrap())
    });
    let button = button.on_hover_text("Click with the pointer. No key starts the update");
    let button = button.on_disabled_hover_text(obstacle.unwrap_or_default());
    // egui makes a click of these keys on the button with the focus.
    let is_key = ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Space));
    if button.clicked() && !is_key && is_seen {
        act = Some(Act::Start);
    }
    act
}

/// Shows the board that is meant, and the ways to another one.
fn board(ui: &mut Ui, board: Option<&Board>) -> Option<Act> {
    let mut act = None;
    let Some(board) = board else {
        ui.label("No connected device");
        ui.add_space(4.0);
        if way(ui, Way::Look).clicked() {
            act = Some(Act::Look);
        }
        weak(ui, text::FIRST_INSTALLATION);
        return act;
    };
    for (name, value) in text::facts(board) {
        ui.horizontal_top(|ui| {
            let start = ui.cursor().left();
            ui.weak(name);
            ui.add_space((start + NAMES - ui.cursor().left()).max(0.0));
            ui.add(Label::new(value).wrap());
        });
    }
    lines(ui, &text::condition(board));
    let warning = match board {
        Board::Connected(_) => stop_warning("the new firmware"),
        Board::Looked(_) | Board::Interrupted(_) => start_warning(),
    };
    // Above the answers, where no length of the question hides it.
    ui.add_space(4.0);
    let warning = RichText::new(warning).color(ui.visuals().warn_fg_color);
    ui.add(Label::new(warning).wrap());
    let (label, hint) = match board {
        Board::Connected(_) => return act,
        Board::Looked(_) => ("Other board", "Leave this board as it is"),
        Board::Interrupted(_) => (
            "Give up repair",
            "Forget the interrupted update. The board can then need nfdevice update --dfu",
        ),
    };
    ui.add_space(4.0);
    if ui.button(label).on_hover_text(hint).clicked() {
        act = Some(Act::LeaveBoard);
    }
    act
}

fn source(
    ui: &mut Ui,
    question: &mut Question,
    change: &mut Option<Change>,
    act: &mut Option<Act>,
) {
    let is_deployment = matches!(question.source(), Source::Deployment { .. });
    ui.horizontal_wrapped(|ui| {
        let deployment = ui.add(RadioButton::new(is_deployment, "Firmware build"));
        if deployment.clicked() && !is_deployment {
            *change = Some(Change::Source(Source::Deployment {
                directory: PathBuf::new(),
                internal: InternalFiles::Keep,
            }));
        }
        let backup = ui.add(RadioButton::new(!is_deployment, "Backup"));
        if backup.clicked() && is_deployment {
            let file = PathBuf::new();
            *change = Some(Change::Source(Source::Backup { file }));
        }
    });
    let mut path = question.source().path().to_owned();
    let (choice, label) = match question.source() {
        Source::Deployment { .. } => (Choice::Deployment, "Output directory of firmware build"),
        Source::Backup { .. } => (Choice::Backup, "Backup file"),
    };
    let is_changed = keyed(ui, label, |ui| field(ui, label, &mut path, choice, act));
    if is_changed {
        *change = Some(Change::Path(path));
    }
    match question.contents() {
        Contents::Unread | Contents::Read(_) => {}
        Contents::Reading(_) => {
            ui.weak("Reading source");
        }
        Contents::Unusable(messages) => lines(ui, &text::messages(messages)),
    }
    if let Source::Deployment { internal, .. } = question.source() {
        let mut chosen = *internal;
        ui.horizontal_wrapped(|ui| {
            ui.label("Files of /int:");
            let keep = ui.radio_value(&mut chosen, InternalFiles::Keep, "Keep");
            keep.on_hover_text("The files of the board stay");
            let replace = ui.radio_value(&mut chosen, InternalFiles::Replace, "Replace");
            replace.on_hover_text("The board gets all files of the build");
        });
        question.set_internal(chosen);
    }
}

/// Shows the refusals that the user can accept, with their reasons.
fn exceptions(ui: &mut Ui, question: &mut Question) {
    let mut accepted = None;
    for offer in question.offers() {
        ui.add_space(4.0);
        lines(ui, &text::refusal(offer.reason()));
        let mut is_on = offer.is_accepted();
        if ui
            .checkbox(&mut is_on, text::exception(offer.exception()))
            .changed()
        {
            accepted = Some((offer.exception(), is_on));
        }
    }
    if let Some((exception, is_on)) = accepted {
        question.accept(exception, is_on);
    }
}

fn backup(ui: &mut Ui, question: &mut Question, backups: &mut PathBuf, act: &mut Option<Act>) {
    let mut is_on = question.writes_backup();
    let toggle = ui.checkbox(&mut is_on, "Write backup of present firmware");
    if toggle.changed() {
        question.set_backup(is_on);
    }
    if is_on {
        field(ui, "Directory for backups", backups, Choice::Backups, act);
    }
    if !question.board().is_none_or(Board::has_firmware) {
        weak(ui, text::NO_FIRMWARE);
    } else if !is_on {
        let text = RichText::new(text::NO_BACKUP).color(ui.visuals().warn_fg_color);
        ui.add(Label::new(text).wrap());
    }
}

/// Shows the field of a path and the button for the dialog of the system. Returns whether the
/// user has changed the path.
fn field(
    ui: &mut Ui,
    label: &str,
    path: &mut PathBuf,
    choice: Choice,
    act: &mut Option<Act>,
) -> bool {
    // A path that is no Unicode stays as it is until the user edits it.
    let mut text = path.to_string_lossy().into_owned();
    let title = ui.label(label);
    let is_changed = ui.horizontal_top(|ui| {
        // A field of one line hides the end of a long path.
        let edit = TextEdit::multiline(&mut text)
            .desired_rows(1)
            .return_key(None)
            .desired_width((ui.available_width() - CHOOSE).max(0.0));
        let field = ui.add(edit).labelled_by(title.id);
        let choose = ui.button("Choose...");
        name(&choose, &format!("Choose: {label}"));
        if choose.clicked() {
            *act = Some(Act::Choose(choice));
        }
        field.changed()
    });
    if is_changed.inner {
        // A pasted line has its end.
        text.retain(|c| !matches!(c, '\n' | '\r'));
        *path = text.into();
    }
    is_changed.inner
}

/// Shows what is known of an update outside of its window.
pub fn summary(ui: &mut Ui, update: &Update) {
    match update.phase() {
        Phase::Working(working) => {
            progress(ui, working);
            if working.is_writing() {
                let text = RichText::new(text::KEEP_CABLE).color(ui.visuals().warn_fg_color);
                ui.add(Label::new(text.strong()).wrap());
            }
        }
        Phase::End(end) => {
            ui.add(Label::new(text::title(&end.outcome)).wrap());
        }
        Phase::Question(_) => {}
    }
    if update.has_repair() && !update.is_working() {
        let text = RichText::new(text::NEEDS_REPAIR).color(ui.visuals().warn_fg_color);
        ui.add(Label::new(text).wrap());
    }
}

/// Shows the present step of a job.
fn progress(ui: &mut Ui, working: &Working) {
    match working.progress() {
        Some(progress) => {
            ui.label(text::progress(progress));
            let done = progress.done as f32 / progress.total as f32;
            // The end of a step is not the end of the update.
            ui.add(ProgressBar::new(done).show_percentage());
        }
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(text::waiting(working.task, working.events().last()));
            });
        }
    }
}

fn working(ui: &mut Ui, working: &Working) -> Option<Act> {
    let mut act = None;
    if let Some(board) = working.board() {
        ui.add(Label::new(RichText::new(text::board(board)).strong()).wrap());
    }
    let events = working.events();
    progress(ui, working);
    ui.add_space(4.0);
    if working.is_writing() {
        let text = RichText::new(text::KEEP_CABLE).color(ui.visuals().warn_fg_color);
        ui.label(text.strong());
    } else if working.is_stopping() {
        let cancel = ui.add_enabled(false, Button::new("Cancel"));
        cancel.on_disabled_hover_text("Stops at the end of the present step");
    } else if working.can_stop() && ui.button("Cancel").clicked() {
        act = Some(Act::Cancel);
    }
    ui.separator();
    steps(ui, events);
    act
}

fn end(ui: &mut Ui, end: &End) -> Option<Act> {
    let mut act = None;
    ui.heading(text::title(&end.outcome));
    if let Some(board) = end.board() {
        ui.add(Label::new(text::board(board)).wrap());
    }
    ui.add_space(4.0);
    for event in end.events() {
        // The results that the user needs. The rest is among the steps.
        if let Event::Confirmed { .. } | Event::BackupWritten { .. } = event {
            lines(ui, &text::event(event));
        }
    }
    lines(ui, &text::outcome(&end.outcome));
    if let Some(left) = end.left() {
        lines(ui, &text::left(left));
    }
    if let Some(advice) = end.refused().and_then(text::advice) {
        lines(ui, &[note(advice)]);
    }
    if end.offer().is_some() {
        lines(ui, &[note("Try again offers to accept this")]);
    }
    if end.lacks_offer() {
        lines(ui, &[note(text::NO_OFFER)]);
    }
    let events = end.events().iter();
    let events = events.filter(|event| !matches!(event, Event::BackupWritten { .. }));
    let notes = events.flat_map(text::event);
    let notes: Vec<Line> = notes.filter(|line| line.tone != Tone::Plain).collect();
    if !notes.is_empty() {
        ui.separator();
        lines(ui, &notes);
    }
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        for own in end.ways() {
            if way(ui, own).clicked() {
                act = Some(Act::Go(own));
            }
        }
        if ui.button("Close").clicked() {
            act = Some(Act::Close);
        }
    });
    if !end.events().is_empty() {
        ui.add_space(4.0);
        CollapsingHeader::new("Steps").show(ui, |ui| steps(ui, end.events()));
    }
    act
}

fn way(ui: &mut Ui, way: Way) -> Response {
    let (label, hint) = text::way(way);
    ui.button(label).on_hover_text(hint)
}

fn steps(ui: &mut Ui, events: &[Event]) {
    for event in events {
        lines(ui, &text::event(event));
    }
}

fn note(text: &str) -> Line {
    Line {
        tone: Tone::Note,
        text: text.to_owned(),
    }
}

fn weak(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).weak()).wrap());
}

fn lines(ui: &mut Ui, lines: &[Line]) {
    let visuals = ui.visuals();
    let (warning, error) = (visuals.warn_fg_color, visuals.error_fg_color);
    for Line { tone, text } in lines {
        let text = RichText::new(text);
        let text = match tone {
            Tone::Plain | Tone::Note => text,
            Tone::Warning => text.color(warning),
            Tone::Error => text.color(error),
        };
        ui.add(Label::new(text).wrap());
    }
}
