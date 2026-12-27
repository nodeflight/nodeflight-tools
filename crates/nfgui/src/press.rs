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

//! Buttons of a panel that belong to the project in which the user presses them.

use eframe::egui::Response;
use nf_app::{Snapshot, Version};

/// Button of a panel that is down, if any.
#[derive(Debug, Default)]
pub struct Press(Option<Held>);

#[derive(Debug)]
struct Held {
    /// Accessible name of the button.
    name: String,
    /// Project in which the press began.
    project: Snapshot,
}

impl Press {
    /// Returns the project in which the user pressed a button, once it is clicked.
    pub fn clicked(
        &mut self,
        name: &str,
        button: &Response,
        project: &Snapshot,
    ) -> Option<Snapshot> {
        let is_held = self.0.as_ref().is_some_and(|held| held.name == name);
        if button.clicked() {
            // A key has no press before the click.
            let held = self.0.take().filter(|_| is_held);
            return Some(held.map_or_else(|| project.clone(), |held| held.project));
        }
        if !button.is_pointer_button_down_on() {
            if is_held {
                self.0 = None;
            }
        } else if !is_held {
            self.0 = Some(Held {
                name: name.to_owned(),
                project: project.clone(),
            });
        }
        None
    }

    /// Follows a change that the window makes for the user, such as the end of the entry
    /// of a text by a press on a button here.
    pub fn applied(&mut self, before: Version, project: &Snapshot) {
        if let Some(held) = &mut self.0
            && held.project.version() == before
        {
            held.project = project.clone();
        }
    }
}
