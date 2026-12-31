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

//! Lines and facts of the windows for work on a device.

use eframe::egui::{Label, RichText, Ui};
use nf_core::Shown;
use nf_device::show;
use nfcp::state::LoadStatus;

/// Width of the names of the facts.
const NAMES: f32 = 64.0;

const NEW_DEPLOYMENT: &str = "Configuration needs new deployment";

/// How a line stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Result of a step.
    Plain,
    /// Fact that the user has to know, and that stays visible at the end.
    Note,
    Warning,
    Error,
}

/// Line of a window. Control characters of its text are escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

pub fn line(tone: Tone, text: impl AsRef<str>) -> Line {
    let text = Shown(text.as_ref()).to_string();
    Line { tone, text }
}

/// Returns the messages of a failure, a line each.
pub fn messages(messages: &[String]) -> Vec<Line> {
    messages.iter().map(|m| line(Tone::Error, m)).collect()
}

/// Returns the end of the load after a start of the device.
pub fn loaded(load: &LoadStatus) -> Vec<Line> {
    match load {
        LoadStatus::Complete => vec![line(Tone::Plain, "Configuration loaded")],
        LoadStatus::Loading => vec![line(Tone::Warning, "Configuration still loads")],
        LoadStatus::StoppedAtFile { .. }
        | LoadStatus::StoppedAtLine { .. }
        | LoadStatus::StoppedAtLink { .. }
        | LoadStatus::StoppedAtSchedule { .. } => {
            let text = format!("Load of configuration {}", show::load(load));
            vec![line(Tone::Warning, text), new_deployment()]
        }
    }
}

pub fn new_deployment() -> Line {
    line(Tone::Warning, NEW_DEPLOYMENT)
}

pub fn lines(ui: &mut Ui, lines: &[Line]) {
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

/// Shows a value beside its name.
pub fn fact(ui: &mut Ui, name: &str, value: &str) {
    ui.horizontal_top(|ui| {
        let start = ui.cursor().left();
        ui.weak(name);
        ui.add_space((start + NAMES - ui.cursor().left()).max(0.0));
        ui.add(Label::new(value).wrap());
    });
}
