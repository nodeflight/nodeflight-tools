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

//! Quantities of the wires: one assignment of quantities to all quantity
//! variables makes the two ends of every wire equal.
//!
//! Each wire is an equation between two products of powers. The equations are
//! solved one by one, in the order of the wires, for integer exponents: a
//! solved variable is replaced everywhere by its value, a product of variables
//! that are not solved. The first equation without a solution is the error.

use std::collections::BTreeMap;

use super::design::{Block, BlockId, Draft, Link, ParamId};
use super::variables;
use crate::catalog::{Argument, ArgumentKind, Factor, Quantity, Units};
use crate::diagnostic::Diagnostic;
use crate::model::{HierarchicalName, LoadedProject, Source};
use crate::reader::QUANTITY;

/// Variable of the project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Variable {
    /// Of the arguments and outputs of a block.
    Block(BlockId, char),
    /// Of the interface and the params of an instance of a graph; `None` is
    /// the top graph.
    Instance(Option<HierarchicalName>, char),
    /// Quantity of a param, for [`infer`].
    Param(ParamId),
    /// Helper of the solver, by number.
    Helper(usize),
}

/// Base of a power. Variables sort before quantities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Base {
    Variable(Variable),
    Named(String),
}

/// Product of powers, without exponents of 0. The empty product is 1.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Product(BTreeMap<Base, i64>);

/// Assignment of values to variables.
#[derive(Debug, Clone, Default)]
struct Assignment {
    /// Values hold no solved variable.
    solved: BTreeMap<Variable, Product>,
    helpers: usize,
}

/// Exponent that `i64` does not hold.
struct Overflow;

impl Product {
    fn new(quantity: &Quantity, variable: impl Fn(char) -> Variable) -> Self {
        let powers = quantity.powers().map(|(factor, power)| {
            let base = match factor {
                Factor::Variable(letter) => Base::Variable(variable(*letter)),
                Factor::Named(name) => Base::Named(name.clone()),
            };
            (base, i64::from(power))
        });
        Self(powers.collect())
    }

    /// Multiplies by `other` to the power `exponent`.
    fn multiply(&mut self, other: &Self, exponent: i64) -> Result<(), Overflow> {
        for (base, power) in &other.0 {
            let added = power.checked_mul(exponent).ok_or(Overflow)?;
            let own = self.0.get(base).copied().unwrap_or_default();
            let sum = own.checked_add(added).ok_or(Overflow)?;
            if sum == 0 {
                self.0.remove(base);
            } else {
                self.0.insert(base.clone(), sum);
            }
        }
        Ok(())
    }

    /// Returns the quantity; `None` when a variable is left, or an exponent
    /// exceeds the ones of a quantity.
    fn quantity(&self) -> Option<Quantity> {
        let powers = self.0.iter().map(|(base, power)| match base {
            Base::Named(name) => Some((Factor::Named(name.clone()), i32::try_from(*power).ok()?)),
            Base::Variable(_) => None,
        });
        powers.collect()
    }

    /// Replaces a variable by its value.
    fn substitute(&mut self, variable: &Variable, value: &Self) -> Result<(), Overflow> {
        match self.0.remove(&Base::Variable(variable.clone())) {
            Some(power) => self.multiply(value, power),
            None => Ok(()),
        }
    }

    /// Returns the variables with their exponents.
    fn variables(&self) -> impl Iterator<Item = (&Variable, i64)> {
        self.0.iter().filter_map(|(base, power)| match base {
            Base::Variable(variable) => Some((variable, *power)),
            Base::Named(_) => None,
        })
    }
}

impl Assignment {
    /// Extends the assignment so that `product` is 1. Returns whether that is
    /// possible.
    fn unify(&mut self, mut product: Product) -> Result<bool, Overflow> {
        let variables: Vec<_> = product.variables().map(|(v, _)| v.clone()).collect();
        for variable in variables {
            if let Some(value) = self.solved.get(&variable) {
                product.substitute(&variable, value)?;
            }
        }
        // Each round solves the variable with the smallest exponent n. Its
        // value takes the part of the other exponents that n divides; the rest
        // is left to a helper, so the exponents of the next round are smaller
        // than n.
        loop {
            let smallest = product.variables().min_by_key(|(_, n)| n.unsigned_abs());
            let Some((variable, n)) = smallest else {
                return Ok(product.0.is_empty());
            };
            let variable = variable.clone();
            let mut value = Product::default();
            let mut is_exact = true;
            let mut has_other_variable = false;
            for (base, power) in &product.0 {
                if *base == Base::Variable(variable.clone()) {
                    continue;
                }
                let quotient = power.checked_div(n).ok_or(Overflow)?;
                if quotient != 0 {
                    let negated = quotient.checked_neg().ok_or(Overflow)?;
                    value.0.insert(base.clone(), negated);
                }
                if power.checked_rem(n) != Some(0) {
                    is_exact = false;
                    has_other_variable |= matches!(base, Base::Variable(_));
                }
            }
            if !is_exact {
                if !has_other_variable {
                    // x*x = time has no solution.
                    return Ok(false);
                }
                let helper = Variable::Helper(self.helpers);
                self.helpers += 1;
                value.0.insert(Base::Variable(helper), 1);
            }
            for solved in self.solved.values_mut() {
                solved.substitute(&variable, &value)?;
            }
            product.substitute(&variable, &value)?;
            self.solved.insert(variable, value);
        }
    }

    /// Extends the assignment as [`unify`](Self::unify) does, or leaves it
    /// unchanged when that is not possible.
    fn try_unify(&mut self, product: Product) -> bool {
        let before = self.clone();
        let is_solved = matches!(self.unify(product), Ok(true));
        if !is_solved {
            *self = before;
        }
        is_solved
    }

    /// Returns the value of a variable.
    fn value(&self, variable: &Variable) -> Product {
        let own = || Product(BTreeMap::from([(Base::Variable(variable.clone()), 1)]));
        self.solved.get(variable).cloned().unwrap_or_else(own)
    }
}

/// Finds a quantity for each param from the inputs that read it, whatever its
/// declaration says. The result has one entry per param of the draft.
///
/// The wires between blocks count before those of params, and a wire that
/// leaves no assignment is left out. A quantity that the wires leave open is
/// 1 where that is possible, for the params in their order.
pub(super) fn infer(draft: &Draft<'_>) -> Vec<Quantity> {
    let mut wires = Vec::new();
    let mut readers = Vec::new();
    for (id, block) in draft.blocks() {
        for (argument, link) in block.links() {
            let ArgumentKind::Link { signal, .. } = &argument.kind else {
                continue;
            };
            let Some(expected) = signal.quantity() else {
                continue;
            };
            let expected = Product::new(expected, |letter| Variable::Block(id, letter));
            match link {
                Link::Output { block, output } => {
                    let signal = &draft.block(block).module.outputs[output].signal;
                    if let Some(found) = signal.quantity() {
                        let found = Product::new(found, |letter| Variable::Block(block, letter));
                        wires.push((expected, found));
                    }
                }
                Link::Param(param) => {
                    let found = Assignment::default().value(&Variable::Param(param));
                    readers.push((expected, found));
                }
            }
        }
    }
    let mut assignment = Assignment::default();
    for (mut equation, found) in wires.into_iter().chain(readers) {
        if equation.multiply(&found, -1).is_ok() {
            assignment.try_unify(equation);
        }
    }
    let params = (0..draft.params.len()).map(|param| {
        let param = Variable::Param(ParamId(param));
        if !assignment.try_unify(assignment.value(&param)) {
            // Such as `time*x*x`: without its variables, the quantity stays.
            while let Some((variable, _)) = assignment.value(&param).variables().next() {
                let variable = assignment.value(&variable.clone());
                if !assignment.try_unify(variable) {
                    break;
                }
            }
        }
        assignment.value(&param).quantity().unwrap_or_default()
    });
    params.collect()
}

/// Wires that [`of_inputs`] leaves out before it stops. A project with more
/// contradictions has no useful quantities.
const MAX_CONFLICTS: usize = 8;

/// Finds the quantity of each input that reads a number, in the order of the
/// blocks and their arguments; `None` for one that the wires leave open. A
/// wire that leaves no assignment does not count.
pub(super) fn of_inputs<'p>(
    draft: &Draft<'p>,
    units: &Units,
) -> Vec<(BlockId, &'p Argument, Option<Quantity>)> {
    let mut inputs = Vec::new();
    for (id, block) in draft.blocks() {
        for (argument, link) in block.links() {
            if let ArgumentKind::Link { signal, .. } = &argument.kind
                && let Some(expected) = signal.quantity()
            {
                let expected = Product::new(expected, |letter| Variable::Block(id, letter));
                let equation = source(draft, link, units).and_then(|(_, found)| {
                    let mut equation = expected.clone();
                    equation.multiply(&found, -1).is_ok().then_some(equation)
                });
                inputs.push((id, argument, expected, equation));
            }
        }
    }
    let mut conflicts = Vec::new();
    let assignment = loop {
        let mut assignment = Assignment::default();
        let conflict = inputs.iter().enumerate().position(|(index, input)| {
            let equation = input.3.clone().filter(|_| !conflicts.contains(&index));
            equation.is_some_and(|equation| !matches!(assignment.unify(equation), Ok(true)))
        });
        // The failed wire may have left a part of its equation.
        match conflict {
            None => break assignment,
            Some(_) if conflicts.len() == MAX_CONFLICTS => break Assignment::default(),
            Some(index) => conflicts.push(index),
        }
    };
    let solved = |mut product: Product| {
        let variables: Vec<_> = product.variables().map(|(v, _)| v.clone()).collect();
        for variable in variables {
            let value = assignment.solved.get(&variable);
            if let Some(value) = value {
                product.substitute(&variable, value).ok()?;
            }
        }
        product.quantity()
    };
    let inputs = inputs.into_iter();
    inputs
        .map(|(id, argument, expected, _)| (id, argument, solved(expected)))
        .collect()
}

/// Checks the quantities of all inputs. Reports the first one that leaves no
/// assignment.
pub(super) fn check(project: &LoadedProject, draft: &Draft<'_>, diagnostics: &mut Vec<Diagnostic>) {
    let units = &project.catalog().units;
    let mut assignment = Assignment::default();
    for (id, block) in draft.blocks() {
        for (argument, link) in block.links() {
            let ArgumentKind::Link { signal, .. } = &argument.kind else {
                continue;
            };
            let Some(expected) = signal.quantity() else {
                continue;
            };
            let Some((found, product)) = source(draft, link, units) else {
                continue;
            };
            let mut equation = Product::new(expected, |letter| Variable::Block(id, letter));
            let result = equation.multiply(&product, -1);
            if !matches!(result.and_then(|()| assignment.unify(equation)), Ok(true)) {
                diagnostics.push(mismatch(block, argument, expected, &found));
                return;
            }
        }
    }
}

/// Returns the quantity of what an input reads, as declared and with the
/// quantity variables of the project; `None` when it has none or an unknown
/// one.
fn source(draft: &Draft<'_>, link: Link, units: &Units) -> Option<(Quantity, Product)> {
    match link {
        Link::Output { block: id, output } => {
            let quantity = draft.block(id).module.outputs[output].signal.quantity()?;
            let product = Product::new(quantity, |letter| Variable::Block(id, letter));
            Some((quantity.clone(), product))
        }
        Link::Param(id) => {
            let param = draft.param(id);
            let quantity = variables::quantity(param.kind())?.value.quantity();
            let is_known = |factor: &Factor| match factor {
                Factor::Named(name) => units.get(name).is_some(),
                Factor::Variable(_) => true,
            };
            if !quantity.powers().all(|(factor, _)| is_known(factor)) {
                return None;
            }
            let instance = &param.origin.instance;
            let variable = |letter| Variable::Instance(instance.clone(), letter);
            let product = Product::new(&quantity, variable);
            Some((quantity, product))
        }
    }
}

fn mismatch<A>(
    block: &Block<'_, A>,
    argument: &Argument,
    expected: &Quantity,
    found: &Quantity,
) -> Diagnostic {
    let (span, source) = match block.input(argument).map(|input| &input.source) {
        Some(Source::Wire { from, .. }) => (from.span, from.value.to_string()),
        Some(Source::Param(param)) => (param.span, param.value.to_string()),
        None => (block.item.node.span, String::new()),
    };
    let name = &argument.name;
    let headline = format!("Expected {expected} for {name}, found {found} of {source}");
    block.origin.graph.error(span, QUANTITY, headline)
}

#[cfg(test)]
mod tests {
    use super::{Assignment, BlockId, Product, Variable};
    use crate::catalog::Quantity;

    /// Adds equations between expressions, whose variables are shared.
    /// Returns the index of the first one without a solution.
    fn first_error(equations: &[(&str, &str)]) -> Option<usize> {
        let mut assignment = Assignment::default();
        let product = |text: &str| {
            let quantity = Quantity::parse(text).expect("expression is valid");
            Product::new(&quantity, |letter| Variable::Block(BlockId(0), letter))
        };
        equations.iter().position(|(left, right)| {
            let mut equation = product(left);
            let result = equation.multiply(&product(right), -1);
            !matches!(result.and_then(|()| assignment.unify(equation)), Ok(true))
        })
    }

    #[test]
    fn equations_have_integer_solutions() {
        for equations in [
            &[("x", "time"), ("x*y", "1"), ("y", "1/time")][..],
            &[("x", "y"), ("y", "z"), ("z", "time"), ("x", "time")],
            &[("x*x", "time*time"), ("x", "time")],
            // Exponents without a common factor: x = time, y = 1/time.
            &[("x*x*y*y*y", "1/time"), ("x*y", "1")],
            &[("x*x", "y*y*y"), ("y", "time*time")],
            &[("x", "x*y"), ("y", "1")],
        ] {
            assert_eq!(first_error(equations), None, "{equations:?}");
        }
    }

    #[test]
    fn the_first_equation_without_solution_is_found() {
        for (equations, expected) in [
            (&[("time", "angle")][..], 0),
            (&[("x", "time"), ("y", "x"), ("y", "angle")], 2),
            (&[("x*x", "time")], 0),
            (&[("x*x", "y*y*y"), ("y", "time")], 1),
            (&[("x", "x*time")], 0),
            (&[("x*x*x*x", "y*y*time")], 0),
        ] {
            assert_eq!(first_error(equations), Some(expected), "{equations:?}");
        }
    }
}
