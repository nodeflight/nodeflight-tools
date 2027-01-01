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

//! Stages of the netlist and the blocks of each.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::design::{Design, Link, ScheduleId, Slot};
use super::device::{Definition, Internal};
use super::flatten::{Flat, WireNode};
use crate::catalog::Direction;
use crate::diagnostic::{Detail, Diagnostic};
use crate::model::{At, HierarchicalName, LoadedProject, Name};
use crate::reader::STAGE;

/// Index of a stage, in the order of loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct StageId(pub(super) usize);

/// Stages of a project, at least one.
pub(super) struct Stages<'p> {
    /// Without `stage` nodes the name of the project.
    names: Vec<&'p At<Name>>,
    /// Stages of the blocks of the top graph that an `include` names.
    included: BTreeMap<&'p str, StageId>,
}

impl<'p> Stages<'p> {
    pub(super) fn read(project: &'p LoadedProject) -> Self {
        let content = project.project().content();
        let stages = &content.output.stages;
        let mut names: Vec<_> = stages.iter().map(|stage| &stage.name).collect();
        if names.is_empty() {
            names.push(&content.name);
        }
        let mut included = BTreeMap::new();
        for (index, stage) in stages.iter().enumerate() {
            for block in stage.include.iter().flat_map(|include| &include.blocks) {
                // A second `include` of a block is an error.
                let stage = included.entry(block.value.as_str());
                stage.or_insert(StageId(index));
            }
        }
        Self { names, included }
    }

    /// Returns the stages with their names.
    pub(super) fn iter(&self) -> impl Iterator<Item = (StageId, &'p At<Name>)> {
        let names = self.names.iter().enumerate();
        names.map(|(index, name)| (StageId(index), *name))
    }

    pub(super) fn name(&self, id: StageId) -> &'p Name {
        &self.names[id.0].value
    }

    /// Returns the stage of a block: the one of the block of the top graph
    /// that is or holds it.
    pub(super) fn of(&self, block: &HierarchicalName) -> StageId {
        let top = block.split('/').next().unwrap_or(block);
        self.included.get(top).copied().unwrap_or(StageId(0))
    }

    /// Returns the stage of the source of each schedule; `None` for a schedule
    /// without one.
    pub(super) fn of_schedules<'q, A: Slot<'q>>(
        &self,
        design: &Design<'q, A>,
    ) -> Vec<Option<StageId>> {
        let mut stages = vec![None; design.schedules.len()];
        for block in &design.blocks {
            for (_, ScheduleId(schedule)) in block.schedules(Direction::Out) {
                stages[schedule].get_or_insert(self.of(&block.name));
            }
        }
        stages
    }

    /// Checks the names against the `/int` files of the catalog, and the
    /// blocks against the top graph.
    pub(super) fn check_names(
        &self,
        project: &LoadedProject,
        internal: &Internal<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let file = project.project();
        for name in &self.names {
            if internal
                .definition(Definition::Stage, &name.value)
                .is_some()
            {
                let headline = format!("Duplicate stage {}", name.value);
                diagnostics.push(file.error(name.span, STAGE, headline));
            }
        }
        let stages = file.content().output.stages.iter();
        let includes = stages.filter_map(|stage| stage.include.as_ref());
        for block in includes.flat_map(|include| &include.blocks) {
            let name = &block.value;
            if project.top().content().blocks.get(name).is_none() {
                let headline = format!("Unknown block {name}");
                diagnostics.push(file.error(block.span, STAGE, headline));
            }
        }
    }

    /// Checks that a block reads and uses what its stage or an earlier one
    /// defines.
    pub(super) fn check_order(
        &self,
        project: &LoadedProject,
        flat: &Flat<'_, '_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if self.names.len() == 1 {
            return;
        }
        let draft = &flat.draft;
        let schedules = self.of_schedules(draft);
        let confines = project.catalog().modules.confines_stages();
        // Stages divide the blocks of the top graph, so a wire between two of
        // them passes through it.
        let mut error = |span, headline| {
            diagnostics.push(Diagnostic {
                detail: Detail::StageOrder,
                ..project.top().error(span, STAGE, headline)
            });
        };
        for block in &draft.blocks {
            let own = self.of(&block.name);
            for (operand, link) in block.links() {
                let Link::Output { block: driver, .. } = link else {
                    continue;
                };
                let stage = self.of(&draft.block(driver).name);
                if stage > own
                    && let Some(input) = flat.top_input(block, operand)
                {
                    let from = WireNode::Input(input).source(project.top().content());
                    let headline = format!(
                        "Invalid read of {from} in stage {}, defined in later stage {}",
                        self.name(own),
                        self.name(stage)
                    );
                    error(input.node.span, headline);
                }
            }
            // The blocks are in one graph, so those of two stages are in the top graph.
            for (argument, named) in block.named() {
                let named = draft.block(named);
                let stage = self.of(&named.name);
                let place = match stage.cmp(&own) {
                    Ordering::Greater => "later",
                    Ordering::Less => "earlier",
                    Ordering::Equal => continue,
                };
                let headline = format!(
                    "Invalid use of block {} in stage {}, defined in {place} stage {}",
                    named.name,
                    self.name(own),
                    self.name(stage)
                );
                error(block.argument_span(argument), headline);
            }
            for (argument, schedule) in block.schedules(Direction::In) {
                let Some(stage) = schedules[schedule.0] else {
                    continue;
                };
                let place = match stage.cmp(&own) {
                    Ordering::Greater => "later",
                    // The task of a schedule reaches only the memory of its own stage.
                    Ordering::Less if confines && !argument.kind.takes_any_stage() => "earlier",
                    Ordering::Less | Ordering::Equal => continue,
                };
                let headline = format!(
                    "Invalid use of schedule {} in stage {}, defined in {place} stage {}",
                    draft.schedule(schedule).name.value,
                    self.name(own),
                    self.name(stage)
                );
                error(flat.top_schedule(block, argument), headline);
            }
        }
    }
}
