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
use nf_device::parameters::{self, Parameters, PartialParameters, SetError, WriteError};
use nf_device::partial::Progress;
use nf_device::running::{PartialConfiguration, RunningConfiguration};
use nf_device::state::{Compared, Comparison, State};
use nf_device::{Build, Failure, Port};
use nfcp::file::DevicePath;
use nfcp::param::{ParameterName, Value};
use nfcp::state::ChipId;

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
            (
                change("gen_amp", 1.0, 2.0),
                SinceStart::Changed {
                    start: Value::Float(1.0)
                }
            ),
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

/// Reads what a comparison without the device needs.
fn read(device: &Device) -> (RunningConfiguration, Parameters) {
    let port = Port::new(Path::new("sim"), device);
    let mut client = port.client().expect("port opens");
    let mut session = client.open().expect("session opens");
    let running = RunningConfiguration::read(&mut session, None).expect("files are those");
    let parameters = Parameters::read(&mut session).expect("device answers");
    (running, parameters)
}

#[test]
fn a_comparison_needs_no_device() {
    let project = Project::new("device_offline");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let read = read(&device);
    let requests = device.simulator().requests().len();
    // The values move to another thread, and stay while the project changes.
    let project = std::thread::spawn(move || {
        let (running, parameters) = &read;
        let compare = |project: &Project| running.compare(&build(project), parameters);
        assert_eq!(compare(&project).unwrap().project.len(), 1);
        project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
        assert_eq!(compare(&project).unwrap().project.len(), 2);
        project.edit("system.nfgraph", "frequency=1000", "frequency=500");
        let failure = compare(&project).unwrap_err();
        assert!(matches!(failure, Failure::OtherConfiguration(_)));
        project.edit("system.nfgraph", "frequency=500", "frequency=1000");
        project
    });
    let project = project.join().unwrap();
    assert_eq!(device.simulator().requests().len(), requests);
    let (running, parameters) = self::read(&device);
    let build = build(&project);
    let offline = running.compare(&build, &parameters).unwrap();
    assert_eq!(offline, compare(&device, &build).unwrap());
}

#[test]
fn a_running_configuration_comes_from_the_deployed_build() {
    let project = Project::new("device_running");
    let device = Device::running(&project);
    let deployed = build(&project);
    for (path, _) in project.built() {
        device.simulator().put(&path, b"");
    }
    let port = Port::new(Path::new("sim"), &device);
    let mut client = port.client().unwrap();
    let mut session = client.open().unwrap();
    let failure = RunningConfiguration::read(&mut session, None).unwrap_err();
    assert!(matches!(failure, Failure::UnknownConfiguration { .. }));
    let running = RunningConfiguration::read(&mut session, Some(&deployed)).unwrap();
    assert!(running.is_run_by(&session.identity().unwrap()));
    drop(session);
    device.restart();
    let mut session = client.reconnect(Duration::from_secs(10)).unwrap();
    session.wait_loaded(Duration::from_secs(10)).unwrap();
    assert!(!running.is_run_by(&session.identity().unwrap()));
}

#[test]
fn the_digest_tells_of_changed_parameters() {
    let project = Project::new("device_digest");
    let device = Device::running(&project);
    let (_, parameters) = read(&device);
    let expected = build(&project).manifest.param_digest;
    assert_eq!(parameters.digest().0, *expected.as_bytes());
    let port = Port::new(Path::new("sim"), &device);
    let mut client = port.client().unwrap();
    let mut session = client.open().unwrap();
    let count = device.simulator().requests().len();
    assert!(parameters.is_current(&mut session).unwrap());
    assert_eq!(device.simulator().requests().len(), count + 1);
    let name = ParameterName::new("gen_amp").unwrap();
    session.set_parameter(&name, Value::Float(2.0)).unwrap();
    assert!(!parameters.is_current(&mut session).unwrap());
    session.set_parameter(&name, Value::Float(1.0)).unwrap();
    assert!(parameters.is_current(&mut session).unwrap());
}

#[test]
fn parameters_are_read_one_by_one() {
    let project = Project::new("device_partial");
    let device = Device::running(&project);
    let (_, expected) = read(&device);
    let port = Port::new(Path::new("sim"), &device);
    let mut client = port.client().unwrap();
    let mut session = client.open().unwrap();
    let mut partial = PartialParameters::begin(&mut session).unwrap();
    let mut steps = 0;
    let mut all = loop {
        let count = device.simulator().requests().len();
        match partial.advance(&mut session).unwrap() {
            Progress::Partial(next) => partial = next,
            Progress::Complete(all) => break all,
        }
        assert_eq!(device.simulator().requests().len(), count + 1);
        steps += 1;
    };
    assert_eq!((steps, &all), (expected.iter().count(), &expected));

    let name = ParameterName::new("gen_amp").unwrap();
    session.set_parameter(&name, Value::Float(2.0)).unwrap();
    all.update(&name, Value::Int(3));
    assert_eq!(all, expected);
    all.update(&name, Value::Float(2.0));
    assert!(all.is_current(&mut session).unwrap());
    let value = all.get("gen_amp").map(|own| own.setting.value());
    assert_eq!((value, all.get("none")), (Some(Value::Float(2.0)), None));
}

/// Between two steps without an open file, the caller can read a file of its own.
#[test]
fn a_running_configuration_is_read_request_by_request() {
    let project = Project::new("device_partial_configuration");
    let device = Device::running(&project);
    let (expected, _) = read(&device);
    let deployed = build(&project);
    let boot = DevicePath::new("/int/boot.nfnet").unwrap();
    let port = Port::new(Path::new("sim"), &device);
    let mut client = port.client().unwrap();
    let mut session = client.open().unwrap();
    for deployed in [None, Some(&deployed)] {
        let mut partial = PartialConfiguration::new(deployed).unwrap();
        let mut steps = 0;
        let all = loop {
            let count = device.simulator().requests().len();
            match partial.advance(&mut session).unwrap() {
                Progress::Partial(next) => partial = next,
                Progress::Complete(all) => break all,
            }
            let sent = device.simulator().requests().len() - count;
            assert!(sent <= 4, "{sent}");
            steps += 1;
            if !partial.has_open_file() {
                session.read_file(&boot).unwrap();
            }
        };
        assert!(steps > 10);
        assert_eq!(all, expected);
    }
}

#[test]
fn a_value_is_set_only_in_place_of_the_one_that_was_seen() {
    let project = Project::new("device_set");
    let device = Device::running(&project);
    let chip = ChipId::new(&[0xa1, 0xb2]);
    device
        .simulator()
        .configure(|setup| setup.chip_id = vec![0xa1, 0xb2]);
    let port = Port::new(Path::new("sim"), &device);
    let mut client = port.client().unwrap();
    let mut session = client.open().unwrap();
    let amplitude = ParameterName::new("gen_amp").unwrap();
    let [one, two] = [1.0, 2.0].map(Value::Float);
    let mut set = |chip: Option<&ChipId>, name: &ParameterName, seen, new| {
        parameters::set(&mut session, chip, name, seen, new)
    };
    let other = ChipId::new(&[0xc3]);
    let error = set(other.as_ref(), &amplitude, one, two).unwrap_err();
    assert_eq!(
        error.to_string(),
        "[device error]: Expected chip ID c3, found a1b2"
    );
    let error = set(None, &amplitude, one, two).unwrap_err();
    assert!(matches!(error, SetError::OtherChip { .. }), "{error}");
    let error = set(chip.as_ref(), &amplitude, two, two).unwrap_err();
    assert_eq!(
        error.to_string(),
        "[parameter error]: Expected present value 2 of gen_amp, found 1"
    );
    let unknown = ParameterName::new("none").unwrap();
    let error = set(chip.as_ref(), &unknown, one, two).unwrap_err();
    assert!(matches!(error, SetError::UnknownParameter(_)), "{error}");
    // Another type than the parameter has.
    let error = set(chip.as_ref(), &amplitude, one, Value::Int(2)).unwrap_err();
    let is_refused = matches!(error, SetError::Write(WriteError::Refused { .. }));
    assert!(is_refused, "{error}");
    assert_eq!(set(chip.as_ref(), &amplitude, one, two).unwrap(), two);
    assert_eq!(set(chip.as_ref(), &amplitude, two, one).unwrap(), one);
}

/// Run by `cargo test --release -p nf-device --test difference -- --ignored --nocapture`.
#[test]
#[ignore = "measures time"]
fn a_comparison_of_1000_blocks() {
    use common::core::large::{self, GridSize};

    let files = large::files_of(GridSize::BLOCKS_1000);
    let project = Project::of("device_large", large::NAME, &files);
    let device = Device::running(&project);
    let (running, parameters) = read(&device);
    let build = build(&project);
    let mut times: Vec<Duration> = (0..50)
        .map(|_| {
            let start = std::time::Instant::now();
            let difference = running.compare(&build, &parameters).unwrap();
            assert!(difference.project.is_empty() && difference.missing.is_empty());
            start.elapsed()
        })
        .collect();
    times.sort();
    let count = parameters.iter().count();
    println!(
        "{count} parameters: median {:?}, longest {:?}",
        times[25], times[49]
    );
}
