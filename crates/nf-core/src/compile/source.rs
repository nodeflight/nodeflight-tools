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

//! Sources of schedules.

use super::design::{Block, Draft, ScheduleId};
use crate::catalog::{ArgumentKind, Direction};
use crate::diagnostic::Diagnostic;
use crate::model::{ArgumentValue, BlockKind, LoadedProject};
use crate::reader::GRAPH;

/// Checks that every schedule of the top graph has one source.
pub(super) fn check(project: &LoadedProject, draft: &Draft<'_>, diagnostics: &mut Vec<Diagnostic>) {
    let top = project.top();
    // The first source in the order of the file is the one that counts.
    let mut sources = Vec::new();
    for block in &draft.blocks {
        for (argument, schedule) in block.schedules(Direction::Out) {
            sources.push((block.argument_span(argument), schedule, block));
        }
    }
    sources.sort_by_key(|(span, ..)| span.map(|span| span.start));

    for (index, schedule) in draft.schedules.iter().enumerate() {
        let name = &schedule.name.value;
        let own = sources.iter().filter(|(_, id, _)| *id == ScheduleId(index));
        let mut own = own.map(|(span, _, block)| (span, block));
        let Some((_, first)) = own.next() else {
            if !may_have_source(project, draft, name) {
                let headline = format!("Missing source of schedule {name}");
                diagnostics.push(top.error(schedule.name.span, GRAPH, headline));
            }
            continue;
        };
        for (span, block) in own {
            let headline = format!("Duplicate source of schedule {name}, also {}", first.name);
            diagnostics.push(block.origin.graph.error(*span, GRAPH, headline));
        }
    }
}

/// Returns whether an error in a block may hide the source of a schedule: an
/// argument that names a schedule to drive has an error, or a block of an
/// unknown module names the schedule.
fn may_have_source(project: &LoadedProject, draft: &Draft<'_>, schedule: &str) -> bool {
    let has_faulty_output = |block: &Block<'_, Option<_>>| {
        let mut slots = block.module.arguments.iter().zip(&block.arguments);
        slots.any(|(argument, value)| {
            let is_output = matches!(
                argument.kind,
                ArgumentKind::Schedule {
                    direction: Direction::Out,
                    ..
                }
            );
            is_output && value.is_none()
        })
    };
    if draft.blocks.iter().any(has_faulty_output) {
        return true;
    }
    let modules = &project.catalog().modules;
    let mut blocks = project.top().content().blocks.iter();
    blocks.any(|block| {
        let is_unknown =
            matches!(&block.kind, BlockKind::Module(name) if modules.get(&name.value).is_none());
        is_unknown
            && block.arguments.iter().any(|argument| {
                matches!(&argument.value.value, ArgumentValue::Text(text) if text == schedule)
            })
    })
}
