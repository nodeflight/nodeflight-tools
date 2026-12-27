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

//! Stripes of the schedules.

mod common;

use std::collections::BTreeSet;

use common::{World, graph};
use egui_flowgraph_geom::{Diagram, Point, Rect, Vec2, svg_port_names};
use nf_core::model::Graph;
use nf_layout::{Background, GraphDiagram, Interface, ScheduleStyle, StripePart, StripePattern};

/// Font size of block names in the SVG drawing.
const FONT: f32 = 12.0;

fn schedules(count: usize) -> String {
    (0..count)
        .map(|i| format!("schedule s{i} priority=1\n"))
        .collect()
}

/// Returns the only block of a graph with its stripe, after a check of its place.
fn stripe<'a>(diagram: &GraphDiagram<'a>) -> (Rect, Vec<StripePart<'a>>) {
    let block = diagram.blocks().next().expect("graph has a block");
    let parts = diagram.stripe(&block);
    let names = svg_port_names(&block, FONT);
    for (index, part) in parts.iter().enumerate() {
        assert!(block.rect.contains_rect(&part.rect), "{part:?}");
        for name in &names {
            let place = name.place.rect();
            assert!(!part.rect.overlaps(&place), "{part:?} {place:?}");
        }
        let mut others = parts[index + 1..].iter();
        assert!(others.all(|other| !part.rect.overlaps(&other.rect)));
    }
    (block.rect, parts)
}

fn stripe_of(world: &World, holder: &Graph) -> (Rect, usize, Option<Rect>) {
    let diagram = GraphDiagram::new(holder, |block| world.interface(holder, block));
    let (block, parts) = stripe(&diagram);
    (block, parts.len(), parts.first().map(|part| part.rect))
}

#[test]
fn a_stripe_is_at_a_side_without_ports() {
    let world = World::new();
    for (orientation, inputs, expected) in [
        ("right", "", "top"),
        ("left", "", "top"),
        ("up", "", "left"),
        ("down", "", "left"),
        ("right", "input in_1 from=\"b.out\" side=top;", "bottom"),
        ("right", "input in_1 from=\"b.out\" side=bottom;", "top"),
    ] {
        let nodes = format!(
            "schedule s priority=1
block b module=mul_f {{ at 0 0 orient={orientation}; arg schedule=s; {inputs} }}"
        );
        let (block, _, part) = stripe_of(&world, &graph(&nodes));
        let part = part.expect("block has a stripe");
        let (center, size) = (part.center(), part.size());
        let side = match (size.x > size.y, block.center()) {
            (true, middle) if center.y < middle.y => "top",
            (true, _) => "bottom",
            (false, middle) if center.x < middle.x => "left",
            (false, _) => "right",
        };
        assert_eq!(side, expected, "{nodes}");
    }
}

/// [`stripe`] checks the place of each.
#[test]
fn a_stripe_keeps_clear_of_ports_on_all_sides() {
    const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];
    let world = World::new();
    let mut without = BTreeSet::new();
    for orientation in ["right", "left", "up", "down"] {
        for (width, height) in [(120, 40), (40, 120), (40, 20), (120, 14), (10, 10), (1, 1)] {
            for sides in 0..64 {
                let side = |shift: usize| SIDES[(sides >> shift) % 4];
                let nodes = format!(
                    "schedule s priority=1
block b module=mul_f {{ at 7 9 orient={orientation}; size {width} {height}; arg schedule=s; \
input in_1 from=\"b.out\" side={}; input in_2 from=\"b.out\" side={}; output out side={}; }}",
                    side(0),
                    side(2),
                    side(4)
                );
                if stripe_of(&world, &graph(&nodes)).1 == 0 {
                    without.insert((width, height));
                }
            }
        }
    }
    // Every combination of sides leaves room in a block of the default size.
    assert!(!without.contains(&(120, 40)) && !without.contains(&(40, 120)));
    assert!(without.contains(&(1, 1)));
}

#[test]
fn an_instance_has_one_part_per_schedule() {
    let ports: String = (0..4).map(|i| format!("schedule p{i}\n")).collect();
    let target = graph(&ports);
    let parts = |arguments: &str, width: i32| {
        let nodes = format!(
            "{}block b graph=x {{ at 0 0; size {width} 40; arg {arguments}; }}",
            schedules(4)
        );
        let holder = graph(&nodes);
        let diagram = GraphDiagram::new(&holder, |_| Interface::Graph(&target));
        let (_, parts) = stripe(&diagram);
        let names = parts.iter().map(|part| part.schedule.to_owned());
        names.collect::<Vec<_>>()
    };
    assert_eq!(parts("p0=s2 p1=s0 p2=s2", 120), ["s0", "s2"]);
    assert_eq!(parts("p0=s3 p1=s2 p2=s1 p3=s0", 120).len(), 4);
    assert_eq!(parts("p0=s1 p1=none", 120), ["s1"]);
    // Parts without room for their patterns.
    assert!(parts("p0=s3 p1=s2 p2=s1 p3=s0", 30).is_empty());
}

#[test]
fn schedules_have_different_looks() {
    let graph = graph(&schedules(33));
    for background in [Background::Light, Background::Dark] {
        let looks = (0..33).map(|i| {
            let style = ScheduleStyle::of(&graph, &format!("s{i}")).expect("schedule exists");
            (style.colour(background), format!("{:?}", style.pattern()))
        });
        let looks: Vec<_> = looks.collect();
        assert_eq!(looks[..32].iter().collect::<BTreeSet<_>>().len(), 32);
        assert_eq!(looks[32], looks[0]);
    }
    assert_eq!(ScheduleStyle::of(&graph, "none"), None);
}

#[test]
fn marks_reach_both_ends() {
    let start = Point::new(3.0, 5.0);
    for pattern in [
        StripePattern::Solid,
        StripePattern::Dashed,
        StripePattern::Dotted,
        StripePattern::DashDotted,
    ] {
        for length in [14.0, 36.0, 112.0, 2.0e9] {
            for size in [Vec2::new(length, 3.0), Vec2::new(3.0, length)] {
                let area = Rect::from_min_size(start, size);
                let marks = pattern.marks(area);
                assert!(marks.len() <= 2000);
                let (first, last) = (marks[0], marks[marks.len() - 1]);
                assert_eq!(first.min(), area.min());
                let rest = area.max() - last.max();
                assert!(rest.x.abs() + rest.y.abs() <= length * 1e-5, "{rest:?}");
            }
        }
    }
}
