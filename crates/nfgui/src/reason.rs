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

//! Reasons why the project has not taken a change.

use std::fmt;

use eframe::egui::{Color32, Label, RichText, TextStyle, Ui, Vec2, vec2};
use nf_app::Site;

use crate::jump::{description, named};

/// Reason why a change has no effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// A part of the window has refused the change.
    Text(String),
    /// The project has refused it.
    Project(nf_app::Error),
}

impl Reason {
    /// Shows the reason in a field or a dialog, with a button for the item that has the
    /// refused name. Returns the item when the user goes there.
    pub fn show(&self, ui: &mut Ui) -> Option<Site> {
        let text = RichText::new(self.to_string()).color(ui.visuals().error_fg_color);
        ui.add(Label::new(text).wrap());
        let (site, name) = self.holder()?;
        ui.small_button(name).clicked().then_some(site)
    }

    /// Returns the item that has the refused name, with the text of the button for it.
    fn holder(&self) -> Option<(Site, String)> {
        let Self::Project(error) = self else {
            return None;
        };
        let site = error.name_holder()?;
        let name = match &site {
            // The change was for the same graph.
            Site::Graph { item, .. } => format!("Show {}", named(item)),
            site => description(site),
        };
        Some((site, name))
    }

    /// Returns the size that [`show`](Self::show) takes with texts of at most `width`.
    pub fn size(&self, ui: &Ui, width: f32) -> Vec2 {
        let measure = |text: String, style: TextStyle, width: f32| {
            let font = style.resolve(ui.style());
            let painter = ui.painter();
            painter
                .layout(text, font, Color32::PLACEHOLDER, width)
                .size()
        };
        let text = measure(self.to_string(), TextStyle::Body, width);
        let Some((_, name)) = self.holder() else {
            return text.ceil();
        };
        let button = measure(name, TextStyle::Body, f32::INFINITY);
        let spacing = ui.spacing();
        let across = button.x + 2.0 * spacing.button_padding.x;
        let down = text.y + spacing.item_spacing.y + button.y;
        vec2(text.x.max(across), down).ceil()
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Project(error) => error.fmt(f),
        }
    }
}

impl From<String> for Reason {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&str> for Reason {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<nf_app::Error> for Reason {
    fn from(error: nf_app::Error) -> Self {
        Self::Project(error)
    }
}
