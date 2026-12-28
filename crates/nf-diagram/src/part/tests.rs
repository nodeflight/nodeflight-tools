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

use egui_flowgraph::geom::Point;
use nf_app::Workspace;
use nf_app::command::Command;
use nf_layout::{Annotations, Outline};

use super::*;
use crate::{Addition, Picture};

use crate::support::common::projects::{Files, complete, project, servo_wave};

/// Returns a state of every project of the fixtures with another catalog.
fn projects() -> Vec<Snapshot> {
    let open = |files: Files| {
        let mut names = files.keys().filter(|path| path.ends_with(".nfproj"));
        let name = names.next().expect("project has a file").clone();
        let workspace = Workspace::open(files, &name).expect("project opens");
        workspace.snapshot().expect("project loads")
    };
    let files = [
        project("bench-lib"),
        servo_wave(),
        complete("sim"),
        complete("free"),
    ];
    files.map(open).into()
}

#[test]
fn every_part_looks_as_the_block_that_a_user_adds() {
    let (mut symbols, mut dangers, mut graphs) = (0, 0, 0);
    for project in projects() {
        let path = project.project().top().path();
        let picture = Picture::new(&project, path, &Annotations::default());
        let picture = picture.expect("graph exists");
        for part in project.parts() {
            let name = part.name;
            let drawing = PartDrawing::new(&project, path, &part).expect("part has a drawing");
            let own = &drawing.block;

            let addition = Addition::new(&picture, &part);
            let placed = addition.place(&picture, Point::default(), 10.0);
            let (mut edit, rect) = placed.expect("part has a place");
            let [Command::AddBlock(block)] = &mut edit.commands[..] else {
                panic!("{name} is one block");
            };
            block.at = model::Point { x: 0, y: 0 };
            let graph = project.preview(path, &edit.commands);
            let graph = graph.expect("edit applies");
            let diagram = project.diagram_of(path, &graph).expect("graph exists");
            let mut items = diagram.blocks().zip(diagram.bodies());
            let new = items.find(|(block, _)| edit.select.first() == ItemId::of(block.id).as_ref());
            let (block, body) = new.expect("graph has the block");
            let added = Block::new(block, body, own.position).expect("part is a block");

            assert_eq!(own.rect, added.rect, "{name}");
            assert_eq!(own.rect.size(), rect.size(), "{name}");
            assert_eq!(own.ports, added.ports, "{name}");
            assert_eq!(own.outline, added.outline, "{name}");
            assert_eq!(own.sign.is_some(), added.sign.is_some(), "{name}");
            assert_eq!(own.schedules, crate::picture::Schedules::Stripe(Vec::new()));
            let texts = own.inside.iter().chain(&own.beside);
            let names = texts.filter(|text| text.text == name).count();
            assert_eq!(names, 1, "{name}");
            symbols += usize::from(own.figure().is_some());
            dangers += usize::from(own.sign.is_some());
            graphs += usize::from(own.outline == Outline::Graph);
        }
    }
    assert!(symbols > 5 && dangers > 1 && graphs > 1);
}

#[test]
fn a_drawing_fits_a_width_and_does_not_grow() {
    for project in projects() {
        let path = project.project().top().path();
        for part in project.parts() {
            let name = part.name;
            let drawing = PartDrawing::new(&project, path, &part).expect("part has a drawing");
            let full = drawing.size(1.0);
            assert!(full.x > 0.0 && full.y > 0.0, "{name}");
            assert_eq!(drawing.scale_to_fit(1000.0, 0.8), 0.8, "{name}");
            for width in [30.0, 60.0, 120.0] {
                let scale = drawing.scale_to_fit(width, 1.0);
                assert!(scale > 0.0 && scale <= 1.0, "{name}: {scale}");
                let shown = drawing.size(scale).x;
                assert!(shown < width + 0.5, "{name}: {shown} of {width}");
            }
        }
    }
}
