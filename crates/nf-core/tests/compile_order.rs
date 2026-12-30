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

//! Execution order, delays, rates and rate transitions of compiled projects.

mod common;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

use common::Random;
use common::flat::{output, report_without_heartbeats as report, stage, with_graph};

/// Block of `sum` or `show` with the outputs that its inputs read. The name
/// gives the module and the schedule: `x.` is a `show`, and a capital letter
/// is on `slow`.
fn block(name: &str, reads: &[&str]) -> String {
    let schedule = if name.starts_with(|c: char| c.is_ascii_uppercase()) {
        "slow"
    } else {
        "fast"
    };
    let is_show = name.to_ascii_lowercase().starts_with('x');
    let (module, inputs) = if is_show {
        ("show", ["in", "", ""])
    } else {
        ("sum", ["a", "b", "c"])
    };
    let mut text = format!("block {name} module={module} {{ at 0 0; arg s={schedule}; ");
    for (input, from) in inputs.iter().zip(reads) {
        let _ = write!(text, "input {input} from=\"{from}.out\"; ");
    }
    text + "}\n"
}

const SOURCES: &str = "schedule fast priority=2
schedule slow priority=1
block clock module=clock { at 0 0; arg s=fast f=1000; }
block divide module=divide { at 0 0; arg in=fast out=slow f=100; }
";

fn graph(blocks: &[(&str, &[&str])]) -> String {
    let blocks = blocks.iter().map(|(name, reads)| block(name, reads));
    SOURCES.to_owned() + &blocks.collect::<String>()
}

/// Returns the names of the blocks in the order of their lines, each with its
/// inputs that take a delay.
fn order(graph: &str) -> Vec<String> {
    let text = output(&with_graph(graph), "flat.nfnet");
    let mut order = Vec::new();
    let mut delays = String::new();
    for line in text.lines() {
        let words: Vec<_> = line.split(' ').collect();
        match words[..] {
            ["#@", "feedback", input, _] => {
                delays.push('/');
                delays.push_str(input);
            }
            ["mod", name, ..] => order.push(name.to_owned() + &std::mem::take(&mut delays)),
            _ => {}
        }
    }
    order
}

fn check(blocks: &[(&str, &[&str])], expected: &str) {
    assert_eq!(order(&graph(blocks)).join(" "), expected, "{blocks:?}");
}

#[test]
fn an_input_reads_the_value_of_the_same_run() {
    // Chain against the order of the names.
    check(
        &[("a", &["b"]), ("b", &["c"]), ("c", &[])],
        "clock c b a divide",
    );
    // Diamond.
    check(
        &[("a", &["b", "c"]), ("b", &["d"]), ("c", &["d"]), ("d", &[])],
        "clock d b c a divide",
    );
    // An output that is read twice.
    check(&[("a", &["b", "b"]), ("b", &[])], "clock b a divide");
}

#[test]
fn ties_go_to_outputs_and_then_to_the_name() {
    check(
        &[("x1", &["b"]), ("c", &[]), ("b", &[]), ("x0", &["c"])],
        "clock b c x0 x1 divide",
    );
}

#[test]
fn loops_have_one_delay() {
    check(&[("a", &["a"])], "clock a/a divide");
    // The block furthest from the sources drives the delayed input.
    check(
        &[("a", &["c", "s"]), ("b", &["a"]), ("c", &["b"]), ("s", &[])],
        "clock s a/a b c divide",
    );
    // Without a source, every block is furthest: the lowest name takes it.
    check(&[("b", &["a"]), ("a", &["b"])], "clock a/a b divide");
    // Both wires of the loop between the same blocks.
    check(&[("b", &["a"]), ("a", &["b", "b"])], "clock a/a/b b divide");
    // The reader of a loop is no part of it.
    check(
        &[("a", &["c"]), ("b", &["c"]), ("c", &["b"])],
        "clock b/a c a divide",
    );
}

#[test]
fn nested_loops_have_one_delay_each() {
    // Outer loop a b c d, inner loop b c.
    check(
        &[
            ("a", &["s", "d"]),
            ("b", &["a", "c"]),
            ("c", &["b"]),
            ("d", &["c"]),
            ("s", &[]),
        ],
        "clock s a/b b/b c d divide",
    );
}

#[test]
fn loops_across_schedules_have_no_delay() {
    let graph = graph(&[("a", &["B"]), ("B", &["a"])]);
    assert_eq!(order(&graph), ["clock", "a", "divide", "B"]);
    let files = with_graph(&graph);
    let (_, found) = report(&files);
    assert_eq!(
        found,
        [
            "top.nfgraph:6:42: info: [rate info]: a.a reads B.out at 1000 Hz from 100 Hz",
            "top.nfgraph:7:42: warning: [rate warning]: B.a reads a.out at 100 Hz from 1000 Hz without low-pass",
        ]
    );
}

#[test]
fn schedules_follow_those_that_they_read() {
    // `fast` is the first one in the file and reads `slow`.
    check(&[("a", &["B"]), ("B", &[])], "clock B a divide");
}

#[test]
fn unknown_rates_are_infos() {
    let graph = "schedule own priority=2
schedule other priority=1
block source module=trigger { at 0 0; arg p=usb s=own; }
block clock module=clock { at 0 0; arg s=other f=0.0e1; }
block near module=show { at 0 0; arg s=own; input in from=\"source.n\"; }
block far module=show { at 0 0; arg s=other; input in from=\"source.n\"; }
block none module=every { at 0 0; arg count=1; }
block still module=every { at 0 0; arg count=1; input on from=\"none.high\"; }
"
    .replace("0.0e1", "12.5");
    let mut files = with_graph(&graph);
    let hardware = "nodeflight-hw version=1\nperipheral usb instance=usb_vcp\n";
    files.insert("flat.nfhw".to_owned(), hardware.into());
    assert_eq!(
        report(&files),
        (
            true,
            vec![
                "top.nfgraph:7:46: info: [rate info]: far.in reads source.n at 12.5 Hz from unknown rate"
                    .to_owned()
            ]
        )
    );
    assert_eq!(
        stage(&files),
        [
            "begin flat 0.1",
            "sch own 2",
            "sch other 1",
            "per usb usb_vcp",
            "mod clock clock other 12.5",
            "mod none every 0.5 1 true - -",
            "mod source trigger usb own",
            "mod still every 0.5 1 true - none.high",
            "mod near show own source.n -",
            "mod far show other source.n -",
            "end flat",
        ]
    );
    let text = output(&files, "flat.nfnet");
    assert!(text.contains("\n#@ rate in source.n own - other 12.5\n"));
    assert!(text.contains("\n# Schedule own, in execution order\n"));
}

/// Reference for the order of one group, after the text of the rules without
/// regard to speed. `reads` holds the drivers of each block, by name.
fn reference(group: &[&str], reads: &BTreeMap<&str, Vec<&str>>) -> Vec<String> {
    let distance = |block: &str| {
        let mut near = vec![block];
        for distance in 0..=reads.len() {
            if near.iter().any(|block| reads[block].is_empty()) {
                return distance;
            }
            near = near
                .iter()
                .flat_map(|block| &reads[block])
                .copied()
                .collect();
            near.sort_unstable();
            near.dedup();
        }
        usize::MAX
    };
    let mut left: Vec<&str> = group.to_vec();
    left.sort_unstable();
    let mut cut: Vec<(&str, usize)> = Vec::new();
    let mut order: Vec<&str> = Vec::new();
    while !left.is_empty() {
        let waits = |block: &str| {
            let wires = reads[block].iter().enumerate();
            let wires = wires.filter(|(wire, driver)| {
                left.contains(driver) && !cut.iter().any(|(b, w)| *b == block && w == wire)
            });
            wires
                .map(|(wire, driver)| (wire, *driver))
                .collect::<Vec<_>>()
        };
        let ready = left.iter().filter(|block| waits(block).is_empty());
        if let Some(block) = ready.min_by_key(|block| (block.starts_with(['x', 'X']), **block)) {
            let block = *block;
            order.push(block);
            left.retain(|other| *other != block);
            continue;
        }
        // Whether `block` is `target` or waits for it over any path.
        let depends = |block: &str, target: &str| {
            let mut seen = vec![block];
            let mut index = 0;
            while index < seen.len() {
                for (_, driver) in waits(seen[index]) {
                    if !seen.contains(&driver) {
                        seen.push(driver);
                    }
                }
                index += 1;
            }
            seen.contains(&target)
        };
        let mut best: Option<(usize, &str, usize)> = None;
        for block in &left {
            for (wire, driver) in waits(block) {
                let is_further = best.is_none_or(|(far, ..)| distance(driver) > far);
                if depends(driver, block) && is_further {
                    best = Some((distance(driver), block, wire));
                }
            }
        }
        let (_, block, wire) = best.expect("a loop is left");
        cut.push((block, wire));
    }
    let place = |block: &str| order.iter().position(|other| *other == block);
    let with_delays = order.iter().map(|block| {
        let mut text = (*block).to_owned();
        for (wire, driver) in reads[block].iter().enumerate() {
            if place(driver).is_some_and(|driver| Some(driver) >= place(block)) {
                text.push('/');
                text.push_str(if text.starts_with(['x', 'X']) {
                    "in"
                } else {
                    ["a", "b", "c"][wire]
                });
            }
        }
        text
    });
    with_delays.collect()
}

#[test]
fn random_graphs_follow_the_rules() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for round in 0..400 {
        let count = 1 + random.next(12);
        let names: Vec<String> = (0..count)
            .map(|index| {
                let letter = ["b", "k", "x", "B", "X"][random.next(5)];
                // The number keeps the names apart, the prefix mixes their
                // order.
                format!("{letter}{}_{index}", random.next(10))
            })
            .collect();
        let outputs: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| !name.starts_with(['x', 'X']))
            .collect();
        let mut reads: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for name in &names {
            let wires = if name.starts_with(['x', 'X']) {
                1
            } else {
                random.next(4)
            };
            let wires = if outputs.is_empty() { 0 } else { wires };
            let own = (0..wires).map(|_| outputs[random.next(outputs.len())]);
            reads.insert(name, own.collect());
        }
        // A reader without outputs needs an input.
        if outputs.is_empty() {
            continue;
        }

        let mut blocks: Vec<String> = reads.iter().map(|(n, r)| block(n, r)).collect();
        let found = with_graph(&(SOURCES.to_owned() + &blocks.concat()));
        let text = output(&found, "flat.nfnet");

        let is_slow = |name: &&str| name.starts_with(|c: char| c.is_ascii_uppercase());
        let (slow, fast): (Vec<&str>, Vec<&str>) = reads.keys().copied().partition(is_slow);
        let mut on_fast = reference(&fast, &reads);
        on_fast.push("divide".to_owned());
        let on_slow = reference(&slow, &reads);
        let reads_slow = fast
            .iter()
            .any(|b| reads[b].iter().any(|d| slow.contains(d)));
        let reads_fast = slow
            .iter()
            .any(|b| reads[b].iter().any(|d| fast.contains(d)));
        let expected = if reads_slow && !reads_fast {
            [vec!["clock".to_owned()], on_slow, on_fast].concat()
        } else {
            [vec!["clock".to_owned()], on_fast, on_slow].concat()
        };
        let graph = SOURCES.to_owned() + &blocks.concat();
        assert_eq!(order(&graph), expected, "round {round}: {reads:?}");

        // The order of the blocks in the file does not matter.
        for index in (1..blocks.len()).rev() {
            blocks.swap(index, random.next(index + 1));
        }
        let shuffled = with_graph(&(SOURCES.to_owned() + &blocks.concat()));
        assert_eq!(output(&shuffled, "flat.nfnet"), text, "round {round}");
    }
}

#[test]
fn large_graphs_compile_in_time() {
    // 600 blocks in a chain with a loop per block and one over all of them.
    let names: Vec<String> = (0..600).map(|index| format!("b{index}")).collect();
    let last = names.len() - 1;
    let blocks: String = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let before = names[index.checked_sub(1).unwrap_or(last)].as_str();
            let after = names[(index + 1).min(last)].as_str();
            block(name, &[before, after, name])
        })
        .collect();
    let files = with_graph(&(SOURCES.to_owned() + &blocks));
    let start = Instant::now();
    assert_eq!(output(&files, "flat.nfnet").matches("\nmod ").count(), 602);
    // About 2 s without optimisation. The bound leaves room for a loaded
    // machine and still finds one more factor of the number of blocks.
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(180), "{elapsed:?}");
}
