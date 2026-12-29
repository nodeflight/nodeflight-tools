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
//!
//! The wires are those of the graphs, not of the netlist: a wire into an
//! instance ends at the inport, whose quantity the wires inside the instance
//! share. These come first, so a contradiction inside a graph is found there,
//! and one with the surroundings of an instance at the wire that leads to it.

use std::collections::{BTreeMap, BTreeSet};

use super::design::{BlockId, ParamId};
use super::flatten::{End, Flat, InstanceId, Wire, WireNode};
use super::variables;
use crate::catalog::{ArgumentKind, Factor, Quantity, Units};
use crate::diagnostic::Diagnostic;
use crate::model::{HierarchicalName, ParamKind};
use crate::reader::QUANTITY;

/// Variable of the project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Variable {
    /// Of the arguments and outputs of a block.
    Block(BlockId, char),
    /// Of the interface and the params of an instance of a graph.
    Instance(InstanceId, char),
    /// Quantity of an inport that declares none, by index in its graph.
    Inport(InstanceId, usize),
    /// Quantity of a param, for [`infer`].
    Param(ParamId),
    /// Structural type of an inport, by index in its graph, for
    /// [`wiring`](super::wiring).
    Type(InstanceId, usize),
    /// Helper of the solver, by number.
    Helper(usize),
}

/// Base of a power. Variables sort before quantities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Base {
    Variable(Variable),
    Named(String),
}

/// Product of powers, without exponents of 0. The empty product is 1.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Product(BTreeMap<Base, i64>);

/// Assignment of values to variables.
#[derive(Debug, Clone, Default)]
pub(super) struct Assignment {
    /// A value holds only variables that were not solved before its own, so a
    /// replacement ends and the last values can be taken back.
    solved: BTreeMap<Variable, Product>,
    /// Solved variables in their order.
    order: Vec<Variable>,
    helpers: usize,
}

/// State of an [`Assignment`], to go back to.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mark(usize);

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

    /// Returns a variable as a product.
    pub(super) fn of(variable: Variable) -> Self {
        Self(BTreeMap::from([(Base::Variable(variable), 1)]))
    }

    /// Returns the word as the only factor.
    pub(super) fn named(name: &str) -> Self {
        Self(BTreeMap::from([(Base::Named(name.to_owned()), 1)]))
    }

    /// Returns the product that is 1 when both have one value; `None` when an
    /// exponent exceeds its type.
    pub(super) fn ratio(mut self, other: &Self) -> Option<Self> {
        let result = self.multiply(other, -1);
        result.ok().map(|()| self)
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

    /// Writes the product with a letter per variable: the one of its
    /// declaration, or another one when it has none or shares it.
    fn shown(&self) -> String {
        let mut letters: BTreeSet<char> = BTreeSet::new();
        let powers = self.0.iter().map(|(base, power)| {
            let factor = match base {
                Base::Named(name) => Factor::Named(name.clone()),
                Base::Variable(variable) => {
                    let own = match variable {
                        Variable::Block(_, letter) | Variable::Instance(_, letter) => Some(*letter),
                        Variable::Inport(..)
                        | Variable::Param(_)
                        | Variable::Type(..)
                        | Variable::Helper(_) => None,
                    };
                    let mut choice = own.into_iter().chain("xyz".chars()).chain('a'..='w');
                    let letter = choice.find(|letter| !letters.contains(letter));
                    let letter = letter.unwrap_or('x');
                    letters.insert(letter);
                    Factor::Variable(letter)
                }
            };
            (factor, i32::try_from(*power).unwrap_or(i32::MAX))
        });
        powers.collect::<Quantity>().to_string()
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
    fn unify(&mut self, product: Product) -> Result<bool, Overflow> {
        let mut product = self.solve(product)?;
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
            product.substitute(&variable, &value)?;
            self.order.push(variable.clone());
            self.solved.insert(variable, value);
        }
    }

    /// Extends the assignment as [`unify`](Self::unify) does, or leaves it
    /// unchanged when that is not possible.
    pub(super) fn try_unify(&mut self, product: Product) -> bool {
        let mark = self.mark();
        let is_solved = matches!(self.unify(product), Ok(true));
        if !is_solved {
            self.reset(mark);
        }
        is_solved
    }

    /// Returns the present state for [`reset`](Self::reset).
    pub(super) fn mark(&self) -> Mark {
        Mark(self.order.len())
    }

    /// Takes back every equation since `mark`.
    pub(super) fn reset(&mut self, Mark(length): Mark) {
        for variable in self.order.drain(length..) {
            self.solved.remove(&variable);
        }
    }

    /// Replaces the solved variables of a product.
    fn solve(&self, mut product: Product) -> Result<Product, Overflow> {
        loop {
            let solved = |(variable, _)| self.solved.get_key_value(variable);
            let next = product.variables().find_map(solved);
            let Some((variable, value)) = next else {
                return Ok(product);
            };
            product.substitute(variable, value)?;
        }
    }

    /// Writes what a product is by the equations, as an error does.
    pub(super) fn shown(&self, product: &Product) -> String {
        let solved = self.solve(product.clone());
        solved.unwrap_or_else(|Overflow| product.clone()).shown()
    }

    /// Returns the value of a variable.
    fn value(&self, variable: &Variable) -> Product {
        let own = || Product::of(variable.clone());
        self.solve(own()).unwrap_or_else(|Overflow| own())
    }
}

/// Where the quantity of a param comes from.
#[derive(Clone, Copy)]
enum Params {
    /// Its declaration.
    Declared,
    /// The inputs that read it, whatever the declaration says.
    Inferred,
}

/// Returns the quantity of an end as its file declares it; `None` when the end
/// has none.
fn declared(flat: &Flat<'_, '_>, end: End<'_>) -> Option<Quantity> {
    match end {
        End::Argument { argument, .. } => match &argument.kind {
            ArgumentKind::Link { signal, .. } => signal.quantity().cloned(),
            _ => None,
        },
        End::Output { block, output } => {
            let module = flat.draft.block(block).module;
            module.outputs[output].signal.quantity().cloned()
        }
        End::Param { item, .. } => Some(variables::quantity(&item.kind)?.value.quantity()),
        End::Inport { port, .. } => Some(port.quantity.as_ref()?.value.quantity()),
    }
}

/// Returns the quantity of an end with the variables of the project; `None`
/// when it has none or names an unknown one.
fn product(flat: &Flat<'_, '_>, units: &Units, end: End<'_>, params: Params) -> Option<Product> {
    if let (End::Param { id, item, .. }, Params::Inferred) = (end, params) {
        let is_number = !matches!(item.kind, ParamKind::Bool { .. });
        return is_number.then(|| Product::of(Variable::Param(id)));
    }
    let Some(quantity) = declared(flat, end) else {
        return match end {
            End::Inport {
                instance, index, ..
            } => Some(Product::of(Variable::Inport(instance, index))),
            _ => None,
        };
    };
    let is_known = |factor: &Factor| match factor {
        Factor::Named(name) => units.get(name).is_some(),
        Factor::Variable(_) => true,
    };
    if !quantity.powers().all(|(factor, _)| is_known(factor)) {
        return None;
    }
    Some(Product::new(&quantity, |letter| match end {
        End::Argument { block, .. } | End::Output { block, .. } => Variable::Block(block, letter),
        End::Param { instance, .. } | End::Inport { instance, .. } => {
            Variable::Instance(instance, letter)
        }
    }))
}

/// Returns the declared quantity of an end with the variables of the project;
/// `None` when it has none or names an unknown one.
pub(super) fn of_end(flat: &Flat<'_, '_>, units: &Units, end: End<'_>) -> Option<Product> {
    product(flat, units, end, Params::Declared)
}

/// Returns the product that is 1 when both ends of a wire have one quantity;
/// `None` for a wire without quantities.
fn equation(
    flat: &Flat<'_, '_>,
    units: &Units,
    wire: &Wire<'_>,
    params: Params,
) -> Option<Result<Product, Overflow>> {
    let mut equation = product(flat, units, wire.reader, params)?;
    let source = product(flat, units, wire.source, params)?;
    Some(equation.multiply(&source, -1).map(|()| equation))
}

/// Finds a quantity for each param from the inputs that read it, whatever its
/// declaration says. The result has one entry per param of the draft.
///
/// The wires between blocks count before those of params, and a wire that
/// leaves no assignment is left out. A quantity that the wires leave open is
/// 1 where that is possible, for the params in their order.
pub(super) fn infer(flat: &Flat<'_, '_>, units: &Units) -> Vec<Quantity> {
    let is_reader = |wire: &&Wire<'_>| matches!(wire.source, End::Param { .. });
    let (readers, wires): (Vec<_>, Vec<_>) = flat.wires.iter().partition(is_reader);
    let mut assignment = Assignment::default();
    for wire in wires.into_iter().chain(readers) {
        if let Some(Ok(equation)) = equation(flat, units, wire, Params::Inferred) {
            assignment.try_unify(equation);
        }
    }
    let params = (0..flat.draft.params.len()).map(|param| {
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

/// Wires that [`of_ports`] leaves out before it stops. A project with more
/// contradictions has no useful quantities.
const MAX_CONFLICTS: usize = 8;

/// Quantities of ports by the names of the block or the instance and of the port.
pub(super) type Found = BTreeMap<(HierarchicalName, String), Quantity>;

/// Quantities that [`of_ports`] finds. A port that carries no number, or whose
/// quantity the wires leave open, is not there.
pub(super) struct Ports {
    /// Of the blocks and the instances.
    pub(super) inputs: Found,
    /// Of the instances, by their sources, which need no reader.
    pub(super) outports: Found,
}

/// Finds the quantities of the inputs that read a wire and of the outports. A wire
/// that leaves no assignment does not count.
pub(super) fn of_ports(flat: &Flat<'_, '_>, units: &Units) -> Ports {
    let equations = flat
        .wires
        .iter()
        .map(|wire| equation(flat, units, wire, Params::Declared)?.ok());
    let equations: Vec<_> = equations.collect();
    let mut conflicts = Vec::new();
    let assignment = loop {
        let mut assignment = Assignment::default();
        let conflict = equations.iter().enumerate().position(|(index, equation)| {
            let equation = equation.clone().filter(|_| !conflicts.contains(&index));
            equation.is_some_and(|equation| !matches!(assignment.unify(equation), Ok(true)))
        });
        // The failed wire may have left a part of its equation.
        match conflict {
            None => break assignment,
            Some(_) if conflicts.len() == MAX_CONFLICTS => break Assignment::default(),
            Some(index) => conflicts.push(index),
        }
    };
    let solved = |end| {
        let own = product(flat, units, end, Params::Declared)?;
        assignment.solve(own).ok()?.quantity()
    };
    let inputs = flat.wires.iter().filter_map(|wire| {
        let WireNode::Input(input) = wire.node else {
            return None;
        };
        let name = (flat.reader(wire)?.clone(), input.name.value.to_string());
        Some((name, solved(wire.reader)?))
    });
    let outports = flat.outports().filter_map(|(instance, port, end)| {
        Some(((instance.clone(), port.to_string()), solved(end)?))
    });
    Ports {
        inputs: inputs.collect(),
        outports: outports.collect(),
    }
}

/// Adds the equations of wires in their order, without those that leave no
/// assignment.
fn assign<'w, 'p: 'w>(
    flat: &Flat<'_, 'p>,
    units: &Units,
    wires: impl Iterator<Item = &'w Wire<'p>>,
) -> Assignment {
    let mut assignment = Assignment::default();
    for wire in wires {
        if let Some(Ok(equation)) = equation(flat, units, wire, Params::Declared) {
            assignment.try_unify(equation);
        }
    }
    assignment
}

/// Returns block and index of the output that a wire reads, when its quantity
/// is that of what it feeds.
fn free_output(flat: &Flat<'_, '_>, wire: &Wire<'_>) -> Option<(BlockId, usize)> {
    let End::Output { block, output } = wire.source else {
        return None;
    };
    let module = flat.draft.block(block).module;
    let is_free = module.is_free(&module.outputs[output]);
    is_free.then_some((block, output))
}

/// Writes the error at a wire from an output whose quantity is that of what it
/// feeds. The declaration of the output does not tell what is wrong, since the
/// wires before gave the quantity: the error names an input that has it without
/// the output, unless several wires give it together.
fn free_headline<'p>(
    flat: &Flat<'_, 'p>,
    units: &Units,
    before: &[Wire<'p>],
    wire: &Wire<'p>,
    output: (BlockId, usize),
) -> String {
    let solve = |assignment: &Assignment, end| {
        let product = product(flat, units, end, Params::Declared);
        let solved = product.and_then(|product| assignment.solve(product).ok());
        solved.unwrap_or_default()
    };
    let is_fed = |wire: &&Wire<'_>| free_output(flat, wire) == Some(output);
    let without_output = assign(flat, units, before.iter().filter(|wire| !is_fed(wire)));
    let giver = before.iter().filter(is_fed).find(|wire| {
        let own = solve(&without_output, wire.reader);
        own.variables().next().is_none()
    });
    let giver = giver.and_then(|giver| giver_clause(flat, wire, giver));
    let expected = solve(&without_output, wire.reader).shown();
    let found = solve(&assign(flat, units, before.iter()), wire.source).shown();
    let (name, from) = (wire.node.name(), wire.node.source(wire.graph.content()));
    let giver = giver.unwrap_or_default();
    format!("Expected {expected} for {name}, found {found} of {from}{giver}")
}

/// Writes the clause of the error at `wire` that names the input of the wire
/// `giver`; `None` when that wire does not enter a block.
fn giver_clause<'p>(flat: &Flat<'_, 'p>, wire: &Wire<'p>, giver: &Wire<'p>) -> Option<String> {
    let block = flat.reader(giver)?.to_string();
    // The graph of an instance knows its blocks by their own names.
    let own = flat.holder(wire).and_then(|holder| {
        let rest = block.strip_prefix(holder.to_string().as_str())?;
        rest.strip_prefix('/')
    });
    let block = own.unwrap_or(&block);
    Some(format!(", given by {block}.{}", giver.node.name()))
}

/// Factors of a solved quantity that an error shows. Each square in a chain of
/// blocks doubles the exponents, so the text has no other limit.
const MAX_SHOWN_FACTORS: u32 = 64;

/// Returns the first of the wires that completes a product, and the quantity
/// that the product then has. `None` when a variable stays open or the quantity
/// is too long for an error.
fn completed<'w, 'p>(
    flat: &Flat<'_, 'p>,
    units: &Units,
    before: &'w [Wire<'p>],
    product: &Product,
) -> Option<(&'w Wire<'p>, Quantity)> {
    let mut assignment = Assignment::default();
    let (wire, quantity) = before.iter().find_map(|wire| {
        if let Some(Ok(equation)) = equation(flat, units, wire, Params::Declared) {
            assignment.try_unify(equation);
        }
        let solved = assignment.solve(product.clone()).ok()?;
        Some((wire, solved.quantity()?))
    })?;
    let factors = quantity.powers().map(|(_, power)| power.unsigned_abs());
    let count = factors.fold(0, u32::saturating_add);
    (count <= MAX_SHOWN_FACTORS).then_some((wire, quantity))
}

/// Writes the quantity of an end of `wire` for its error, and the clause about
/// the input that gave it. A declaration with variables tells nothing about the
/// quantity that the wires before gave them.
fn shown_end<'p>(
    flat: &Flat<'_, 'p>,
    units: &Units,
    before: &[Wire<'p>],
    wire: &Wire<'p>,
    end: End<'p>,
) -> (String, String) {
    let product = product(flat, units, end, Params::Declared).unwrap_or_default();
    let Some(declared) = declared(flat, end) else {
        // The wires before give the quantity of an inport that declares none.
        let solved = assign(flat, units, before.iter()).solve(product);
        return (solved.unwrap_or_default().shown(), String::new());
    };
    let variables = declared.variables().count();
    let completed = (variables > 0).then(|| completed(flat, units, before, &product));
    let Some((giver, quantity)) = completed.flatten() else {
        return (declared.to_string(), String::new());
    };
    // Several wires together give a quantity with several variables.
    let clause = (variables == 1).then(|| giver_clause(flat, wire, giver));
    (quantity.to_string(), clause.flatten().unwrap_or_default())
}

/// Checks the quantities of all wires and bindings. Returns the error of the
/// first one that leaves no assignment.
pub(super) fn check(flat: &Flat<'_, '_>, units: &Units) -> Option<Diagnostic> {
    let mut assignment = Assignment::default();
    let index = flat.wires.iter().position(|wire| {
        let equation = equation(flat, units, wire, Params::Declared);
        let result = equation.map(|equation| assignment.unify(equation?));
        !matches!(result, None | Some(Ok(true)))
    })?;
    let wire = &flat.wires[index];

    let before = &flat.wires[..index];
    let headline = match free_output(flat, wire) {
        Some(output) => free_headline(flat, units, before, wire, output),
        None => {
            let (name, from) = (wire.node.name(), wire.node.source(wire.graph.content()));
            // Without the assignment of the failed wire, which may have left a
            // part of its equation.
            let shown = |end| shown_end(flat, units, before, wire, end);
            let (expected, expected_giver) = shown(wire.reader);
            let (found, found_giver) = shown(wire.source);
            format!(
                "Expected {expected} for {name}{expected_giver}, found {found} of {from}{found_giver}"
            )
        }
    };
    Some(
        wire.graph
            .error(wire.node.source_span(), QUANTITY, headline),
    )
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
