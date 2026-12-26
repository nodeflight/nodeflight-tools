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

//! Projects with graphs beside the top graph, on the catalog of
//! [`flat`](super::flat).

use super::flat::{NAME, output, with_graph};
use super::projects::Files;

/// Nodes of the project file, and files with their content. The first line of
/// a KDL file, its format node, is added.
pub struct Nested<'a> {
    /// Nodes `library` and `graph`.
    pub lists: &'a str,
    /// Nodes `stage`.
    pub stages: &'a str,
    pub top: &'a str,
    pub files: &'a [(&'a str, &'a str)],
}

/// Schedule `fast` at 1000 Hz and `slow` at 100 Hz, on lines 2 to 5 of the top
/// graph.
pub const SOURCES: &str = "schedule fast priority=2
schedule slow priority=1
block clock module=clock { at 0 0; arg s=fast f=1000; }
block divide module=divide { at 0 0; arg in=fast out=slow f=100; }
";

impl Nested<'_> {
    /// Returns the files of the project. The list of libraries and graphs
    /// starts on line 4 of the project file, `output` follows it.
    pub fn files(&self) -> Files {
        let mut files = with_graph(self.top);
        let Self { lists, stages, .. } = self;
        let project = format!(
            "nodeflight-project version=1
name flat
catalog \"catalog\"
{lists}
output dir=\"/ext/nf\" {{
{stages}
}}
top \"top.nfgraph\"
variables \"a.nfvars\"
variables \"b.nfvars\"
"
        );
        files.insert(NAME.to_owned(), project.into_bytes());
        files.remove("flat.nfhw");
        for (path, text) in self.files {
            let format = match path.rsplit_once('.') {
                Some((_, "nfgraph")) => "graph",
                Some((_, "nflib")) => "library",
                Some((_, "nfvars")) => "vars",
                Some((_, "nfhw")) => "hw",
                _ => panic!("{path} has another format"),
            };
            let text = format!("nodeflight-{format} version=1\n{text}");
            files.insert((*path).to_owned(), text.into_bytes());
        }
        files
    }
}

/// Returns the files of a project with `SOURCES` in its top graph, and with
/// graphs of its own by name.
pub fn project(top: &str, graphs: &[(&str, &str)]) -> Files {
    let lists = graphs
        .iter()
        .map(|(name, _)| format!("graph {name} \"{name}.nfgraph\";"));
    let paths: Vec<_> = graphs
        .iter()
        .map(|(name, text)| (format!("{name}.nfgraph"), *text))
        .collect();
    let paths: Vec<_> = paths.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    Nested {
        lists: &lists.collect::<String>(),
        stages: "",
        top: &format!("{SOURCES}{top}"),
        files: &paths,
    }
    .files()
}

/// Returns the lines of a file of the output with a keyword, without it. A
/// feedback annotation counts as `feedback`, a rate annotation as `rate`.
pub fn lines(files: &Files, name: &str, keywords: &[&str]) -> Vec<String> {
    let text = output(files, name);
    let lines = text.lines().map(|line| line.trim_start_matches("#@ "));
    let is_wanted = |line: &&str| {
        let first = line.split(' ').next().unwrap_or_default();
        keywords.contains(&first)
    };
    lines.filter(is_wanted).map(str::to_owned).collect()
}
