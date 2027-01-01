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

//! Filters of the firmware whose coefficients are vectors, on the catalog of
//! [`flat`](super::flat).

use super::nested;
use super::projects::Files;

/// Description files of the filters, by name.
const MODULES: [&str; 3] = ["lowpass2.nfmod", "notch.nfmod", "bandpass.nfmod"];

/// Param `speed` and the block `nc`, whose output `coef` has the 4 coefficients of
/// a notch, on lines 6 and 7 of the top graph.
pub const COEF: &str = r#"param speed type=float quantity="angle/time" default=1257
block nc module=notch_coef_f { at 0 200; arg schedule=fast width=126 min=300; input frequency param=speed; }
"#;

/// Returns a block that reads `coef` as its coefficients.
pub fn notch(name: &str, schedule: &str, coef: &str) -> String {
    format!(
        "block {name} module=notch_apply_f {{ at 0 0; arg schedule={schedule}; input in from=\"time.t\"; input coef from=\"{coef}\"; }}\n"
    )
}

/// Block `time` with the output `t`.
pub const TIME: &str = "block time module=elapsed { at 0 0; arg s=fast; }\n";

/// Adds the filters and the quantities of the firmware to a project.
pub fn add(files: &mut Files) {
    let read = |path: &str| {
        let path = super::root().join("firmware/src").join(path);
        std::fs::read(path).expect("fixture is readable")
    };
    for name in MODULES {
        files.insert(
            format!("catalog/modules/{name}"),
            read(&format!("fundamentals/filter/{name}")),
        );
    }
    let units = "units.nfunits";
    files.insert(format!("catalog/{units}"), read(&format!("core/{units}")));
}

/// Returns the files of a project like [`nested::project`] with the filters.
pub fn project(top: &str, graphs: &[(&str, &str)]) -> Files {
    let mut files = nested::project(top, graphs);
    add(&mut files);
    files
}
