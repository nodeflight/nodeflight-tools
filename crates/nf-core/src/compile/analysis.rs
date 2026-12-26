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

//! What the compiler finds out about a project that may not compile yet, for
//! tools that show or write projects.

use std::collections::BTreeMap;

use super::design::{Argument, Design, Draft};
use super::device::Internal;
use super::{draft, order, quantity, timing};
use crate::catalog::{Direction, Quantity};
use crate::model::{HierarchicalName, LoadedProject, Name, ParamKind, QuantityText};

/// Values of a project that no file stores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Computed {
    /// Rate in Hz, as in the output, of the schedules whose rate is known.
    pub rates: BTreeMap<Name, String>,
    /// Quantities of the inputs that read a number, by block and argument. An
    /// input whose quantity the wires leave open is not there.
    pub quantities: BTreeMap<(HierarchicalName, String), Quantity>,
    /// Place of each block among those of its schedule. Empty when a block
    /// cannot be resolved.
    pub places: BTreeMap<HierarchicalName, Placement>,
}

/// Place of a block in the execution order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub schedule: Name,
    /// Counts from 1.
    pub place: usize,
}

/// Computes what is known of a project, which may have errors.
pub fn computed(project: &LoadedProject) -> Computed {
    let internal = Internal::read(project.catalog());
    let (_, draft) = draft(project, &internal, &mut Vec::new());
    let mut rates = BTreeMap::new();
    for block in &draft.blocks {
        for (_, schedule) in block.schedules(Direction::Out) {
            if let Some(rate) = timing::rate(block) {
                let name = draft.schedule(schedule).name.value.clone();
                rates.insert(name, rate.to_string());
            }
        }
    }
    let quantities = quantity::of_inputs(&draft, &project.catalog().units);
    let quantities = quantities
        .into_iter()
        .filter_map(|(block, argument, quantity)| {
            let block = draft.block(block).name.clone();
            Some(((block, argument.name.clone()), quantity?))
        });
    Computed {
        rates,
        quantities: quantities.collect(),
        places: places(project, draft).unwrap_or_default(),
    }
}

fn places(
    project: &LoadedProject,
    draft: Draft<'_>,
) -> Option<BTreeMap<HierarchicalName, Placement>> {
    let design = complete(project, draft)?;
    let mut places = BTreeMap::new();
    for group in order::order(&design).groups {
        for (index, block) in group.blocks.iter().enumerate() {
            let placement = Placement {
                schedule: design.schedule(group.schedule).name.value.clone(),
                place: index + 1,
            };
            places.insert(design.block(*block).name.clone(), placement);
        }
    }
    Some(places)
}

/// Returns the design of a project whose blocks are all resolved.
fn complete<'p>(project: &LoadedProject, draft: Draft<'p>) -> Option<Design<'p, Argument<'p>>> {
    // A block with an unknown module is not part of the draft.
    if draft.blocks.len() < project.top().content().blocks.len() {
        return None;
    }
    draft.complete()
}

/// Returns a quantity for every param of the top graph that is a number, by
/// name: the one of the inputs that read it, whatever its declaration says.
///
/// A quantity that the inputs leave open is `1` where that is possible. Of
/// inputs that disagree, a part counts.
pub fn param_quantities(project: &LoadedProject) -> BTreeMap<HierarchicalName, QuantityText> {
    let internal = Internal::read(project.catalog());
    let (_, draft) = draft(project, &internal, &mut Vec::new());
    let quantities = quantity::infer(&draft);
    let params = draft.params.iter().zip(quantities);
    let numbers = params.filter(|(param, _)| !matches!(param.kind(), ParamKind::Bool { .. }));
    let texts = numbers.filter_map(|(param, quantity)| {
        Some((
            param.name.clone(),
            QuantityText::new(&quantity.to_string())?,
        ))
    });
    texts.collect()
}

/// Returns the blocks in the order of their `mod` lines, or `None` for a
/// project whose blocks cannot be resolved.
///
/// The quantities do not matter: a project whose only errors are quantity
/// errors has an order.
pub fn execution_order(project: &LoadedProject) -> Option<Vec<HierarchicalName>> {
    let internal = Internal::read(project.catalog());
    let (_, draft) = draft(project, &internal, &mut Vec::new());
    let design = complete(project, draft)?;
    let execution = order::order(&design);
    let groups = execution.groups.iter().flat_map(|group| &group.blocks);
    let blocks = execution.unscheduled.iter().chain(groups);
    Some(blocks.map(|id| design.block(*id).name.clone()).collect())
}
