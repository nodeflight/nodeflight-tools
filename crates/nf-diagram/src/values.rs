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

//! Present values at the wires of a graph.
//!
//! A value stands beside the first part of its wire, in a room whose size does not follow
//! the text. The rooms depend on the drawing alone, so a new value moves nothing.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use egui_flowgraph::Transform;
use egui_flowgraph::egui::{self, Align2, FontId, Painter, Visuals};
use egui_flowgraph::geom::{Path, Point, Rect, Vec2};

use crate::picture::WireId;

/// Values by the start of their wires.
pub type WireValues = HashMap<WireId, WireValue>;

/// Present value of the wires that begin at one start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireValue {
    /// `None` keeps the room free for a value that is not there.
    pub text: Option<String>,
    /// Text with the greatest width that the value can have.
    pub widest: &'static str,
    /// Unit behind the text, empty without one.
    pub unit: String,
}

impl WireValue {
    /// Returns the present value with its unit.
    pub(crate) fn full_text(&self) -> Option<String> {
        let text = self.text.as_ref()?;
        Some(match self.unit.as_str() {
            "" => text.clone(),
            unit => format!("{text} {unit}"),
        })
    }
}

/// Height of the texts in canvas units.
const SIZE: f32 = 9.0;
/// Least height of a legible text on the screen, in points.
const LEGIBLE: f32 = 6.0;
/// Distance of the texts from the sides of the room, and between a value and its unit.
const PADDING: Vec2 = Vec2::new(2.0, 1.0);
/// Distance between a wire and the room beside it.
const GAP: f32 = 2.0;
/// Distance of the first room from the port.
const START: f32 = 2.0;
/// Distance between two places along a wire.
const STEP: f32 = 2.0;
/// Greatest distance of a room from the port, along the wire.
const REACH: f32 = 200.0;
/// Overlap of a room with the empty margin of something else that nobody sees.
const SLACK: f32 = 1.5;
/// Size of an arrowhead.
const ARROW: f32 = 9.0;

/// Costs of a place, relative to a distance of 1 from the port. A far place is better than
/// one on something else, and a wire below the room is better than a text.
const COVERED: f32 = 1000.0;
const CROSSED: f32 = 60.0;
/// Just above the wire of another start, a value seems to belong to that one.
const MISLEADING: f32 = 300.0;
/// Greatest distance from such a wire that a reader takes for the one of its value.
const CLOSE: f32 = 9.0;
/// Below a wire, a value can seem to belong to the wire of the next port. All texts of the
/// drawing are above their wires.
const BELOW: f32 = 120.0;
/// On the left of an upright part.
const LEFT: f32 = 8.0;

/// What a frame has painted, for the rooms of the values.
#[derive(Debug, Default)]
pub(crate) struct Trace {
    /// Areas of items, names, marks and labels.
    pub(crate) covered: RefCell<Vec<Rect>>,
    /// Wires with their starts, in the order of the picture.
    pub(crate) wires: RefCell<Vec<(WireId, Path)>>,
    /// Label at the pointer, which is above everything.
    pub(crate) label: RefCell<Option<Rect>>,
}

/// Returns whether the values have a legible size at a scale of the graph.
pub(crate) fn is_legible(scale: f32) -> bool {
    SIZE * scale >= LEGIBLE
}

/// Paints the values, and returns the places of their texts on the screen. There are none at
/// a zoom at which they are not legible.
pub(crate) fn paint(
    painter: &Painter,
    transform: &Transform,
    visuals: &Visuals,
    values: &WireValues,
    trace: Trace,
) -> Vec<egui::Rect> {
    let scale = transform.scale();
    if !is_legible(scale) {
        return Vec::new();
    }
    let width = |text: &str| text_width(painter, text) * SIZE;
    let label = trace.label.into_inner();
    let wires = trace.wires.into_inner();
    let rooms = rooms(&wires, trace.covered.into_inner(), |start| {
        values.get(start).map(|value| size(value, width))
    });
    let mut places = Vec::new();
    for (start, room) in rooms {
        let Some((value, text)) = values.get(start).and_then(|v| Some((v, v.text.as_ref()?)))
        else {
            continue;
        };
        let place = transform.rect_to_screen(room);
        let is_below_label = label.is_some_and(|label| label.overlaps(&room));
        if is_below_label || !painter.clip_rect().intersects(place) {
            continue;
        }
        let ink = visuals.strong_text_color();
        let fill = visuals
            .panel_fill
            .lerp_to_gamma(visuals.hyperlink_color, 0.18);
        painter.rect_filled(place, 2.0 * scale, fill);
        let font = FontId::proportional(SIZE * scale);
        // The last digit stays at its place.
        let end = Point::new(
            room.min().x + PADDING.x + width(value.widest),
            room.center().y,
        );
        let at = transform.to_screen(end);
        painter.text(at, Align2::RIGHT_CENTER, text, font.clone(), ink);
        if !value.unit.is_empty() {
            let at = transform.to_screen(end + Vec2::new(PADDING.x, 0.0));
            let ink = visuals.text_color();
            painter.text(at, Align2::LEFT_CENTER, &value.unit, font, ink);
        }
        places.push(place.intersect(painter.clip_rect()));
    }
    places
}

/// Returns the width of a text of the height 1, which does not depend on the zoom.
fn text_width(painter: &Painter, text: &str) -> f32 {
    let font = FontId::proportional(1.0);
    painter.fonts_mut(|fonts| text.chars().map(|c| fonts.glyph_width(&font, c)).sum())
}

fn size(value: &WireValue, width: impl Fn(&str) -> f32) -> Vec2 {
    let unit = match value.unit.as_str() {
        "" => 0.0,
        unit => PADDING.x + width(unit),
    };
    let width = width(value.widest) + unit + 2.0 * PADDING.x;
    Vec2::new(width, SIZE * 1.2 + 2.0 * PADDING.y)
}

/// Finds a room beside the first part of the wires from each start that has a value.
/// `covered` has the areas to keep clear of, and each room is one for the next ones.
fn rooms(
    wires: &[(WireId, Path)],
    mut covered: Vec<Rect>,
    size: impl Fn(&WireId) -> Option<Vec2>,
) -> Vec<(&WireId, Rect)> {
    covered.extend(wires.iter().map(|(_, path)| {
        let target = path.target();
        let (along, half) = (target.normal() * ARROW, ARROW / 2.0);
        let across = Vec2::new(target.normal().y, target.normal().x) * half;
        Rect::from_corners(
            target.position + across,
            target.position + along + across * -1.0,
        )
    }));
    let segments: Vec<(&WireId, Rect)> = wires
        .iter()
        .flat_map(|(start, path)| {
            let segments = path.segments();
            segments.map(move |(a, b)| (start, Rect::from_corners(a, b)))
        })
        .collect();
    let mut by_start: HashMap<&WireId, Vec<&Path>> = HashMap::new();
    for (start, path) in wires {
        by_start.entry(start).or_default().push(path);
    }
    let mut seen = HashSet::new();
    let starts = wires.iter().map(|(start, _)| start);
    let starts = starts.filter(|start| seen.insert(*start));
    let mut rooms = Vec::new();
    for start in starts {
        let Some(size) = size(start) else { continue };
        let paths = by_start.get(start).into_iter().flatten();
        let places: Vec<(f32, Rect)> = paths.flat_map(|path| places(path, size)).collect();
        // Few things are near, and every place has to be compared with all of them.
        let all = places.iter().map(|(_, room)| *room);
        let Some(near) = all.reduce(|all, room| all.union(&room)) else {
            continue;
        };
        // A wire below the lowest room counts as well.
        let near = near.expanded(CLOSE);
        let covered_near: Vec<Rect> = { covered.iter().copied() }
            .filter(|own| own.overlaps(&near))
            .collect();
        let crossing: Vec<(bool, Rect)> = { segments.iter() }
            .filter(|(_, own)| own.overlaps(&near))
            .map(|(own, section)| (*own == start, *section))
            .collect();
        let cost = |(distance, room): &(f32, Rect)| {
            let covered: f32 = covered_near.iter().map(|own| part(own, room)).sum();
            let crossed: f32 = crossing.iter().map(|(_, own)| length(own, room)).sum();
            let mut others = crossing.iter().filter(|(is_own, _)| !is_own);
            let misleading = match others.any(|(_, own)| is_just_above(room, own)) {
                true => MISLEADING,
                false => 0.0,
            };
            distance + COVERED * covered + CROSSED * crossed / size.y + misleading
        };
        let costs = places.iter().map(|place| (cost(place), place.1));
        if let Some((_, room)) = costs.min_by(|(a, _), (b, _)| a.total_cmp(b)) {
            covered.push(room);
            rooms.push((start, room));
        }
    }
    rooms
}

/// Returns the places beside the first part of a wire, each with its distance from the port.
fn places(path: &Path, size: Vec2) -> Vec<(f32, Rect)> {
    let mut places = Vec::new();
    let mut before = 0.0;
    for (a, b) in path.segments() {
        let (from, to) = (b - a, before);
        let length = from.x.abs() + from.y.abs();
        before += length;
        if length == 0.0 {
            continue;
        }
        let along = from * (1.0 / length);
        let is_level = along.x != 0.0;
        let mut at = START;
        while at < length.max(START + STEP) && to + at < REACH {
            let near = a + along * at;
            let mut add = |corner: Point, cost: f32| {
                places.push((to + at + cost, Rect::from_min_size(corner, size)));
            };
            if is_level {
                let left = if along.x > 0.0 {
                    near.x
                } else {
                    near.x - size.x
                };
                add(Point::new(left, near.y - GAP - size.y), 0.0);
                add(Point::new(left, near.y + GAP), BELOW);
            } else {
                let top = if along.y > 0.0 {
                    near.y
                } else {
                    near.y - size.y
                };
                add(Point::new(near.x + GAP, top), 0.0);
                add(Point::new(near.x - GAP - size.x, top), LEFT);
            }
            at += STEP;
        }
        if before >= REACH {
            break;
        }
    }
    places
}

/// Returns the common size of two areas.
fn common(a: &Rect, b: &Rect) -> Option<Vec2> {
    let width = a.max().x.min(b.max().x) - a.min().x.max(b.min().x);
    let height = a.max().y.min(b.max().y) - a.min().y.max(b.min().y);
    (width >= 0.0 && height >= 0.0).then_some(Vec2::new(width, height))
}

/// Returns the cost of a room on something, relative to a room that covers it whole.
fn part(covered: &Rect, room: &Rect) -> f32 {
    let Some(common) = common(covered, room) else {
        return 0.0;
    };
    if common.x <= SLACK || common.y <= SLACK {
        return 0.0;
    }
    let (own, room) = (covered.size(), room.size());
    let least = (own.x * own.y).min(room.x * room.y).max(1.0);
    // Even a corner of a text is too much.
    0.3 + common.x * common.y / least
}

/// Returns the length of a section of a wire below a room.
fn length(section: &Rect, room: &Rect) -> f32 {
    common(section, room).map_or(0.0, |common| common.x + common.y)
}

/// Returns whether a room is where the value of a level section of a wire stands.
fn is_just_above(room: &Rect, section: &Rect) -> bool {
    let distance = section.min().y - room.max().y;
    section.size().y == 0.0
        && (0.0..=CLOSE).contains(&distance)
        && section.min().x < room.max().x
        && room.min().x < section.max().x
}

#[cfg(test)]
mod tests {
    use egui_flowgraph::geom::{Anchor, Endpoint, Side};

    use super::*;
    use crate::picture::{ItemId, PortId};

    const ROOM: Vec2 = Vec2::new(40.0, 12.0);

    fn start(name: &str) -> WireId {
        Endpoint::new(ItemId::Block(name.into()), PortId::Output("out".into()))
    }

    fn wire(name: &str, corners: &[(f32, f32)]) -> (WireId, Path) {
        let corners: Vec<Point> = corners.iter().map(|(x, y)| Point::new(*x, *y)).collect();
        let [first, inner @ .., last] = corners.as_slice() else {
            panic!("wire has two ends");
        };
        let anchor = |position: &Point, side| Anchor {
            position: *position,
            side,
        };
        let (source, target) = (anchor(first, Side::Right), anchor(last, Side::Left));
        let path = Path::through(source, target, inner, 0.0);
        (start(name), path.expect("corners make a path"))
    }

    fn find(wires: &[(WireId, Path)], covered: &[Rect]) -> Vec<Rect> {
        let rooms = rooms(wires, covered.to_vec(), |_| Some(ROOM));
        rooms.into_iter().map(|(_, room)| room).collect()
    }

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect::from_corners(Point::new(left, top), Point::new(right, bottom))
    }

    #[test]
    fn a_room_is_above_the_wire_next_to_the_port() {
        let room = find(&[wire("a", &[(0.0, 0.0), (200.0, 0.0)])], &[]);
        assert_eq!(room, [rect(START, -GAP - 12.0, START + 40.0, -GAP)]);
    }

    #[test]
    fn wires_of_one_start_have_one_room() {
        let wires = [
            wire("a", &[(0.0, 0.0), (200.0, 0.0)]),
            wire(
                "a",
                &[(0.0, 0.0), (100.0, 0.0), (100.0, 80.0), (200.0, 80.0)],
            ),
            wire("b", &[(0.0, 40.0), (60.0, 40.0)]),
        ];
        let rooms = rooms(&wires, Vec::new(), |_| Some(ROOM));
        let starts: Vec<&WireId> = rooms.iter().map(|(start, _)| *start).collect();
        assert_eq!(starts, [&start("a"), &start("b")]);
    }

    #[test]
    fn a_room_keeps_clear_of_other_things() {
        let wires = [wire("a", &[(0.0, 0.0), (300.0, 0.0)])];
        let name = rect(10.0, -12.0, 60.0, -3.0);
        let [room] = find(&wires, &[name])[..] else {
            panic!("value has a room");
        };
        assert!(!room.overlaps(&name));
        assert_eq!(
            room.max().y,
            -GAP,
            "behind the name is better than below the wire"
        );
        // Below is better than far away.
        let long = rect(10.0, -12.0, 250.0, -3.0);
        let [room] = find(&wires, &[long])[..] else {
            panic!("value has a room");
        };
        assert_eq!(room.min(), Point::new(START, GAP));
    }

    #[test]
    fn rooms_keep_clear_of_each_other_and_of_wires() {
        // The outputs of a block with narrow rows.
        let wires: Vec<_> = (0..4)
            .map(|row| {
                let y = row as f32 * 10.0;
                wire(&row.to_string(), &[(0.0, y), (300.0, y)])
            })
            .collect();
        let rooms = find(&wires, &[]);
        for (index, room) in rooms.iter().enumerate() {
            let others = rooms.iter().skip(index + 1);
            assert!(others.into_iter().all(|other| !room.overlaps(other)));
        }
        let crossing = [
            wire("a", &[(0.0, 0.0), (300.0, 0.0)]),
            wire(
                "b",
                &[(-20.0, -50.0), (20.0, -50.0), (20.0, 50.0), (90.0, 50.0)],
            ),
        ];
        let room = find(&crossing, &[])[0];
        assert!(room.min().x >= 20.0, "{room:?}");
    }

    #[test]
    fn a_room_is_not_above_the_wire_of_another_start() {
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 90.0), (60.0, 90.0)];
        let above = rect(-40.0, -40.0, 100.0, -1.0);
        let free = find(&[wire("a", &corners)], &[above])[0];
        let y = free.max().y + GAP;
        let other = wire("b", &[(-50.0, y), (200.0, y)]);
        let room = find(&[wire("a", &corners), other], &[above])[0];
        assert!((room.max().y - free.max().y).abs() > GAP, "{room:?}");
    }

    #[test]
    fn a_room_stands_beside_an_upright_part() {
        let wires = [wire(
            "a",
            &[(0.0, 0.0), (10.0, 0.0), (10.0, 90.0), (60.0, 90.0)],
        )];
        let above = rect(-40.0, -40.0, 100.0, -1.0);
        let block = rect(-60.0, -40.0, 0.0, 40.0);
        let room = find(&wires, &[above, block])[0];
        assert!(room.min().x > 10.0 && room.min().y >= 0.0, "{room:?}");
    }
}
