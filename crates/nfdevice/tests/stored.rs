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

//! Comparison of the files of a device with its own manifest by `nfdevice info`.

mod common;

use std::time::Duration;

use common::{Device, FINAL, Project};
use nfcp::simulator::{Fault, Trigger};

const OPEN: (u8, u8) = (2, 2);
const MANIFEST: &str = "/ext/nf/main.nfman";

/// Returns the lines that tell about the manifest on the device.
#[track_caller]
fn info(device: &Device, code: u8) -> Vec<String> {
    let output = device.run(&["info"]).expect(code);
    let is_own = |line: &&str| {
        ["files of ", "config of ", "manifest: "]
            .iter()
            .any(|start| line.starts_with(start))
    };
    output
        .out
        .lines()
        .filter(is_own)
        .map(str::to_owned)
        .collect()
}

/// Returns a device that runs a build, and a build of which every netlist is another one.
fn two_builds(name: &str) -> (Device, Project) {
    let project = Project::new(name);
    let device = Device::running(&project);
    (device, project)
}

/// Other content of a netlist, with the same meaning.
fn changed(bytes: &[u8]) -> Vec<u8> {
    [b"# Other build\n", bytes].concat()
}

#[test]
fn equal_files_are_no_finding() {
    let (device, _) = two_builds("stored_equal");
    let files = device.simulator().files();
    assert_eq!(info(&device, 0), ["files of /ext/nf/main.nfman: equal"]);
    assert_eq!(device.simulator().files(), files);
}

#[test]
fn an_interruption_between_two_renames_is_told() {
    // The device has the manifest of the build, and old netlists from `first` on.
    for first in 1..FINAL.len() {
        let (device, project) = two_builds("stored_mixture");
        for (path, bytes) in &project.built()[first..] {
            device.simulator().put(path, &changed(bytes));
        }
        let mut lines: Vec<String> = FINAL[first..]
            .iter()
            .map(|path| format!("files of {MANIFEST}: {path} differs"))
            .collect();
        // The manifest has the netlists in the order of loading, `main.nfnet` first.
        lines.rotate_right(1);
        assert_eq!(info(&device, 1), lines);
        device.run(&["deploy", &project.out()]).expect(0);
        assert_eq!(info(&device, 0), ["files of /ext/nf/main.nfman: equal"]);
    }
}

#[test]
fn a_missing_netlist_is_told() {
    let (device, _) = two_builds("stored_missing");
    device
        .run(&["rm", "/ext/nf/vars.nfnet", "--used"])
        .expect(0);
    assert_eq!(
        info(&device, 1),
        ["files of /ext/nf/main.nfman: /ext/nf/vars.nfnet missing"]
    );
}

#[test]
fn a_device_without_a_manifest_is_no_finding() {
    let (device, _) = two_builds("stored_none");
    device.run(&["rm", MANIFEST, "--used"]).expect(0);
    assert_eq!(info(&device, 0), ["manifest: none"]);
}

#[test]
fn a_file_that_the_device_does_not_give_is_not_checked() {
    let (device, _) = two_builds("stored_busy");
    // The files are /int/boot.nfnet, the manifest and the netlists.
    for (index, line) in [
        (1, "not checked, [device error]: FILE OPEN: In use"),
        (
            2,
            "/ext/nf/main.nfnet not checked, [device error]: FILE OPEN: In use",
        ),
    ] {
        let trigger = Trigger::on(OPEN.0, OPEN.1).after(index);
        device.simulator().inject(Fault::Fail(6), trigger);
        assert_eq!(info(&device, 1), [format!("files of {MANIFEST}: {line}")]);
    }
    device
        .simulator()
        .put(MANIFEST, b"nodeflight-manifest version=1\n");
    let lines = info(&device, 1);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("files of /ext/nf/main.nfman: not checked, "),
        "{lines:?}"
    );
}

#[test]
fn files_that_wait_for_a_restart_are_told() {
    let (device, project) = two_builds("stored_restart");
    project
        .edit("variables.nfvars", "gen_amp 1.0", "gen_amp 2.0")
        .build();
    let built = project.built();
    for (path, bytes) in &built {
        device.simulator().put(path, bytes);
    }
    assert_eq!(
        info(&device, 1),
        [
            "files of /ext/nf/main.nfman: equal",
            "config of /ext/nf/main.nfman: not running, loaded at next restart"
        ]
    );
    device.restart();
    device.simulator().advance(Duration::from_secs(1));
    assert_eq!(info(&device, 0), ["files of /ext/nf/main.nfman: equal"]);

    let boot = device.simulator().file("/int/boot.nfnet").unwrap();
    let boot = [&b"begin other 0.1\nvar other int 1\nend other\n"[..], &boot].concat();
    device.simulator().put("/int/boot.nfnet", &boot);
    device.restart();
    device.simulator().advance(Duration::from_secs(1));
    assert_eq!(
        info(&device, 1),
        [
            "files of /ext/nf/main.nfman: equal",
            "config of /ext/nf/main.nfman: not running, other files in /int"
        ]
    );
}
