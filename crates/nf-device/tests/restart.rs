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

//! Restart of a device that the user has seen.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::path::Path;
use std::time::Duration;

use common::{Device, Project};
use nf_device::connect::SessionOf;
use nf_device::deploy::Changed;
use nf_device::parameters::Listing;
use nf_device::restart::{Restarted, Unrestarted, restart_seen};
use nf_device::{Failure, Port};
use nfcp::Error;
use nfcp::param::Value;
use nfcp::simulator::{Fault, Trigger};
use nfcp::state::{ChipId, LoadStatus};

/// Class and operation of `MGMT RESET`.
const RESET: (u8, u8) = (0, 4);

/// Device with a chip ID that runs the bench.
fn device(name: &str) -> Device {
    let device = Device::running(&Project::new(name));
    set_chip(&device, &[1]);
    device
}

fn set_chip(device: &Device, id: &[u8]) {
    let id = id.to_vec();
    device.simulator().configure(|setup| setup.chip_id = id);
}

fn session<R>(device: &Device, work: impl FnOnce(&mut SessionOf<'_, '_, Device>) -> R) -> R {
    let port = Port::new(Path::new("sim"), device);
    let mut client = port.client().expect("port opens");
    let mut session = client.open().expect("session opens");
    work(&mut session)
}

fn seen(device: &Device) -> (Option<ChipId>, Listing) {
    session(device, |session| {
        let chip = session.chip_id().unwrap();
        (chip, Listing::read(session).unwrap())
    })
}

fn restart(device: &Device, seen: &(Option<ChipId>, Listing)) -> Result<Restarted, Unrestarted> {
    session(device, |session| {
        restart_seen(session, seen.0.as_ref(), &seen.1)
    })
}

/// Restarts a device that has changed since `seen`. Returns the difference, after which no
/// restart was requested.
#[track_caller]
fn refusal(device: &Device, seen: &(Option<ChipId>, Listing)) -> Changed {
    let simulator = device.simulator();
    let (start, restarts) = (simulator.requests().len(), simulator.restarts());
    let result = restart(device, seen);
    assert_eq!(simulator.restarts(), restarts);
    assert!(!device.operations(start).contains(&RESET));
    match result {
        Err(Unrestarted::Refused(Failure::Changed(changed))) => *changed,
        result => panic!("{result:?}"),
    }
}

#[test]
fn a_device_as_seen_restarts() {
    let device = device("restart_equal");
    let amplitude = || device.simulator().parameter("gen_amp");
    device
        .simulator()
        .set_parameter("gen_amp", Value::Float(2.0));
    let seen = seen(&device);
    let restarts = device.simulator().restarts();
    assert_eq!(amplitude(), Some(Value::Float(2.0)));
    let restarted = restart(&device, &seen).unwrap();
    assert_eq!(restarted.load, LoadStatus::Complete);
    assert_eq!(device.simulator().restarts(), restarts + 1);
    assert_eq!(amplitude(), Some(Value::Float(1.0)));
}

#[test]
fn another_chip_does_not_restart() {
    let device = device("restart_chip");
    let seen = seen(&device);
    for found in [&[2][..], &[]] {
        set_chip(&device, found);
        let expected = Changed::Chip {
            seen: ChipId::new(&[1]),
            found: ChipId::new(found),
        };
        assert_eq!(refusal(&device, &seen), expected);
    }
}

#[test]
fn a_device_with_another_value_does_not_restart() {
    let device = device("restart_value");
    let seen = seen(&device);
    device
        .simulator()
        .set_parameter("gen_amp", Value::Float(2.0));
    assert_eq!(refusal(&device, &seen), Changed::Parameters);
}

#[test]
fn a_refusal_to_tell_the_parameters_is_compared_as_well() {
    let device = device("restart_refused");
    let refuse = || {
        let trigger = Trigger::on(5, 0);
        device.simulator().inject(Fault::RejectClass, trigger);
    };
    let known = seen(&device);
    refuse();
    let refused = seen(&device);
    assert!(matches!(
        refused.1,
        Listing::Refused(Error::Rejected { .. })
    ));

    assert_eq!(refusal(&device, &refused), Changed::Parameters);
    refuse();
    assert_eq!(refusal(&device, &known), Changed::Parameters);
    refuse();
    let restarts = device.simulator().restarts();
    restart(&device, &refused).unwrap();
    assert_eq!(device.simulator().restarts(), restarts + 1);
}

#[test]
fn a_device_that_still_loads_is_not_asked() {
    let device = device("restart_loading");
    let seen = seen(&device);
    let simulator = device.simulator();
    simulator.configure(|setup| setup.load_time = Duration::from_secs(60));
    device.restart();
    // The port is back, and the load goes on.
    simulator.advance(Duration::from_secs(1));
    let (start, restarts) = (simulator.requests().len(), simulator.restarts());
    let result = restart(&device, &seen);
    assert_eq!(simulator.restarts(), restarts);
    assert!(!device.operations(start).contains(&RESET));
    let is_expected = matches!(
        result,
        Err(Unrestarted::Refused(Failure::Device(Error::LoadTimeout)))
    );
    assert!(is_expected, "{result:?}");
}

/// The end of the load comes after the longest wait.
#[test]
fn a_restart_without_an_end_is_unknown() {
    let device = device("restart_unknown");
    let seen = seen(&device);
    let simulator = device.simulator();
    let restarts = simulator.restarts();
    simulator.configure(|setup| setup.load_time = Duration::from_secs(60));
    let result = restart(&device, &seen);
    assert!(
        matches!(result, Err(Unrestarted::Unknown(Failure::Device(_)))),
        "{result:?}"
    );
    assert_eq!(simulator.restarts(), restarts + 1);
}
