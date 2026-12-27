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

//! Symbols of the modules of [`flat`](super::flat).

use super::flat;
use super::projects::Files;

/// Path of the symbol file in the project.
pub const PATH: &str = "catalog/modules/m.nfsym";

/// Path of the module file in the project.
pub const MODULES: &str = "catalog/modules/m.nfmod";

/// Symbols of `gain` and `sum`.
pub const SYMBOLS: &str = r#"// Symbols of m.nfmod
nodeflight-symbols version=1

symbol product width=40 height=40 {
    circle 0 0 radius=20
    line -6 -6 6 6
    line -6 6 6 -6
    port k side=bottom
}

symbol amplifier width=80 height=40 {
    polygon -40 -20 -40 20 40 0
    origin -12 0
    param-name 0 0
}

symbol sum width=60 height=40 {
    rectangle -30 -20 30 20 radius=4
    curve 6 -11 3 -14 0 -12 -0.5 -7
    port a text="+"
    port b text="−" side=bottom
}
"#;

/// Returns the project with symbols of two modules, without a finding.
pub fn files() -> Files {
    let mut files = flat::edited(&[
        (MODULES, "version=1", "version=2"),
        (
            MODULES,
            "    doc \"Product.\"\n",
            "    doc \"Product.\"\n    symbol product\n    symbol amplifier when=param\n",
        ),
        (
            MODULES,
            "    doc \"Sum.\"\n",
            "    doc \"Sum.\"\n    symbol sum\n",
        ),
    ]);
    files.insert(PATH.to_owned(), SYMBOLS.as_bytes().to_vec());
    files
}
