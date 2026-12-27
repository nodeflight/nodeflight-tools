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

//! Messages about results, which go away.

use std::time::Duration;

use eframe::egui::{Align2, Area, Context, Frame, Id, Order, RichText, Ui, vec2};
use egui_phosphor::regular as icon;
use nf_diagram::{Copied, Pasted};

use crate::bars::counted;

/// Seconds for which a result stays.
const LIFETIME: f64 = 4.0;
/// Messages on the window at the same time. Older ones go first.
const MAX: usize = 4;
const WIDTH: f32 = 420.0;

/// Accessible name of the button that takes a message away.
pub const DISMISS: &str = "Dismiss";

#[derive(Debug, Clone, PartialEq)]
struct Toast {
    text: String,
    end: End,
}

/// Moment at which a message goes away.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// Time of the window.
    At(f64),
    /// An error stays until the user has read it.
    Dismissed,
}

/// Messages of the window, the oldest first.
#[derive(Debug, Default)]
pub struct Toasts(Vec<Toast>);

impl Toasts {
    /// Shows a result for a few seconds.
    pub fn result(&mut self, text: impl Into<String>, now: f64) {
        self.push(text.into(), End::At(now + LIFETIME));
    }

    /// Shows an error, with its code.
    pub fn error(&mut self, error: impl ToString) {
        self.push(error.to_string(), End::Dismissed);
    }

    fn push(&mut self, text: String, end: End) {
        self.0.retain(|toast| toast.text != text);
        self.0.push(Toast { text, end });
        let excess = self.0.len().saturating_sub(MAX);
        self.0.drain(..excess);
    }

    /// Takes the expired messages away. Returns the seconds until the next one
    /// expires.
    fn expire(&mut self, now: f64) -> Option<f64> {
        let left = |toast: &Toast| match toast.end {
            End::At(time) => Some(time - now),
            End::Dismissed => None,
        };
        self.0
            .retain(|toast| left(toast).is_none_or(|left| left > 0.0));
        self.0.iter().filter_map(left).reduce(f64::min)
    }

    /// Shows the messages above everything else, also above a dialog.
    pub fn show(&mut self, ctx: &Context, now: f64) {
        if let Some(next) = self.expire(now) {
            ctx.request_repaint_after(Duration::from_secs_f64(next));
        }
        if self.0.is_empty() {
            return;
        }
        let mut dismissed = None;
        let area = Area::new(Id::unique("toasts")).order(Order::Tooltip);
        let area = area.anchor(Align2::CENTER_BOTTOM, vec2(0.0, -40.0));
        area.show(ctx, |ui| {
            for (index, toast) in self.0.iter().enumerate() {
                if show(ui, toast) {
                    dismissed = Some(index);
                }
            }
        });
        if let Some(index) = dismissed {
            self.0.remove(index);
        }
    }
}

/// Names that a message lists. The inspector and the panel Problems show all.
const NAMES: usize = 6;

/// Returns the message for items on the clipboard.
pub fn copied(verb: &str, copied: &Copied) -> String {
    let items = counted(copied.count, "item");
    match copied.ports {
        0 => format!("{verb} {items}"),
        ports => format!("{verb} {items} without {}", counted(ports, "port")),
    }
}

/// Returns the message for what a paste changes beside adding the items; `None` when
/// there is nothing.
pub fn pasted(pasted: &Pasted) -> Option<String> {
    let list = |names: &[String]| {
        let shown = names.iter().take(NAMES).cloned().collect::<Vec<_>>();
        let omitted = names.len().saturating_sub(NAMES);
        let more = if omitted > 0 {
            format!(" and {omitted} more")
        } else {
            String::new()
        };
        format!("{}{more}", shown.join(", "))
    };
    let (new, numbered): (Vec<_>, Vec<_>) = pasted
        .params
        .iter()
        .partition(|param| param.name == param.original);
    let new: Vec<String> = new.iter().map(|param| param.name.to_string()).collect();
    let numbered: Vec<String> = numbered
        .iter()
        .map(|param| format!("{} as {}", param.original, param.name))
        .collect();
    let mut lines = vec![format!("Added {}", counted(pasted.count, "item"))];
    for (title, names) in [
        ("New params", &new),
        ("New params, names in use", &numbered),
        ("Inputs without source", &pasted.open),
    ] {
        if !names.is_empty() {
            lines.push(format!("{title}: {}", list(names)));
        }
    }
    (lines.len() > 1).then(|| lines.join("\n"))
}

/// Shows a message. Returns whether the user takes it away.
fn show(ui: &mut Ui, toast: &Toast) -> bool {
    let colour = ui.visuals().error_fg_color;
    let frame = Frame::popup(ui.style()).show(ui, |ui| {
        ui.set_max_width(WIDTH);
        ui.horizontal(|ui| {
            match toast.end {
                End::At(_) => ui.label(icon::CHECK),
                End::Dismissed => ui.label(RichText::new(icon::WARNING_CIRCLE).color(colour)),
            };
            let button = ui.small_button(icon::X).on_hover_text(DISMISS);
            crate::bars::name(&button, DISMISS);
            ui.add(eframe::egui::Label::new(&toast.text).wrap());
            button.clicked()
        })
    });
    frame.inner.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(toasts: &Toasts) -> Vec<&str> {
        toasts.0.iter().map(|toast| toast.text.as_str()).collect()
    }

    #[test]
    fn results_expire_and_errors_stay() {
        let mut toasts = Toasts::default();
        toasts.result("Saved", 10.0);
        toasts.error("[io error]: Cannot write a");
        assert_eq!(toasts.expire(11.0), Some(3.0));
        assert_eq!(toasts.expire(14.0), None);
        assert_eq!(texts(&toasts), ["[io error]: Cannot write a"]);
    }

    #[test]
    fn a_repeated_message_shows_once() {
        let mut toasts = Toasts::default();
        toasts.error("a");
        toasts.error("b");
        toasts.error("a");
        assert_eq!(texts(&toasts), ["b", "a"]);
        for text in ["c", "d", "e"] {
            toasts.error(text);
        }
        assert_eq!(texts(&toasts), ["a", "c", "d", "e"]);
    }
}
