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

//! Fill of the outline of a symbol, which can be concave.

use egui_flowgraph::egui::{Color32, Mesh, Pos2, Shape, Stroke, pos2};

/// Returns the shape of a polygon with a fill and a line, which each line across the block in
/// its direction crosses twice, as a
/// [`CrossedPolygon`](nf_core::catalog::symbol::CrossedPolygon) in one of the four directions.
pub(crate) fn polygon(corners: Vec<Pos2>, fill: Color32, stroke: Stroke) -> Shape {
    // egui smooths the edge of a convex polygon, and cannot fill another one.
    if is_convex(&corners) {
        return Shape::convex_polygon(corners, fill, stroke);
    }
    let fill = Shape::mesh(mesh(&corners, fill));
    Shape::Vec(vec![fill, Shape::closed_line(corners, stroke)])
}

/// Returns whether the corners of a polygon that goes around once all turn the same way.
/// Straight corners fit both ways.
fn is_convex(corners: &[Pos2]) -> bool {
    let next = corners.iter().cycle().skip(1);
    let after = corners.iter().cycle().skip(2);
    let turns = corners.iter().zip(next).zip(after).map(|((a, b), c)| {
        let (along, on) = (*b - *a, *c - *b);
        along.x * on.y - along.y * on.x
    });
    let (mut left, mut right) = (false, false);
    for turn in turns {
        left |= turn < 0.0;
        right |= turn > 0.0;
    }
    !(left && right)
}

/// Returns the fill of such a polygon, in strips between its two chains.
fn mesh(corners: &[Pos2], color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    // A block that faces up or down has its chains above each other.
    let is_level = !is_crossed_twice(corners.iter().map(|corner| corner.y));
    let turned = |point: Pos2| {
        if is_level {
            pos2(point.y, point.x)
        } else {
            point
        }
    };
    let corners: Vec<Pos2> = corners.iter().copied().map(turned).collect();
    let mut heights: Vec<f32> = corners.iter().map(|corner| corner.y).collect();
    heights.sort_unstable_by(f32::total_cmp);
    heights.dedup();
    let [mut down, mut up] = chains(&corners).map(|chain| chain.into_iter().peekable());
    for (from, to) in heights.iter().zip(heights.iter().skip(1)) {
        // One edge of each chain spans the strip between two neighbouring heights.
        for edges in [&mut down, &mut up] {
            while edges.next_if(|[_, end]| end.y <= *from).is_some() {}
        }
        let (Some(a), Some(b)) = (down.peek(), up.peek()) else {
            break;
        };
        let first = mesh.vertices.len() as u32;
        for point in [x_at(a, *from), x_at(b, *from), x_at(b, *to), x_at(a, *to)] {
            mesh.colored_vertex(turned(point), color);
        }
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first, first + 2, first + 3);
    }
    mesh
}

/// Returns whether the values around a polygon rise once and fall once.
fn is_crossed_twice(values: impl Iterator<Item = f32> + Clone) -> bool {
    let next = values.clone().cycle().skip(1);
    let steps = values.zip(next).filter(|(a, b)| a != b);
    let is_rising: Vec<bool> = steps.map(|(a, b)| a < b).collect();
    let next = is_rising.iter().cycle().skip(1);
    is_rising.iter().zip(next).filter(|(a, b)| a != b).count() == 2
}

/// Returns the edges that lead down and those that lead up, each from its upper to its lower
/// end, from the top on. A level edge is in neither.
fn chains(corners: &[Pos2]) -> [Vec<[Pos2; 2]>; 2] {
    let (mut down, mut up) = (Vec::new(), Vec::new());
    for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        if a.y < b.y {
            down.push([*a, *b]);
        } else if a.y > b.y {
            up.push([*b, *a]);
        }
    }
    for chain in [&mut down, &mut up] {
        chain.sort_unstable_by(|[a, _], [b, _]| a.y.total_cmp(&b.y));
    }
    [down, up]
}

/// Returns the point of an edge at a height within it.
fn x_at([a, b]: &[Pos2; 2], y: f32) -> Pos2 {
    // Exact at both ends.
    if y == b.y {
        *b
    } else {
        pos2(a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)), y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Corners of a block that faces right: a concave back with a round front, a triangle, a
    /// box, an arrow with its back close to its tip, and one with straight corners.
    fn outlines() -> Vec<Vec<Pos2>> {
        let mut gate = vec![pos2(-30.0, -20.0)];
        gate.extend((0..=16).map(|step| {
            let angle = std::f32::consts::PI * (step as f32 / 16.0 - 0.5);
            pos2(10.0 + 20.0 * angle.cos(), 20.0 * angle.sin())
        }));
        gate.push(pos2(-30.0, 20.0));
        gate.extend((1..16).map(|step| {
            let part = step as f32 / 16.0;
            let bulge = 4.0 * part * (1.0 - part);
            pos2(-30.0 + 10.0 * bulge, 20.0 - 40.0 * part)
        }));
        let of = |corners: &[(f32, f32)]| corners.iter().map(|&(x, y)| pos2(x, y)).collect();
        vec![
            gate,
            of(&[(-30.0, -20.0), (20.0, 0.0), (-30.0, 20.0)]),
            of(&[(-30.0, -20.0), (30.0, -20.0), (30.0, 20.0), (-30.0, 20.0)]),
            of(&[(-30.0, -20.0), (30.0, 5.0), (-30.0, 20.0), (-5.0, 1.0)]),
            of(&[
                (-20.0, -20.0),
                (0.0, -20.0),
                (20.0, -20.0),
                (20.0, 0.0),
                (20.0, 20.0),
                (-20.0, 20.0),
            ]),
            // The middle of the lower end is outside the outline.
            of(&[
                (10.0, -20.0),
                (30.0, -20.0),
                (15.0, 0.0),
                (30.0, 20.0),
                (10.0, 20.0),
                (-30.0, 0.0),
            ]),
        ]
    }

    #[test]
    fn only_a_concave_polygon_has_a_mesh() {
        let stroke = Stroke::new(1.0, Color32::BLACK);
        let shapes = outlines()
            .into_iter()
            .map(|corners| polygon(corners, Color32::RED, stroke));
        let is_mesh: Vec<bool> = shapes
            .map(|shape| match shape {
                Shape::Path(path) => {
                    assert!(path.closed && path.fill == Color32::RED);
                    false
                }
                Shape::Vec(parts) => {
                    let [Shape::Mesh(_), Shape::Path(line)] = &parts[..] else {
                        panic!("{parts:?}");
                    };
                    assert!(line.closed && line.fill == Color32::TRANSPARENT);
                    true
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(is_mesh, [true, false, false, true, false, true]);
    }

    fn area(corners: &[Pos2]) -> f32 {
        let next = corners.iter().cycle().skip(1);
        let doubled = corners.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y);
        (doubled.sum::<f32>() / 2.0).abs()
    }

    fn contains(corners: &[Pos2], point: Pos2) -> bool {
        let edges = corners.iter().zip(corners.iter().cycle().skip(1));
        let right = edges.filter(|(a, b)| {
            (a.y > point.y) != (b.y > point.y)
                && point.x < a.x + (b.x - a.x) * ((point.y - a.y) / (b.y - a.y))
        });
        right.count() % 2 == 1
    }

    /// The middle of the triangles and the points next to their corners are in the polygon, and
    /// their areas add up to its area, so they cover it once.
    #[test]
    fn the_mesh_covers_the_polygon_in_four_directions() {
        for outline in outlines() {
            for turn in [
                |p: Pos2| p,
                |p: Pos2| pos2(-p.x, p.y),
                |p: Pos2| pos2(p.y, p.x),
                |p: Pos2| pos2(p.y, -p.x),
            ] {
                let corners = outline.iter().map(|corner| turn(*corner) * 1.7);
                let corners: Vec<Pos2> = corners.map(|p| pos2(p.x + 321.3, p.y + 98.6)).collect();
                let mesh = mesh(&corners, Color32::RED);
                assert!(mesh.is_valid());
                let mut sum = 0.0;
                for triangle in mesh.indices.chunks(3) {
                    let ends: Vec<Pos2> = triangle
                        .iter()
                        .map(|index| mesh.vertices[*index as usize].pos)
                        .collect();
                    let own = area(&ends);
                    sum += own;
                    if own < 0.01 {
                        continue;
                    }
                    let middle = (ends[0] + ends[1].to_vec2() + ends[2].to_vec2()) / 3.0;
                    assert!(contains(&corners, middle), "{corners:?} {ends:?}");
                    for end in ends {
                        let near = end + (middle - end) * 0.02;
                        assert!(contains(&corners, near), "{corners:?} {end:?}");
                    }
                }
                let expected = area(&corners);
                assert!((sum - expected).abs() < expected * 1e-3, "{sum} {expected}");
            }
        }
    }
}
