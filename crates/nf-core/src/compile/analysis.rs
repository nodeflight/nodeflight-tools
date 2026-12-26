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
//! tools that write projects.

use std::collections::BTreeMap;

use super::device::Internal;
use super::{draft, order, quantity};
use crate::model::{HierarchicalName, LoadedProject, ParamKind, QuantityText};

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
    // A block with an unknown module is not part of the draft.
    if draft.blocks.len() < project.top().content().blocks.len() {
        return None;
    }
    let design = draft.complete()?;
    let execution = order::order(&design);
    let groups = execution.groups.iter().flat_map(|group| &group.blocks);
    let blocks = execution.unscheduled.iter().chain(groups);
    Some(blocks.map(|id| design.block(*id).name.clone()).collect())
}
