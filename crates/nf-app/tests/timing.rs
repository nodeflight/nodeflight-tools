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

//! Times of the operations that an editor waits for. The numbers depend on the
//! computer, so nothing asserts them:
//!
//! ```sh
//! cargo test --release -p nf-app --test timing -- --ignored --nocapture
//! ```

mod support;

use std::hint::black_box;
use std::time::{Duration, Instant};

use nf_app::{Basis, GraphCopy, Origin, Workspace};
use nf_core::compile::Wiring;
use nf_core::model::{Name, Point, WireReference};
use nf_core::netlist::Directory;
use support::common::large;
use support::{commands, selection};

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
    let median = milliseconds(times[times.len() / 2]);
    let largest = milliseconds(times[times.len() - 1]);
    println!("{what:<40} median {median:6.2} ms, largest {largest:6.2} ms");
}

fn measure(what: &str, count: usize, mut run: impl FnMut(usize)) {
    let times = (0..count).map(|index| {
        let start = Instant::now();
        run(index);
        start.elapsed()
    });
    report(what, times.collect());
}

/// Returns a batch that moves blocks and the bends of their wires.
fn moves(blocks: usize, index: usize) -> String {
    let y = (index % 2) * 20;
    let commands = (0..blocks).flat_map(|block| {
        let (column, row) = (block / 10 + 1, block % 10);
        let name = format!("sum{column}_{row}");
        let (x, y) = (column * 160, row * 100 + y);
        let at = format!(r#"{{"op":"move_block","in":"system.nfgraph","name":"{name}","at":[{x},{y}]}}"#);
        let via = format!(
            r#"{{"op":"set_via","in":"system.nfgraph","block":"{name}","input":"b","via":[[{0},{1}],[{0},{2}]]}}"#,
            x - 30,
            y + 110,
            y + 40
        );
        let has_bends = row < 5;
        [Some(at), has_bends.then_some(via)].into_iter().flatten()
    });
    format!("[{}]", commands.collect::<Vec<_>>().join(","))
}

/// Measures the ways of blocks through the clipboard.
fn copies(w: &mut Workspace<Directory>, what: &str, copied: &[String]) {
    let blocks = selection(copied.iter().map(String::as_str), []);
    let project = w.snapshot().expect("project loads");
    let copy = || project.copy("system.nfgraph", &blocks);
    let copy = || copy().expect("blocks exist").copy;
    measure(&format!("copy, {what}"), 20, |_| {
        drop(black_box(copy().to_text()))
    });
    let text = copy().to_text();
    let paste = || {
        let copy = GraphCopy::parse(&text).expect("text is a copy");
        let paste = project.paste("system.nfgraph", &copy, Point { x: 0, y: 2000 });
        paste.expect("parts are known")
    };
    measure(&format!("commands of a paste, {what}"), 20, |_| {
        drop(black_box(paste()))
    });
    let paste = paste();
    measure(&format!("apply, paste of {what}"), 20, |_| {
        let basis = Basis::Complete(&paste.revisions);
        let applied = w.apply_from(Origin::User, "Paste", &paste.commands, basis);
        applied.expect("batch applies");
        w.undo(Origin::User).expect("step exists");
    });
    let removals = copied
        .iter()
        .map(|name| format!(r#"{{"op":"remove_block","in":"system.nfgraph","name":"{name}"}}"#));
    let removals = commands(&format!("[{}]", removals.collect::<Vec<_>>().join(",")));
    measure(&format!("apply, cut of {what}"), 20, |_| {
        w.apply(Origin::User, "Cut", &removals)
            .expect("batch applies");
        w.undo(Origin::User).expect("step exists");
    });
}

/// Returns values for the instances of the large graph.
fn values() -> String {
    let gen_values =
        |index| format!("value \"gen{index}/amp\" 1.5\nvalue \"gen{index}/omega\" 3.0\n");
    let gen_values: String = (0..10).map(gen_values).collect();
    let lp_values = (0..18).map(|index| format!("value \"lp{index}/gain\" 25.0\n"));
    let lp_values: String = lp_values.collect();
    format!("nodeflight-vars version=1\n\n{gen_values}{lp_values}")
}

#[test]
#[ignore = "measures times, without a result to check"]
fn large_graph() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("timing");
    let mut files = large::files();
    files.insert("variables.nfvars".to_owned(), values().into_bytes());
    for (path, bytes) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("file has a directory"))
            .expect("directory is writable");
        std::fs::write(path, bytes).expect("file is writable");
    }
    let mut w = Workspace::open(Directory(root), large::NAME).expect("project file is readable");
    w.compile().expect("project has no errors");
    measure("compile", 20, |_| drop(black_box(w.compile())));
    for blocks in [1, 10, 100] {
        let what = format!("apply, {blocks} moved blocks");
        measure(&what, 20, |index| {
            let batch = commands(&moves(blocks, index + 1));
            let applied = w
                .apply(Origin::User, "Move", &batch)
                .expect("batch applies");
            assert_eq!(applied.files.len(), 1);
        });
    }
    measure("undo", 20, |_| {
        drop(w.undo(Origin::User).expect("step exists"))
    });
    measure("redo", 20, |_| {
        drop(w.redo(Origin::User).expect("step exists"))
    });
    measure("reload", 20, |_| {
        drop(w.reload().expect("files are readable"))
    });
    // Batches that an action in a window gives.
    let graph = r#""in":"system.nfgraph""#;
    let edits = [
        (
            "rotate",
            r#"{"op":"move_block",G,"name":"sum5_3","at":[830,280]},
               {"op":"orient_block",G,"name":"sum5_3","orient":"down"},
               {"op":"set_via",G,"block":"sum5_3","input":"b","via":[]}"#,
        ),
        (
            "rename",
            r#"{"op":"rename_block",G,"name":"sum5_3","to":"other"}"#,
        ),
        ("remove", r#"{"op":"remove_block",G,"name":"sum5_3"}"#),
        (
            "connect",
            r#"{"op":"connect",G,"block":"sum5_3","input":"a","from":"gen3.out"}"#,
        ),
    ];
    for (name, batch) in edits {
        let batch = commands(&format!("[{}]", batch.replace('G', graph)));
        measure(&format!("apply, {name}"), 20, |_| {
            w.apply(Origin::User, name, &batch).expect("batch applies");
            w.undo(Origin::User).expect("step exists");
        });
    }
    let modules = (0..20).map(|block| format!("sum{}_{}", block / 10 + 1, block % 10));
    copies(&mut w, "20 blocks", &modules.collect::<Vec<_>>());
    let instances = (0..20).map(|block| match block {
        0..10 => format!("gen{block}"),
        _ => format!("lp{}", block - 10),
    });
    copies(&mut w, "20 instances", &instances.collect::<Vec<_>>());
    // No input that has a wire takes the integral of the value that it carries.
    let integral = r#"[{"op":"add_block","in":"system.nfgraph","name":"integral","module":"int_f","at":[0,2000],
        "arg":{"schedule":"fast"},"input":{"in":{"from":"gen0.out"}}}]"#;
    let added = w.apply(Origin::User, "Add", &commands(integral));
    added.expect("batch applies");
    let project = w.loaded().expect("project loads");
    let wiring = || Wiring::of(project, "system.nfgraph").expect("graph exists");
    measure("ends of the wires", 20, |_| drop(black_box(wiring())));
    let wiring = wiring();
    let sources: Vec<_> = wiring.all_sources().iter().collect();
    let targets: Vec<_> = wiring.all_targets().iter().collect();
    measure("targets of a source", sources.len(), |index| {
        drop(black_box(wiring.targets(sources[index], &[])))
    });
    measure("targets of a moved wire", targets.len(), |index| {
        let source = sources[index % sources.len()];
        drop(black_box(
            wiring.targets(source, std::slice::from_ref(targets[index])),
        ))
    });
    measure("sources of a target", targets.len(), |index| {
        drop(black_box(wiring.sources(targets[index], &[])))
    });
    let integral = WireReference::Output {
        block: Name::new("integral").expect("name is valid"),
        output: Name::new("out").expect("name is valid"),
    };
    assert!(wiring.targets(&integral, &[]).len() < targets.len() / 2);
    measure("targets of the integral", 20, |_| {
        drop(black_box(wiring.targets(&integral, &[])))
    });
    measure("changed_in_storage", 20, |_| drop(w.changed_in_storage()));
}

/// Measures a rename with scenarios that use the old name, which are loaded twice.
#[test]
#[ignore = "measures times, without a result to check"]
fn renames_with_scenarios() {
    let scenario = r#"nodeflight-scenario version=1
project "../bench-lib.nfproj"
catalog "../catalog"
duration 1.0
record "sum5_3.out"
"#;
    let batch = r#"[{"op":"rename_block","in":"system.nfgraph","name":"sum5_3","to":"other"}]"#;
    let batch = commands(batch);
    let sizes = [
        (150, large::GridSize::BLOCKS_150),
        (1000, large::GridSize::BLOCKS_1000),
    ];
    for (blocks, size) in sizes {
        for count in [0, 1, 10] {
            let name = format!("timing-{blocks}-{count}");
            let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
            let mut files = large::files_of(size);
            let scenarios = (0..count).map(|index| format!("scenarios/{index}.nfscen"));
            files.extend(scenarios.map(|path| (path, scenario.into())));
            for (path, bytes) in files {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().expect("file has a directory"))
                    .expect("directory is writable");
                std::fs::write(path, bytes).expect("file is writable");
            }
            let w = Workspace::open(Directory(root), large::NAME);
            let mut w = w.expect("project file is readable");
            measure(&format!("{blocks} blocks, {count} scenarios"), 20, |_| {
                let applied = w.apply(Origin::User, "Rename", &batch);
                let scenarios = applied.expect("batch applies").scenarios(w.storage());
                assert_eq!(scenarios.len(), count);
                w.undo(Origin::User).expect("step exists");
            });
        }
    }
}
