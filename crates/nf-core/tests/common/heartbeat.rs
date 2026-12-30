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

//! Modules with the link type `heartbeat`, on the catalog of [`flat`](super::flat).

use super::flat::with_graph;
use super::projects::Files;

/// The modules around a heartbeat, a gate that reads bools of two schedules, and the
/// monitor of the firmware before the type.
pub const MODULES: &str = r#"nodeflight-modules version=2
module heartbeat_source {
    doc "Issues a heartbeat on each run."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    output out type=heartbeat { doc "Heartbeat."; }
}
module heartbeat_source_gated {
    doc "Issues a heartbeat on each run while a bool is true."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg healthy kind=link type=bool { doc "Condition."; }
    output out type=heartbeat { doc "Heartbeat."; }
}
module heartbeat_monitor {
    doc "Tells whether a heartbeat is young."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg in kind=link type=heartbeat { doc "Heartbeat."; }
    arg max_age kind=const type=float quantity="time" min=0.001 max=60.0 { doc "Age."; }
    output healthy type=bool { doc "State."; }
}
module sch_monitor {
    doc "Tells whether a schedule runs."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg monitored kind=scheduler dir=in { doc "Other schedule."; }
    arg max_age kind=const type=float quantity="time" min=0.0 max=60.0 { doc "Age."; }
    output healthy type=bool { doc "State."; }
}
module permit {
    doc "Gives and takes a permit."
    arg schedule kind=scheduler dir=in { doc "Schedule."; }
    arg in kind=link type=arming optional=#true { doc "Permit."; }
    output out type=arming { doc "Permit."; }
}
"#;

/// Returns the files of a project with the top graph `nodes` and the modules.
pub fn project(nodes: &str) -> Files {
    let mut files = with_graph(nodes);
    let path = "catalog/modules/heartbeat.nfmod".to_owned();
    files.insert(path, MODULES.as_bytes().to_vec());
    files
}
