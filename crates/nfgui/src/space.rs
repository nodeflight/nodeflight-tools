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

//! Places of the messages that lie over the graph.

use eframe::egui::{Context, Order, Pos2, Rect, Vec2, pos2, vec2};

/// Least distance of a message from the edges and from what it keeps clear of.
const GAP: f32 = 8.0;
/// Distance of a message from the bottom of the window, above the status bar.
const FOOT: f32 = 40.0;

/// Space over the graph in a frame.
#[derive(Debug, Default, PartialEq)]
pub enum Space {
    /// The window shows no graph.
    #[default]
    None,
    Graph {
        area: Rect,
        /// Legend, buttons of the view and messages with a place of their own.
        taken: Vec<Rect>,
    },
}

/// Places of what lies over the panels and the graph.
#[derive(Debug, Default)]
pub struct Covers {
    /// Dialogs, menus and open lists.
    dialogs: Vec<Rect>,
    /// Windows that the user can move.
    windows: Vec<Rect>,
}

impl Covers {
    pub fn of(ctx: &Context) -> Self {
        ctx.memory(|memory| {
            let layers = memory.areas().visible_layer_ids();
            let places = |order: Order| {
                let own = layers.iter().filter(|layer| layer.order == order);
                own.filter_map(|layer| memory.area_rect(layer.id)).collect()
            };
            Self {
                dialogs: places(Order::Foreground),
                windows: places(Order::Middle),
            }
        })
    }
}

impl Space {
    /// Returns the place of a message about a field: over the graph, as near to the field as
    /// possible. Without room there, it is beside the field, over the panels. `others` are the
    /// other messages.
    pub fn beside(&self, field: Rect, size: Vec2, window: Rect, others: &[Rect]) -> Rect {
        let over_graph = self.over_graph(field.center(), size, others);
        over_graph.unwrap_or_else(|| {
            let window = window.shrink(GAP);
            let taken: Vec<Rect> = others.iter().copied().chain([field]).collect();
            let own = free(window, size, field.center(), &taken);
            own.or_else(|| free(window, size, field.center(), &[field]))
                .unwrap_or_else(|| nearest(window, size, field.center()))
        })
    }

    /// Returns the place of a message about no field: at the bottom of the graph, or of a window
    /// without room there. It never covers a dialog or a menu, and is `None` when nothing is
    /// left beside them. It covers another window, the legend or the buttons of the view only
    /// without another place.
    pub fn bottom(&self, size: Vec2, window: Rect, covers: &Covers) -> Option<Rect> {
        let Covers { dialogs, windows } = covers;
        let all: Vec<Rect> = dialogs.iter().chain(windows).copied().collect();
        let bottom =
            |area: Rect, margin: f32| area.center_bottom() - vec2(0.0, margin + size.y / 2.0);
        let goal = bottom(window, FOOT);
        let window = window.shrink(GAP);
        let over_graph = match self {
            Self::None => None,
            Self::Graph { area, taken } => {
                let goal = bottom(*area, 0.0);
                let area = area.shrink(GAP);
                let own: Vec<Rect> = taken.iter().chain(&all).copied().collect();
                free(area, size, goal, &own).or_else(|| free(area, size, goal, &all))
            }
        };
        over_graph
            .or_else(|| free(window, size, goal, &all))
            .or_else(|| free(window, size, goal, dialogs))
            .or_else(|| dialogs.is_empty().then(|| nearest(window, size, goal)))
    }

    /// Returns the place over the graph that is the nearest to `goal`. It covers the legend or
    /// the buttons of the view only when the graph has no other place.
    fn over_graph(&self, goal: Pos2, size: Vec2, others: &[Rect]) -> Option<Rect> {
        let Self::Graph { area, taken } = self else {
            return None;
        };
        let area = area.shrink(GAP);
        if size.x > area.width() || size.y > area.height() {
            return None;
        }
        let all: Vec<Rect> = taken.iter().chain(others).copied().collect();
        let own = free(area, size, goal, &all);
        Some(own.unwrap_or_else(|| nearest(area, size, goal)))
    }
}

/// Returns the point of `area` that is the nearest to `point`. An area without room gives its
/// bottom right corner.
pub fn inside(area: Rect, point: Pos2) -> Pos2 {
    point.max(area.min).min(area.max)
}

/// Returns the place in `area` with its centre the nearest to `goal`. A message that is larger
/// than the area begins at its top left corner.
fn nearest(area: Rect, size: Vec2, goal: Pos2) -> Rect {
    let min = goal - size / 2.0;
    let last = area.max - size;
    let min = pos2(
        min.x.min(last.x).max(area.left()),
        min.y.min(last.y).max(area.top()),
    );
    Rect::from_min_size(min.round(), size)
}

/// Returns the nearest place in `area` that overlaps none of `taken`.
fn free(area: Rect, size: Vec2, goal: Pos2, taken: &[Rect]) -> Option<Rect> {
    let first = nearest(area, size, goal);
    // The nearest free place is the first one, or touches the gap around a taken place on an
    // axis.
    let (mut lefts, mut tops) = (vec![first.left()], vec![first.top()]);
    for rect in taken {
        lefts.extend([rect.left() - GAP - size.x, rect.right() + GAP]);
        tops.extend([rect.top() - GAP - size.y, rect.bottom() + GAP]);
    }
    let places = lefts.iter().flat_map(|left| {
        let corners = tops.iter().map(|top| pos2(*left, *top));
        corners.map(|min| Rect::from_min_size(min, size))
    });
    let is_free = |place: &Rect| {
        let around = place.expand(GAP - 1.0);
        area.expand(0.5).contains_rect(*place) && !taken.iter().any(|t| t.intersects(around))
    };
    let distance = |place: &Rect| place.center().distance_sq(goal);
    places
        .filter(is_free)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_without_room_gives_a_point() {
        let area = rect(10.0, 10.0, 4.0, 20.0);
        assert_eq!(inside(area, pos2(50.0, 0.0)), pos2(4.0, 10.0));
        assert_eq!(inside(WINDOW, pos2(-5.0, 30.0)), pos2(0.0, 30.0));
    }

    const WINDOW: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 800.0));
    const SIZE: Vec2 = vec2(200.0, 50.0);

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect::from_min_max(pos2(left, top), pos2(right, bottom))
    }

    fn graph(area: Rect) -> Space {
        let bottom = area.bottom();
        let taken = vec![
            rect(
                area.left() + 8.0,
                bottom - 40.0,
                area.left() + 108.0,
                bottom - 8.0,
            ),
            rect(
                area.right() - 240.0,
                bottom - 40.0,
                area.right() - 8.0,
                bottom - 8.0,
            ),
        ];
        Space::Graph { area, taken }
    }

    #[test]
    fn a_message_is_near_its_field_and_clear_of_the_rest() {
        let area = rect(200.0, 0.0, 800.0, 600.0);
        let space = graph(area);
        let Space::Graph { taken, .. } = &space else {
            unreachable!()
        };
        // At the side of a panel, as high as the field.
        let field = rect(850.0, 290.0, 990.0, 310.0);
        let place = space.beside(field, SIZE, WINDOW, &[]);
        assert_eq!(place, rect(592.0, 275.0, 792.0, 325.0));
        // Fields below the graph, and one beside the buttons of the view.
        for x in [210.0, 300.0, 500.0, 780.0, 900.0] {
            for y in [590.0, 700.0] {
                let field = Rect::from_center_size(pos2(x, y), vec2(80.0, 20.0));
                let place = space.beside(field, SIZE, WINDOW, &[]);
                assert!(area.contains_rect(place), "{x} {y}");
                assert!(!taken.iter().any(|own| own.intersects(place)), "{x} {y}");
                let other = [place];
                let second = space.beside(field, SIZE, WINDOW, &other);
                assert!(area.contains_rect(second) && !second.intersects(place));
            }
        }
        let place = space
            .bottom(vec2(420.0, 60.0), WINDOW, &Covers::default())
            .expect("graph has room");
        assert_eq!((place.center().x, place.bottom()), (500.0, 552.0));
    }

    #[test]
    fn a_small_or_hidden_graph_leaves_the_message_in_the_window() {
        let small = graph(rect(200.0, 0.0, 320.0, 100.0));
        for space in [small, Space::None] {
            let place = space.bottom(SIZE, WINDOW, &Covers::default());
            assert_eq!(place, Some(rect(400.0, 710.0, 600.0, 760.0)));
            for (x, y) in [(5.0, 5.0), (995.0, 5.0), (500.0, 400.0), (995.0, 795.0)] {
                let field = Rect::from_center_size(pos2(x, y), vec2(80.0, 20.0));
                let place = space.beside(field, SIZE, WINDOW, &[]);
                assert!(WINDOW.contains_rect(place) && !place.intersects(field));
            }
        }
    }

    #[test]
    fn a_low_graph_keeps_the_message_over_its_buttons() {
        let area = rect(200.0, 0.0, 560.0, 80.0);
        let field = rect(210.0, 100.0, 290.0, 120.0);
        let place = graph(area).beside(field, SIZE, WINDOW, &[]);
        assert!(area.contains_rect(place));
    }

    #[test]
    fn a_message_never_covers_a_dialog() {
        let area = rect(200.0, 0.0, 800.0, 600.0);
        let bottom = |dialog: Rect, windows: Vec<Rect>| {
            let dialogs = vec![dialog];
            graph(area).bottom(SIZE, WINDOW, &Covers { dialogs, windows })
        };
        let dialog = rect(300.0, 200.0, 700.0, 590.0);
        let place = bottom(dialog, Vec::new()).expect("graph has room");
        assert!(area.contains_rect(place) && !place.intersects(dialog));
        // The dialog fills the graph, but not the window.
        let dialog = rect(200.0, 0.0, 800.0, 650.0);
        let place = bottom(dialog, Vec::new()).expect("window has room");
        assert!(WINDOW.contains_rect(place) && !place.intersects(dialog));
        // Another window yields to it.
        assert!(bottom(dialog, vec![WINDOW]).is_some());
        assert_eq!(bottom(WINDOW.shrink(20.0), Vec::new()), None);
    }
}
