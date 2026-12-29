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

//! Quantities of the wires of compiled projects.

mod common;

use common::flat::{report, with_graph};

const SOURCE: &str = "schedule fast priority=1
param amount type=float quantity=\"1\" default=1
param period type=float quantity=\"time\" default=1
param any type=float quantity=\"z\" default=1
param square type=float quantity=\"z*z\" default=1
block clock module=clock { at 0 0; arg s=fast f=10; }
block t module=elapsed { at 0 0; arg s=fast; }
";

/// Name, module and inputs of a block; an input with its source.
type Block<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// Block on `fast` with inputs. A source with a dot is an output.
fn block(name: &str, module: &str, inputs: &[(&str, &str)]) -> String {
    let inputs = inputs.iter().map(|(input, source)| {
        let key = if source.contains('.') {
            "from"
        } else {
            "param"
        };
        format!("input {input} {key}=\"{source}\"; ")
    });
    let inputs: String = inputs.collect();
    format!("block {name} module={module} {{ at 0 0; arg s=fast; {inputs}}}\n")
}

/// Returns the errors of a graph without their positions.
fn errors(blocks: &[Block<'_>]) -> Vec<String> {
    let blocks = blocks
        .iter()
        .map(|(name, module, inputs)| block(name, module, inputs));
    let (compiles, found) = report(&with_graph(
        &(SOURCE.to_owned() + &blocks.collect::<String>()),
    ));
    let errors = found.iter().filter(|line| line.contains(" error: "));
    let errors: Vec<_> = errors
        .map(|line| {
            line.split_once(" error: ")
                .expect("line has an error")
                .1
                .to_owned()
        })
        .collect();
    assert_eq!(compiles, errors.is_empty());
    errors
}

#[test]
fn variables_belong_to_one_block() {
    // One module with two assignments of its variables.
    assert_eq!(
        errors(&[
            ("a", "gain", &[("in", "t.t"), ("k", "amount")]),
            ("b", "gain", &[("in", "amount"), ("k", "a.out")]),
            ("w1", "wait", &[("t", "a.out")]),
            ("w2", "wait", &[("t", "b.out")]),
        ]),
        [""; 0]
    );
}

#[test]
fn variables_pass_through_chains() {
    let chain: &[Block<'_>] = &[
        ("a", "sum", &[("a", "t.t")]),
        ("b", "sum", &[("a", "a.out")]),
        ("c", "sum", &[("a", "b.out"), ("b", "period")]),
        ("d", "wait", &[("t", "c.out")]),
    ];
    assert_eq!(errors(chain), [""; 0]);
    let wrong = [chain, &[("e", "sum", &[("a", "c.out"), ("b", "amount")])]].concat();
    assert_eq!(
        errors(&wrong),
        ["[quantity error]: Expected time for b, given by e.a, found 1 of amount"]
    );
}

#[test]
fn loops_agree_with_themselves() {
    // The sum of the loop has the quantity that `wait` asks for.
    let sums: &[Block<'_>] = &[
        ("a", "sum", &[("a", "b.out")]),
        ("b", "sum", &[("a", "a.out")]),
        ("w", "wait", &[("t", "b.out")]),
    ];
    assert_eq!(errors(sums), [""; 0]);
    // A gain in a loop is a plain number.
    let gain = |k| {
        errors(&[
            ("a", "sum", &[("a", "b.out"), ("b", "period")]),
            ("b", "gain", &[("in", "a.out"), ("k", k)]),
        ])
    };
    assert_eq!(gain("amount"), [""; 0]);
    assert_eq!(
        gain("period"),
        ["[quantity error]: Expected 1 for k, given by b.in, found time of period"]
    );
}

#[test]
fn the_first_wire_without_an_assignment_is_the_error() {
    // Two mistakes; the wires are in the order of blocks and arguments.
    assert_eq!(
        errors(&[
            ("z", "wait", &[("t", "amount")]),
            (
                "a",
                "sum",
                &[("c", "amount"), ("b", "t.t"), ("a", "amount")]
            ),
        ]),
        ["[quantity error]: Expected 1 for b, given by a.a, found time of t.t"]
    );
}

#[test]
fn variables_of_params_are_shared() {
    let use_of = |any: &str, square: &str| {
        errors(&[
            ("a", "sum", &[("a", "any"), ("b", any)]),
            ("b", "sum", &[("a", "square"), ("b", square)]),
        ])
    };
    assert_eq!(use_of("amount", "amount"), [""; 0]);
    assert_eq!(
        use_of("period", "amount"),
        ["[quantity error]: Expected time*time for b, given by b.a, found 1 of amount"]
    );
    // No quantity has the square `time`.
    assert_eq!(
        use_of("any", "period"),
        ["[quantity error]: Expected x for b, found time of period"]
    );
}

#[test]
fn a_giver_can_be_in_another_block() {
    assert_eq!(
        errors(&[
            ("a", "sum", &[("a", "c.out")]),
            ("b", "sum", &[("a", "a.out"), ("b", "amount")]),
            ("c", "sum", &[("a", "period")]),
        ]),
        ["[quantity error]: Expected 1 for a, given by b.b, found time of period"]
    );
}

#[test]
fn both_ends_have_a_giver() {
    assert_eq!(
        errors(&[
            ("a", "sum", &[("a", "amount")]),
            ("b", "sum", &[("a", "period")]),
            ("c", "sum", &[("a", "a.out"), ("b", "b.out")]),
        ]),
        ["[quantity error]: Expected 1 for b, given by c.a, found time of b.out, given by b.a"]
    );
}

#[test]
fn two_variables_have_no_giver() {
    let product: &[Block<'_>] = &[
        ("a", "gain", &[("in", "period"), ("k", "period")]),
        ("w", "wait", &[("t", "a.out")]),
    ];
    assert_eq!(
        errors(product),
        ["[quantity error]: Expected time for t, found time*time of a.out"]
    );
}

/// The project has no quantity `x*x` that is a time, whatever `x` is.
#[test]
fn an_open_variable_is_written_as_declared() {
    assert_eq!(
        errors(&[
            ("a", "sum", &[("a", "any")]),
            ("b", "sum", &[("a", "square"), ("b", "period")]),
        ]),
        ["[quantity error]: Expected x for b, found time of period"]
    );
}

/// Each block squares the quantity before it.
#[test]
fn a_long_quantity_is_written_as_declared() {
    let error = |count: usize| {
        let names: Vec<_> = (0..count).map(|n| format!("g{n:02}")).collect();
        let outputs: Vec<_> = names.iter().map(|name| format!("{name}.out")).collect();
        let sources = std::iter::once("period").chain(outputs.iter().map(String::as_str));
        let inputs: Vec<_> = sources.map(|from| [("in", from), ("k", from)]).collect();
        let blocks = names.iter().zip(&inputs);
        let mut blocks: Vec<Block<'_>> = blocks
            .map(|(name, inputs)| (name.as_str(), "gain", inputs.as_slice()))
            .collect();
        let wait = [("t", inputs[count][0].1)];
        blocks.push(("w", "wait", &wait));
        errors(&blocks)
    };
    assert_eq!(
        error(2),
        ["[quantity error]: Expected time for t, found time*time*time*time of g01.out"]
    );
    assert_eq!(
        error(30),
        ["[quantity error]: Expected time for t, found x*y of g29.out"]
    );
    // An exponent exceeds its type.
    assert_eq!(
        error(70),
        ["[quantity error]: Expected x for in, found x*y of g62.out"]
    );
}
