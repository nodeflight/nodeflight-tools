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

use eframe::egui::{
    Id, Margin, Painter, Rect, Sense, StrokeKind, Ui, UiBuilder, Visuals, WidgetText,
};
use egui_tiles::{
    Container, Linear, LinearDir, SimplificationOptions, Tabs, Tile, TileId, Tiles, Tree,
    UiResponse,
};

/// Panel beside the graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    /// Diagnostics.
    Problems,
    /// Values of all params.
    Variables,
    /// Unsaved changes.
    Changes,
}

impl PanelKind {
    /// Every panel, in the order of the menu.
    pub const ALL: [Self; 8] = [
        Self::Project,
        Self::Catalog,
        Self::Stages,
        Self::Pins,
        Self::Inspector,
        Self::Problems,
        Self::Variables,
        Self::Changes,
    ];

    /// Returns the text of the tab.
    pub fn title(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Catalog => "Catalog",
            Self::Stages => "Stages",
            Self::Pins => "Pins",
            Self::Inspector => "Inspector",
            Self::Problems => "Problems",
            Self::Variables => "Variables",
            Self::Changes => "Changes",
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
const BELOW: [PanelKind; 3] = [
    PanelKind::Problems,
    PanelKind::Variables,
    PanelKind::Changes,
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
/// go into their area as a second tab.
#[derive(Debug, Clone, PartialEq)]
pub struct Dock {
    tree: Tree<Pane>,
}

impl Default for Dock {
    fn default() -> Self {
        let mut tiles = Tiles::default();
        let graphs = tiles.insert_pane(Pane::Graphs);
        let root = tiles.insert_tab_tile(vec![graphs]);
        let mut dock = Self {
            tree: Tree::new(Id::unique("panels"), root, tiles),
        };
        for kind in PanelKind::ALL.into_iter().rev() {
            dock.open(kind);
        }
        dock
    }
}

impl Dock {
    /// Shows the panels and the graphs in the available space.
    pub fn show(&mut self, ui: &mut Ui, content: &mut dyn Content) {
        let before = self.tree.clone();
        let graphs = graphs_group(&self.tree.tiles);
        let mut behavior = Behavior {
            content,
            graphs,
            graphs_rect: graphs.and_then(|group| self.tree.tiles.rect(group)),
        };
        self.tree.ui(&mut behavior, ui);
        // `egui_tiles` accepts a drop everywhere.
        if !self.has_graphs_alone() {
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
    /// variables and the unsaved changes as tabs below the graphs, the inspector at the
    /// right of both. Its tab comes to the front.
    pub fn open(&mut self, kind: PanelKind) {
        if self.is_open(kind) {
            self.tree
                .make_active(|_, tile| *tile == Tile::Pane(Pane::Panel(kind)));
            return;
        }
        // Behind the last open panel before it in the group, else before the next one.
        let groups: [&[PanelKind]; 2] = [&LEFT, &BELOW];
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
            PanelKind::Problems | PanelKind::Variables | PanelKind::Changes => {
                if let Some(graphs) = graphs_group(tiles) {
                    self.split(graphs, group, LinearDir::Vertical, 0.8);
                }
            }
            PanelKind::Inspector => {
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

    /// Returns whether the graphs are there, in a group of their own.
    fn has_graphs_alone(&self) -> bool {
        let tiles = &self.tree.tiles;
        let group = graphs_group(tiles).and_then(|group| tiles.get_container(group));
        group.is_some_and(|group| group.num_children() == 1)
    }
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
    /// Group of the graphs, and where it was in the last frame.
    graphs: Option<TileId>,
    graphs_rect: Option<Rect>,
}

impl egui_tiles::Behavior<Pane> for Behavior<'_> {
    fn pane_ui(&mut self, ui: &mut Ui, _tile: TileId, pane: &mut Pane) -> UiResponse {
        match *pane {
            Pane::Graphs => self.content.graphs(ui),
            Pane::Panel(kind) => {
                let rect = ui.max_rect() - Margin::same(6);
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
        // A drop beside the graphs as a second tab has no effect.
        let covers = |graphs: Rect| {
            graphs.expand(1.0).contains_rect(preview) && {
                let size = graphs.size() - preview.size();
                size.x < 1.0 && size.y < 1.0 + self.tab_bar_height(&Default::default())
            }
        };
        if self.graphs_rect.is_some_and(covers) {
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

    const DEFAULT: &str = "Horizontal(Project Catalog Stages Pins Vertical(graphs Problems Variables Changes) Inspector)";

    #[test]
    fn a_panel_opens_at_its_default_place() {
        assert_eq!(Dock::default().outline(), DEFAULT);
        for order in [
            [0, 1, 2, 3, 4, 5, 6, 7],
            [7, 6, 5, 4, 3, 2, 1, 0],
            [1, 2, 0, 3, 4, 7, 6, 5],
            [3, 0, 6, 4, 1, 5, 7, 2],
            [4, 7, 2, 5, 0, 3, 6, 1],
        ] {
            let mut dock = Dock::default();
            for index in order {
                dock.close(PanelKind::ALL[index]);
                assert!(!dock.is_open(PanelKind::ALL[index]));
            }
            assert_eq!(dock.outline(), "graphs");
            for index in order {
                dock.open(PanelKind::ALL[index]);
                assert!(dock.has_graphs_alone());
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

    /// The drop that `egui_tiles` allows and the window takes back.
    #[test]
    fn a_panel_beside_the_graphs_as_a_tab_is_noticed() {
        let mut dock = Dock::default();
        let tiles = &dock.tree.tiles;
        let group = graphs_group(tiles).expect("dock has the graphs");
        let panel = tiles.find_pane(&Pane::Panel(PanelKind::Project));
        let panel = panel.expect("panel is open");
        dock.tree.move_tile_to_container(panel, group, 1, false);
        assert!(!dock.has_graphs_alone());
    }
}
