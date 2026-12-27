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

use nf_app::{Origin, Workspace};
use nf_core::netlist::Directory;
use support::commands;
use support::common::large;

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
    let median = milliseconds(times[times.len() / 2]);
    let largest = milliseconds(times[times.len() - 1]);
    println!("{what:<36} median {median:6.2} ms, largest {largest:6.2} ms");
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
            r#"{{"op":"set_via","in":"system.nfgraph","block":"{name}","input":"in_2","via":[[{0},{1}],[{0},{2}]]}}"#,
            x - 30,
            y + 110,
            y + 40
        );
        let has_bends = row < 5;
        [Some(at), has_bends.then_some(via)].into_iter().flatten()
    });
    format!("[{}]", commands.collect::<Vec<_>>().join(","))
}

#[test]
#[ignore = "measures times, without a result to check"]
fn large_graph() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("timing");
    for (path, bytes) in large::files() {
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
    measure("changed_in_storage", 20, |_| drop(w.changed_in_storage()));
}
