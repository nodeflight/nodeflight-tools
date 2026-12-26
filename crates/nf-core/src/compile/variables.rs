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

//! Params with their values: the last one of the variables files, else the
//! default.

use std::collections::BTreeMap;

use super::design::{Origin, Param};
use super::value::{self, Constant, INTEGERS};
use crate::catalog::{Factor, Units};
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{
    BlockKind, File, Graph, HierarchicalName, LoadedProject, NumericParam, ParamKind, QuantityText,
};
use crate::reader::{RANGE, REFERENCE};

/// Reads the params of the top graph, sorted by name, and checks the values of
/// the variables files.
pub(super) fn params<'p>(
    project: &'p LoadedProject,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<Param<'p>> {
    let top = project.top();
    let mut params: Vec<Param<'p>> = Vec::new();
    for item in &top.content().params {
        declaration(top, &item.kind, &item.name.value, diagnostics);
        quantity_names(top, &item.kind, &project.catalog().units, diagnostics);
        params.push(Param {
            name: HierarchicalName::from(item.name.value.clone()),
            origin: Origin {
                graph: top,
                instance: None,
            },
            item,
            value: default(&item.kind),
        });
    }
    params.sort_by(|a, b| a.name.cmp(&b.name));
    let indices: BTreeMap<HierarchicalName, usize> = params
        .iter()
        .enumerate()
        .map(|(index, param)| (param.name.clone(), index))
        .collect();

    for file in project.variables() {
        for entry in &file.content().values {
            let name = &entry.name.value;
            let Some(index) = indices.get(name.as_str()) else {
                if !is_in_instance(top.content(), name) {
                    diagnostics.push(file.diagnostic(
                        entry.name.span,
                        Severity::Warning,
                        "variables warning",
                        format!("Unknown parameter {name}"),
                    ));
                }
                continue;
            };
            let param = &mut params[*index];
            if has_empty_range(param.kind()) {
                continue;
            }
            match value::param(name, param.kind(), &entry.value.value) {
                Ok(value) => param.value = value,
                Err(error) => {
                    diagnostics.push(file.error(entry.value.span, error.code, error.headline));
                }
            }
        }
    }
    params
}

/// Returns whether a name is below an instance of a graph, whose params are
/// not known: instances are not supported.
fn is_in_instance(top: &Graph, name: &HierarchicalName) -> bool {
    let first = name.split('/').next().unwrap_or_default();
    let block = top.blocks.get(first);
    block.is_some_and(|block| matches!(block.kind, BlockKind::Graph { .. }))
}

/// Returns whether no value is valid, which is an error of the declaration.
fn has_empty_range(kind: &ParamKind) -> bool {
    match kind {
        ParamKind::Float(param) => param.bounds().is_empty(),
        ParamKind::Int(param) => param.bounds().is_empty(),
        ParamKind::Bool { .. } => false,
    }
}

fn default(kind: &ParamKind) -> Constant {
    match kind {
        ParamKind::Float(param) => Constant::Float(param.default.value.get()),
        ParamKind::Int(param) => Constant::Int(param.default.value),
        ParamKind::Bool { default } => Constant::Bool(default.value),
    }
}

/// Checks that the numbers of a declaration have a spelling in a netlist. The
/// rules of the graph file cover the rest.
fn declaration(
    file: &File<Graph>,
    kind: &ParamKind,
    name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let ParamKind::Int(NumericParam {
        default, limits, ..
    }) = kind
    else {
        return;
    };
    let limits = limits.iter().flat_map(|limits| [&limits.min, &limits.max]);
    for number in [default].into_iter().chain(limits) {
        if !INTEGERS.contains(number.value) {
            let headline = format!("Invalid value {} of {name}, range {INTEGERS}", number.value);
            diagnostics.push(file.error(number.span, RANGE, headline));
        }
    }
}

/// Checks that the quantity of a param names quantities of the catalog.
fn quantity_names(
    file: &File<Graph>,
    kind: &ParamKind,
    units: &Units,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(quantity) = quantity(kind) else {
        return;
    };
    for (factor, _) in quantity.value.quantity().powers() {
        if let Factor::Named(name) = factor
            && units.get(name).is_none()
        {
            let headline = format!("Unknown quantity {name}");
            diagnostics.push(file.error(quantity.span, REFERENCE, headline));
        }
    }
}

/// Returns the quantity of a param; `None` for a bool.
pub(super) fn quantity(kind: &ParamKind) -> Option<&crate::model::At<QuantityText>> {
    match kind {
        ParamKind::Float(param) => Some(&param.quantity),
        ParamKind::Int(param) => Some(&param.quantity),
        ParamKind::Bool { .. } => None,
    }
}
