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

//! State and values of a device as data.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::Duration;

use common::{Device, Project};
use nf_device::build::OriginItem;
use nf_device::difference::{self, Change, Difference, OtherConfiguration, Reference, SinceStart};
use nf_device::state::{Compared, Comparison, State};
use nf_device::{Build, Failure, Port};
use nfcp::param::Value;

fn build(project: &Project) -> Build {
    Build::read(Path::new(&project.build().out())).expect("build is valid")
}

fn compare(device: &Device, build: &Build) -> Result<Difference, Failure> {
    let port = Port::new(Path::new("sim"), device);
    let mut client = port.client().expect("port opens");
    let mut session = client.open().expect("session opens");
    difference::compare(&mut session, build, None)
}

fn change(name: &str, old: f32, new: f32) -> Change {
    Change {
        name: name.to_owned(),
        old: Value::Float(old),
        new: Value::Float(new),
    }
}

#[test]
fn values_are_told_apart_by_the_side_that_moved() {
    let project = Project::new("device_values");
    let device = Device::running(&project);
    let set = ["vars", "set", "gen_amp=2", "test_kp=1.5"];
    device.run(&set).expect(0);
    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    let difference = compare(&device, &build(&project)).unwrap();
    let mut project = difference.project;
    project.sort_by(|a, b| a.change.name.cmp(&b.change.name));
    let project: Vec<_> = project
        .into_iter()
        .map(|value| (value.change, value.since_start))
        .collect();
    assert_eq!(
        project,
        [
            (change("gen_amp", 1.0, 2.0), SinceStart::Changed),
            (change("lp_gain", 20.0, 10.0), SinceStart::Unchanged),
        ]
    );
    assert_eq!(difference.firmware, [change("test_kp", 0.5, 1.5)]);
    assert_eq!(difference.missing, [""; 0]);
}

#[test]
fn a_parameter_that_the_device_does_not_report_is_told() {
    let project = Project::new("device_missing");
    let device = Device::running(&project);
    let hide = |setup: &mut nfcp::simulator::Setup| {
        setup.parameters.retain(|p| p.name.as_str() != "gen_amp");
    };
    device.simulator().configure(hide);
    // The simulator takes the parameters at its start. A restart of `device` would
    // set all of them.
    device.simulator().restart();
    device.simulator().advance(Duration::from_secs(1));
    let difference = compare(&device, &build(&project)).unwrap();
    assert_eq!(difference.missing, ["gen_amp"]);
}

#[test]
fn another_configuration_has_the_first_differing_lines() {
    let project = Project::new("device_other");
    let device = Device::running(&project);
    project.edit("system.nfgraph", "frequency=1000", "frequency=500");
    let build = build(&project);
    let failure = compare(&device, &build).unwrap_err();
    let Failure::OtherConfiguration(other) = failure else {
        panic!("{failure:?}");
    };
    let OtherConfiguration::Lines { project, device } = *other else {
        panic!("{other:?}");
    };
    assert_eq!(project.text, "mod fast_src sch_timer bench_tim fast 500");
    assert_eq!(device.text, "mod fast_src sch_timer bench_tim fast 1000");
    assert_eq!((&project.path, project.number), (&device.path, 12));
    let origin = build.origin(&project.path, project.number).unwrap();
    assert_eq!(origin.item(), Some(OriginItem::Block("fast_src")));
}

#[test]
fn messages_name_no_option_of_a_program() {
    let project = Project::new("device_messages");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    let build = build(&project);
    for (path, bytes) in project.built() {
        device.simulator().put(&path, &bytes);
    }
    let failure = compare(&device, &build).unwrap_err();
    assert!(matches!(
        failure,
        Failure::UnknownConfiguration {
            reference: Reference::Device,
            ..
        }
    ));
    let messages = failure.messages();
    assert_eq!(messages.len(), 1);
    let end = ", other than files of device, comparison needs deployed build";
    assert!(messages[0].ends_with(end), "{messages:?}");
}

#[test]
fn the_state_is_compared_with_a_manifest() {
    let project = Project::new("device_state");
    let device = Device::running(&project);
    let port = Port::new(Path::new("sim"), &device);
    let mut client = port.client().unwrap();
    let state = State::read(&mut client.open().unwrap()).unwrap();
    assert!(state.target.starts_with("nodeflight-"));
    let first = build(&project).manifest;
    assert!(Comparison::new(&first, &state.identity).is_equal());

    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    let second = build(&project).manifest;
    let comparison = Comparison::new(&second, &state.identity);
    assert!(comparison.firmware.is_equal());
    let Compared::Differs {
        expected,
        found: Some(found),
    } = comparison.configuration.parameters
    else {
        panic!("{comparison:?}");
    };
    assert_eq!(expected, second.param_digest);
    assert_eq!(found.0, *first.param_digest.as_bytes());
}
