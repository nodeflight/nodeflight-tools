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

use eframe::egui::{Key, KeyboardShortcut, Modifiers, ThemePreference};
use egui_phosphor::regular as icon;
use nf_app::{GraphItem, Site, Snapshot, StepId, Version};
use nf_core::model::{SignalReference, WireReference};
use nf_diagram::{
    Act, Alignment, Axis, Copied, Edit, ItemId, Labelling, Missing, Pasted, Point, Subsystem,
};

use crate::catalog::CatalogView;
use crate::device::{self, DeployWanted, JobKind};
use crate::dock::PanelKind;
use crate::focus::Step;
use crate::simulation;
use crate::stages::StageAct;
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
    /// Shows a block of the top graph and selects it.
    ShowHardware {
        block: String,
    },
    /// Shows a param of the netlist by its hierarchical name in the panel Inspector: one of
    /// the top graph among the params of the graph, any other one at its instance.
    ShowParam(String),
    /// Shows the item that a finding or an unsaved change is about. It is refused when the
    /// project has another version by now.
    ShowSite {
        version: Version,
        site: Site,
    },
    /// Shows items of the graph at a project path, selected together. Without items, nothing
    /// is selected. It is refused when the project has another version by now.
    ShowItems {
        version: Version,
        graph: String,
        items: Vec<GraphItem>,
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
    /// Shows the catalog in this way, also in later runs.
    ShowCatalog(CatalogView),
    /// Selects every item of the graph at a project path, in a tab that shows it.
    SelectAll {
        tab: TabId,
        graph: String,
    },
    /// Selects nothing in the graph at a project path, in a tab that shows it.
    SelectNone {
        tab: TabId,
        graph: String,
    },
    /// Opens the window with the keys and the gestures.
    ShowShortcuts,
    /// Opens the window with the settings.
    ShowSettings,
    /// Shows the values of the device at the wires, or ends that.
    ShowLiveValues(bool),
}

/// What a widget of the window asks for. The window carries it out after the frame
/// is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Shows the dialog for a new project.
    NewProject,
    ChooseProject,
    OpenProject(PathBuf),
    Save,
    /// Asks for the directory of a build.
    Build,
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
    /// Action on the selection of the graph in a tab. It is refused when the project
    /// has another version by now.
    Act {
        tab: TabId,
        graph: String,
        version: Version,
        act: Act,
    },
    /// Puts items on the clipboard.
    Copy(Copied),
    /// Puts items on the clipboard and takes them out of the graph.
    Cut {
        tab: TabId,
        graph: String,
        at: Point,
        edit: Edit,
        copied: Copied,
    },
    /// Adds copies of items to the graph.
    Paste {
        tab: TabId,
        graph: String,
        at: Point,
        edit: Edit,
        pasted: Box<Pasted>,
    },
    /// Asks for the name of a graph that takes blocks of the graph in the tab.
    Subsystem {
        tab: TabId,
        subsystem: Subsystem,
    },
    /// Asks for the name of a label for the graph in the tab.
    Label {
        tab: TabId,
        labelling: Labelling,
    },
    /// Opens the field for the name of an item of the graph in a tab. A refusal appears at
    /// the place `at`.
    Rename {
        tab: TabId,
        graph: String,
        item: ItemId,
        at: Point,
    },
    /// Adds the signal of a wire to the plot, by the start of the wire in the graph of a tab.
    Plot {
        tab: TabId,
        graph: String,
        start: WireReference,
    },
    /// Opens the panel Inspector and gives it the focus of the keyboard.
    Inspect,
    /// Gives the focus of the keyboard to another part of the window.
    Step(Step),
    /// Asks for the name of a new graph of the project.
    NewGraph,
    /// Action on a stage of the project that the user saw.
    Stage {
        project: Snapshot,
        act: StageAct,
    },
    /// Edit of the hardware file.
    Hardware(Edit),
    View(ViewCommand),
    /// Shows the question about changed files again.
    AskAgain,
    /// Shows the dialog for the access of AI clients.
    ShowClient,
    /// Shows the dialog for the port of a device.
    ChooseDevice,
    /// Ends the connection with the device.
    Disconnect,
    /// Acts on the files or the log of the device.
    Device(device::Act),
    /// Runs the scenario at a path relative to the directory of the project.
    Simulate(simulation::Choice),
    /// Begins the draft of a scenario, after a question about the present one.
    BeginDraft(simulation::Beginning),
    DiscardDraft,
    /// Writes the draft to the file that it has.
    SaveDraft,
    /// Shows the dialog of the system for the file of the draft.
    SaveDraftAs,
    /// Records the signal of a wire in the draft.
    Record {
        tab: TabId,
        graph: String,
        start: WireReference,
    },
    /// Shows the dialog of the system for the catalog of the draft.
    ChooseNativeCatalog,
    /// Shows the dialog of the system for the record of an input of the draft.
    ChooseCurve(SignalReference),
    /// Ends the run of the scenario.
    StopSimulation,
    /// Shows the signals of the last run in the panel Plot.
    PlotSimulation,
    /// Shows the dialog for the native firmware.
    ChooseFirmware,
    /// Shows the dialog for the directory of the firmware builds.
    ChooseFirmwareBuilds,
    /// Shows the window in this theme, also in later runs.
    ChooseTheme(ThemePreference),
    /// Puts every panel at its default place.
    RestorePanels,
}

/// Entry of the button bar, the menu and the shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewProject,
    Open,
    Save,
    Build,
    /// Asks before the project goes to the device.
    Deploy,
    /// Asks before the device starts again.
    Restart,
    ShowChanges,
    Connect,
    LiveValues,
    Client,
    Undo,
    Redo,
    /// The keys belong to the graph, and to a text field with the focus.
    Act(Act),
    /// The key belongs to the graph.
    SelectAll,
    /// The key belongs to the graph.
    SelectNone,
    NewGraph,
    Up,
    Fit,
    NextPanel,
    PreviousPanel,
    Panel(PanelKind),
    Settings,
    Shortcuts,
}

/// What the user may do with the project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProjectState {
    /// The window has no project.
    #[default]
    Closed,
    /// The present texts do not load.
    ReadOnly,
    Editable,
}

/// Graph of the active tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveGraph {
    /// Project path.
    pub path: String,
    /// State of the project that the window shows.
    pub version: Version,
    pub selected: Vec<ItemId>,
    pub is_editable: bool,
}

/// State of the window that decides which actions are possible.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Situation {
    pub project: ProjectState,
    /// The window has a device, or tries to reach one.
    pub has_device: bool,
    /// Kind of the job on a device that runs, with or without a device of the window.
    pub job: Option<JobKind>,
    /// The wires have the values of the device.
    pub has_live_values: bool,
    pub has_unsaved: bool,
    /// Reason why the project cannot be built.
    pub build_barrier: Option<&'static str>,
    /// Reason why the project cannot be deployed.
    pub deployment_barrier: Option<&'static str>,
    /// Reason why the device cannot restart.
    pub restart_barrier: Option<&'static str>,
    /// Steps with their labels.
    pub undo: Option<(StepId, String)>,
    pub redo: Option<(StepId, String)>,
    /// Active tab and the number of instances that lead to its graph.
    pub tab: Option<(TabId, usize)>,
    pub graph: Option<ActiveGraph>,
    pub open_panels: Vec<PanelKind>,
}

impl Action {
    /// Every action, in the order of the menu.
    pub const ALL: [Self; 46] = [
        Self::NewProject,
        Self::Open,
        Self::Save,
        Self::Build,
        Self::ShowChanges,
        Self::Connect,
        Self::LiveValues,
        Self::Deploy,
        Self::Restart,
        Self::Client,
        Self::Undo,
        Self::Redo,
        Self::Act(Act::Cut),
        Self::Act(Act::Copy),
        Self::Act(Act::Paste),
        Self::Act(Act::Duplicate),
        Self::SelectAll,
        Self::SelectNone,
        Self::Act(Act::Align(Alignment::Left)),
        Self::Act(Act::Align(Alignment::CenterX)),
        Self::Act(Act::Align(Alignment::Right)),
        Self::Act(Act::Align(Alignment::Top)),
        Self::Act(Act::Align(Alignment::CenterY)),
        Self::Act(Act::Align(Alignment::Bottom)),
        Self::Act(Act::Distribute(Axis::X)),
        Self::Act(Act::Distribute(Axis::Y)),
        Self::Act(Act::Subsystem),
        Self::NewGraph,
        Self::Up,
        Self::Fit,
        Self::NextPanel,
        Self::PreviousPanel,
        Self::Panel(PanelKind::Project),
        Self::Panel(PanelKind::Catalog),
        Self::Panel(PanelKind::Stages),
        Self::Panel(PanelKind::Pins),
        Self::Panel(PanelKind::Inspector),
        Self::Panel(PanelKind::Device),
        Self::Panel(PanelKind::Problems),
        Self::Panel(PanelKind::Variables),
        Self::Panel(PanelKind::Changes),
        Self::Panel(PanelKind::Log),
        Self::Panel(PanelKind::Plot),
        Self::Panel(PanelKind::Simulation),
        Self::Settings,
        Self::Shortcuts,
    ];

    /// Returns whether the graph takes the keys of the action.
    pub fn is_of_graph(self) -> bool {
        matches!(self, Self::Act(_) | Self::SelectAll | Self::SelectNone)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::NewProject => "New project",
            Self::Open => "Open project",
            Self::Save => "Save",
            Self::Build => "Build",
            Self::Deploy => "Deploy to device",
            Self::Restart => "Restart connected device",
            Self::ShowChanges => "Show changes",
            Self::Connect => "Connect device",
            Self::LiveValues => "Live values",
            Self::Client => "AI client",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Act(act) => act.label(),
            Self::SelectAll => "Select all",
            Self::SelectNone => "Select nothing",
            Self::NewGraph => "New graph",
            Self::Up => "Graph above",
            Self::Fit => "Fit graph",
            Self::NextPanel => "Next panel",
            Self::PreviousPanel => "Previous panel",
            Self::Panel(PanelKind::Project) => "Panel Project",
            Self::Panel(PanelKind::Catalog) => "Panel Catalog",
            Self::Panel(PanelKind::Stages) => "Panel Stages",
            Self::Panel(PanelKind::Pins) => "Panel Pins",
            Self::Panel(PanelKind::Inspector) => "Panel Inspector",
            Self::Panel(PanelKind::Device) => "Panel Device",
            Self::Panel(PanelKind::Problems) => "Panel Problems",
            Self::Panel(PanelKind::Variables) => "Panel Variables",
            Self::Panel(PanelKind::Changes) => "Panel Changes",
            Self::Panel(PanelKind::Log) => "Panel Log",
            Self::Panel(PanelKind::Plot) => "Panel Plot",
            Self::Panel(PanelKind::Simulation) => "Panel Simulation",
            Self::Settings => "Settings",
            Self::Shortcuts => "Keyboard shortcuts",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::NewProject => icon::FOLDER_PLUS,
            Self::Open => icon::FOLDER_OPEN,
            Self::Save => icon::FLOPPY_DISK,
            Self::Build => icon::HAMMER,
            Self::Deploy => icon::UPLOAD_SIMPLE,
            Self::Restart => icon::POWER,
            Self::ShowChanges | Self::Panel(PanelKind::Changes) => icon::GIT_DIFF,
            Self::Connect => icon::PLUGS_CONNECTED,
            Self::LiveValues => icon::PULSE,
            Self::Client => icon::ROBOT,
            Self::Undo => icon::ARROW_COUNTER_CLOCKWISE,
            Self::Redo => icon::ARROW_CLOCKWISE,
            Self::Act(Act::Copy) => icon::COPY,
            Self::Act(Act::Cut) => icon::SCISSORS,
            Self::Act(Act::Paste) => icon::CLIPBOARD_TEXT,
            Self::Act(Act::Duplicate) => icon::COPY_SIMPLE,
            Self::Act(Act::Align(Alignment::Left)) => icon::ALIGN_LEFT,
            Self::Act(Act::Align(Alignment::CenterX)) => icon::ALIGN_CENTER_HORIZONTAL,
            Self::Act(Act::Align(Alignment::Right)) => icon::ALIGN_RIGHT,
            Self::Act(Act::Align(Alignment::Top)) => icon::ALIGN_TOP,
            Self::Act(Act::Align(Alignment::CenterY)) => icon::ALIGN_CENTER_VERTICAL,
            Self::Act(Act::Align(Alignment::Bottom)) => icon::ALIGN_BOTTOM,
            Self::Act(Act::Distribute(Axis::X)) => icon::COLUMNS,
            Self::Act(Act::Distribute(Axis::Y)) => icon::ROWS,
            Self::Act(Act::Subsystem) => icon::GRAPH,
            Self::SelectAll => icon::SELECTION_ALL,
            Self::SelectNone => icon::SELECTION_SLASH,
            Self::NewGraph => icon::FILE_PLUS,
            Self::Up => icon::ARROW_UP,
            Self::Fit => icon::CORNERS_OUT,
            Self::NextPanel => icon::CARET_RIGHT,
            Self::PreviousPanel => icon::CARET_LEFT,
            Self::Panel(PanelKind::Project) => icon::TREE_STRUCTURE,
            Self::Panel(PanelKind::Catalog) => icon::BOOKS,
            Self::Panel(PanelKind::Stages) => icon::STACK,
            Self::Panel(PanelKind::Pins) => icon::CPU,
            Self::Panel(PanelKind::Inspector) => icon::SLIDERS_HORIZONTAL,
            Self::Panel(PanelKind::Device) => icon::PLUGS,
            Self::Panel(PanelKind::Problems) => icon::WARNING_CIRCLE,
            Self::Panel(PanelKind::Variables) => icon::TABLE,
            Self::Panel(PanelKind::Log) => icon::SCROLL,
            Self::Panel(PanelKind::Plot) => icon::CHART_LINE,
            Self::Panel(PanelKind::Simulation) => icon::FLASK,
            Self::Settings => icon::GEAR,
            Self::Shortcuts => icon::KEYBOARD,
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
            Self::Act(act) => {
                let key = match act {
                    Act::Copy => Key::C,
                    Act::Cut => Key::X,
                    Act::Paste => Key::V,
                    Act::Duplicate => Key::D,
                    Act::Align(_) | Act::Distribute(_) | Act::Subsystem => return Vec::new(),
                };
                vec![command(key)]
            }
            Self::SelectAll => vec![command(Key::A)],
            Self::SelectNone => vec![shifted(Key::A)],
            Self::NextPanel => vec![KeyboardShortcut::new(Modifiers::NONE, Key::F6)],
            Self::PreviousPanel => vec![KeyboardShortcut::new(Modifiers::SHIFT, Key::F6)],
            Self::Shortcuts => vec![KeyboardShortcut::new(Modifiers::NONE, Key::F1)],
            Self::Up => vec![KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp)],
            // Ctrl+0 is the zoom of the whole window.
            Self::Fit => vec![KeyboardShortcut::new(Modifiers::NONE, Key::Home)],
            Self::NewProject
            | Self::Build
            | Self::Deploy
            | Self::Restart
            | Self::ShowChanges
            | Self::Connect
            | Self::LiveValues
            | Self::Client
            | Self::NewGraph
            | Self::Settings
            | Self::Panel(_) => Vec::new(),
        }
    }

    /// Returns whether the action switches something that is on.
    pub fn is_on(self, situation: &Situation) -> bool {
        match self {
            Self::Panel(kind) => situation.open_panels.contains(&kind),
            Self::LiveValues => situation.has_live_values,
            _ => false,
        }
    }

    /// Returns what the action asks for, or the reason why it is not possible.
    pub fn request(self, situation: &Situation) -> Result<Request, &'static str> {
        const NO_PROJECT: &str = "No open project";
        let is_closed = situation.project == ProjectState::Closed;
        let needs_project = !matches!(
            self,
            Self::NewProject
                | Self::Open
                | Self::Connect
                | Self::Restart
                | Self::LiveValues
                | Self::NextPanel
                | Self::PreviousPanel
                | Self::Panel(_)
                | Self::Settings
                | Self::Shortcuts
        );
        if is_closed && needs_project {
            return Err(NO_PROJECT);
        }
        Ok(match self {
            Self::NewProject => Request::NewProject,
            Self::Open => Request::ChooseProject,
            Self::Save if !situation.has_unsaved => return Err("No unsaved changes"),
            Self::Save => Request::Save,
            Self::Build => match situation.build_barrier {
                Some(reason) => return Err(reason),
                None => Request::Build,
            },
            Self::Deploy => match situation.deployment_barrier {
                Some(reason) => return Err(reason),
                None => Request::Device(device::Act::Open(DeployWanted::Deployment)),
            },
            Self::Restart => match situation.restart_barrier {
                Some(reason) => return Err(reason),
                None => Request::Device(device::Act::Open(DeployWanted::Restart)),
            },
            Self::ShowChanges if !situation.has_unsaved => return Err("No unsaved changes"),
            Self::ShowChanges => Request::View(ViewCommand::OpenPanel(PanelKind::Changes)),
            Self::Connect if situation.has_device => return Err("Device is connected"),
            Self::Connect => match situation.job {
                Some(job) => return Err(job.barrier()),
                None => Request::ChooseDevice,
            },
            Self::LiveValues => Request::View(ViewCommand::ShowLiveValues(!self.is_on(situation))),
            Self::Client => Request::ShowClient,
            Self::Undo => match &situation.undo {
                Some((step, _)) => Request::Undo(*step),
                None => return Err("No step to undo"),
            },
            Self::Redo => match &situation.redo {
                Some((step, _)) => Request::Redo(*step),
                None => return Err("No step to redo"),
            },
            Self::Act(act) => {
                let graph = situation.tab.zip(situation.graph.as_ref());
                let Some(((tab, _), graph)) = graph else {
                    return Err("No open graph");
                };
                if act != Act::Copy && !graph.is_editable {
                    return Err("Read-only graph");
                }
                match act.missing(&graph.selected) {
                    Some(Missing::Content) => return Err("No selected block, label or note"),
                    Some(Missing::Two) => return Err("Fewer than two selected items"),
                    Some(Missing::Three) => return Err("Fewer than three selected items"),
                    Some(Missing::Block) => return Err("No selected block"),
                    None => {}
                }
                Request::Act {
                    tab,
                    graph: graph.path.clone(),
                    version: graph.version,
                    act,
                }
            }
            Self::SelectAll => match situation.tab.zip(situation.graph.as_ref()) {
                Some(((tab, _), graph)) => Request::View(ViewCommand::SelectAll {
                    tab,
                    graph: graph.path.clone(),
                }),
                None => return Err("No open graph"),
            },
            Self::SelectNone => match situation.tab.zip(situation.graph.as_ref()) {
                Some(((tab, _), graph)) => Request::View(ViewCommand::SelectNone {
                    tab,
                    graph: graph.path.clone(),
                }),
                None => return Err("No open graph"),
            },
            Self::NextPanel => Request::Step(Step::Next),
            Self::PreviousPanel => Request::Step(Step::Previous),
            Self::Settings => Request::View(ViewCommand::ShowSettings),
            Self::Shortcuts => Request::View(ViewCommand::ShowShortcuts),
            Self::NewGraph if situation.project != ProjectState::Editable => {
                return Err("Read-only project");
            }
            Self::NewGraph => Request::NewGraph,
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
        let situation = Situation {
            restart_barrier: Some("No connected device"),
            ..Situation::default()
        };
        let possible = Action::ALL.into_iter();
        let possible = possible.filter(|action| action.request(&situation).is_ok());
        let possible: Vec<Action> = possible.collect();
        let panels = PanelKind::ALL.map(Action::Panel);
        let first = [
            Action::NewProject,
            Action::Open,
            Action::Connect,
            Action::LiveValues,
        ];
        let steps = [Action::NextPanel, Action::PreviousPanel];
        let expected = first.into_iter().chain(steps).chain(panels);
        let expected = expected.chain([Action::Settings, Action::Shortcuts]);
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
