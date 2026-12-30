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

//! Parameters that changed since the start of a device, compared with projects.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::Duration;

use common::{Device, FINAL, Project};
use nf_device::parameters::Parameters;
use nf_device::running::RunningConfiguration;
use nf_device::since_start::{ChangedParameter, Changes, InProject, Use};
use nf_device::{Build, Failure, Port};
use nfcp::param::{Setting, Value};

/// Second configuration, which the device does not run.
const OTHER_WIRING: (&str, &str) = ("frequency=1000", "frequency=500");

fn build(project: &Project) -> Build {
    Build::read(Path::new(&project.build().out())).expect("build is valid")
}

fn read(device: &Device) -> (RunningConfiguration, Parameters) {
    let port = Port::new(Path::new("sim"), device);
    let mut client = port.client().expect("port opens");
    let mut session = client.open().expect("session opens");
    let running = RunningConfiguration::read(&mut session, None).expect("files are those");
    let parameters = Parameters::read(&mut session).expect("device answers");
    (running, parameters)
}

fn changes(device: &Device, build: &Build) -> Changes {
    let (running, parameters) = read(device);
    running.changes_since_start(build, &parameters)
}

fn set(device: &Device, name: &str, value: f32) {
    device.simulator().set_parameter(name, Value::Float(value));
}

fn changed(name: &str, start: f32, device: f32, project: InProject) -> ChangedParameter {
    ChangedParameter {
        name: name.to_owned(),
        start: Value::Float(start),
        device: Value::Float(device),
        project,
    }
}

fn keepable(value: f32) -> InProject {
    let value = Value::Float(value);
    InProject::Keepable { value }
}

/// Returns the use by the second input, whose argument follows the schedule and the first one.
fn at_input_b(instance: &str, module: &str) -> Use {
    Use {
        instance: instance.to_owned(),
        module: module.to_owned(),
        argument: 3,
    }
}

/// Compares a device with `gen_amp` 2 in place of 1 with an edited project. Returns what the
/// project has for the parameter.
#[track_caller]
fn of_amplitude(device: &Device, project: &Project) -> InProject {
    set(device, "gen_amp", 2.0);
    let changes = changes(device, &build(project));
    let [changed] = <[ChangedParameter; 1]>::try_from(changes.changed).unwrap();
    assert_eq!(changed.name, "gen_amp");
    changed.project
}

#[test]
fn changed_values_are_found_with_any_wiring() {
    let project = Project::new("since_start_wiring");
    let device = Device::running(&project);
    assert_eq!(changes(&device, &build(&project)).changed, []);

    set(&device, "gen_amp", 2.0);
    set(&device, "lp_gain", 12.0);
    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    let expected = Changes {
        changed: vec![
            changed("gen_amp", 1.0, 2.0, keepable(1.0)),
            changed("lp_gain", 10.0, 12.0, keepable(20.0)),
        ],
        missing: Vec::new(),
        unknown: Vec::new(),
    };
    assert_eq!(changes(&device, &build(&project)), expected);

    project.edit("system.nfgraph", OTHER_WIRING.0, OTHER_WIRING.1);
    let build = build(&project);
    let (running, parameters) = read(&device);
    let failure = running.compare(&build, &parameters).unwrap_err();
    assert!(matches!(failure, Failure::OtherConfiguration(_)));
    assert_eq!(running.changes_since_start(&build, &parameters), expected);
}

#[test]
fn a_project_without_the_param_keeps_no_value() {
    let project = Project::new("since_start_missing_param");
    let device = Device::running(&project);
    project.edit("variables.nfvars", "gen_amp", "gen_other");
    project.edit("system.nfgraph", "param=gen_amp", "param=gen_other");
    project.edit("system.nfgraph", "param gen_amp", "param gen_other");
    assert_eq!(of_amplitude(&device, &project), InProject::MissingParam);
}

#[test]
fn another_module_keeps_no_value() {
    let project = Project::new("since_start_other_module");
    let device = Device::running(&project);
    let text = project.read("system.nfgraph");
    let other = |module: &str, name: &str| InProject::OtherUse {
        device: vec![at_input_b("gen_amp_m", "mul_f")],
        project: vec![at_input_b(name, module)],
    };
    project.edit(
        "system.nfgraph",
        "block gen_amp_m module=mul_f",
        "block gen_amp_m module=add_f",
    );
    assert_eq!(of_amplitude(&device, &project), other("add_f", "gen_amp_m"));

    // The name has another meaning in this project.
    project.write("system.nfgraph", &text.replace("gen_amp_m", "scaled"));
    assert_eq!(of_amplitude(&device, &project), other("mul_f", "scaled"));

    // One more module uses the value.
    let shared = text.replace("input b param=gen_offset", "input b param=gen_amp");
    project.write("system.nfgraph", &shared);
    let expected = InProject::OtherUse {
        device: vec![at_input_b("gen_amp_m", "mul_f")],
        project: vec![at_input_b("gen", "add_f"), at_input_b("gen_amp_m", "mul_f")],
    };
    assert_eq!(of_amplitude(&device, &project), expected);
}

#[test]
fn another_input_of_the_same_module_keeps_no_value() {
    let project = Project::new("since_start_other_input");
    let device = Device::running(&project);
    let text = String::from_utf8(device.simulator().file(FINAL[2]).unwrap()).unwrap();
    let moved = text.replace("gen_sin.out @gen_amp", "@gen_amp gen_sin.out");
    assert_ne!(moved, text);
    device.hold(&[(FINAL[2].to_owned(), moved.into_bytes())]);
    let input_a = Use {
        argument: 2,
        ..at_input_b("gen_amp_m", "mul_f")
    };
    let expected = InProject::OtherUse {
        device: vec![input_a],
        project: vec![at_input_b("gen_amp_m", "mul_f")],
    };
    assert_eq!(of_amplitude(&device, &project), expected);
}

#[test]
fn a_module_that_is_not_known_keeps_no_value() {
    let project = Project::new("since_start_unknown_module");
    let device = Device::running(&project);
    // The same type of module does not show that the instance is the same one.
    let bench = String::from_utf8(device.simulator().file(FINAL[2]).unwrap()).unwrap();
    let line = "mod dt print_f fast tf_us.out 1000";
    let unnamed = bench.replace(line, "mod - print_f fast @gen_amp 1000");
    assert_ne!(unnamed, bench);
    device.hold(&[(FINAL[2].to_owned(), unnamed.into_bytes())]);
    assert_eq!(of_amplitude(&device, &project), InProject::UnknownModule);

    // No module on either side.
    let unused = |text: &str| text.replace("gen_sin.out @gen_amp", "gen_sin.out @gen_offset");
    device.hold(&[(FINAL[2].to_owned(), unused(&bench).into_bytes())]);
    project.edit("system.nfgraph", "param=gen_amp", "param=gen_offset");
    assert_eq!(of_amplitude(&device, &project), InProject::UnknownModule);
}

#[test]
fn another_type_keeps_no_value() {
    let project = Project::new("since_start_other_type");
    let device = Device::running(&project);
    let text = project.read("system.nfgraph");
    let text = text.replace("input b param=gen_amp", "input b param=gen_offset");
    let declaration = "param gen_amp type=float quantity=\"1\" default=1.0 min=-100.0 max=100.0";
    let block = "block inverted module=not_b {\n    at 40 480\n    arg schedule=fast\n    \
                 input in param=gen_amp\n}\n";
    let text = text.replace(declaration, "param gen_amp type=bool default=#true");
    project.write("system.nfgraph", &format!("{text}\n{block}"));
    project.edit("variables.nfvars", "value gen_amp 1.0\n", "");
    let value = Value::Bool(true);
    assert_eq!(
        of_amplitude(&device, &project),
        InProject::OtherType { value }
    );
}

#[test]
fn a_value_outside_of_the_range_of_the_project_is_not_kept() {
    let project = Project::new("since_start_range");
    let device = Device::running(&project);
    let range = |max: &str| {
        let text = project.read("system.nfgraph");
        let (before, after) = text.split_once("default=1.0 min=-100.0 max=").unwrap();
        let (_, after) = after.split_once(' ').unwrap();
        let text = format!("{before}default=1.0 min=-100.0 max={max} {after}");
        project.write("system.nfgraph", &text);
    };
    range("1.5");
    let [value, min, max] = [1.0, -100.0, 1.5];
    let expected = InProject::OutOfRange {
        project: Setting::Float { value, min, max },
    };
    assert_eq!(of_amplitude(&device, &project), expected);
    // Both limits belong to the range.
    range("2.0");
    assert_eq!(of_amplitude(&device, &project), keepable(1.0));
}

#[test]
fn a_parameter_of_the_firmware_has_no_place_in_a_project() {
    let project = Project::new("since_start_firmware");
    let device = Device::running(&project);
    set(&device, "test_kp", 1.5);
    project.edit("system.nfgraph", OTHER_WIRING.0, OTHER_WIRING.1);
    let changes = changes(&device, &build(&project));
    let expected = [changed("test_kp", 0.5, 1.5, InProject::Firmware)];
    assert_eq!(changes.changed, expected);
}

#[test]
fn parameters_of_one_side_are_told() {
    let project = Project::new("since_start_missing");
    let device = Device::running(&project);
    device.simulator().configure(|setup| {
        let parameters = &mut setup.parameters;
        parameters.retain(|own| !["gen_amp", "test_kp"].contains(&own.name.as_str()));
    });
    // A restart of `device` would set all parameters.
    device.simulator().restart();
    device.simulator().advance(Duration::from_secs(1));
    let build = build(&project);
    let changes = self::changes(&device, &build);
    assert_eq!(changes.missing, ["test_kp", "gen_amp"]);
    assert_eq!((changes.changed, changes.unknown), (vec![], vec![]));

    let (running, _) = read(&device);
    project.edit("system.nfgraph", "gen_amp", "gen_other");
    project.edit("variables.nfvars", "gen_amp", "gen_other");
    project.build();
    device.hold(&project.built());
    let (_, parameters) = read(&device);
    let changes = running.changes_since_start(&build, &parameters);
    assert_eq!(changes.missing, ["gen_amp"]);
    assert_eq!(changes.unknown, ["gen_other"]);
}
