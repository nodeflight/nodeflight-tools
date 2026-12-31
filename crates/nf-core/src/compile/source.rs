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
use super::timing;
use crate::catalog::Direction;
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
    check_circles(project, draft, diagnostics);
}

/// Reports each circle of schedules that follow each other, at its first schedule in the
/// order of the graph: none of them would run, and the firmware stops the load.
fn check_circles(project: &LoadedProject, draft: &Draft<'_>, diagnostics: &mut Vec<Diagnostic>) {
    let mut followed = vec![None; draft.schedules.len()];
    for block in &draft.blocks {
        let source = block.module.divider();
        let source = source.and_then(|divider| timing::divided(block, divider));
        for (_, schedule) in block.schedules(Direction::Out) {
            if let Some((source, _)) = source {
                followed[schedule.0] = Some(source.0);
            }
        }
    }
    for (index, schedule) in draft.schedules.iter().enumerate() {
        let next = |at: &usize| followed[*at];
        let chain = std::iter::successors(next(&index), next).take(followed.len());
        let circle: Vec<usize> = chain.take_while(|at| *at != index).collect();
        let last = circle.last().copied().unwrap_or(index);
        if followed[last] == Some(index) && circle.iter().all(|at| *at > index) {
            let headline = format!("Schedule {} follows itself", schedule.name.value);
            let error = project.top().error(schedule.name.span, GRAPH, headline);
            diagnostics.push(error);
        }
    }
}

/// Returns whether an error in a block may hide the source of a schedule: an
/// argument that names a schedule to drive has an error, or a block of an
/// unknown module names the schedule.
fn may_have_source(project: &LoadedProject, draft: &Draft<'_>, schedule: &str) -> bool {
    let has_faulty_output = |block: &Block<'_, Option<_>>| {
        block.operands().any(|(operand, value)| {
            let is_output = operand.argument.kind.direction() == Some(Direction::Out);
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
