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

//! Flat project with modules whose last argument is a list of inputs.

use super::flat::with_graph;
use super::projects::Files;

/// Path of the modules.
pub const PATH: &str = "catalog/modules/lists.nfmod";

/// Modules with a list of either least number of inputs. `pick` has an input beside it.
pub const MODULES: &str = r#"nodeflight-modules version=2
module total {
    doc "Sum."
    arg s kind=scheduler dir=in { doc "S."; }
    arg in kind=link type=float quantity="x" list=0 { doc "Terms."; }
    output out type=float quantity="x" { doc "Out."; }
}
module all {
    doc "Operands."
    arg s kind=scheduler dir=in { doc "S."; }
    arg in kind=link type=bool list=1 { doc "Operands."; }
    output out type=bool { doc "Out."; }
}
module pick {
    doc "Selection."
    arg s kind=scheduler dir=in { doc "S."; }
    arg a kind=link type=float quantity="1" { doc "Index."; }
    arg in kind=link type=float quantity="x" list=0 { doc "Values."; }
    output out type=float quantity="x" { doc "Out."; }
}
"#;

/// Schedules, params and sources for the blocks of a test.
const HEAD: &str = r#"schedule fast priority=4
schedule slow priority=2
param level type=float quantity="1" default=2 min=0 max=10
param on type=bool default=#true
block clock module=clock { at 0 0; arg s=fast f=1000; }
block clock2 module=clock { at 0 0; arg s=slow f=100; }
block time module=elapsed { at 0 0; arg s=fast; }
"#;

/// Returns the project with these nodes after those of [`HEAD`].
pub fn files(nodes: &str) -> Files {
    let mut files = with_graph(&format!("{HEAD}{nodes}"));
    files.insert(PATH.to_owned(), MODULES.as_bytes().to_vec());
    files
}
