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
//! Vectors: the block that reads one runs on the schedule of the one that writes
//! it. A schedule can interrupt another one between two values, and the reader
//! would get values of two runs. The firmware does not check this.

use super::design::{BlockId, Draft, Link};
use crate::catalog::{LinkType, Signal};
use crate::diagnostic::Diagnostic;
use crate::reader::SCHEDULE;

/// Returns the outputs of a draft that are vectors, each with the index of the
/// output in the module.
pub(super) fn outputs(draft: &Draft<'_>) -> impl Iterator<Item = (BlockId, usize)> {
    draft.blocks().flat_map(|(id, block)| {
        let outputs = block.module.outputs.iter().enumerate();
        let vectors = outputs.filter(|(_, output)| is_vector(&output.signal));
        vectors.map(move |(output, _)| (id, output))
    })
}

fn is_vector(signal: &Signal) -> bool {
    matches!(signal.link_type(), LinkType::Floats(_))
}

/// Reports each input that reads a vector of another schedule, at its `input`
/// node in the graph of its block.
pub(super) fn check(draft: &Draft<'_>, diagnostics: &mut Vec<Diagnostic>) {
    for (_, block) in draft.blocks() {
        for (argument, link) in block.links() {
            let Link::Output { block: id, output } = link else {
                continue;
            };
            let driver = draft.block(id);
            if !is_vector(&driver.module.outputs[output].signal) {
                continue;
            }
            let Some(transition) = draft.transition(driver, block) else {
                continue;
            };
            let name = |schedule| &draft.schedule(schedule).name.value;
            let headline = format!(
                "Invalid vector between schedules, {}.{} on {} reads {} on {}",
                block.name,
                argument.name,
                name(transition.consumer),
                draft.link_word(link),
                name(transition.producer),
            );
            let place = block.input(argument).and_then(|input| input.node.span);
            diagnostics.push(block.origin.graph.error(place, SCHEDULE, headline));
        }
    }
}
