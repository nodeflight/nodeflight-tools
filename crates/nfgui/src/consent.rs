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

//! Question whether an edit of an AI client applies that adds blocks with a warning.
//!
//! The question comes without an action of the user, who can be in the middle of something
//! else. It waits until the window is free, and takes no answer until the user has had the
//! time to see it.

use eframe::egui::{Button, Context, Id, Key, Label, Modal, Modifiers, RichText, ScrollArea, Ui};
use egui_phosphor::regular as icon;
use nf_app::Additions;
use nf_mcp::Question;

use crate::bars::counted;
use crate::dialogs::{self, WIDTH};
use crate::guard::Guard;
use crate::words;

/// Largest height of the warnings and the commands.
const HEIGHT: f32 = 360.0;

/// Answer of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentAnswer {
    Refuse,
    Apply,
}

/// Question of an AI client, which ends with its access.
#[derive(Debug)]
pub struct Consent {
    question: Question,
    stage: Stage,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// The user is in the middle of something.
    Waiting,
    /// The dialog is open. It takes no answer while the guard is on.
    Open(Guard),
}

impl Consent {
    pub fn new(question: Question) -> Self {
        Self {
            question,
            stage: Stage::Waiting,
        }
    }

    pub fn question(&self) -> &Question {
        &self.question
    }

    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open(_))
    }

    /// Opens the dialog, or lets the time for an answer begin again.
    pub fn open(&mut self) {
        self.stage = Stage::Open(Guard::Unseen);
    }

    /// Closes the dialog without an answer, for something that comes first.
    pub fn put_back(&mut self) {
        self.stage = Stage::Waiting;
    }

    /// Asks about other additions than before, which the user has not seen.
    pub fn renew(&mut self, additions: Additions) {
        self.question.additions = additions;
        self.put_back();
    }

    /// Begins a frame that the user sees.
    pub fn begin(&mut self, now: f64) {
        if let Stage::Open(guard) = &mut self.stage {
            guard.begin(now);
        }
    }

    /// Ends a frame. `is_held` tells of a key or a button that is down.
    pub fn end(&mut self, is_held: bool) {
        if let Stage::Open(guard) = &mut self.stage {
            guard.end(is_held);
        }
    }

    /// Returns the time until the dialog takes an answer.
    pub fn rest(&self, now: f64) -> Option<f64> {
        match self.stage {
            Stage::Waiting => None,
            Stage::Open(guard) => guard.rest(now),
        }
    }

    /// Shows the dialog while it is open. Without `is_current`, the project has other files
    /// than the client has read, and only a refusal is possible. No button has the focus,
    /// and a click beside the dialog does nothing.
    pub fn ask(&self, ctx: &Context, is_current: bool) -> Option<ConsentAnswer> {
        let Stage::Open(guard) = self.stage else {
            return None;
        };
        let is_ready = !guard.is_on();
        let modal = Modal::new(Id::unique("consent")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading(format!("{}  Apply edit of AI client?", icon::WARNING));
            ui.add_space(8.0);
            let label = format!("Label: {}", words::text(&self.question.label));
            ui.add(Label::new(label).wrap());
            ui.add_space(8.0);
            let area = ScrollArea::vertical().max_height(HEIGHT);
            area.show(ui, |ui| self.content(ui));
            if !is_current {
                ui.add_space(8.0);
                let text = "A file of this edit has changed since the question, so the edit \
                            does not apply. The client can make it again.";
                let text = RichText::new(text).color(ui.visuals().warn_fg_color);
                ui.add(Label::new(text).wrap());
            }
            ui.add_space(12.0);
            let mut answer = None;
            ui.horizontal(|ui| {
                let refuse = ui.add_enabled(is_ready, Button::new("Refuse"));
                if refuse.on_hover_text("Escape").clicked() {
                    answer = Some(ConsentAnswer::Refuse);
                }
                let apply = ui.add_enabled(is_ready && is_current, Button::new("Apply"));
                if apply.on_hover_text("Undo takes the edit back").clicked() {
                    answer = Some(ConsentAnswer::Apply);
                }
            });
            answer
        });
        let is_escape = is_ready
            && modal.is_top_modal
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let escape = is_escape.then_some(ConsentAnswer::Refuse);
        modal.inner.or(escape)
    }

    /// Shows the warnings before the commands, so that many commands do not hide them.
    fn content(&self, ui: &mut Ui) {
        ui.take_available_width();
        dialogs::warnings(ui, &self.question.additions);
        ui.add_space(10.0);
        let commands = &self.question.commands;
        ui.strong(counted(commands.len(), "command"));
        for command in commands {
            let text = format!("- {}", words::describe(command));
            ui.add(Label::new(text).wrap());
        }
    }
}
