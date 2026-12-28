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

//! Removal of the binding of a param without a change of its value.
//!
//! A bound param of an instance follows a param of the graph that holds the instance.
//! Without the binding it is a param of the project of its own, with its own default.

use nf_core::model::{BlockKind, Name};

use crate::command::Command;
use crate::copy::values::{UnsetReason, UnsetValue, is_equal, misfit, told};
use crate::revision::Revisions;
use crate::snapshot::Snapshot;

/// Batch that removes a binding and keeps the effective values.
#[derive(Debug, Clone, PartialEq)]
pub struct Unbinding {
    pub commands: Vec<Command>,
    /// Revisions of the files that the values depend on.
    pub revisions: Revisions,
    /// Values that the params lose.
    pub unset: Vec<UnsetValue>,
}

/// Param of an instance whose value differs without the binding.
struct Unbound {
    name: String,
    /// Value with the binding, for a message.
    value: String,
    /// Command that keeps the value.
    kept: Result<Command, UnsetReason>,
}

impl Snapshot {
    /// Returns the batch that removes the binding of `param` of an instance in the graph
    /// at `path`. Each instance of this graph has a value of its own.
    pub fn unbind(&self, path: &str, block: &Name, param: &Name) -> Unbinding {
        let mut revisions = self.revisions(path);
        revisions.extend(self.value_sources(path));
        let mut unbinding = Unbinding {
            commands: vec![Command::UnbindParam {
                graph: path.to_owned(),
                block: block.clone(),
                param: param.clone(),
            }],
            revisions,
            unset: Vec::new(),
        };
        // The command refuses what is not known.
        for unbound in self.unbound(path, block, param).unwrap_or_default() {
            let Unbound { name, value, kept } = unbound;
            match kept {
                Ok(command) => unbinding.commands.push(command),
                Err(reason) => unbinding.unset.push(UnsetValue {
                    name,
                    value,
                    reason,
                }),
            }
        }
        unbinding
    }

    /// Returns the params that lose their value with the binding; `None` when the param
    /// or its source is not known.
    fn unbound(&self, path: &str, block: &str, param: &str) -> Option<Vec<Unbound>> {
        let (_, graph) = self.graph(path)?;
        let BlockKind::Graph { bindings, .. } = &graph.blocks.get(block)?.kind else {
            return None;
        };
        let from = &bindings.get(param)?.from.value;
        let (_, target) = self.graph(self.target(path, block)?)?;
        let declared = &target.params.get(param)?.kind;
        let instances = self.instances(path);
        if instances.is_empty() {
            let value = graph.params.get(from)?.kind.default_value();
            let is_lost = !is_equal(&value, &declared.default_value());
            let lost = is_lost.then(|| Unbound {
                name: format!("{block}/{param}"),
                value: told(declared, &value),
                kept: Err(UnsetReason::NoInstance),
            });
            return Some(lost.into_iter().collect());
        }
        let values = instances.iter().filter_map(|instance| {
            let source = self.project_param(instance.trim_end_matches('/'), from)?;
            let value = self.effective(&source)?;
            let name = format!("{instance}{block}/{param}");
            // A variables file can still have a value from before the binding.
            let after = self.value(&name).map(|(_, value)| value.clone());
            let after = after.unwrap_or_else(|| declared.default_value());
            if is_equal(&value, &after) {
                return None;
            }
            let kept = match misfit(declared, &value) {
                Some(reason) => Err(reason),
                None => self.set(&name, &value),
            };
            Some(Unbound {
                name,
                value: told(declared, &value),
                kept,
            })
        });
        Some(values.collect())
    }
}
