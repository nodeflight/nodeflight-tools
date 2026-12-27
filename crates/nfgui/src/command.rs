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

//! What the user can ask for, apart from the content of dialogs.

use std::path::PathBuf;

use eframe::egui::{Key, KeyboardShortcut, Modifiers};
use egui_phosphor::regular as icon;
use nf_app::StepId;
use nf_diagram::{Edit, Point};

use crate::dock::PanelKind;
use crate::tabs::TabId;

/// Change of what the window shows. The project stays as it is.
///
/// A command names what it acts on. One that was made for an earlier state of the
/// window fails when that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewCommand {
    /// Shows a graph of the project in a tab, by its project path.
    OpenGraph(String),
    /// Shows the graph that a block instantiates in the tab of the graph at the
    /// project path `from`.
    Enter {
        tab: TabId,
        from: String,
        block: String,
    },
    /// Goes back to the graph below the first `depth` instances of a tab.
    Ascend {
        tab: TabId,
        depth: usize,
    },
    SelectTab(TabId),
    CloseTab(TabId),
    /// Shows the whole graph of the active tab.
    Fit,
    OpenPanel(PanelKind),
    ClosePanel(PanelKind),
}

/// What a widget of the window asks for. The window carries it out after the frame
/// is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    ChooseProject,
    OpenProject(PathBuf),
    Save,
    Undo(StepId),
    Redo(StepId),
    /// Edit of the graph at a project path. When it does not apply, the reason
    /// appears at the place `at` of the graph in the tab.
    Edit {
        tab: TabId,
        graph: String,
        at: Point,
        edit: Edit,
    },
    View(ViewCommand),
    /// Shows the question about changed files again.
    AskAgain,
}

/// Entry of the button bar, the menu and the shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    Save,
    Undo,
    Redo,
    Up,
    Fit,
    Panel(PanelKind),
}

/// State of the window that decides which actions are possible.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Situation {
    pub has_project: bool,
    pub has_unsaved: bool,
    /// Steps with their labels.
    pub undo: Option<(StepId, String)>,
    pub redo: Option<(StepId, String)>,
    /// Active tab and the number of instances that lead to its graph.
    pub tab: Option<(TabId, usize)>,
    pub open_panels: Vec<PanelKind>,
}

impl Action {
    /// Every action, in the order of the menu.
    pub const ALL: [Self; 10] = [
        Self::Open,
        Self::Save,
        Self::Undo,
        Self::Redo,
        Self::Up,
        Self::Fit,
        Self::Panel(PanelKind::Project),
        Self::Panel(PanelKind::Catalog),
        Self::Panel(PanelKind::Inspector),
        Self::Panel(PanelKind::Problems),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open project",
            Self::Save => "Save",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Up => "Graph above",
            Self::Fit => "Fit graph",
            Self::Panel(PanelKind::Project) => "Panel Project",
            Self::Panel(PanelKind::Catalog) => "Panel Catalog",
            Self::Panel(PanelKind::Inspector) => "Panel Inspector",
            Self::Panel(PanelKind::Problems) => "Panel Problems",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Open => icon::FOLDER_OPEN,
            Self::Save => icon::FLOPPY_DISK,
            Self::Undo => icon::ARROW_COUNTER_CLOCKWISE,
            Self::Redo => icon::ARROW_CLOCKWISE,
            Self::Up => icon::ARROW_UP,
            Self::Fit => icon::CORNERS_OUT,
            Self::Panel(PanelKind::Project) => icon::TREE_STRUCTURE,
            Self::Panel(PanelKind::Catalog) => icon::BOOKS,
            Self::Panel(PanelKind::Inspector) => icon::SLIDERS_HORIZONTAL,
            Self::Panel(PanelKind::Problems) => icon::WARNING_CIRCLE,
        }
    }

    /// Returns the shortcuts, the one that the menu shows first.
    pub fn shortcuts(self) -> Vec<KeyboardShortcut> {
        let command = |key| KeyboardShortcut::new(Modifiers::COMMAND, key);
        let shifted = |key| KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), key);
        match self {
            Self::Open => vec![command(Key::O)],
            Self::Save => vec![command(Key::S)],
            Self::Undo => vec![command(Key::Z)],
            Self::Redo => vec![shifted(Key::Z), command(Key::Y)],
            Self::Up => vec![KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp)],
            // Ctrl+0 is the zoom of the whole window.
            Self::Fit => vec![KeyboardShortcut::new(Modifiers::NONE, Key::Home)],
            Self::Panel(_) => Vec::new(),
        }
    }

    /// Returns whether the action switches something that is on.
    pub fn is_on(self, situation: &Situation) -> bool {
        matches!(self, Self::Panel(kind) if situation.open_panels.contains(&kind))
    }

    /// Returns what the action asks for, or the reason why it is not possible.
    pub fn request(self, situation: &Situation) -> Result<Request, &'static str> {
        const NO_PROJECT: &str = "No open project";
        if !situation.has_project && !matches!(self, Self::Open | Self::Panel(_)) {
            return Err(NO_PROJECT);
        }
        Ok(match self {
            Self::Open => Request::ChooseProject,
            Self::Save if !situation.has_unsaved => return Err("No unsaved changes"),
            Self::Save => Request::Save,
            Self::Undo => match &situation.undo {
                Some((step, _)) => Request::Undo(*step),
                None => return Err("No step to undo"),
            },
            Self::Redo => match &situation.redo {
                Some((step, _)) => Request::Redo(*step),
                None => return Err("No step to redo"),
            },
            Self::Up => match situation.tab {
                Some((tab, depth @ 1..)) => {
                    let depth = depth - 1;
                    Request::View(ViewCommand::Ascend { tab, depth })
                }
                _ => return Err("No graph above"),
            },
            Self::Fit => match situation.tab {
                Some(_) => Request::View(ViewCommand::Fit),
                None => return Err("No open graph"),
            },
            Self::Panel(kind) if self.is_on(situation) => {
                Request::View(ViewCommand::ClosePanel(kind))
            }
            Self::Panel(kind) => Request::View(ViewCommand::OpenPanel(kind)),
        })
    }

    /// Returns the label with the step that an undo or a redo names.
    pub fn description(self, situation: &Situation) -> String {
        let step = match self {
            Self::Undo => &situation.undo,
            Self::Redo => &situation.redo,
            _ => &None,
        };
        match step {
            Some((_, label)) => format!("{}: {label}", self.label()),
            None => self.label().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_unique() {
        let shortcuts = Action::ALL.into_iter().flat_map(Action::shortcuts);
        let shortcuts: Vec<_> = shortcuts.collect();
        for (index, shortcut) in shortcuts.iter().enumerate() {
            assert!(!shortcuts[..index].contains(shortcut), "{shortcut:?}");
        }
    }

    #[test]
    fn an_empty_window_opens_projects_and_panels() {
        let situation = Situation::default();
        let possible = Action::ALL.into_iter();
        let possible = possible.filter(|action| action.request(&situation).is_ok());
        let possible: Vec<Action> = possible.collect();
        let panels = PanelKind::ALL.map(Action::Panel);
        let expected = [Action::Open].into_iter().chain(panels);
        assert_eq!(possible, expected.collect::<Vec<_>>());
    }

    #[test]
    fn a_panel_action_switches() {
        let kind = PanelKind::Problems;
        let mut situation = Situation::default();
        let request = |situation: &Situation| Action::Panel(kind).request(situation);
        let open = Request::View(ViewCommand::OpenPanel(kind));
        assert_eq!(request(&situation), Ok(open));
        situation.open_panels.push(kind);
        let close = Request::View(ViewCommand::ClosePanel(kind));
        assert_eq!(request(&situation), Ok(close));
    }
}
