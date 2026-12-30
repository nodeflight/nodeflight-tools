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

use egui_flowgraph_geom::CanConnect;
use nf_core::compile::{Mismatch, WireTarget, Wiring};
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

/// End of a wire that reads a value, as the diagram has it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Reader(WireTarget),
    Label(Name),
}

/// End that the last question was about, with every port that it goes with.
#[derive(Debug)]
struct Held {
    replaced: Option<Target>,
    end: End,
}

#[derive(Debug)]
enum End {
    Source {
        source: WireReference,
        targets: BTreeSet<Target>,
        /// Target of the first question. Another source for it tells that a drag
        /// holds the target.
        first: Target,
    },
    Target {
        target: Target,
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

    /// Tells whether a wire from `source` to `target` adds no error, adds one, or is none
    /// that the file has. It replaces the wire that the target has now, and `replaced`,
    /// whose end a drag moves.
    ///
    /// A wire from an output or an inport to an input, an outport or a label is in the
    /// format, whatever the compiler reports about it. A tag feeds no label.
    ///
    /// Every wire fits a port of a block whose module or graph is not known. A wire to a
    /// label fits when all readers of the label can take it and its signal has no other label.
    pub fn can_connect(
        &self,
        source: WireId<'_>,
        target: WireId<'_>,
        replaced: Option<WireId<'_>>,
    ) -> CanConnect {
        let Some((source, target)) = reference(source).zip(self::target(target)) else {
            return CanConnect::No;
        };
        let replaced = replaced.and_then(self::target);
        let wiring = &self.wiring;
        let freed = replaced.as_ref().map_or(&[][..], |end| self.readers(end));
        let is_tag = matches!(
            &source,
            WireReference::Output { block, .. } if wiring.label_readers(block).is_some()
        );
        let is_known = match &target {
            Target::Reader(reader) => wiring.all_targets().contains(reader),
            Target::Label(_) if is_tag => return CanConnect::No,
            Target::Label(name) => wiring.label_readers(name).is_some(),
        };
        if self.named(&source, &target, replaced.as_ref()).is_some() {
            return CanConnect::Mismatch;
        }
        if !wiring.all_sources().contains(&source) || !is_known {
            return CanConnect::Yes;
        }

        // A panic leaves no partial value.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let last = held.take().filter(|held| held.replaced == replaced);
        let end = match last.map(|held| held.end) {
            Some(end) if end.has(&source, &target) => end,
            Some(End::Source { first, .. }) if first == target => End::Target {
                sources: match &target {
                    Target::Reader(reader) => wiring.sources(reader, freed),
                    Target::Label(name) => wiring.label_sources(name, freed),
                },
                target: target.clone(),
            },
            _ => {
                let readers = wiring.targets(&source, freed).into_iter();
                let labels = wiring.labels(&source, freed).into_iter();
                let targets = readers.map(Target::Reader);
                End::Source {
                    targets: targets.chain(labels.map(Target::Label)).collect(),
                    source: source.clone(),
                    first: target.clone(),
                }
            }
        };
        let fits = match &end {
            End::Source { targets, .. } => targets.contains(&target),
            End::Target { sources, .. } => sources.contains(&source),
        };
        *held = Some(Held { replaced, end });
        if fits {
            CanConnect::Yes
        } else {
            CanConnect::Mismatch
        }
    }

    /// Returns the rule that a [mismatch](CanConnect::Mismatch) breaks, for the arguments
    /// of [`can_connect`](Self::can_connect).
    ///
    /// Each call solves the equations of the graph once, so it is for one port and not for
    /// each.
    pub fn mismatch(
        &self,
        source: WireId<'_>,
        target: WireId<'_>,
        replaced: Option<WireId<'_>>,
    ) -> Option<Mismatch> {
        let (source, target) = reference(source).zip(self::target(target))?;
        let replaced = replaced.and_then(self::target);
        let freed = replaced.as_ref().map_or(&[][..], |end| self.readers(end));
        if let Some(label) = self.named(&source, &target, replaced.as_ref()) {
            return Some(Mismatch::Named(label.clone()));
        }
        self.wiring.mismatch(&source, self.readers(&target), freed)
    }

    /// Returns the label that keeps the signal of `source` from the label `target`. One
    /// that loses its wire by the drag does not.
    fn named(
        &self,
        source: &WireReference,
        target: &Target,
        replaced: Option<&Target>,
    ) -> Option<&Name> {
        let holder = match target {
            Target::Label(_) => self.wiring.label_from(source)?,
            Target::Reader(_) => return None,
        };
        let is_holder = |end: &Target| matches!(end, Target::Label(name) if name == holder);
        (!is_holder(target) && !replaced.is_some_and(is_holder)).then_some(holder)
    }

    /// Returns the inputs and the outports that get their value by an end.
    fn readers<'a>(&'a self, end: &'a Target) -> &'a [WireTarget] {
        match end {
            Target::Reader(reader) => std::slice::from_ref(reader),
            Target::Label(name) => self.wiring.label_readers(name).unwrap_or_default(),
        }
    }
}

impl End {
    /// Returns whether the ports of this end answer a question.
    fn has(&self, source: &WireReference, target: &Target) -> bool {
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

fn target(end: WireId<'_>) -> Option<Target> {
    let PortId::Input(input) = end.port else {
        return None;
    };
    match end.block {
        NodeId::Outport(name) => Some(Target::Reader(WireTarget::Outport(Name::new(name)?))),
        NodeId::Block(block) => Some(Target::Reader(WireTarget::Input {
            block: Name::new(block)?,
            input: Name::new(input)?,
        })),
        NodeId::Label(name) => Some(Target::Label(Name::new(name)?)),
        NodeId::Note(_) | NodeId::Inport(_) | NodeId::Tag { .. } => None,
    }
}
