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

//! Response times of the server for large files. The numbers depend on the
//! computer, so nothing asserts them:
//!
//! ```sh
//! cargo test --release -p nflsp --test timing -- --ignored --nocapture
//! ```

mod common;
mod process;

use std::fmt::Write;
use std::time::{Duration, Instant};

use process::{Directory, Server, position_of};
use serde_json::{Value, json};

/// Edits per file.
const EDITS: i32 = 40;

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let median = milliseconds(times[times.len() / 2]);
    let largest = milliseconds(times[times.len() - 1]);
    println!("  {what:<34} median {median:7.1} ms, largest {largest:7.1} ms");
}

/// Opens a file, then types into it. `place` is the word after which the text
/// goes in, and `inside` a name for the requests about a position.
fn measure(directory: &Directory, path: &str, place: &str, inside: &str) {
    let text = directory.read(path);
    println!(
        "{path}: {} lines, {} bytes",
        text.lines().count(),
        text.len()
    );
    let mut server = Server::start(directory);
    server.initialize(json!({}));
    let start = Instant::now();
    server.open(path, 0, &text);
    let published = server.diagnostics(path, Some(0));
    report("open to diagnostics", vec![start.elapsed()]);
    println!(
        "  findings: {}",
        published["diagnostics"].as_array().map_or(0, Vec::len)
    );

    let document = json!({ "textDocument": { "uri": directory.uri(path) } });
    let mut at = document.clone();
    at["position"] = position_of(&text, inside, 1);
    let mut range = document.clone();
    let last = json!({ "line": text.lines().count(), "character": 0 });
    range["range"] = json!({ "start": { "line": 0, "character": 0 }, "end": last });
    let requests: [(&str, &Value); 5] = [
        ("textDocument/semanticTokens/full", &document),
        ("textDocument/inlayHint", &range),
        ("textDocument/hover", &at),
        ("textDocument/completion", &at),
        ("textDocument/definition", &at),
    ];
    let mut times: Vec<Vec<Duration>> = vec![Vec::new(); requests.len()];
    let cursor = position_of(&text, place, place.len());
    let after =
        json!({ "line": cursor["line"], "character": cursor["character"].as_u64().map(|c| c + 1) });
    for version in 1..=EDITS {
        // One character in, one out.
        let (range, text) = if version % 2 == 1 {
            (json!({ "start": cursor, "end": cursor }), " ")
        } else {
            (json!({ "start": cursor, "end": after }), "")
        };
        server.change(path, version, json!([{ "range": range, "text": text }]));
        // Each request comes first after a change once in a while, and then
        // pays for what the others share.
        for index in 0..requests.len() {
            let index = (index + version as usize) % requests.len();
            let (method, params) = requests[index];
            let start = Instant::now();
            server.request(method, params.clone());
            times[index].push(start.elapsed());
        }
    }
    for ((method, _), times) in requests.iter().zip(times) {
        report(method, times);
    }
    let mut times = Vec::new();
    for version in EDITS + 1..EDITS + 11 {
        let range = json!({ "start": cursor, "end": cursor });
        let start = Instant::now();
        server.change(path, version, json!([{ "range": range, "text": " " }]));
        server.diagnostics(path, Some(version));
        times.push(start.elapsed());
    }
    report("edit to diagnostics, pause included", times);
    assert_eq!(server.finish(), Some(0));
}

/// Builds a graph with 500 blocks, each of which reads the one before.
fn large_graph() -> String {
    let mut graph = "nodeflight-graph version=1\n\nschedule fast priority=4\n\n".to_owned();
    graph += "param level type=float quantity=\"1\" default=2.0 min=0.0 max=10.0\n\n";
    graph += "block b000 module=elapsed {\n    at 0 0\n    arg s=fast\n}\n";
    graph += "block clock module=clock {\n    at 0 0\n    arg s=fast f=1000\n}\n";
    for index in 1..499 {
        let output = if index == 1 { "t" } else { "out" };
        write!(
            graph,
            "block b{index:03} module=gain {{\n    at {} 0\n    arg s=fast\n    \
             input in from=\"b{:03}.{output}\"\n    input k param=level\n}}\n",
            index * 10,
            index - 1,
        )
        .expect("a string takes any text");
    }
    graph
}

/// Builds a graph with 400 instances of a graph with 20 blocks.
fn many_instances() -> (String, String) {
    let mut top = "nodeflight-graph version=1\n\nschedule fast priority=4\n\n".to_owned();
    top += "block clock module=clock {\n    at 0 0\n    arg s=fast f=1000\n}\n";
    for index in 0..400 {
        write!(
            top,
            "block i{index:03} graph=chain {{\n    at {} 0\n    arg run=fast\n}}\n",
            index * 10
        )
        .expect("a string takes any text");
    }
    let mut graph = "nodeflight-graph version=1\n\nschedule run\n\n".to_owned();
    graph += "param level type=float quantity=\"1\" default=2.0 min=0.0 max=10.0\n\n";
    graph += "block b00 module=elapsed {\n    at 0 0\n    arg s=run\n}\n";
    for index in 1..20 {
        let output = if index == 1 { "t" } else { "out" };
        write!(
            graph,
            "block b{index:02} module=gain {{\n    at {} 0\n    arg s=run\n    \
             input in from=\"b{:02}.{output}\"\n    input k param=level\n}}\n",
            index * 10,
            index - 1,
        )
        .expect("a string takes any text");
    }
    (top, graph)
}

#[test]
#[ignore = "measures times, without a result to check"]
fn many_uses() {
    let directory = Directory::new();
    for (path, bytes) in common::core::flat::files() {
        directory.write(&path, &bytes);
    }
    let (top, chain) = many_instances();
    directory.write("top.nfgraph", top.as_bytes());
    directory.write("chain.nfgraph", chain.as_bytes());
    let project = directory.read("flat.nfproj");
    let project = project.replacen("\noutput ", "\ngraph chain \"chain.nfgraph\"\n\noutput ", 1);
    directory.write("flat.nfproj", project.as_bytes());
    directory.write("flat.nfhw", b"nodeflight-hw version=1\n");
    measure(
        &directory,
        "chain.nfgraph",
        "block b10 module=gain",
        "level type",
    );
}

#[test]
#[ignore = "measures times, without a result to check"]
fn large_files() {
    let directory = Directory::new();
    for (path, bytes) in common::core::flat::files() {
        directory.write(&format!("project/{path}"), &bytes);
    }
    directory.write("project/top.nfgraph", large_graph().as_bytes());
    directory.write("project/flat.nfhw", b"nodeflight-hw version=1\n");
    for (path, bytes) in common::tree("firmware") {
        directory.write(&format!("firmware/{path}"), &bytes);
    }
    measure(
        &directory,
        "project/top.nfgraph",
        "block b250 module=gain",
        "level type",
    );
    let chip = "firmware/src/platform/stm32f7xx/stm32f7xx.nfchip";
    measure(
        &directory,
        chip,
        "uart uart1 USART1 0 variant=f72x_f74x",
        "uart1 USART1",
    );
    let boot = "firmware/deployments/nucleo-f746zg/boot.nfnet";
    measure(&directory, boot, "begin boot 0.1", "stdout");
}
