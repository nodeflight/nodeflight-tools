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

//! Ranges of the values on the wires.
//!
//! Each output has its range, and one linear bound below and one above in terms of other
//! outputs of the same run, such as `correction <= 0.4 * throttle`. The bounds keep what
//! several inputs of a sum have in common. They are replaced by numbers only at the end, from
//! the last block to the first.
//!
//! Only values of the same run of a schedule have a common bound. A param, and an output of
//! another schedule or of the run before, is independent at each input: it can change between
//! two reads. Such an output is 0 before its first run.
//!
//! A range covers every value but a NaN. The rules of the modules follow the calculation of the
//! firmware, and a module without a rule has the range of its description.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::design::{Argument, Block, BlockId, Design, Link, ParamId};
use super::order::Execution;
use super::timing::Timing;
use super::value::Constant;
use crate::catalog::{ArgumentKind, Signal};
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::ParamKind;

const WARNING: &str = "range warning";
const INFO: &str = "range info";
/// Passes over all blocks. Each one starts from correct ranges and makes them narrower, so
/// any number gives correct ones. Values of other schedules and of earlier runs need a second.
const PASSES: usize = 8;
/// Part of a limit by which a value may exceed it, for the rounding of `float`.
const TOLERANCE: f64 = 1e-5;
/// Params that a warning names.
const MAX_CAUSES: usize = 3;

/// Least and largest value, infinite where they are not known. `Display` writes
/// `<min> to <max>` with at most 6 digits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    min: f64,
    max: f64,
}

// No limit is a NaN.
impl Eq for Span {}

impl Span {
    const UNKNOWN: Self = Self {
        min: f64::NEG_INFINITY,
        max: f64::INFINITY,
    };

    /// Creates a range; `None` for a limit that is not known.
    pub fn new(min: Option<impl Into<f64>>, max: Option<impl Into<f64>>) -> Self {
        Self {
            min: min.map_or(f64::NEG_INFINITY, Into::into),
            max: max.map_or(f64::INFINITY, Into::into),
        }
    }

    fn point(value: f64) -> Self {
        Self {
            min: value,
            max: value,
        }
    }

    /// Returns the least value; `None` when it is not known.
    pub fn min(&self) -> Option<f64> {
        self.min.is_finite().then_some(self.min)
    }

    /// Returns the largest value; `None` when it is not known.
    pub fn max(&self) -> Option<f64> {
        self.max.is_finite().then_some(self.max)
    }

    /// Returns whether both limits are known.
    pub fn is_known(&self) -> bool {
        self.min.is_finite() && self.max.is_finite()
    }

    /// Returns the least range that covers both.
    #[must_use]
    pub fn hull(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// Returns the common part. Two correct ranges overlap apart from rounding.
    fn and(self, other: Self) -> Self {
        let min = self.min.max(other.min);
        Self {
            min,
            max: self.max.min(other.max).max(min),
        }
    }

    fn product(self, other: Self) -> Self {
        let ends = [
            times(self.min, other.min),
            times(self.min, other.max),
            times(self.max, other.min),
            times(self.max, other.max),
        ];
        Self {
            min: ends.into_iter().fold(f64::INFINITY, f64::min),
            max: ends.into_iter().fold(f64::NEG_INFINITY, f64::max),
        }
    }

    /// Returns the range of `1 / x`; unknown when `x` can be 0.
    fn inverse(self) -> Self {
        if self.min > 0.0 || self.max < 0.0 {
            Self {
                min: 1.0 / self.max,
                max: 1.0 / self.min,
            }
        } else {
            Self::UNKNOWN
        }
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {}", rounded(self.min), rounded(self.max))
    }
}

fn rounded(value: f64) -> f64 {
    // The value has this format, so it parses.
    let rounded: f64 = format!("{value:.5e}").parse().unwrap_or(value);
    // The sum with 0 takes the sign of -0.
    rounded + 0.0
}

/// Returns the product, 0 for 0 times a value that is not known.
fn times(a: f64, b: f64) -> f64 {
    if a == 0.0 || b == 0.0 { 0.0 } else { a * b }
}

/// Output by the place of its block in the execution order and its index in the module.
type Variable = (usize, usize);

/// Sum of outputs of the present run, each with its factor, and a constant. An infinite
/// constant is a bound that is not known.
#[derive(Debug, Clone, PartialEq)]
struct Linear {
    terms: BTreeMap<Variable, f64>,
    constant: f64,
}

impl Linear {
    fn constant(constant: f64) -> Self {
        Self {
            terms: BTreeMap::new(),
            constant,
        }
    }

    fn variable(variable: Variable) -> Self {
        Self {
            terms: BTreeMap::from([(variable, 1.0)]),
            constant: 0.0,
        }
    }

    fn add(&mut self, other: &Self, factor: f64) {
        self.constant += times(other.constant, factor);
        for (variable, own) in &other.terms {
            let sum = self.terms.entry(*variable).or_default();
            *sum += own * factor;
            if *sum == 0.0 {
                self.terms.remove(variable);
            }
        }
    }

    fn scaled(&self, factor: f64) -> Self {
        let mut scaled = Self::constant(0.0);
        scaled.add(self, factor);
        scaled
    }

    fn minus(&self, other: &Self) -> Self {
        let mut difference = self.clone();
        difference.add(other, -1.0);
        difference
    }
}

/// What is known of a value: its range, and bounds that depend on outputs of the same run.
#[derive(Debug, Clone, PartialEq)]
struct Known {
    span: Span,
    low: Linear,
    high: Linear,
}

impl Known {
    /// Returns a value that depends on no output of the run.
    fn independent(span: Span) -> Self {
        Self {
            span,
            low: Linear::constant(span.min),
            high: Linear::constant(span.max),
        }
    }

    fn negated(&self) -> Self {
        Self {
            span: Span {
                min: -self.span.max,
                max: -self.span.min,
            },
            low: self.high.scaled(-1.0),
            high: self.low.scaled(-1.0),
        }
    }
}

/// Ranges of the outputs of a design.
pub(super) struct Ranges<'a, 'p> {
    design: &'a Design<'p, Argument<'p>>,
    timing: &'a Timing<'a, 'p>,
    /// Place of each block in `values`.
    places: Vec<usize>,
    /// Values of the outputs of each block, in the execution order.
    values: Vec<Vec<Known>>,
}

impl<'a, 'p> Ranges<'a, 'p> {
    pub(super) fn new(
        design: &'a Design<'p, Argument<'p>>,
        executions: &[Execution],
        timing: &'a Timing<'a, 'p>,
    ) -> Self {
        let order: Vec<BlockId> = executions.iter().flat_map(Execution::blocks).collect();
        let mut places = vec![0; design.blocks.len()];
        for (place, block) in order.iter().enumerate() {
            places[block.0] = place;
        }
        let unknown = |block: &BlockId| {
            let outputs = design.block(*block).module.outputs.iter();
            outputs
                .map(|output| Known::independent(described(&output.signal)))
                .collect()
        };
        let mut ranges = Self {
            design,
            timing,
            places,
            values: order.iter().map(unknown).collect(),
        };
        for _ in 0..PASSES {
            let mut is_changed = false;
            for (place, block) in order.iter().enumerate() {
                for output in 0..ranges.values[place].len() {
                    let value = ranges.output(*block, output);
                    is_changed |= value.span != ranges.values[place][output].span;
                    ranges.values[place][output] = value;
                }
            }
            if !is_changed {
                break;
            }
        }
        ranges
    }

    /// Returns the range of an output or a param; `None` when no limit is known.
    pub(super) fn of(&self, link: Link) -> Option<Span> {
        let span = match link {
            Link::Output { block, output } => self.values[self.places[block.0]][output].span,
            Link::Param(id) => self.param(id),
        };
        (span != Span::UNKNOWN).then_some(span)
    }

    /// Reports the inputs whose value can leave the range that they take, or is not known to
    /// stay in it.
    pub(super) fn report(&self, diagnostics: &mut Vec<Diagnostic>) {
        for (id, block) in self.design.blocks() {
            for (operand, link) in block.links() {
                let ArgumentKind::Link { signal, .. } = &operand.argument.kind else {
                    continue;
                };
                let taken = described(signal);
                if taken == Span::UNKNOWN {
                    continue;
                }
                let found = self.read(id, link).span;
                let source = match link {
                    Link::Param(id) => self.design.param(id).name.to_string(),
                    Link::Output { .. } => self.design.link_word(link).to_string(),
                };
                let (severity, code, finding) = if leaves(taken, found) {
                    let causes = causes(&self.causes(link));
                    (
                        Severity::Warning,
                        WARNING,
                        format!("{source} spans {found}{causes}"),
                    )
                } else if taken.min().is_some() && found.min().is_none()
                    || taken.max().is_some() && found.max().is_none()
                {
                    (Severity::Info, INFO, format!("range of {source} not known"))
                } else {
                    continue;
                };
                let headline = format!("{}.{} takes {taken}, {finding}", block.name, operand.name);
                let place = block.input(operand).and_then(|input| input.node.span);
                let graph = block.origin.graph;
                diagnostics.push(graph.diagnostic(place, severity, code, headline));
            }
        }
    }

    /// Returns the params with a range that the range of a value depends on.
    fn causes(&self, link: Link) -> BTreeSet<&str> {
        let mut causes = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut links = vec![link];
        while let Some(link) = links.pop() {
            match link {
                Link::Param(id) => {
                    let span = self.param(id);
                    if span != Span::UNKNOWN && span.min != span.max {
                        causes.insert(self.design.param(id).name.as_str());
                    }
                }
                Link::Output { block, output } => {
                    let span = self.values[self.places[block.0]][output].span;
                    // What comes through a value without a known limit has no part in a range.
                    if span != Span::UNKNOWN && seen.insert((block, output)) {
                        links.extend(self.followed(block));
                    }
                }
            }
        }
        causes
    }

    /// Returns the inputs that the range of the output of a block depends on. A range of the
    /// description depends on none.
    fn followed(&self, id: BlockId) -> Vec<Link> {
        let block = self.design.block(id);
        if self.calculated(id, block).is_none() {
            return Vec::new();
        }
        let links = block.links().filter(|(operand, _)| {
            !matches!(
                (block.module.name.as_str(), operand.argument.name.as_str()),
                ("int_wrap_f", _) | ("int_limit_f", "in" | "start")
            )
        });
        links.map(|(_, link)| link).collect()
    }

    fn param(&self, id: ParamId) -> Span {
        match self.design.param(id).kind() {
            ParamKind::Float(param) => {
                let bounds = param.bounds();
                Span::new(bounds.min, bounds.max)
            }
            ParamKind::Int(param) => {
                let bounds = param.bounds();
                Span::new(bounds.min, bounds.max)
            }
            ParamKind::Bool { .. } => Span::UNKNOWN,
        }
    }

    /// Returns what the block `reader` reads from a link.
    fn read(&self, reader: BlockId, link: Link) -> Known {
        let (block, output) = match link {
            Link::Output { block, output } => (block, output),
            Link::Param(id) => return Known::independent(self.param(id)),
        };
        let place = self.places[block.0];
        let span = self.values[place][output].span;
        let producer = self.design.block(block).run_by();
        let is_same_run = producer.is_some()
            && producer == self.design.block(reader).run_by()
            && !self.timing.is_delayed(reader, link);
        if is_same_run {
            let value = Linear::variable((place, output));
            return Known {
                span,
                low: value.clone(),
                high: value,
            };
        }
        Known::independent(span.hull(Span::point(0.0)))
    }

    /// Computes an output from the present values of the others.
    fn output(&self, id: BlockId, output: usize) -> Known {
        let block = self.design.block(id);
        let described = described(&block.module.outputs[output].signal);
        let Some(Known { span, low, high }) = self.calculated(id, block) else {
            return Known::independent(described);
        };
        let bounds = Span {
            min: self.least(&low),
            max: self.largest(&high),
        };
        Known {
            span: span.and(bounds).and(described),
            low,
            high,
        }
    }

    /// Returns the value of the only output of a module whose calculation is known.
    fn calculated(&self, id: BlockId, block: &Block<'p, Argument<'p>>) -> Option<Known> {
        let input = |name: &str| {
            let mut links = block.links();
            let (_, link) = links.find(|(operand, _)| operand.argument.name == name)?;
            Some(self.read(id, link))
        };
        let number = |name: &str| {
            let mut given = block.given();
            given.find_map(|(operand, value)| match value {
                Argument::Constant(Constant::Float(number)) if operand.argument.name == name => {
                    Some(f64::from(number))
                }
                _ => None,
            })
        };
        let value = match block.module.name.as_str() {
            "add_f" => {
                let terms = block.links().map(|(_, link)| self.read(id, link));
                terms.fold(Known::independent(Span::point(0.0)), |a, b| sum(&a, &b))
            }
            "sub_f" => sum(&input("pos")?, &input("neg")?.negated()),
            "neg_f" => input("in")?.negated(),
            "mul_f" => self.product(&input("a")?, &input("b")?),
            "div_f" => {
                let inverse = Known::independent(input("den")?.span.inverse());
                self.product(&input("num")?, &inverse)
            }
            "min_f" => self.smaller(&input("a")?, &input("b")?),
            "max_f" => self.larger(&input("a")?, &input("b")?),
            "clamp_f" => self.limited(&input("in")?, &input("min")?, &input("max")?),
            "map_f" => {
                let (in_min, in_max) = (number("in_min")?, number("in_max")?);
                let (out_min, out_max) = (number("out_min")?, number("out_max")?);
                let scale = (out_max - out_min) / (in_max - in_min);
                if !scale.is_finite() {
                    return None;
                }
                let point = |value| Known::independent(Span::point(value));
                let scaled = self.product(&input("in")?, &point(scale));
                let mapped = sum(&scaled, &point(out_min - in_min * scale));
                let (low, high) = (out_min.min(out_max), out_min.max(out_max));
                self.limited(&mapped, &point(low), &point(high))
            }
            "int_wrap_f" => Known::independent(Span {
                min: number("min")?,
                max: number("max")?,
            }),
            // The sum itself has no range. A reset takes `start` within the limits.
            "int_limit_f" => {
                let any = Known::independent(Span::UNKNOWN);
                self.limited(&any, &input("min")?, &input("max")?)
            }
            "select_f" => self.either(&input("on")?, &input("off")?),
            // The value can be the one of any earlier run, or of none.
            "hold_f" | "hold_i" => Known::independent(input("in")?.span.hull(Span::point(0.0))),
            _ => return None,
        };
        (block.module.outputs.len() == 1).then_some(value)
    }

    fn product(&self, a: &Known, b: &Known) -> Known {
        let span = a.span.product(b.span);
        // The factor with bounds of its own stays, and the other one counts with its range.
        let (value, factor) = if a.low.terms.is_empty() {
            (b, a.span)
        } else {
            (a, b.span)
        };
        let opposite = Span {
            min: -factor.max,
            max: -factor.min,
        };
        Known {
            span,
            low: product_bound(value, opposite).scaled(-1.0),
            high: product_bound(value, factor),
        }
    }

    fn smaller(&self, a: &Known, b: &Known) -> Known {
        let high = if a.span.max <= b.span.max { a } else { b };
        Known {
            span: Span {
                min: a.span.min.min(b.span.min),
                max: high.span.max,
            },
            low: self.common_low(a, b),
            high: high.high.clone(),
        }
    }

    fn larger(&self, a: &Known, b: &Known) -> Known {
        self.smaller(&a.negated(), &b.negated()).negated()
    }

    /// Returns `value` within the limits, of which `max` wins.
    fn limited(&self, value: &Known, min: &Known, max: &Known) -> Known {
        self.smaller(&self.larger(value, min), max)
    }

    /// Returns what holds for both values.
    fn either(&self, a: &Known, b: &Known) -> Known {
        let high = self.common_low(&a.negated(), &b.negated());
        Known {
            span: a.span.hull(b.span),
            low: self.common_low(a, b),
            high: high.scaled(-1.0),
        }
    }

    /// Returns a bound below two values: the one of the first that is below the other value
    /// as well, or else a number.
    fn common_low(&self, a: &Known, b: &Known) -> Linear {
        for (own, other) in [(a, b), (b, a)] {
            if own.low.constant.is_finite() && self.least(&other.low.minus(&own.low)) >= 0.0 {
                return own.low.clone();
            }
        }
        Linear::constant(a.span.min.min(b.span.min))
    }

    fn least(&self, bound: &Linear) -> f64 {
        -self.largest(&bound.scaled(-1.0))
    }

    /// Returns the largest value of a sum. Replaces its outputs by their bounds, the last one
    /// in the execution order first, so that common parts add up or cancel before they
    /// become numbers.
    fn largest(&self, bound: &Linear) -> f64 {
        let mut rest = bound.clone();
        let mut largest = self.at_ends(&rest);
        while let Some(((place, output), factor)) = rest.terms.pop_last() {
            let value = &self.values[place][output];
            let bound = if factor > 0.0 {
                &value.high
            } else {
                &value.low
            };
            rest.add(bound, factor);
            if !rest.constant.is_finite() {
                break;
            }
            largest = largest.min(self.at_ends(&rest));
        }
        largest
    }

    /// Returns the largest value of a sum with every output at an end of its range.
    fn at_ends(&self, bound: &Linear) -> f64 {
        let terms = bound.terms.iter().map(|((place, output), factor)| {
            let span = self.values[*place][*output].span;
            times(if *factor > 0.0 { span.max } else { span.min }, *factor)
        });
        bound.constant + terms.sum::<f64>()
    }
}

fn sum(a: &Known, b: &Known) -> Known {
    let add = |a: &Linear, b: &Linear| {
        let mut sum = a.clone();
        sum.add(b, 1.0);
        sum
    };
    Known {
        span: Span {
            min: a.span.min + b.span.min,
            max: a.span.max + b.span.max,
        },
        low: add(&a.low, &b.low),
        high: add(&a.high, &b.high),
    }
}

/// Returns a bound above `value` times any factor of a range.
fn product_bound(value: &Known, factor: Span) -> Linear {
    let Span { min, max } = value.span;
    // Above 0 the largest factor counts, below 0 the least one.
    let slope = if min >= 0.0 || factor.min == factor.max {
        factor.max
    } else if max <= 0.0 {
        factor.min
    } else {
        // The line through the values at both ends of the range of `value`.
        (times(max, factor.max) - times(min, factor.min)) / (max - min)
    };
    if !slope.is_finite() {
        return Linear::constant(f64::INFINITY);
    }
    let bound = if slope > 0.0 { &value.high } else { &value.low };
    let mut line = bound.scaled(slope);
    if min < 0.0 && max > 0.0 && factor.min != factor.max {
        line.constant += times(max, factor.max) - slope * max;
    }
    line
}

/// Returns the range in the description of an input or an output.
fn described(signal: &Signal) -> Span {
    match signal {
        Signal::Float(numeric) => Span::new(numeric.range.min, numeric.range.max),
        Signal::Int(numeric) => Span::new(numeric.range.min, numeric.range.max),
        _ => Span::UNKNOWN,
    }
}

/// Reports whether a known limit of `found` is outside of `taken`.
fn leaves(taken: Span, found: Span) -> bool {
    let tolerance = |limit: f64| {
        let width = taken.max - taken.min;
        TOLERANCE
            * if width.is_finite() {
                width
            } else {
                limit.abs()
            }
    };
    let is_below = found.min.is_finite() && found.min < taken.min - tolerance(taken.min);
    let is_above = found.max.is_finite() && found.max > taken.max + tolerance(taken.max);
    is_below || is_above
}

fn causes(names: &BTreeSet<&str>) -> String {
    let names: Vec<&str> = names.iter().copied().collect();
    match names.as_slice() {
        [] => String::new(),
        [name] => format!(" by the range of {name}"),
        names if names.len() > MAX_CAUSES => {
            let (shown, more) = names.split_at(MAX_CAUSES);
            let shown = shown.join(", ");
            format!(" by the ranges of {shown} and {} more", more.len())
        }
        [first @ .., last] => format!(" by the ranges of {} and {last}", first.join(", ")),
    }
}
