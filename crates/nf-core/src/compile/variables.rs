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

use super::flatten::Flat;
use super::graphs::Source;
use super::value::{self, Constant, INTEGERS};
use crate::catalog::{Factor, Units};
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{
    At, HierarchicalName, LoadedProject, NumericParam, Param, ParamKind, QuantityText,
};
use crate::reader::{RANGE, REFERENCE};

/// Gives the params the values of the variables files, and checks these.
pub(super) fn apply(
    project: &LoadedProject,
    flat: &mut Flat<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let params = flat.draft.params.iter().enumerate();
    let indices: BTreeMap<HierarchicalName, usize> = params
        .map(|(index, param)| (param.name.clone(), index))
        .collect();
    for file in project.variables() {
        for entry in &file.content().values {
            let name = &entry.name.value;
            let Some(index) = indices.get(name.as_str()) else {
                if !flat.may_have(name) {
                    diagnostics.push(file.diagnostic(
                        entry.name.span,
                        Severity::Warning,
                        "variables warning",
                        format!("Unknown parameter {name}"),
                    ));
                }
                continue;
            };
            let param = &mut flat.draft.params[*index];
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
}

/// Returns whether no value is valid, which is an error of the declaration.
pub(super) fn has_empty_range(kind: &ParamKind) -> bool {
    match kind {
        ParamKind::Float(param) => param.bounds().is_empty(),
        ParamKind::Int(param) => param.bounds().is_empty(),
        ParamKind::Bool { .. } => false,
    }
}

/// Returns the default of a declaration.
pub(super) fn default(kind: &ParamKind) -> Constant {
    match kind {
        ParamKind::Float(param) => Constant::Float(param.default.value.get()),
        ParamKind::Int(param) => Constant::Int(param.default.value),
        ParamKind::Bool { default } => Constant::Bool(default.value),
    }
}

/// Checks that the numbers of a declaration have a spelling in a netlist. The
/// rules of the graph file cover the rest.
pub(super) fn declaration(source: Source<'_>, param: &Param, diagnostics: &mut Vec<Diagnostic>) {
    let ParamKind::Int(NumericParam {
        default, limits, ..
    }) = &param.kind
    else {
        return;
    };
    let limits = limits.iter().flat_map(|limits| [&limits.min, &limits.max]);
    for number in [default].into_iter().chain(limits) {
        if !INTEGERS.contains(number.value) {
            let name = &param.name.value;
            let headline = format!("Invalid value {} of {name}, range {INTEGERS}", number.value);
            diagnostics.push(source.error(number.span, RANGE, headline));
        }
    }
}

/// Checks that the quantities of the params and inports of a graph name
/// quantities of the catalog.
pub(super) fn quantity_names(source: Source<'_>, units: &Units, diagnostics: &mut Vec<Diagnostic>) {
    let graph = source.content();
    let params = graph.params.iter().filter_map(|item| quantity(&item.kind));
    let inports = graph
        .inports
        .iter()
        .filter_map(|port| port.quantity.as_ref());
    for quantity in params.chain(inports) {
        for (factor, _) in quantity.value.quantity().powers() {
            if let Factor::Named(name) = factor
                && units.get(name).is_none()
            {
                let headline = format!("Unknown quantity {name}");
                diagnostics.push(source.error(quantity.span, REFERENCE, headline));
            }
        }
    }
}

/// Returns the quantity of a param; `None` for a bool.
pub(super) fn quantity(kind: &ParamKind) -> Option<&At<QuantityText>> {
    match kind {
        ParamKind::Float(param) => Some(param.quantity.text()),
        ParamKind::Int(param) => Some(&param.quantity),
        ParamKind::Bool { .. } => None,
    }
}
