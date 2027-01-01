//! Modules whose blocks others name, as a recorder and its values.

use super::flat::{self, NAME};
use super::nested;
use super::projects::Files;

const MODULES: &str = r#"nodeflight-modules version=2
module recorder {
    doc "Records samples."
    arg schedule kind=scheduler dir=in { doc "S."; }
    arg channels kind=const type=int quantity="1" min=1 max=255 default=8 { doc "C."; }
    arg buffer kind=const type=int quantity="1" min=384 default=49152 { doc "B."; }
    arg decimation kind=const type=int quantity="1" min=1 default=1 { doc "D."; }
    arg run kind=link type=bool optional=#true { doc "R."; }
}
module rec_f {
    doc "Adds a float."
    arg recorder kind=string instance=recorder { doc "R."; }
    arg value kind=link type=float quantity="x" { doc "V."; }
}
module rec_b {
    doc "Adds a bool."
    arg recorder kind=string instance=recorder { doc "R."; }
    arg value kind=link type=bool { doc "V."; }
}
"#;

/// Recorders `quick` and `slow_rec` with a value each.
pub const BLOCKS: &str = "block time module=elapsed { at 0 0; arg s=fast; }
block quick module=recorder { at 0 0; arg schedule=fast decimation=4; }
block slow_rec module=recorder { at 0 0; arg schedule=slow; }
block a_t module=rec_f { at 0 0; arg recorder=quick; input value from=\"time.t\"; }
block b_t module=rec_f { at 0 0; arg recorder=slow_rec; input value from=\"time.t\"; }
";

/// Returns the files of a project with the modules, `nodes` in its top graph, stages,
/// and graphs of its own by name.
pub fn project(nodes: &str, stages: &str, graphs: &[(&str, &str)]) -> Files {
    let mut files = nested::project(nodes, graphs);
    files.insert("catalog/modules/recorder.nfmod".to_owned(), MODULES.into());
    if !stages.is_empty() {
        super::projects::edit(
            &mut files,
            NAME,
            "output dir=\"/ext/nf\" {\n",
            &format!("output dir=\"/ext/nf\" {{\n{stages}\n"),
        );
    }
    files
}

/// Returns the names in the `mod` lines of the output.
pub fn lines(files: &Files, name: &str) -> Vec<String> {
    let text = flat::output(files, name);
    let lines = text.lines().filter_map(|line| line.strip_prefix("mod "));
    lines.map(ToOwned::to_owned).collect()
}
