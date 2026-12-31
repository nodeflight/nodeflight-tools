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

//! Arrangement of the panels around the graphs. The only module that knows
//! `egui_tiles`.

use std::num::NonZeroU16;

use eframe::egui::{
    Id, Margin, Painter, Rect, Sense, StrokeKind, Ui, UiBuilder, Visuals, WidgetText,
};
use egui_tiles::{
    Container, Linear, LinearDir, SimplificationOptions, Tabs, Tile, TileId, Tiles, Tree,
    UiResponse,
};
use serde::{Deserialize, Serialize};

use crate::arrangement::{Arrangement, Cell, PanelTabs, Part};

/// Sum of the shares in a row or a column of an [`Arrangement`], apart from rounding.
const WHOLE: f64 = 10_000.0;

/// Least width and height of a panel that shows its content.
const LEAST: f32 = 24.0;

/// Panel beside the graphs. The settings of the user have the names of the variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelKind {
    /// Files of the project.
    Project,
    /// Modules and graphs for new blocks.
    Catalog,
    /// Stages of the netlist.
    Stages,
    /// Pins and DMA streams in use.
    Pins,
    /// Fields of the selection.
    Inspector,
    /// Connected device.
    Device,
    /// Diagnostics.
    Problems,
    /// Values of all params.
    Variables,
    /// Unsaved changes.
    Changes,
    /// Log of the device.
    Log,
    /// Signals of the device over time.
    Plot,
    /// Scenarios and their results.
    Simulation,
}

impl PanelKind {
    /// Every panel, in the order of the menu.
    pub const ALL: [Self; 12] = [
        Self::Project,
        Self::Catalog,
        Self::Stages,
        Self::Pins,
        Self::Inspector,
        Self::Device,
        Self::Problems,
        Self::Variables,
        Self::Changes,
        Self::Log,
        Self::Plot,
        Self::Simulation,
    ];

    /// Returns the text of the tab.
    pub fn title(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Catalog => "Catalog",
            Self::Stages => "Stages",
            Self::Pins => "Pins",
            Self::Inspector => "Inspector",
            Self::Device => "Device",
            Self::Problems => "Problems",
            Self::Variables => "Variables",
            Self::Changes => "Changes",
            Self::Log => "Log",
            Self::Plot => "Plot",
            Self::Simulation => "Simulation",
        }
    }
}

/// Panels of the group at the left of the window.
const LEFT: [PanelKind; 4] = [
    PanelKind::Project,
    PanelKind::Catalog,
    PanelKind::Stages,
    PanelKind::Pins,
];

/// Panels of the group below the graphs, which has the width for a table.
const BELOW: [PanelKind; 5] = [
    PanelKind::Problems,
    PanelKind::Variables,
    PanelKind::Changes,
    PanelKind::Log,
    PanelKind::Plot,
];

/// Panels of the group at the right of both.
const RIGHT: [PanelKind; 3] = [
    PanelKind::Inspector,
    PanelKind::Device,
    PanelKind::Simulation,
];

/// Content of the window beside its bars.
pub trait Content {
    /// Shows the graphs. The area is always there.
    fn graphs(&mut self, ui: &mut Ui);
    fn panel(&mut self, ui: &mut Ui, kind: PanelKind);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Graphs,
    Panel(PanelKind),
}

/// Panels and their places.
///
/// The user drags panels by their tabs. The graphs have no tab, and no panel can
/// go into their area as a second tab, or in front of a part that has them.
#[derive(Debug, Clone)]
pub struct Dock {
    tree: Tree<Pane>,
    /// Arrangement at the start or at the last change that was taken.
    taken: Arrangement,
}

impl Default for Dock {
    fn default() -> Self {
        let mut dock = Self::with(&Part::Graphs);
        for kind in PanelKind::ALL.into_iter().rev() {
            dock.open(kind);
        }
        dock.take_change();
        dock
    }
}

impl Dock {
    /// Puts the panels where the user has left them, else at their default places.
    pub fn new(left: Option<Arrangement>) -> Self {
        left.map_or_else(Self::default, |left| Self::with(left.part()))
    }

    /// Builds the tree of a valid arrangement.
    fn with(part: &Part) -> Self {
        let mut tiles = Tiles::default();
        let root = insert(&mut tiles, part);
        let mut tree = Tree::new(Id::unique("panels"), root, tiles);
        // A row in a row becomes one, which is no change by the user.
        tree.simplify(&SIMPLIFICATION);
        let taken = arrangement(&tree).expect("arrangement is valid");
        Self { tree, taken }
    }

    /// Returns the present arrangement; `None` when the window cannot have it.
    pub fn arrangement(&self) -> Option<Arrangement> {
        arrangement(&self.tree)
    }

    /// Returns the arrangement when it differs from the last one that was taken.
    pub fn take_change(&mut self) -> Option<Arrangement> {
        let present = self.arrangement()?;
        if present == self.taken {
            return None;
        }
        self.taken = present.clone();
        Some(present)
    }

    /// Puts every panel at its default place. Returns the arrangement, which is taken.
    pub fn restore(&mut self) -> Arrangement {
        *self = Self::default();
        self.taken.clone()
    }

    /// Shows the panels and the graphs in the available space.
    pub fn show(&mut self, ui: &mut Ui, content: &mut dyn Content) {
        let before = self.tree.clone();
        let graphs = graphs_group(&self.tree.tiles);
        let mut behavior = Behavior {
            content,
            graphs,
            closed: closed(&self.tree.tiles),
        };
        self.tree.ui(&mut behavior, ui);
        self.tree.simplify(&SIMPLIFICATION);
        // `egui_tiles` accepts a drop everywhere.
        if self.arrangement().is_none() {
            self.tree = before;
            ui.request_repaint();
        }
    }

    /// Takes the clicks and the drags on the panels in place of their widgets, after
    /// [`Dock::show`] in the same `ui`. Returns whether the user has just pressed a button
    /// there.
    pub fn shield(&self, ui: &Ui) -> bool {
        let tiles = &self.tree.tiles;
        let graphs = graphs_group(tiles);
        let groups = tiles.tile_ids().filter(|tile| {
            let container = tiles.get_container(*tile);
            matches!(container, Some(Container::Tabs(_))) && Some(*tile) != graphs
        });
        let mut is_pressed = false;
        for (tile, rect) in groups.filter_map(|tile| Some((tile, tiles.rect(tile)?))) {
            // Not a place for the focus of the keyboard.
            let sense = Sense::CLICK | Sense::DRAG;
            let shield = ui.interact(rect, ui.scope_id().with(("shield", tile)), sense);
            is_pressed |= shield.is_pointer_button_down_on();
        }
        is_pressed && ui.input(|input| input.pointer.any_pressed())
    }

    pub fn is_open(&self, kind: PanelKind) -> bool {
        self.tree.tiles.find_pane(&Pane::Panel(kind)).is_some()
    }

    /// Takes a panel away.
    pub fn close(&mut self, kind: PanelKind) {
        if let Some(tile) = self.tree.tiles.find_pane(&Pane::Panel(kind)) {
            self.tree.remove_recursively(tile);
            self.tree.simplify(&SIMPLIFICATION);
        }
    }

    /// Adds a panel at its place in the default arrangement: the files, the catalog,
    /// the stages and the pins as tabs at the left of the window, the diagnostics, the
    /// variables, the unsaved changes, the log and the plot as tabs below the graphs, the
    /// inspector, the device and the simulation as tabs at the right of both. Its tab comes to
    /// the front.
    pub fn open(&mut self, kind: PanelKind) {
        if self.is_open(kind) {
            self.tree
                .make_active(|_, tile| *tile == Tile::Pane(Pane::Panel(kind)));
            return;
        }
        // Behind the last open panel before it in the group, else before the next one.
        let groups: [&[PanelKind]; 3] = [&LEFT, &BELOW, &RIGHT];
        let neighbours = groups.into_iter().flat_map(|group| {
            let place = group.iter().position(|own| *own == kind);
            place.into_iter().flat_map(move |place| {
                let before = group[..place].iter().rev().map(|other| (*other, 1));
                before.chain(group[place + 1..].iter().map(|other| (*other, 0)))
            })
        });
        let neighbour = { neighbours }.find_map(|(other, side)| {
            let tiles = &self.tree.tiles;
            let other = tiles.find_pane(&Pane::Panel(other))?;
            let group = tiles.parent_of(other)?;
            let Some(Tile::Container(Container::Tabs(tabs))) = tiles.get(group) else {
                return None;
            };
            let index = tabs.children.iter().position(|child| *child == other)?;
            Some((group, index + side))
        });
        let tiles = &mut self.tree.tiles;
        let pane = tiles.insert_pane(Pane::Panel(kind));
        if let Some((group, index)) = neighbour
            && let Some(Tile::Container(Container::Tabs(tabs))) = tiles.get_mut(group)
        {
            tabs.children.insert(index, pane);
            tabs.set_active(pane);
            return;
        }
        let group = tiles.insert_tab_tile(vec![pane]);
        self.place(kind, group);
        // Panels beside each other are in one row, whatever the order of opening.
        self.tree.simplify(&SIMPLIFICATION);
    }

    /// Puts a new group with a panel at its place in the default arrangement.
    fn place(&mut self, kind: PanelKind, group: TileId) {
        let tiles = &mut self.tree.tiles;
        match kind {
            PanelKind::Project | PanelKind::Catalog | PanelKind::Stages | PanelKind::Pins => {
                let Some(root) = self.tree.root else {
                    return;
                };
                // The four tabs fit in a window that is 1200 wide.
                let split = Linear::new_binary(LinearDir::Horizontal, [group, root], 0.24);
                self.tree.root = Some(tiles.insert_container(split));
            }
            PanelKind::Problems
            | PanelKind::Variables
            | PanelKind::Changes
            | PanelKind::Log
            | PanelKind::Plot => {
                if let Some(graphs) = graphs_group(tiles) {
                    self.split(graphs, group, LinearDir::Vertical, 0.8);
                }
            }
            PanelKind::Inspector | PanelKind::Device | PanelKind::Simulation => {
                let Some(graphs) = graphs_group(tiles) else {
                    return;
                };
                // The panels below the graphs have their width.
                let below = BELOW.iter().filter_map(|kind| {
                    let pane = tiles.find_pane(&Pane::Panel(*kind))?;
                    tiles.parent_of(tiles.parent_of(pane)?)
                });
                let column = { below }.find(|column| {
                    tiles.parent_of(graphs) == Some(*column)
                        && matches!(tiles.get_container(*column), Some(Container::Linear(linear))
                            if linear.dir == LinearDir::Vertical)
                });
                self.split(column.unwrap_or(graphs), group, LinearDir::Horizontal, 0.7);
            }
        }
    }

    /// Puts `new` behind a tile, which keeps the part `share` of its space.
    fn split(&mut self, tile: TileId, new: TileId, direction: LinearDir, share: f32) {
        let tiles = &mut self.tree.tiles;
        let parent = tiles.parent_of(tile);
        let split = Linear::new_binary(direction, [tile, new], share);
        let split = tiles.insert_container(split);
        match parent.and_then(|parent| tiles.get_mut(parent)) {
            Some(Tile::Container(parent)) => {
                let replaced = parent.replace_child(tile, split);
                debug_assert!(replaced.is_some(), "parent has the child");
            }
            _ => self.tree.root = Some(split),
        }
    }
}

/// Adds the tiles of a part.
fn insert(tiles: &mut Tiles<Pane>, part: &Part) -> TileId {
    let (dir, cells) = match part {
        Part::Graphs => {
            let graphs = tiles.insert_pane(Pane::Graphs);
            return tiles.insert_tab_tile(vec![graphs]);
        }
        Part::Tabs(tabs) => {
            let panes = tabs
                .panels()
                .map(|kind| tiles.insert_pane(Pane::Panel(kind)));
            let panes: Vec<TileId> = panes.collect();
            let active = panes[tabs.before.len()];
            let mut tabs = Tabs::new(panes);
            tabs.set_active(active);
            return tiles.insert_container(tabs);
        }
        Part::Row(cells) => (LinearDir::Horizontal, cells),
        Part::Column(cells) => (LinearDir::Vertical, cells),
    };
    let children = cells.iter().map(|cell| insert(tiles, &cell.part));
    let mut linear = Linear::new(dir, children.collect());
    // `egui_tiles` gives a new tile the share 1, which has to be the mean.
    let sum: f32 = cells.iter().map(|cell| f32::from(cell.share.get())).sum();
    let scale = cells.len() as f32 / sum;
    for (cell, tile) in cells.iter().zip(linear.children.clone()) {
        let share = f32::from(cell.share.get()) * scale;
        linear.shares.set_share(tile, share);
    }
    tiles.insert_container(linear)
}

/// Returns the arrangement of a simplified tree; `None` when the window cannot have it.
fn arrangement(tree: &Tree<Pane>) -> Option<Arrangement> {
    Arrangement::try_from(part(&tree.tiles, tree.root?)?).ok()
}

fn part(tiles: &Tiles<Pane>, tile: TileId) -> Option<Part> {
    match tiles.get_container(tile)? {
        Container::Tabs(tabs) => {
            let panes = tabs.children.iter().map(|child| tiles.get_pane(child));
            let panes: Vec<&Pane> = panes.collect::<Option<_>>()?;
            if panes == [&Pane::Graphs] {
                return Some(Part::Graphs);
            }
            let panels = panes.into_iter().map(|pane| match pane {
                Pane::Graphs => None,
                Pane::Panel(kind) => Some(*kind),
            });
            let mut before: Vec<PanelKind> = panels.collect::<Option<_>>()?;
            // The active tab can be gone until the next frame.
            let active = tabs.next_active(tiles)?;
            let index = tabs.children.iter().position(|child| *child == active)?;
            let after = before.split_off(index + 1);
            let active = before.pop()?;
            Some(Part::Tabs(PanelTabs {
                before,
                active,
                after,
            }))
        }
        Container::Linear(linear) => {
            let shares = linear.children.iter().map(|child| linear.shares[*child]);
            let sum: f64 = shares.map(f64::from).sum();
            let cells = linear.children.iter().map(|child| {
                let share = f64::from(linear.shares[*child]) / sum * WHOLE;
                // `egui_tiles` divides by the size of parts, which can be 0.
                let share = share.is_finite().then(|| share.round().max(1.0) as u16);
                Some(Cell {
                    share: NonZeroU16::new(share?)?,
                    part: part(tiles, *child)?,
                })
            });
            let cells = cells.collect::<Option<_>>()?;
            Some(match linear.dir {
                LinearDir::Horizontal => Part::Row(cells),
                LinearDir::Vertical => Part::Column(cells),
            })
        }
        // No drop makes a grid.
        Container::Grid(_) => None,
    }
}

/// Returns the places that take no panel as a tab: the graphs, and each row and column.
fn closed(tiles: &Tiles<Pane>) -> Vec<Rect> {
    let linear = tiles.iter().filter_map(|(tile, content)| {
        matches!(content, Tile::Container(Container::Linear(_))).then_some(*tile)
    });
    let closed = linear.chain(graphs_group(tiles));
    closed.filter_map(|tile| tiles.rect(tile)).collect()
}

/// Returns the group of tabs that holds the graphs.
fn graphs_group(tiles: &Tiles<Pane>) -> Option<TileId> {
    tiles.parent_of(tiles.find_pane(&Pane::Graphs)?)
}

const SIMPLIFICATION: SimplificationOptions = SimplificationOptions {
    prune_empty_tabs: true,
    prune_empty_containers: true,
    prune_single_child_tabs: true,
    prune_single_child_containers: true,
    // The tab is the title and the handle of a panel.
    all_panes_must_have_tabs: true,
    join_nested_linear_containers: true,
    flatten_tabs_in_tabs: true,
};

struct Behavior<'a> {
    content: &'a mut dyn Content,
    /// Group of the graphs.
    graphs: Option<TileId>,
    /// Places in the last frame that take no panel as a tab.
    closed: Vec<Rect>,
}

impl egui_tiles::Behavior<Pane> for Behavior<'_> {
    fn pane_ui(&mut self, ui: &mut Ui, _tile: TileId, pane: &mut Pane) -> UiResponse {
        match *pane {
            Pane::Graphs => self.content.graphs(ui),
            Pane::Panel(kind) => {
                let rect = ui.max_rect() - Margin::same(6);
                // Widgets with a fixed size fail in less.
                if rect.width().min(rect.height()) < LEAST {
                    return UiResponse::None;
                }
                // The state of the widgets follows a panel that moves.
                let builder = UiBuilder::new().id_salt(kind.title()).max_rect(rect);
                let mut ui = ui.new_child(builder);
                self.content.panel(&mut ui, kind);
            }
        }
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> WidgetText {
        match pane {
            Pane::Graphs => "Graphs".into(),
            Pane::Panel(kind) => kind.title().into(),
        }
    }

    fn is_tab_bar_visible(&self, tile: TileId, _tabs: &Tabs) -> bool {
        // The graphs have a bar of their own.
        self.graphs != Some(tile)
    }

    fn paint_drag_preview(
        &self,
        visuals: &Visuals,
        painter: &Painter,
        parent: Option<Rect>,
        preview: Rect,
    ) {
        // A drop as a tab has no effect there.
        let covers = |closed: &Rect| {
            closed.expand(1.0).contains_rect(preview) && {
                let size = closed.size() - preview.size();
                size.x < 1.0 && size.y < 1.0 + self.tab_bar_height(&Default::default())
            }
        };
        if self.closed.iter().any(covers) {
            return;
        }
        let stroke = self.drag_preview_stroke(visuals);
        if let Some(parent) = parent {
            painter.rect_stroke(parent, 1.0, stroke, StrokeKind::Inside);
        }
        let fill = self.drag_preview_color(visuals);
        painter.rect(preview, 1.0, fill, stroke, StrokeKind::Inside);
    }

    fn is_tab_closable(&self, _tiles: &Tiles<Pane>, _tile: TileId) -> bool {
        true
    }

    fn simplification_options(&self) -> SimplificationOptions {
        SIMPLIFICATION
    }

    fn min_size(&self) -> f32 {
        80.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Dock {
        /// Returns the panes from the left and the top, with the direction of
        /// each split.
        fn outline(&self) -> String {
            fn walk(tiles: &Tiles<Pane>, tile: TileId) -> String {
                match tiles.get(tile) {
                    Some(Tile::Pane(Pane::Graphs)) => "graphs".to_owned(),
                    Some(Tile::Pane(Pane::Panel(kind))) => kind.title().to_owned(),
                    Some(Tile::Container(container)) => {
                        let children = container.children().map(|child| walk(tiles, *child));
                        let children = children.collect::<Vec<_>>().join(" ");
                        match container {
                            Container::Tabs(_) => children,
                            Container::Linear(linear) => format!("{:?}({children})", linear.dir),
                            Container::Grid(_) => format!("Grid({children})"),
                        }
                    }
                    None => "none".to_owned(),
                }
            }
            let root = self.tree.root.expect("dock has a root");
            walk(&self.tree.tiles, root)
        }
    }

    const DEFAULT: &str = "Horizontal(Project Catalog Stages Pins Vertical(graphs Problems Variables Changes Log Plot) Inspector Device Simulation)";

    #[test]
    fn a_panel_opens_at_its_default_place() {
        assert_eq!(Dock::default().outline(), DEFAULT);
        for order in [
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            [11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
            [1, 2, 0, 3, 10, 4, 9, 8, 11, 7, 6, 5],
            [3, 0, 6, 11, 4, 1, 5, 7, 9, 2, 8, 10],
            [4, 10, 7, 2, 8, 9, 5, 11, 0, 3, 6, 1],
        ] {
            let mut dock = Dock::default();
            for index in order {
                dock.close(PanelKind::ALL[index]);
                assert!(!dock.is_open(PanelKind::ALL[index]));
            }
            assert_eq!(dock.outline(), "graphs");
            for index in order {
                dock.open(PanelKind::ALL[index]);
                assert!(arrangement(&dock.tree).is_some());
            }
            assert_eq!(dock.outline(), DEFAULT, "{order:?}");
        }
    }

    #[test]
    fn an_open_panel_does_not_open_twice() {
        let mut dock = Dock::default();
        dock.open(PanelKind::Project);
        assert_eq!(dock.outline(), DEFAULT);
    }

    fn parse(json: &str) -> Option<Arrangement> {
        serde_json::from_str(json).ok()
    }

    #[test]
    fn an_arrangement_becomes_the_same_tree() {
        let mut dock = Dock::default();
        assert_eq!(dock.take_change(), None);
        dock.close(PanelKind::Stages);
        dock.close(PanelKind::Inspector);
        dock.close(PanelKind::Device);
        dock.close(PanelKind::Simulation);
        dock.open(PanelKind::Pins);
        dock.open(PanelKind::Problems);
        let change = dock.take_change().expect("panels have changed");
        assert_eq!(dock.take_change(), None);
        let json = serde_json::to_string(&change).expect("arrangement has a JSON form");
        assert_eq!(
            json,
            r#"{"row":[{"share":3109,"part":{"tabs":{"before":["project","catalog"],"active":"pins","after":[]}}},{"share":6891,"part":{"column":[{"share":8000,"part":"graphs"},{"share":2000,"part":{"tabs":{"before":[],"active":"problems","after":["variables","changes","log","plot"]}}}]}}]}"#
        );
        let mut again = Dock::new(parse(&json));
        assert_eq!(again.outline(), dock.outline());
        assert_eq!(again.taken, change);
        assert_eq!(again.take_change(), None);
        // A panel that opens later has its usual place and space.
        for dock in [&mut dock, &mut again] {
            dock.open(PanelKind::Inspector);
        }
        assert_eq!(again.take_change(), dock.take_change());
    }

    #[test]
    fn every_panel_has_a_stable_name() {
        let names = PanelKind::ALL.map(|kind| serde_json::to_value(kind).expect("kind has a name"));
        let expected = [
            "project",
            "catalog",
            "stages",
            "pins",
            "inspector",
            "device",
            "problems",
            "variables",
            "changes",
            "log",
            "plot",
            "simulation",
        ];
        assert_eq!(names, expected);
    }

    #[test]
    fn only_a_possible_arrangement_loads() {
        const PINS: &str = r#"{"tabs":{"before":[],"active":"pins","after":[]}}"#;
        let row = |parts: &[(&str, &str)]| {
            let cells = parts.iter();
            let cells = cells.map(|(share, part)| format!(r#"{{"share":{share},"part":{part}}}"#));
            format!(r#"{{"row":[{}]}}"#, cells.collect::<Vec<_>>().join(","))
        };
        let graphs = r#""graphs""#;
        for valid in [
            graphs.to_owned(),
            row(&[("1", PINS), ("65535", graphs)]),
            row(&[("65535", PINS), ("1", graphs)]),
        ] {
            assert!(parse(&valid).is_some(), "{valid}");
        }
        let mut deep = graphs.to_owned();
        for _ in 0..30 {
            deep = row(&[("1", &deep)]);
        }
        for invalid in [
            // Without graphs, or with several.
            PINS.to_owned(),
            row(&[("1", graphs), ("1", graphs)]),
            r#"{"tabs":{"before":[],"active":"graphs","after":[]}}"#.to_owned(),
            // Panels that are there twice, or are unknown.
            row(&[("1", PINS), ("1", graphs), ("1", PINS)]),
            row(&[
                ("1", graphs),
                (
                    "1",
                    r#"{"tabs":{"before":["pins"],"active":"pins","after":[]}}"#,
                ),
            ]),
            row(&[
                ("1", graphs),
                ("1", r#"{"tabs":{"before":[],"active":"pin","after":[]}}"#),
            ]),
            r#"{"tabs":{"before":[],"after":[]}}"#.to_owned(),
            // Shares.
            row(&[("0", PINS), ("1", graphs)]),
            row(&[("-1", PINS), ("1", graphs)]),
            row(&[("0.5", PINS), ("1", graphs)]),
            row(&[("1e99", PINS), ("1", graphs)]),
            row(&[("null", PINS), ("1", graphs)]),
            // Rows without a division.
            row(&[]),
            row(&[("1", graphs)]),
            deep,
        ] {
            assert_eq!(parse(&invalid), None, "{invalid}");
        }
    }

    #[test]
    fn a_row_in_a_row_is_no_change() {
        let mut dock = Dock::new(parse(
            r#"{"row":[{"share":1,"part":"graphs"},{"share":1,"part":{"row":[
                {"share":1,"part":{"tabs":{"before":[],"active":"pins","after":[]}}},
                {"share":3,"part":{"tabs":{"before":[],"active":"stages","after":[]}}}]}}]}"#,
        ));
        assert_eq!(dock.outline(), "Horizontal(graphs Pins Stages)");
        assert_eq!(dock.take_change(), None);
    }

    #[test]
    fn the_default_places_are_taken_with_their_return() {
        let mut dock = Dock::default();
        let default = dock.taken.clone();
        dock.close(PanelKind::Project);
        assert_eq!(dock.restore(), default);
        assert_eq!(dock.outline(), DEFAULT);
        assert_eq!(dock.take_change(), None);
    }

    /// The graphs would be behind a tab without a name.
    #[test]
    fn a_panel_in_front_of_a_row_is_noticed() {
        let mut dock = Dock::default();
        let tiles = &mut dock.tree.tiles;
        let panel = tiles.find_pane(&Pane::Panel(PanelKind::Project));
        let panel = panel.expect("panel is open");
        let root = dock.tree.root.expect("dock has a root");
        dock.tree.remove_recursively(panel);
        let tiles = &mut dock.tree.tiles;
        let panel = tiles.insert_pane(Pane::Panel(PanelKind::Project));
        dock.tree.root = Some(tiles.insert_tab_tile(vec![root, panel]));
        dock.tree.simplify(&SIMPLIFICATION);
        assert!(arrangement(&dock.tree).is_none());
    }

    /// The drop that `egui_tiles` allows and the window takes back.
    #[test]
    fn a_panel_beside_the_graphs_as_a_tab_is_noticed() {
        let mut dock = Dock::default();
        let tiles = &dock.tree.tiles;
        let group = graphs_group(tiles).expect("dock has the graphs");
        let panel = tiles.find_pane(&Pane::Panel(PanelKind::Project));
        let panel = panel.expect("panel is open");
        dock.tree.move_tile_to_container(panel, group, 1, false);
        assert!(arrangement(&dock.tree).is_none());
    }
}
