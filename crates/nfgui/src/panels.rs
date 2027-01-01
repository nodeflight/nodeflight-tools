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

//! Contents of the panels and of the graph area.

use eframe::egui::{
    Button, Frame, Id, Label, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use egui_phosphor::regular as icon;
use nf_app::{Extent, GraphOwner, Snapshot, StorageChanges};
use nf_core::model::Name;
use nf_diagram::{CanvasEvent, ItemId, Picture};

use crate::bars::keyed;
use crate::catalog::CatalogPanel;
use crate::changes;
use crate::command::{Action, Request, ViewCommand};
use crate::device;
use crate::dock::{Content, PanelKind};
use crate::document::{Access, Document, Question, ShownGraph};
use crate::focus::{Focus, Part, revealing};
use crate::inspector::{Inspector, Side, VariablePanel, View};
use crate::pins::{self, PinPanel};
use crate::plotter::Plotter;
use crate::problems;
use crate::simulation::{self, Beginning, SimulationPanel};
use crate::space::{Space, inside};
use crate::stages::{self, StagePanel};
use crate::tabs::{Tab, Tabs, graph_name};

/// Accessible name of the button that closes a tab, before the name of the tab.
pub const CLOSE: &str = "Close";

/// Distance between the content of a panel and the frame while it has the focus.
const FRAME: f32 = 4.0;

/// Parts of the window that the panels show.
pub struct Panels<'a> {
    pub document: Option<&'a mut Document>,
    pub tabs: &'a mut Tabs,
    pub recent: &'a [std::path::PathBuf],
    pub catalog: &'a mut CatalogPanel,
    pub inspector: &'a mut Inspector,
    pub stages: &'a mut StagePanel,
    pub pins: &'a mut PinPanel,
    pub variables: &'a mut VariablePanel,
    pub device: device::View<'a>,
    pub log: &'a mut device::LogPanel,
    pub plotter: &'a mut Plotter,
    pub simulation: &'a mut SimulationPanel,
    /// Gets the places that AI clients do not see.
    pub private: &'a mut Vec<Rect>,
    /// Gets whether the tooltip of a wire has a value of the device.
    pub describes_value: &'a mut bool,
    pub focus: &'a mut Focus,
    pub requests: &'a mut Vec<Request>,
    /// Gets the space over the graph.
    pub space: &'a mut Space,
    /// Answer to the offer of a reload.
    pub answer: &'a mut Option<OfferAnswer>,
}

/// Answer to the message about changed files, with the changes that it named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferAnswer {
    Reload(StorageChanges),
    Later(StorageChanges),
}

/// Result of showing a graph. The default is that of a window without one.
#[derive(Default)]
struct Drawn {
    /// Widget of the graph.
    graph: Option<Id>,
    /// The graph is the last one without errors.
    is_outdated: bool,
    /// Reason why the graph has no live values, or what takes them.
    live: Option<String>,
    /// Legend and buttons of the view.
    controls: Vec<Rect>,
}

impl Content for Panels<'_> {
    fn graphs(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let graph = self.graph(ui);
        self.focus.show_graph(ui.ctx(), graph);
        if graph.is_none() {
            // The text or the buttons in place of a graph take the focus together.
            self.focus.framed(ui, Part::Graph, area);
        }
        self.focus.end_part(ui.ctx(), Part::Graph);
    }

    fn panel(&mut self, ui: &mut Ui, kind: PanelKind) {
        let part = Part::Panel(kind);
        self.focus.framed(ui, part, ui.max_rect().expand(FRAME));
        self.content(ui, kind);
        self.focus.end_part(ui.ctx(), part);
    }
}

impl Panels<'_> {
    /// Shows the graph of the active tab. Returns its widget; `None` when the window has no
    /// graph to show.
    fn graph(&mut self, ui: &mut Ui) -> Option<Id> {
        let Some(document) = self.document.as_deref_mut() else {
            start(ui, self.recent, self.requests);
            return None;
        };
        let offered = offered(document).cloned();
        if let Some(project) = document.shown() {
            keyed(ui, "tabs", |ui| {
                tab_bar(ui, project, self.tabs, self.requests);
            });
        }
        let area = ui.available_rect_before_wrap();
        let Drawn {
            graph,
            is_outdated,
            live,
            mut controls,
        } = self.canvas(ui).unwrap_or_default();
        // The messages lie over the graph, which stays in its place when they come and go.
        let mut free = area;
        if let Some(changes) = &offered {
            free = banner(ui, free, "offer", |ui| offer(ui, changes, self.answer));
        }
        if is_outdated {
            let text = "The project has errors. The graph shows the last state without them.";
            free = banner(ui, free, "outdated", |ui| {
                ui.label(format!("{} {text}", icon::WARNING_CIRCLE));
            });
        }
        if let Some(text) = &live {
            let place = note(ui, free, text);
            controls.push(place);
            if self.device.device.is_private() {
                self.private.push(place);
            }
        }
        *self.space = Space::Graph {
            area: free,
            taken: controls,
        };
        graph
    }

    /// Shows why a change was not taken, over the graph and near the marked field. Called after
    /// the panels in the same `ui`. `messages` is the place of the other messages.
    pub fn refusal(&mut self, ui: &mut Ui, messages: Option<Rect>) {
        /// Largest width of the text.
        const WIDTH: f32 = 260.0;
        const MARGIN: Margin = Margin::symmetric(8, 5);
        const TIP: f32 = 6.0;
        let Some(notice) = self.inspector.notice() else {
            return;
        };
        let size = notice.reason.size(ui, WIDTH) + MARGIN.sum();
        let others: Vec<Rect> = messages.into_iter().collect();
        let window = ui.max_rect();
        let place = self.space.beside(notice.field, size, window, &others);
        if notice.is_private {
            self.private.push(place.expand(TIP));
        }
        let visuals = ui.visuals();
        let stroke = Stroke::new(1.0, visuals.error_fg_color);
        let frame = Frame::new()
            .fill(visuals.extreme_bg_color)
            .stroke(stroke)
            .corner_radius(3)
            .inner_margin(MARGIN);
        // The tip points to the field.
        let field = notice.field.center();
        let sides = place.shrink2(Vec2::splat(2.0 * TIP).min(place.size() / 2.0));
        let Pos2 { x, y } = inside(sides, field);
        let (base, out) = if field.x > place.right() {
            (pos2(place.right(), y), vec2(TIP, 0.0))
        } else if field.x < place.left() {
            (pos2(place.left(), y), vec2(-TIP, 0.0))
        } else if field.y > place.bottom() {
            (pos2(x, place.bottom()), vec2(0.0, TIP))
        } else {
            (pos2(x, place.top()), vec2(0.0, -TIP))
        };
        let tip = vec![base + out.rot90(), base + out, base - out.rot90()];
        ui.painter()
            .add(Shape::convex_polygon(tip, stroke.color, Stroke::NONE));
        // A click beside the button does not reach the graph below.
        let builder = UiBuilder::new()
            .scope_id(ui.scope_id().with("refusal"))
            .max_rect(place)
            .sense(Sense::click_and_drag());
        let shown = ui.scope_builder(builder, |ui| {
            let shown = frame.show(ui, |ui| {
                ui.set_min_size(size - MARGIN.sum());
                notice.reason.show(ui)
            });
            shown.inner
        });
        if let Some(site) = shown.inner {
            self.inspector.go_to_holder(site);
        }
        // The button of the message belongs to the part that it lies over.
        self.focus.end_part(ui.ctx(), Part::Graph);
    }

    /// Shows the graph of the active tab; `None` when the window has no graph to show.
    fn canvas(&mut self, ui: &mut Ui) -> Option<Drawn> {
        let document = self.document.as_deref_mut()?;
        if document.shown().is_none() {
            ui.centered_and_justified(|ui| ui.weak("The project has errors"));
            return None;
        }
        let Some(tab) = self.tabs.active_mut() else {
            ui.centered_and_justified(|ui| ui.weak("Open a graph from the panel Project"));
            return None;
        };
        let graph = tab.graph().to_owned();
        let ShownGraph { picture, access } = document.graph_at(&graph, &tab.place())?;
        tab.canvas().mark_stage(self.stages.take_marked());
        if self.focus.take(ui, Part::Graph) {
            tab.canvas().focus();
        }
        // The widget keeps its state by the place in the window. Each graph has one.
        let salt = (
            tab.id(),
            tab.instances().map(str::to_owned).collect::<Vec<_>>(),
        );
        let live = self.device.device.live();
        let values = live.values(ui.ctx(), &picture);
        let shown = ui.push_id(salt, |ui| {
            tab.canvas().show_with(ui, &picture, access.mode(), &values)
        });
        self.private.extend(shown.inner.places);
        *self.describes_value = shown.inner.describes_value;
        // A client can have taken the monitor of the values.
        let device = self.device.device;
        let capture = live.is_on().then(|| device.capture_text(ui.ctx()));
        let reason = || live.reason().map(str::to_owned);
        let live = capture.flatten().or_else(reason);
        for event in shown.inner.events {
            let request = request(tab, &picture, access, event);
            self.requests.extend(request);
        }
        Some(Drawn {
            graph: tab.canvas().id(),
            is_outdated: access == Access::Outdated,
            live,
            controls: shown.inner.controls,
        })
    }

    fn content(&mut self, ui: &mut Ui, kind: PanelKind) {
        if kind == PanelKind::Device {
            let document = self.document.as_deref();
            if self.device.device.is_private() {
                self.private.push(ui.max_rect().expand(FRAME));
            }
            return device::show(ui, self.device, document, self.requests);
        }
        if kind == PanelKind::Log {
            let device = self.device.device;
            if device.is_log_private() {
                self.private.push(ui.max_rect().expand(FRAME));
            }
            return self.log.show(ui, device, self.requests);
        }
        let Some(document) = self.document.as_deref_mut() else {
            ui.weak("No open project");
            return;
        };
        if kind == PanelKind::Plot {
            if self.device.device.is_private() || self.plotter.is_private() {
                self.private.push(ui.max_rect().expand(FRAME));
            }
            let is_current = self.simulation.is_current(document);
            let plotting = self.device.device.plotting();
            let list = self.plotter.show(ui, plotting, is_current);
            return self.private.extend(list);
        }
        if kind == PanelKind::Simulation {
            // Errors can name the native firmware.
            self.private.push(ui.max_rect().expand(FRAME));
            let has_signals = self.plotter.has_simulation();
            let panel = &mut *self.simulation;
            let graph = self.tabs.active();
            let graph =
                graph.and_then(|tab| beginning(document.shown()?, tab.graph(), Extent::Whole));
            return simulation::show(ui, document, panel, has_signals, graph, self.requests);
        }
        if kind == PanelKind::Catalog {
            return parts(ui, document, self.tabs, self.catalog, self.requests);
        }
        if kind == PanelKind::Inspector {
            let mut acts = Vec::new();
            let device = side(self.device, self.private, &mut acts);
            let requests = &mut *self.requests;
            inspect(ui, document, self.tabs, self.inspector, device, requests);
            return requests.extend(acts.into_iter().map(Request::Device));
        }
        if kind == PanelKind::Stages {
            return stages(ui, document, self.tabs, self.stages, self.requests);
        }
        if kind == PanelKind::Pins {
            return pins(ui, document, self.tabs, self.pins, self.requests);
        }
        if kind == PanelKind::Variables {
            let mut acts = Vec::new();
            let device = side(self.device, self.private, &mut acts);
            let (inspector, panel) = (&mut *self.inspector, &mut *self.variables);
            variables(ui, document, inspector, panel, device, self.requests);
            return self.requests.extend(acts.into_iter().map(Request::Device));
        }
        if kind == PanelKind::Problems {
            return problems::show(ui, document, self.private, self.requests);
        }
        if kind == PanelKind::Changes {
            return changes::show(ui, document, self.requests);
        }
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            revealing(ui, |ui| files(ui, document, self.tabs, self.requests));
        });
    }
}

/// Tells at the corner of a graph why its wires have no values. Returns the place.
fn note(ui: &mut Ui, graph: Rect, reason: &str) -> Rect {
    let place = UiBuilder::new().max_rect(graph.shrink(8.0));
    let note = ui.scope_builder(place, |ui| {
        let frame = Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .corner_radius(3)
            .inner_margin(Margin::symmetric(8, 4));
        let text = format!("{} Live values: {reason}", icon::PULSE);
        frame
            .show(ui, |ui| {
                ui.add(Label::new(text).selectable(false).truncate())
            })
            .response
            .rect
    });
    note.inner
}

/// Returns the begin of a draft of a graph, which has the path `graph`.
fn beginning(project: &Snapshot, graph: &str, extent: Extent) -> Option<Beginning> {
    let (file, _) = project.graph(graph)?;
    let graph = match &file.owner {
        GraphOwner::Top => None,
        owner => Some(owner.reference()?),
    };
    Some(Beginning { graph, extent })
}

/// Returns what an action on the canvas of a tab asks for. A refusal appears at the
/// place of the action.
pub fn request(
    tab: &mut Tab,
    picture: &Picture,
    access: Access,
    event: CanvasEvent,
) -> Option<Request> {
    let graph = picture.path().to_owned();
    match event {
        CanvasEvent::Edit { edit, at } => Some(Request::Edit {
            tab: tab.id(),
            graph,
            at,
            edit,
        }),
        CanvasEvent::Copy(copied) => Some(Request::Copy(copied)),
        CanvasEvent::Cut { edit, copied, at } => Some(Request::Cut {
            tab: tab.id(),
            graph,
            at,
            edit,
            copied,
        }),
        CanvasEvent::Paste { edit, pasted, at } => Some(Request::Paste {
            tab: tab.id(),
            graph,
            at,
            edit,
            pasted,
        }),
        CanvasEvent::Subsystem(subsystem) => Some(Request::Subsystem {
            tab: tab.id(),
            subsystem,
        }),
        CanvasEvent::Label(labelling) => Some(Request::Label {
            tab: tab.id(),
            labelling,
        }),
        CanvasEvent::Plot(start) => Some(Request::Plot {
            tab: tab.id(),
            graph,
            start,
        }),
        CanvasEvent::Record(start) => Some(Request::Record {
            tab: tab.id(),
            graph,
            start,
        }),
        CanvasEvent::Simulate(blocks) => {
            let blocks = blocks.iter().filter_map(|name| Name::new(name));
            let extent = Extent::Blocks(blocks.collect());
            beginning(picture.project(), &graph, extent).map(Request::BeginDraft)
        }
        CanvasEvent::Refused { at } => {
            tab.canvas().report(refusal(access, &graph), at);
            None
        }
        CanvasEvent::Open(block) => {
            // A module has no graph.
            picture.project().target(&graph, &block)?;
            Some(Request::View(ViewCommand::Enter {
                tab: tab.id(),
                from: graph,
                block,
            }))
        }
        CanvasEvent::OpenCatalog => {
            let command = ViewCommand::OpenPanel(PanelKind::Catalog);
            Some(Request::View(command))
        }
        CanvasEvent::Rename { item, at } => Some(Request::Rename {
            tab: tab.id(),
            graph,
            item,
            at,
        }),
        CanvasEvent::SelectAll => {
            let tab = tab.id();
            Some(Request::View(ViewCommand::SelectAll { tab, graph }))
        }
        CanvasEvent::SelectNone => {
            let tab = tab.id();
            Some(Request::View(ViewCommand::SelectNone { tab, graph }))
        }
        CanvasEvent::Inspect => Some(Request::Inspect),
    }
}

/// Shows the modules and graphs for the graph of the active tab.
fn parts(
    ui: &mut Ui,
    document: &mut Document,
    tabs: &mut Tabs,
    panel: &mut CatalogPanel,
    requests: &mut Vec<Request>,
) {
    let tab = tabs.active_mut();
    let shown = tab.and_then(|tab| {
        let shown = document.graph(tab.graph())?;
        Some((tab, shown))
    });
    let Some((tab, ShownGraph { picture, access })) = shown else {
        ui.weak("No open graph");
        return;
    };
    if let Some(addition) = panel.show(ui, &picture, requests) {
        let event = tab.canvas().add(&picture, access.mode(), &addition);
        requests.extend(event.and_then(|event| request(tab, &picture, access, event)));
    }
}

/// Returns the side of the device for the panels with params; `None` without a device that has
/// the configuration of the project.
fn side<'a>(
    device: device::View<'a>,
    private: &'a mut Vec<Rect>,
    acts: &'a mut Vec<device::Act>,
) -> Option<Side<'a>> {
    let matched = device.device.matched()?;
    Some(Side {
        matched,
        private,
        acts,
    })
}

/// Shows the selection of the active tab.
fn inspect(
    ui: &mut Ui,
    document: &mut Document,
    tabs: &mut Tabs,
    inspector: &mut Inspector,
    device: Option<Side<'_>>,
    requests: &mut Vec<Request>,
) {
    let shown = tabs.active_mut().and_then(|tab| {
        let shown = document.graph(tab.graph())?;
        Some((tab, shown))
    });
    let Some((tab, ShownGraph { picture, access })) = shown else {
        ui.weak("No open graph");
        return;
    };
    let canvas = tab.canvas();
    let items = canvas.selected().into_iter().cloned().collect();
    let wires = canvas.selected_wires().into_iter().cloned().collect();
    let view = View {
        tab: tab.id(),
        root: tab.root(),
        instances: tab.instances().map(str::to_owned).collect(),
        picture: &picture,
        access,
        items,
        wires,
        computed: document.computed(),
        device,
    };
    inspector.show(ui, view);
    if let Some(site) = inspector.take_wanted() {
        let version = picture.project().version();
        let command = ViewCommand::ShowSite { version, site };
        requests.push(Request::View(command));
    }
}

/// Shows the stages of the project. New ones take the selection of the active tab.
fn stages(
    ui: &mut Ui,
    document: &mut Document,
    tabs: &mut Tabs,
    panel: &mut StagePanel,
    requests: &mut Vec<Request>,
) {
    let selected = selected_at_top(document, tabs);
    let Some(project) = document.shown() else {
        ui.weak("The project has errors");
        return;
    };
    let view = stages::View {
        project,
        barrier: barrier(document),
        selected,
    };
    panel.show(ui, &view, requests);
}

/// Shows the pins of the project, and marks those of the selected blocks.
fn pins(
    ui: &mut Ui,
    document: &mut Document,
    tabs: &mut Tabs,
    panel: &mut PinPanel,
    requests: &mut Vec<Request>,
) {
    let selected = selected_at_top(document, tabs).unwrap_or_default();
    let Some(project) = document.shown() else {
        ui.weak("The project has errors");
        return;
    };
    let view = pins::View {
        project,
        barrier: barrier(document),
        selected,
    };
    panel.show(ui, &view, requests);
}

/// Shows the values of all params. Their edits are those of the inspector.
fn variables(
    ui: &mut Ui,
    document: &mut Document,
    inspector: &mut Inspector,
    panel: &mut VariablePanel,
    device: Option<Side<'_>>,
    requests: &mut Vec<Request>,
) {
    let top = document.shown().map(|project| project.project().top());
    let top = top.map(|top| top.path().to_owned());
    let Some(ShownGraph { picture, access }) = top.and_then(|top| document.graph(&top)) else {
        ui.weak("The project has errors");
        return;
    };
    panel.show(ui, inspector, &picture, access, device, requests);
}

/// Returns the reason why the project cannot be changed, if there is one.
fn barrier(document: &Document) -> Option<&'static str> {
    (!document.is_editable()).then_some("Read-only: the project has errors")
}

/// Returns the selection of the active tab; `None` when it does not show the top graph.
fn selected_at_top(document: &mut Document, tabs: &mut Tabs) -> Option<Vec<ItemId>> {
    let tab = tabs.active_mut()?;
    let open = document.graph(tab.graph())?;
    let top = document.shown()?.project().top().path();
    let is_top = tab.graph() == top;
    is_top.then(|| tab.canvas().selected_in(&open.picture))
}

fn refusal(access: Access, graph: &str) -> String {
    match access {
        Access::Outdated => "[project error]: Cannot edit project with errors".to_owned(),
        Access::Library | Access::Edit => {
            format!("[access error]: Cannot edit graph of library, {graph}")
        }
    }
}

/// Shows the window without a project.
fn start(ui: &mut Ui, recent: &[std::path::PathBuf], requests: &mut Vec<Request>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() / 4.0);
        ui.heading("NodeFlight");
        ui.add_space(12.0);
        if ui
            .button(format!("{}  Open project...", icon::FOLDER_OPEN))
            .clicked()
        {
            requests.push(Request::ChooseProject);
        }
        let button = ui.button(format!("{}  New project...", icon::FOLDER_PLUS));
        crate::bars::name(&button, "New project...");
        if button.clicked() {
            requests.push(Request::NewProject);
        }
        if !recent.is_empty() {
            ui.add_space(16.0);
            ui.weak("Recent projects");
            crate::bars::recent(ui, recent, requests);
        }
    });
}

/// Shows a message over the top of `area`. Returns the part of the area below it.
fn banner(ui: &mut Ui, area: Rect, key: &str, add: impl FnOnce(&mut Ui)) -> Rect {
    let visuals = ui.visuals();
    let tint = visuals.warn_fg_color.gamma_multiply(0.15);
    let frame = Frame::new()
        .fill(visuals.panel_fill.blend(tint))
        .inner_margin(Margin::symmetric(8, 4));
    // A click beside the buttons does not reach the graph below.
    let place = UiBuilder::new()
        .scope_id(ui.scope_id().with(key))
        .max_rect(area)
        .sense(Sense::click_and_drag());
    let banner = ui.scope_builder(place, |ui| {
        let frame = frame.show(ui, |ui| {
            ui.horizontal_wrapped(add);
            ui.take_available_width();
        });
        frame.response.rect
    });
    area.with_min_y(banner.inner.bottom())
}

/// Returns the changed files that the window offers to load, when that loses nothing.
fn offered(document: &Document) -> Option<&StorageChanges> {
    match document.question() {
        Some(Question::Offer(changes)) if !document.is_put_off() => Some(changes),
        _ => None,
    }
}

/// Offers to load changed files.
fn offer(ui: &mut Ui, changes: &StorageChanges, answer: &mut Option<OfferAnswer>) {
    let paths = changes.paths().join(", ");
    ui.label(format!("{} Files changed on disk: {paths}", icon::WARNING));
    if ui.button("Reload").clicked() {
        *answer = Some(OfferAnswer::Reload(changes.clone()));
    }
    if ui.button("Later").clicked() {
        *answer = Some(OfferAnswer::Later(changes.clone()));
    }
}

/// Shows the open graphs, and the way to the shown one.
fn tab_bar(ui: &mut Ui, project: &Snapshot, tabs: &Tabs, requests: &mut Vec<Request>) {
    let Some(active) = tabs.active() else {
        return;
    };
    let mut view = |command| requests.push(Request::View(command));
    let margin = Margin::symmetric(6, 3);
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for tab in tabs.iter() {
                let title = graph_name(project, tab.root());
                let is_active = tab.id() == active.id();
                let label = keyed(ui, ("tab", tab.id()), |ui| {
                    ui.selectable_label(is_active, &title)
                });
                if label.on_hover_text(tab.root()).clicked() {
                    view(ViewCommand::SelectTab(tab.id()));
                }
                let name = format!("{CLOSE} {title}");
                let button = Button::new(icon::X).small().frame_when_inactive(false);
                let button = keyed(ui, ("close", tab.id()), |ui| ui.add(button));
                let button = button.on_hover_text(&name);
                crate::bars::name(&button, &name);
                if button.clicked() {
                    view(ViewCommand::CloseTab(tab.id()));
                }
                ui.add_space(6.0);
            }
        });
        let depth = active.instances().len();
        if depth > 0 {
            ui.horizontal_wrapped(|ui| {
                let root = graph_name(project, active.root());
                let names = std::iter::once(root.as_str()).chain(active.instances());
                for (index, name) in names.enumerate() {
                    if index > 0 {
                        ui.weak(icon::CARET_RIGHT);
                    }
                    if index == depth {
                        let graph = graph_name(project, active.graph());
                        ui.label(RichText::new(format!("{name} ({graph})")).strong());
                    } else if ui
                        .link(name)
                        .on_hover_text("Go back to this graph")
                        .clicked()
                    {
                        let tab = active.id();
                        view(ViewCommand::Ascend { tab, depth: index });
                    }
                }
            });
        }
    });
}

/// Lists the files of the project. A click on a graph opens it.
fn files(ui: &mut Ui, document: &Document, tabs: &Tabs, requests: &mut Vec<Request>) {
    let Some(shown) = document.shown() else {
        ui.weak("The project has errors");
        return;
    };
    let project = shown.project();
    let unsaved = document.unsaved();
    let marked = |text: &str, path: &str| {
        let is_unsaved = unsaved.iter().any(|unsaved| unsaved == path);
        format!("{text}{}", if is_unsaved { " *" } else { "" })
    };
    let active = tabs.active().map(|tab| tab.graph());
    let graph = |ui: &mut Ui, path: &str, name: &str, requests: &mut Vec<Request>| {
        let text = marked(&format!("{}  {name}", icon::GRAPH), path);
        let row = ui.selectable_label(active == Some(path), text);
        crate::bars::name(&row, &format!("Graph {name}"));
        if row.on_hover_text(path).clicked() {
            requests.push(Request::View(ViewCommand::OpenGraph(path.to_owned())));
        }
    };
    let top = project.top().path();
    ui.weak("Graphs");
    graph(ui, top, &graph_name(shown, top), requests);
    for file in shown.graphs() {
        if let GraphOwner::Project { name } = file.owner
            && file.path != top
        {
            graph(ui, file.path, name, requests);
        }
    }
    let action = Action::NewGraph;
    let button = Button::new(format!("{}  {}", action.icon(), action.label()));
    keyed(ui, action.label(), |ui| {
        let button = ui.add_enabled(document.is_editable(), button);
        crate::bars::name(&button, action.label());
        if button.on_disabled_hover_text("Read-only project").clicked() {
            requests.push(Request::NewGraph);
        }
    });
    let files = [project.project().path()].into_iter();
    let files = files.chain(project.hardware().map(|file| file.path()));
    let files = files.chain(project.variables().iter().map(|file| file.path()));
    ui.add_space(6.0);
    ui.weak("Files");
    for path in files {
        ui.label(marked(&format!("{}  {path}", icon::FILE_TEXT), path));
    }
    for library in project.libraries() {
        let library = library.entry().name.value.as_str();
        ui.add_space(6.0);
        ui.weak(format!("Library {library}"));
        for file in shown.graphs() {
            if let GraphOwner::Library { library: own, name } = file.owner
                && own == library
            {
                graph(ui, file.path, &format!("{library}/{name}"), requests);
            }
        }
    }
}
