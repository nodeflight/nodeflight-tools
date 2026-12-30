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

use eframe::egui::{Label, RichText, Ui};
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
        let Self::Project(error) = self else {
            return None;
        };
        let site = error.name_holder()?;
        let name = match &site {
            // The change was for the same graph.
            Site::Graph { item, .. } => format!("Show {}", named(item)),
            site => description(site),
        };
        ui.small_button(name).clicked().then_some(site)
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
