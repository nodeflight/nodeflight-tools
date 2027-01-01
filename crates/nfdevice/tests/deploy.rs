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

//! `nfdevice deploy` without faults of the connection.

mod common;

use std::path::Path;

use common::{Device, ID_FILE, Output, Project, bench, bench_id, bench_manifest};

/// Reports whether an operation changes files or restarts the device.
fn is_change((class, op): &(u8, u8)) -> bool {
    matches!((class, op), (2, 4 | 6 | 7 | 8) | (0, 4))
}

/// Deploys a build that the device refuses, and checks that it sent no change.
#[track_caller]
fn refused(device: &Device, arguments: &[&str]) -> Output {
    let start = device.simulator().requests().len();
    let card = device.card();
    let output = device.run(arguments).expect(1);
    assert_eq!(device.card(), card);
    let operations = device.operations(start);
    assert!(!operations.iter().any(is_change), "{operations:?}");
    assert!(
        output.err.ends_with("device: no file written\n"),
        "{}",
        output.err
    );
    output
}

/// Returns a device whose firmware has a catalog with a changed file.
fn device_with(project: &Project, file: &str, from: &str, to: &str) -> Device {
    let original = project.read(file);
    project.edit(file, from, to);
    let device = Device::new(&project.root.join("catalog"));
    project.write(file, &original);
    device
}

#[test]
fn deploys_to_an_empty_card() {
    let project = Project::new("deploy_empty");
    let device = Device::new(&project.root.join("catalog"));
    let output = device.run(&["deploy", &project.out()]).expect(0);
    let manifest = bench_manifest();
    assert_eq!(
        output.out,
        format!(
            "firmware: as build\n\
             /ext/nf/main.nfman: written\n\
             /ext/nf/vars.nfnet: written\n\
             /ext/nf/bench.nfnet: written\n\
             /ext/nf/main.nfnet: written\n\
             load: complete\n\
             config: {}\n\
             parameters: {}\n\
             deployed: bench\n",
            manifest.config_digest, manifest.param_digest
        )
    );
    assert_eq!(
        output.err,
        "[deploy info]: Load of device stopped at /ext/nf/main.nfnet: Cannot open file\n"
    );
    assert!(device.holds(&project.built()));
    assert_eq!(device.card().len(), 4);
    device.run(&["info", &project.out()]).expect(0);
}

#[test]
fn deploys_with_small_packets() {
    let project = Project::new("deploy_small");
    let device = Device::new(&project.root.join("catalog"));
    device.simulator().configure(|setup| setup.max_packet = 128);
    device.run(&["deploy", &project.out()]).expect(0);
    device.run(&["info", &project.out()]).expect(0);
}

#[test]
fn renames_only_after_every_upload_with_the_start_file_last() {
    let project = Project::new("deploy_order");
    let device = Device::new(&project.root.join("catalog"));
    let start = device.simulator().requests().len();
    device.run(&["deploy", &project.out()]).expect(0);
    let requests = device.simulator().requests();
    let requests = &requests[start..];
    let is_rename = |packet: &[u8]| packet[0] >> 2 == 2 && packet[1] == 6;
    let first = requests.iter().position(|r| is_rename(&r.packet)).unwrap();
    // Nothing but the four renames comes between the first and the last.
    let renames = &requests[first..first + 4];
    assert!(renames.iter().all(|r| is_rename(&r.packet)), "{renames:?}");
    let last = String::from_utf8_lossy(&renames[3].packet).into_owned();
    assert!(last.contains("/ext/nf/main.nfnet"), "{last}");
    // A write after it would be a second window.
    let later = device.operations(start + first + 4);
    assert_eq!(
        later.into_iter().filter(is_change).collect::<Vec<_>>(),
        [(0, 4)]
    );
}

#[test]
fn leaves_an_identical_device_alone() {
    let project = Project::new("deploy_identical");
    let device = Device::running(&project);
    let (start, restarts) = (
        device.simulator().requests().len(),
        device.simulator().restarts(),
    );
    let output = device.run(&["deploy", &project.out()]).expect(0);
    assert_eq!(
        (output.out.as_str(), output.err.as_str()),
        (
            "firmware: as build\nfiles: unchanged\ndeployed: already running, not restarted\n",
            ""
        )
    );
    assert!(!device.operations(start).iter().any(is_change));
    assert_eq!(device.simulator().restarts(), restarts);
}

#[test]
fn restarts_a_device_with_the_files_that_runs_something_else() {
    let project = Project::new("deploy_restart");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let restarts = device.simulator().restarts();
    let output = device.run(&["deploy", &project.out()]).expect(0);
    assert_eq!(output.out.matches(": unchanged\n").count(), 4);
    assert_eq!(
        output.err,
        "[deploy info]: Restart drops 1 writes of parameters\n"
    );
    assert_eq!(device.simulator().restarts(), restarts + 1);
    device.run(&["info", &project.out()]).expect(0);
}

#[test]
fn writes_the_changed_files_only() {
    let project = Project::new("deploy_changed");
    let device = Device::running(&project);
    project
        .edit("variables.nfvars", "gen_amp 1.0", "gen_amp 2.5")
        .build();
    let output = device.run(&["deploy", &project.out()]).expect(0);
    assert!(
        output.out.contains(
            "/ext/nf/main.nfman: written\n\
             /ext/nf/vars.nfnet: written\n\
             /ext/nf/bench.nfnet: unchanged\n\
             /ext/nf/main.nfnet: unchanged\n"
        ),
        "{}",
        output.out
    );
    assert!(device.holds(&project.built()));
    assert_eq!(
        device.run(&["vars", "get", "gen_amp"]).expect(0).out,
        "2.5\n"
    );
}

#[test]
fn accepts_another_firmware_with_the_same_modules() {
    let project = Project::new("deploy_firmware");
    let device = Device::new(&project.root.join("catalog"));
    device.set_build_id([0x11; 20]);
    let output = device.run(&["deploy", &project.out()]).expect(0);
    let id = "11".repeat(20);
    let first = format!("firmware: {id}, other than build, 10 modules compatible\n");
    assert!(output.out.starts_with(&first), "{}", output.out);
    // The firmware still differs from the one of the build.
    let output = device.run(&["info", &project.out()]).expect(1);
    let differs = format!("firmware of build: differs, {}", &bench_id()[..8]);
    assert!(output.out.contains(&differs), "{}", output.out);
    assert!(
        output
            .out
            .contains("config of build: equal\nparameters of build: equal\n")
    );
}

/// Returns the files of `/int/modules` that the requests since `start` name.
fn read_modules(device: &Device, start: usize) -> Vec<String> {
    let requests = device.simulator().requests();
    let texts = requests[start..]
        .iter()
        .map(|request| String::from_utf8_lossy(&request.packet).into_owned());
    let names = texts.filter_map(|text| {
        let (_, name) = text.split_once("/int/modules/")?;
        let end = name.find(|c: char| !(c.is_ascii_alphanumeric() || "._".contains(c)));
        Some(name[..end.unwrap_or(name.len())].to_owned())
    });
    names.collect()
}

/// End of the error for a device without descriptions of its program.
const NEEDS: &str = ", needs nfdevice update --int or build of running firmware\n";

#[test]
fn reads_the_build_id_before_the_descriptions() {
    let project = Project::new("deploy_id_first");
    let device = Device::new(&project.root.join("catalog"));
    device.set_build_id([0x11; 20]);
    let start = device.simulator().requests().len();
    device.run(&["deploy", &project.out()]).expect(0);
    let names = read_modules(&device, start);
    assert_eq!(names[0], "build.id");
    assert!(names[1..].iter().any(|name| name == "arithmetic.nfmod"));
    assert!(!names[1..].contains(&names[0]), "{names:?}");
}

/// Deploys a build of another firmware, and checks the error and that the
/// command reads no description.
#[track_caller]
fn refused_without_descriptions(device: &Device, project: &Project, headline: &str) {
    let start = device.simulator().requests().len();
    // The catalog does not stand for the descriptions of the program.
    let catalog = project.path("catalog");
    let output = refused(device, &["deploy", &project.out(), "--catalog", &catalog]);
    let error = format!("\n[compatibility error]: {headline}{NEEDS}device: no file written\n");
    assert!(output.err.ends_with(&error), "{}", output.err);
    let names = read_modules(device, start);
    assert!(names.iter().all(|name| name == "build.id"), "{names:?}");
}

#[test]
fn refuses_another_firmware_with_descriptions_of_no_known_program() {
    let project = Project::new("deploy_unknown_modules");
    let device = Device::new(&project.root.join("catalog"));
    device.set_program_id([0xab; 20]);
    let other = format!(
        "Other firmware {} in /int/modules/build.id of device",
        &bench_id()[..8]
    );
    refused_without_descriptions(&device, &project, &other);

    let id = "ab".repeat(20);
    for content in [
        String::new(),
        "\n".to_owned(),
        format!("{}\n", &id[1..]),
        format!("{id}a\n"),
        id.clone(),
        format!("{id}\n\n"),
        format!("{id}\r\n"),
        format!("{}\n", id.to_uppercase()),
        format!("{}g\n", &id[1..]),
    ] {
        device.simulator().put(ID_FILE, content.as_bytes());
        let damaged = "Damaged /int/modules/build.id on device";
        refused_without_descriptions(&device, &project, damaged);
    }

    device.remove_internal(ID_FILE);
    let missing = "Missing /int/modules/build.id on device";
    refused_without_descriptions(&device, &project, missing);
    device.remove_internal("/int/modules/");
    refused_without_descriptions(&device, &project, "Missing /int/modules on device");
}

#[test]
fn a_build_of_the_running_firmware_needs_no_descriptions() {
    let project = Project::new("deploy_same_firmware");
    let changes: [fn(&Device); 4] = [
        |device| device.remove_internal("/int/modules/"),
        |device| device.remove_internal(ID_FILE),
        |device| device.simulator().put(ID_FILE, b"damaged"),
        |device| {
            let id = format!("{}\n", "22".repeat(20));
            device.simulator().put(ID_FILE, id.as_bytes());
        },
    ];
    for change in changes {
        let device = Device::new(&project.root.join("catalog"));
        change(&device);
        let start = device.simulator().requests().len();
        let output = device.run(&["deploy", &project.out()]).expect(0);
        assert!(output.out.starts_with("firmware: as build\n"));
        assert!(output.out.ends_with("deployed: bench\n"));
        assert_eq!(read_modules(&device, start), [""; 0]);
    }
}

#[test]
fn compares_changed_modules_with_the_catalog() {
    let modules = "catalog/modules/arithmetic.nfmod";
    let (from, to) = ("Subtrahend.", "Number to subtract.");
    let project = Project::new("deploy_modules");
    let device = device_with(&project, modules, from, to);
    device.set_build_id([0x11; 20]);
    let output = refused(&device, &["deploy", &project.out()]);
    for name in ["add_f", "mul_f", "sub_f"] {
        let error = format!(
            "[compatibility error]: Changed description of module {name} on device, comparison \
             needs --catalog\n"
        );
        assert!(output.err.contains(&error), "{}", output.err);
    }
    let catalog = project.path("catalog");
    device
        .run(&["deploy", &project.out(), "--catalog", &catalog])
        .expect(0);

    let output = device.run(&["deploy", &project.out(), "--catalog", "gone"]);
    // The device has the build by now, and the modules still differ.
    assert_eq!(output.code, 2, "{}", output.err);
    assert!(
        output
            .err
            .starts_with("[io error]: Cannot read gone/modules\n"),
        "{}",
        output.err
    );

    // The catalog has to be the one of the build.
    let device = device_with(&project, modules, from, to);
    device.set_build_id([0x11; 20]);
    project.edit(modules, "Minuend.", "Number.");
    let output = refused(&device, &["deploy", &project.out(), "--catalog", &catalog]);
    assert!(
        output
            .err
            .contains("arithmetic.nfmod, other than in manifest"),
        "{}",
        output.err
    );
}

#[test]
fn refuses_incompatible_modules() {
    let modules = "catalog/modules/arithmetic.nfmod";
    for (index, (from, to, expected)) in [
        (
            "module sub_f",
            "module subtract_f",
            "Missing module sub_f on device",
        ),
        (
            "quantity=\"x\" {\n        doc \"Subtrahend.",
            "quantity=\"x/time\" {\n        doc \"Subtrahend.",
            "Expected quantity x of argument neg of sub_f, found x/time",
        ),
        (
            "arg neg kind=link type=float quantity=\"x\" {\n        doc \"Subtrahend.",
            "arg neg kind=link type=int quantity=\"x\" {\n        doc \"Subtrahend.",
            "Expected neg link float as argument 3 of sub_f, found neg link int",
        ),
        // Firmware with two inputs in place of the list.
        (
            "arg in kind=link type=float quantity=\"x\" list=0 {\n        doc \"Terms.\"",
            "arg a kind=link type=float quantity=\"x\" {\n        doc \"Term.\"\n    }\n    arg b kind=link type=float quantity=\"x\" {\n        doc \"Term.\"",
            "Expected in link float list=0 as argument 2 of add_f, found a link float",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let project = Project::new(&format!("deploy_incompatible_{index}"));
        let device = device_with(&project, modules, from, to);
        device.set_build_id([0x11; 20]);
        let catalog = project.path("catalog");
        let output = refused(&device, &["deploy", &project.out(), "--catalog", &catalog]);
        assert!(output.err.contains(expected), "{}", output.err);
        assert!(
            output.err.contains("[compatibility error]: "),
            "{}",
            output.err
        );
    }
}

#[test]
fn refuses_another_boot_file_of_the_firmware() {
    // The build ID does not cover the files of `/int`, so it stays the same.
    let boot = "catalog/int/boot.nfnet";
    let project = Project::new("deploy_boot");
    let device = device_with(&project, boot, "test_kp float 0.5", "test_kp float 0.6");
    let output = refused(&device, &["deploy", &project.out()]);
    assert!(
        output.err.contains(&format!(
            "[compatibility error]: Changed /int/boot.nfnet on device, other than \
             catalog/int/boot.nfnet of build\n\
             [compatibility error]: Expected config digest {}",
            bench_manifest().config_digest
        )),
        "{}",
        output.err
    );

    let device = device_with(&project, boot, "inc /ext/nf/main.nfnet", "");
    let output = refused(&device, &["deploy", &project.out()]);
    let error =
        "[compatibility error]: Missing inc /ext/nf/main.nfnet in /int/boot.nfnet of device";
    assert!(output.err.contains(error), "{}", output.err);

    // A comment changes nothing that the device executes.
    let device = device_with(&project, boot, "# NFCP on the USB", "# The USB");
    device.run(&["deploy", &project.out()]).expect(0);
}

#[test]
fn refuses_changed_local_files_before_it_opens_the_port() {
    let project = Project::new("deploy_tampered");
    let device = Device::new(&project.root.join("catalog"));
    let start = device.simulator().requests().len();
    project.edit("build/vars.nfnet", "gen_amp float 1", "gen_amp float 2");
    let output = device.run(&["deploy", &project.out()]).expect(1);
    let path = Path::new(&project.out()).join("vars.nfnet");
    let error = format!(
        "[digest error]: Changed file {}, other than in main.nfman\n",
        path.display()
    );
    assert_eq!((output.out.as_str(), output.err), ("", error));
    std::fs::remove_file(path).unwrap();
    let output = device.run(&["deploy", &project.out()]).expect(1);
    assert!(
        output.err.contains("[io error]: Cannot read "),
        "{}",
        output.err
    );
    assert_eq!(device.simulator().requests().len(), start);
    assert_eq!(device.card(), []);
}

#[test]
fn recovers_from_a_broken_configuration() {
    let project = Project::new("deploy_broken");
    for broken in [
        &b"inc /ext/nf/gone.nfnet\n"[..],
        b"nonsense\n",
        b"\x00\xff",
        b"",
    ] {
        let device = Device::running(&project);
        device.hold(&[("/ext/nf/main.nfnet".to_owned(), broken.to_vec())]);
        let output = device.run(&["deploy", &project.out()]).expect(0);
        assert!(
            output.out.contains("/ext/nf/main.nfnet: written\n"),
            "{}",
            output.out
        );
        assert!(
            output.out.contains("/ext/nf/vars.nfnet: unchanged\n"),
            "{}",
            output.out
        );
        device.run(&["info", &project.out()]).expect(0);
    }
}

#[test]
fn reports_a_stopped_load_with_its_origin_and_recovers() {
    let project = Project::new("deploy_stopped");
    let device = Device::new(&project.root.join("catalog"));
    device.stop_at("/ext/nf/bench.nfnet", 12, "Cannot start timer");
    let output = device.run(&["deploy", &project.out()]).expect(1);
    let expected = "\
[load error]: Load stopped at /ext/nf/bench.nfnet:12: Cannot start timer
origin: system.nfgraph block=fast_src
log: loader: /ext/nf/bench.nfnet:12: Cannot start timer
device: /ext/nf/main.nfman: new
device: /ext/nf/vars.nfnet: new
device: /ext/nf/bench.nfnet: new
device: /ext/nf/main.nfnet: new
device: restarted since start of deployment
device: runs other configuration ";
    assert!(output.err.contains(expected), "{}", output.err);
    assert!(
        output
            .err
            .ends_with(", load stopped\ndevice: deploy can be repeated\n")
    );

    // The next build does without the line that stops.
    device.stop_no_more();
    project
        .edit("system.nfgraph", "frequency=1000", "frequency=500")
        .build();
    device.run(&["deploy", &project.out()]).expect(0);
    device.run(&["info", &project.out()]).expect(0);
}

#[test]
fn reports_a_refused_restart() {
    let project = Project::new("deploy_blocked");
    let device = Device::new(&project.root.join("catalog"));
    device.simulator().set_prohibit_write(true);
    let output = device.run(&["deploy", &project.out()]).expect(1);
    assert!(
        output
            .err
            .contains("device: /ext/nf/main.nfnet: new\ndevice: not restarted\n")
    );
    assert!(device.holds(&project.built()));
    // The next attempt writes no file.
    let output = device.run(&["deploy", &project.out()]).expect(1);
    assert_eq!(output.err.matches(": unchanged\n").count(), 4);
    assert!(!output.err.contains(": new\n"), "{}", output.err);
    device.simulator().set_prohibit_write(false);
    let output = device.run(&["deploy", &project.out()]).expect(0);
    assert_eq!(output.out.matches(": unchanged\n").count(), 4);
}

#[test]
fn notes_other_files_and_removes_its_own_leftovers() {
    let project = Project::new("deploy_unused");
    let device = Device::running(&project);
    for name in ["old.nfnet", "vars.tmp", "main.new", "notes.tmp"] {
        device.simulator().put(&format!("/ext/nf/{name}"), b"rest");
    }
    let output = device.run(&["deploy", &project.out()]).expect(0);
    let mut lines: Vec<&str> = output.err.lines().collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "[deploy info]: Removed temporary file /ext/nf/main.new",
            "[deploy info]: Removed temporary file /ext/nf/vars.tmp",
            "[deploy info]: Unused file /ext/nf/notes.tmp",
            "[deploy info]: Unused file /ext/nf/old.nfnet",
        ]
    );
    assert_eq!(
        device.simulator().file("/ext/nf/old.nfnet").as_deref(),
        Some(&b"rest"[..])
    );
    assert_eq!(
        device.simulator().file("/ext/nf/notes.tmp").as_deref(),
        Some(&b"rest"[..])
    );
    assert_eq!(device.card().len(), 6);
}

#[test]
fn deploys_the_build_of_the_repository() {
    // The other tests write a copy of it.
    let device = Device::new(&bench().join("catalog"));
    device
        .run(&["deploy", bench().join("build").to_str().unwrap()])
        .expect(0);
}
