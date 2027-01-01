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

//! Time after a change by an AI client, in which the user can still act on what the window
//! showed before it.

use std::fmt;

use nf_diagram::Act;

use crate::command::{Action, Request, ViewCommand};
use crate::device;

/// Time that a person needs to notice a change and to hold back an action, in seconds.
const TIME: f64 = 0.5;

/// Part of the window that something else than the user changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Project,
    /// The active graph and the items that are selected there.
    Selection,
    /// The arrangement of the panels, or the place of a row in one.
    Panels,
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Project => "project",
            Self::Selection => "selection",
            Self::Panels => "panels",
        })
    }
}

/// Time after something new in the window, such as the change of a [`Scope`]. The times are
/// those of the window, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Guard {
    #[default]
    Off,
    /// No frame has shown the change to the user yet.
    Unseen,
    /// The change is on the window since a time.
    Shown(f64),
    /// As `Shown`, and the user holds a button or a key, or has a menu open. The guard stays on
    /// until that ends.
    Held(f64),
}

impl Guard {
    /// Begins a frame that the user sees.
    pub fn begin(&mut self, now: f64) {
        match *self {
            Self::Unseen => *self = Self::Shown(now),
            Self::Shown(since) if now - since >= TIME => *self = Self::Off,
            Self::Off | Self::Shown(_) | Self::Held(_) => {}
        }
    }

    /// Ends a frame after its actions.
    pub fn end(&mut self, is_held: bool) {
        match *self {
            Self::Shown(since) if is_held => *self = Self::Held(since),
            Self::Held(since) if !is_held => *self = Self::Shown(since),
            Self::Off | Self::Unseen | Self::Shown(_) | Self::Held(_) => {}
        }
    }

    pub fn is_on(self) -> bool {
        self != Self::Off
    }

    /// Returns the time until the guard ends by itself.
    pub fn rest(self, now: f64) -> Option<f64> {
        match self {
            Self::Shown(since) => Some((since + TIME - now).max(0.0)),
            Self::Off | Self::Unseen | Self::Held(_) => None,
        }
    }
}

/// Guards of the parts of the window.
#[derive(Debug, Default)]
pub struct Guards {
    project: Guard,
    selection: Guard,
    panels: Guard,
}

impl Guards {
    /// Takes note of a change. The time begins with the next frame that the user sees.
    pub fn change(&mut self, scope: Scope) {
        let guard = match scope {
            Scope::Project => &mut self.project,
            Scope::Selection => &mut self.selection,
            Scope::Panels => &mut self.panels,
        };
        *guard = Guard::Unseen;
    }

    /// Begins a frame that the user sees.
    pub fn begin(&mut self, now: f64) {
        self.all().for_each(|guard| guard.begin(now));
    }

    /// Ends a frame after its actions. `is_held` tells of a button that is down, of a
    /// movement with the arrow keys and of an open menu.
    pub fn end(&mut self, is_held: bool) {
        self.all().for_each(|guard| guard.end(is_held));
    }

    /// Returns the time until the next guard ends by itself.
    pub fn rest(&self, now: f64) -> Option<f64> {
        let guards = [self.project, self.selection, self.panels].into_iter();
        let rests = guards.filter_map(|guard| guard.rest(now));
        rests.reduce(f64::min)
    }

    /// Returns why a click on a panel can be meant for something else than what is there.
    /// The panels show the selection as well, and an edit moves their rows.
    pub fn against_click(&self) -> Option<Scope> {
        let scopes = [Scope::Panels, Scope::Selection, Scope::Project].into_iter();
        { scopes }.find(|scope| self.is_on(*scope))
    }

    /// Returns why a request can be meant for an earlier state, with the name of its
    /// action. The other requests name the state that they are for, or ask before they
    /// change something.
    pub fn against<'a>(&self, request: &'a Request) -> Option<(Scope, &'a str)> {
        const PROJECT: &[Scope] = &[Scope::Project];
        const SELECTION: &[Scope] = &[Scope::Selection];
        const BOTH: &[Scope] = &[Scope::Project, Scope::Selection];
        let (label, scopes) = match request {
            Request::Save => (Action::Save.label(), PROJECT),
            Request::Undo(_) => (Action::Undo.label(), PROJECT),
            Request::Redo(_) => (Action::Redo.label(), PROJECT),
            Request::Act { act: Act::Copy, .. } => (Act::Copy.label(), PROJECT),
            Request::Act { act, .. } => (act.label(), BOTH),
            Request::Edit { edit, .. }
            | Request::Cut { edit, .. }
            | Request::Paste { edit, .. } => (edit.label.as_str(), SELECTION),
            Request::Subsystem { .. } => (Act::Subsystem.label(), SELECTION),
            Request::Label { .. } => ("Add label", SELECTION),
            Request::Rename { .. } => ("Rename", SELECTION),
            Request::View(ViewCommand::SelectAll { .. }) => (Action::SelectAll.label(), SELECTION),
            Request::View(ViewCommand::SelectNone { .. }) => {
                (Action::SelectNone.label(), SELECTION)
            }
            Request::Inspect => ("Go to panel Inspector", SELECTION),
            Request::View(ViewCommand::Ascend { .. }) => (Action::Up.label(), SELECTION),
            Request::Simulate(_) => ("Run scenario", PROJECT),
            Request::Device(device::Act::Keep(_)) => ("Keep in project", PROJECT),
            Request::Device(device::Act::Revert(_)) => ("Revert device", PROJECT),
            Request::NewProject
            | Request::ChooseProject
            | Request::OpenProject(_)
            | Request::Build
            | Request::Copy(_)
            | Request::NewGraph
            | Request::Stage { .. }
            | Request::Hardware(_)
            | Request::View(_)
            // It names the output, and changes no file.
            | Request::Plot { .. }
            | Request::AskAgain
            | Request::ShowClient
            | Request::ChooseDevice
            | Request::Disconnect
            | Request::Device(_)
            // Their results do not depend on the state.
            | Request::Step(_)
            | Request::StopSimulation
            | Request::PlotSimulation
            | Request::ChooseFirmware
            | Request::ChooseFirmwareBuilds
            // A draft is no part of the project.
            | Request::BeginDraft(_)
            | Request::DiscardDraft
            | Request::SaveDraft
            | Request::SaveDraftAs
            | Request::Record { .. }
            | Request::ChooseNativeCatalog
            | Request::ChooseCurve(_)
            | Request::ChooseTheme(_)
            | Request::RestorePanels => return None,
        };
        let changed = scopes.iter().find(|scope| self.is_on(**scope));
        changed.map(|scope| (*scope, label))
    }

    pub fn is_on(&self, scope: Scope) -> bool {
        let guard = match scope {
            Scope::Project => self.project,
            Scope::Selection => self.selection,
            Scope::Panels => self.panels,
        };
        guard.is_on()
    }

    fn all(&mut self) -> impl Iterator<Item = &mut Guard> {
        let Self {
            project,
            selection,
            panels,
        } = self;
        [project, selection, panels].into_iter()
    }
}

/// Returns the message about an action that a change comes before.
pub fn refusal(scope: Scope, action: &str) -> String {
    format!("[conflict error]: Changed {scope}, not applied: {action}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guard_begins_with_the_frame_that_shows_the_change() {
        let mut guards = Guards::default();
        guards.change(Scope::Project);
        let is_on = |guards: &Guards| guards.against(&Request::Save).is_some();
        // A hidden window begins no frame.
        assert!(is_on(&guards) && guards.rest(9.0).is_none());
        for (now, expected) in [(10.0, true), (10.4, true), (10.5, false)] {
            guards.begin(now);
            assert_eq!(is_on(&guards), expected, "{now}");
            guards.end(false);
        }
    }

    #[test]
    fn a_held_button_extends_a_guard_that_is_on() {
        let mut guards = Guards::default();
        guards.change(Scope::Panels);
        for (now, is_held, expected) in [
            (1.0, true, true),
            (9.0, true, true),
            // The click ends in the frame of the release.
            (9.1, false, true),
            (9.2, true, false),
            (9.3, false, false),
        ] {
            guards.begin(now);
            assert_eq!(guards.against_click().is_some(), expected, "{now}");
            guards.end(is_held);
        }
    }

    #[test]
    fn a_further_change_begins_the_time_again() {
        let mut guards = Guards::default();
        for now in [1.0, 1.4] {
            guards.change(Scope::Selection);
            guards.begin(now);
            guards.end(false);
        }
        guards.begin(1.8);
        assert_eq!(guards.against_click(), Some(Scope::Selection));
        guards.begin(1.95);
        assert_eq!(guards.against_click(), None);
    }
}
