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

//! Check of new wires for an editor.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use nf_core::compile::{WireTarget, Wiring};
use nf_core::model::{Name, WireReference};

use crate::diagram::{NodeId, PortId, WireId};

/// Wires that a graph could have, by the types and quantities of the ports and
/// the other rules of the compiler.
///
/// A drag of a wire asks in every frame for each port at the other end. The
/// answers for the end that it holds are kept.
#[derive(Debug)]
pub struct Connections {
    wiring: Wiring,
    held: Mutex<Option<Held>>,
}

/// End that the last question was about, with every port that it goes with.
#[derive(Debug)]
struct Held {
    replaced: Option<WireTarget>,
    end: End,
}

#[derive(Debug)]
enum End {
    Source {
        source: WireReference,
        targets: BTreeSet<WireTarget>,
        /// Target of the first question. Another source for it tells that a drag
        /// holds the target.
        first: WireTarget,
    },
    Target {
        target: WireTarget,
        sources: BTreeSet<WireReference>,
    },
}

impl Connections {
    pub fn new(wiring: Wiring) -> Self {
        Self {
            wiring,
            held: Mutex::new(None),
        }
    }

    /// Returns whether a wire from `source` to `target` adds no error. It
    /// replaces the wire that the target has now, and `replaced`, whose end a
    /// drag moves.
    ///
    /// A port of a block whose module or graph is not known takes every wire. The
    /// wire of an outport does not move to another target, since the outport needs
    /// a source.
    pub fn can_connect(
        &self,
        source: WireId<'_>,
        target: WireId<'_>,
        replaced: Option<WireId<'_>>,
    ) -> bool {
        let is_moved_outport = replaced.is_some_and(|replaced| {
            matches!(replaced.block, NodeId::Outport(_)) && replaced != target
        });
        let ends = reference(source).zip(self::target(target));
        let Some((source, target)) = ends.filter(|_| !is_moved_outport) else {
            return false;
        };
        let wiring = &self.wiring;
        if !wiring.all_sources().contains(&source) || !wiring.all_targets().contains(&target) {
            return true;
        }
        let replaced = replaced.and_then(self::target);

        // A panic leaves no partial value.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let last = held.take().filter(|held| held.replaced == replaced);
        let end = match last.map(|held| held.end) {
            Some(end) if end.has(&source, &target) => end,
            Some(End::Source { first, .. }) if first == target => End::Target {
                sources: wiring.sources(&target, replaced.as_ref()),
                target: target.clone(),
            },
            _ => End::Source {
                targets: wiring.targets(&source, replaced.as_ref()),
                source: source.clone(),
                first: target.clone(),
            },
        };
        let is_allowed = match &end {
            End::Source { targets, .. } => targets.contains(&target),
            End::Target { sources, .. } => sources.contains(&source),
        };
        *held = Some(Held { replaced, end });
        is_allowed
    }
}

impl End {
    /// Returns whether the ports of this end answer a question.
    fn has(&self, source: &WireReference, target: &WireTarget) -> bool {
        match self {
            Self::Source { source: own, .. } => own == source,
            Self::Target { target: own, .. } => own == target,
        }
    }
}

/// Returns the reference that a wire from a port has in the file.
fn reference(end: WireId<'_>) -> Option<WireReference> {
    let PortId::Output(output) = end.port else {
        return None;
    };
    match end.block {
        NodeId::Inport(name) => Some(WireReference::Inport(Name::new(name)?)),
        NodeId::Block(block) | NodeId::Tag { label: block, .. } => Some(WireReference::Output {
            block: Name::new(block)?,
            output: Name::new(output)?,
        }),
        NodeId::Note(_) | NodeId::Label(_) | NodeId::Outport(_) => None,
    }
}

fn target(end: WireId<'_>) -> Option<WireTarget> {
    let PortId::Input(input) = end.port else {
        return None;
    };
    match end.block {
        NodeId::Outport(name) => Some(WireTarget::Outport(Name::new(name)?)),
        NodeId::Block(block) => Some(WireTarget::Input {
            block: Name::new(block)?,
            input: Name::new(input)?,
        }),
        // No check knows labels as the end of a wire.
        NodeId::Note(_) | NodeId::Inport(_) | NodeId::Label(_) | NodeId::Tag { .. } => None,
    }
}
