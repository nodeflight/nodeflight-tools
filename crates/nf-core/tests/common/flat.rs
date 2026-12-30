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

//! Small flat project with a catalog of its own, for tests of the compiler.

use nf_core::compile::{Compiled, compile};
use nf_core::diagnostic::Diagnostic;

use super::descriptions::{export_files, replace};
use super::projects::{Files, load, texts};

/// Modules with every kind of argument. `sum` takes any number of wires.
const MODULES: &str = r#"nodeflight-modules version=1
module clock {
    doc "Source of a schedule with a rate."
    arg s kind=scheduler dir=out { doc "S."; }
    arg f kind=const type=float quantity="1/time" min=1 { doc "F."; }
}
module trigger {
    doc "Source of a schedule without a rate."
    arg p kind=peripheral type=serial { doc "P."; }
    arg s kind=scheduler dir=out { doc "S."; }
    output n type=float quantity="1" { doc "N."; }
}
module divide {
    doc "Source that a schedule runs."
    arg in kind=scheduler dir=in { doc "In."; }
    arg out kind=scheduler dir=out { doc "Out."; }
    arg f kind=const type=int quantity="1/time" min=1 { doc "F."; }
}
module elapsed {
    doc "Time of a run."
    arg s kind=scheduler dir=in { doc "S."; }
    output t type=float quantity="time" { doc "T."; }
}
module gain {
    doc "Product."
    arg s kind=scheduler dir=in { doc "S."; }
    arg in kind=link type=float quantity="x" { doc "In."; }
    arg k kind=link type=float quantity="y" { doc "K."; }
    output out type=float quantity="x*y" { doc "Out."; }
}
module sum {
    doc "Sum."
    arg s kind=scheduler dir=in { doc "S."; }
    arg a kind=link type=float quantity="x" optional=#true { doc "A."; }
    arg b kind=link type=float quantity="x" optional=#true { doc "B."; }
    arg c kind=link type=float quantity="x" optional=#true { doc "C."; }
    output out type=float quantity="x" { doc "Out."; }
}
module show {
    doc "Reader without outputs."
    arg s kind=scheduler dir=in { doc "S."; }
    arg in kind=link type=float quantity="x" { doc "In."; }
    arg label kind=string optional=#true { doc "Label."; }
}
module wait {
    doc "Reader of a time."
    arg s kind=scheduler dir=in { doc "S."; }
    arg t kind=link type=float quantity="time" { doc "T."; }
}
module send {
    doc "User of a peripheral."
    arg port kind=peripheral type=serial { doc "Port."; }
    arg other kind=peripheral type=any optional=#true { doc "Other."; }
}
module every {
    doc "Constants."
    arg real kind=const type=float quantity="1" min=-1 max=1 default=0.5 { doc "Real."; }
    arg count kind=const type=int quantity="1" min=1 max=10 { doc "Count."; }
    arg flag kind=const type=bool default=#true { doc "Flag."; }
    arg free kind=const type=int quantity="1" optional=#true { doc "Free."; }
    arg on kind=link type=bool optional=#true { doc "On."; }
    output high type=bool { doc "High."; }
}
"#;

const PROJECT: &str = r#"nodeflight-project version=1
name flat
catalog "catalog"
top "top.nfgraph"
hardware "flat.nfhw"
variables "a.nfvars"
variables "b.nfvars"
output dir="/ext/nf"
"#;

/// Graph without an error, a warning or an info.
pub const GRAPH: &str = r#"nodeflight-graph version=1
schedule fast priority=4
param level type=float quantity="1" default=2 min=0 max=10
block clock module=clock { at 0 0; arg s=fast f=1000; }
block time module=elapsed { at 0 0; arg s=fast; }
block scaled module=gain { at 0 0; arg s=fast; input in from="time.t"; input k param=level; }
block view module=show { at 0 0; arg s=fast; input in from="scaled.out"; }
block port module=send { at 0 0; arg port=ser; }
block const module=every { at 0 0; arg count=3; }
"#;

const HARDWARE: &str = r#"nodeflight-hw version=1
peripheral ser instance=uart2 pin_tx=pin_a02
"#;

/// Path of the project file.
pub const NAME: &str = "flat.nfproj";

/// Returns the files of the project.
pub fn files() -> Files {
    let mut files = Files::new();
    for (path, bytes) in export_files() {
        files.insert(format!("catalog/{path}"), bytes);
    }
    for (path, text) in [
        ("catalog/modules/m.nfmod", MODULES),
        (
            "catalog/int/boot.nfnet",
            "begin boot 0.1\nend boot\ninc /ext/nf/main.nfnet\n",
        ),
        (NAME, PROJECT),
        ("top.nfgraph", GRAPH),
        ("flat.nfhw", HARDWARE),
        ("a.nfvars", "nodeflight-vars version=1\n"),
        ("b.nfvars", "nodeflight-vars version=1\n"),
    ] {
        files.insert(path.to_owned(), text.as_bytes().to_vec());
    }
    files
}

/// Edit of a file: path, text to replace, new text.
pub type Edit<'a> = (&'a str, &'a str, &'a str);

/// Returns the files of the project after edits.
pub fn edited(edits: &[Edit<'_>]) -> Files {
    let mut files = files();
    for (path, from, to) in edits {
        let bytes = files.get_mut(*path).expect("file exists");
        let text = std::str::from_utf8(bytes).expect("file is UTF-8");
        *bytes = replace(text, from, to).into_bytes();
    }
    files
}

/// Returns the files of the project with another graph. The hardware file has
/// no peripheral.
pub fn with_graph(nodes: &str) -> Files {
    let mut files = files();
    let graph = format!("nodeflight-graph version=1\n{nodes}");
    files.insert("top.nfgraph".to_owned(), graph.into_bytes());
    let hardware = b"nodeflight-hw version=1\n".to_vec();
    files.insert("flat.nfhw".to_owned(), hardware);
    files
}

/// Compiles the project.
pub fn build(files: &Files) -> Result<Compiled, Vec<Diagnostic>> {
    compile(&load(files, NAME).expect("project loads"))
}

/// Returns the diagnostics of the project, and whether it compiles.
pub fn report(files: &Files) -> (bool, Vec<String>) {
    match build(files) {
        Ok(compiled) => (true, texts(&compiled.diagnostics)),
        Err(errors) => (false, texts(&errors)),
    }
}

/// Returns what [`report`] gives without the infos of schedules that read each other,
/// for a test of something else.
pub fn report_without_heartbeats(files: &Files) -> (bool, Vec<String>) {
    let (compiles, mut found) = report(files);
    found.retain(|line| !line.contains(" info: [heartbeat info]: "));
    (compiles, found)
}

/// Returns the text of a file of the output.
pub fn output(files: &Files, name: &str) -> String {
    let compiled = build(files).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let file = compiled.files.into_iter().find(|file| file.name == name);
    let bytes = file.expect("output has the file").bytes;
    String::from_utf8(bytes).expect("output is ASCII")
}

/// Returns the instructions of the stage of the project, without comments and
/// blank lines.
pub fn stage(files: &Files) -> Vec<String> {
    let text = output(files, "flat.nfnet");
    let lines = text.lines();
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines.map(str::to_owned).collect()
}
