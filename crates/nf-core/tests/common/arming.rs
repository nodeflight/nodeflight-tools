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

//! Modules with the link type `arming`, a class and a warning, on the catalog of
//! [`flat`](super::flat).

use super::nested;
use super::projects::Files;

/// Modules around a permit. `motor` reads one, and `lamp` can.
pub const MODULES: &str = r#"nodeflight-modules version=2
module arming_gate {
    doc "Grants the permit after an arming sequence."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg pre_arm kind=link type=bool { doc "First switch."; }
    arg arm kind=link type=bool { doc "Second switch."; }
    arg arm_criteria kind=link type=bool { doc "Allows to arm."; }
    arg run_criteria kind=link type=bool { doc "Keeps the permit."; }
    output out type=arming { doc "Permit."; }
}
module arming_to_bool {
    doc "State of a permit."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg in kind=link type=arming { doc "Permit."; }
    output out type=bool { doc "State."; }
}
module arming_always {
    doc "Grants the permit at all times."
    class dangerous
    warning "Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    output out type=arming { doc "Permit."; }
}
module arming_from_bool {
    doc "Grants the permit while a bool is true."
    class dangerous
    warning "Permit in one step, without an arming sequence: a switch that is on when the netlist is loaded or the receiver connects can start motors and other outputs at once."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg in kind=link type=bool { doc "Permit."; }
    output out type=arming { doc "Permit."; }
}
module motor {
    doc "Drives a motor."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg armed kind=link type=arming { doc "Permit."; }
    arg speed kind=link type=float quantity="1" optional=#true { doc "Speed."; }
}
module lamp {
    doc "Shows a permit."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg armed kind=link type=arming optional=#true { doc "Permit."; }
}
module experiment {
    doc "Has a class only."
    class dangerous
}
module notice {
    doc "Has a warning only."
    warning "Needs a \"cooled\" board."
}
"#;

/// Path of the modules in a project.
pub const PATH: &str = "catalog/modules/arming.nfmod";

/// Block `switch` with the output `high`, a bool, and `gate` with the output `out`,
/// a permit, on lines 6 and 7 of the top graph.
pub const GATE: &str = r#"block switch module=every { at 0 200; arg count=3; }
block gate module=arming_gate { at 200 200; arg schedule=fast; input pre_arm from="switch.high"; input arm from="switch.high"; input arm_criteria from="switch.high"; input run_criteria from="switch.high"; }
"#;

/// Returns the files of a project like [`nested::project`] with the modules.
pub fn project(top: &str, graphs: &[(&str, &str)]) -> Files {
    let mut files = nested::project(top, graphs);
    files.insert(PATH.to_owned(), MODULES.as_bytes().to_vec());
    files
}
