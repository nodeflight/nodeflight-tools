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

//! Project with a large top graph, for measurements.

use std::fmt::Write;

use super::projects::{Files, project};

/// Name of the project file.
pub const NAME: &str = "bench-lib.nfproj";

/// Size of the top graph, which is a grid of sums between generators and filters.
#[derive(Debug, Clone, Copy)]
pub struct GridSize {
    rows: usize,
    columns: usize,
    filters: usize,
}

impl GridSize {
    /// 150 blocks and 258 wires, 60 of them with bends.
    pub const BLOCKS_150: Self = Self {
        rows: 10,
        columns: 12,
        filters: 18,
    };
    /// 1000 blocks and 1918 wires, 470 of them with bends.
    pub const BLOCKS_1000: Self = Self {
        rows: 20,
        columns: 47,
        filters: 38,
    };
}

/// Returns a project whose top graph has 150 blocks.
pub fn files() -> Files {
    files_of(GridSize::BLOCKS_150)
}

/// Returns a project with a top graph of a size.
pub fn files_of(size: GridSize) -> Files {
    let mut files = project("bench-lib");
    files.insert("system.nfgraph".to_owned(), graph(size).into_bytes());
    files
}

fn graph(size: GridSize) -> String {
    let GridSize {
        rows,
        columns,
        filters,
    } = size;
    let mut graph = "nodeflight-graph version=1\n\nschedule fast priority=4\n".to_owned();
    graph += "schedule slow priority=2\n\n";
    graph += "block fast_src module=sch_timer {\n    at 0 -100\n    \
              arg timer=bench_tim schedule=fast frequency=1000\n}\n";
    graph += "block slow_src module=sch_decim {\n    at 160 -100\n    arg schedule_in=fast \
              schedule_out=slow decimation_factor=10 out_frequency=100\n}\n";
    let mut block = |name: &str, kind: &str, column: usize, row: usize, inputs: &[String]| {
        let (x, y) = (column * 160, row * 100);
        writeln!(graph, "block {name} {kind} {{\n    at {x} {y}").expect("a string takes any text");
        let schedule = if kind.starts_with("graph") {
            "loop"
        } else {
            "schedule"
        };
        writeln!(graph, "    arg {schedule}=fast").expect("a string takes any text");
        for input in inputs {
            writeln!(graph, "    {input}").expect("a string takes any text");
        }
        graph += "}\n";
    };
    for row in 0..rows {
        block(&format!("gen{row}"), "graph=\"wave/sine_gen\"", 0, row, &[]);
    }
    let output = |column: usize, row: usize| match column {
        0 => format!("gen{row}.out"),
        _ => format!("sum{column}_{row}.out"),
    };
    for column in 1..=columns {
        for row in 0..rows {
            let from = output(column - 1, (row + 1) % rows);
            let via = if row < rows / 2 {
                let (x, y) = (column * 160 - 30, row * 100);
                format!(
                    " {{\n        via {x} {}\n        via {x} {}\n    }}",
                    y + 110,
                    y + 40
                )
            } else {
                String::new()
            };
            let inputs = [
                format!("input a from=\"{}\"", output(column - 1, row)),
                format!("input b from=\"{from}\"{via}"),
            ];
            block(
                &format!("sum{column}_{row}"),
                "module=add_f",
                column,
                row,
                &inputs,
            );
        }
    }
    for index in 0..filters {
        let from = output(columns, index % rows);
        let (column, row) = (columns + 1 + index / rows, index % rows);
        let input = format!("input in from=\"{from}\"");
        block(
            &format!("lp{index}"),
            "graph=\"wave/lowpass1\"",
            column,
            row,
            &[input],
        );
    }
    graph
}
