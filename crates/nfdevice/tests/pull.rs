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

//! `nfdevice pull`.

mod common;

use common::{Device, Project};
use nf_core::digest::Digest;

const HEADER: &str = "nodeflight-vars version=1\n";

#[test]
fn values_of_the_device_reach_the_project_and_return() {
    let project = Project::new("pull_round_trip");
    let text = "// Head
nodeflight-vars version=1

// Amplitude, measured
value   gen_amp 1.0   // V
value gen_offset 0

// Below
value gen_omega 6.2831855 // 1 Hz
value lp_gain 10.0
// Tail
";
    project.write("variables.nfvars", text);
    let device = Device::new(&project.root.join("catalog"));
    device.run(&["deploy", &project.build().out()]).expect(0);
    let set = [
        "vars",
        "set",
        "gen_amp=0.1",
        "gen_offset=-0.25",
        "gen_omega=0.000000000000000000000000000000000000011754944",
    ];
    device.run(&set).expect(0);

    let before = device.card();
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.err, "");
    let lines: Vec<&str> = output.out.lines().collect();
    assert_eq!(lines[0], "variables.nfvars: gen_amp 1 -> 0.1");
    assert_eq!(lines[1], "variables.nfvars: gen_offset 0 -> -0.25");
    assert!(lines[2].starts_with("variables.nfvars: gen_omega 6.2831855 -> 0.0000000000000000"));
    assert_eq!(lines.len(), 3);
    assert_eq!(device.card(), before);
    let omega = lines[2].rsplit(' ').next().unwrap();
    let expected = text
        .replace("gen_amp 1.0", "gen_amp 0.1")
        .replace("gen_offset 0", "gen_offset -0.25")
        .replace("6.2831855", omega);
    assert_eq!(project.read("variables.nfvars"), expected);

    // The running configuration has the old values as those from the start.
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables: unchanged\n");
    device.run(&["info", &project.build().out()]).expect(1);
    device.run(&["deploy", &project.out()]).expect(0);
    device.run(&["info", &project.out()]).expect(0);
    assert_eq!(
        device.run(&["vars", "get", "gen_offset"]).expect(0).out,
        "-0.25\n"
    );
    let omega = device.run(&["vars", "get", "gen_omega"]).expect(0).out;
    assert_eq!(omega.trim().parse(), Ok(f32::MIN_POSITIVE));
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables: unchanged\n");
}

#[test]
fn a_dry_run_writes_nothing() {
    let project = Project::new("pull_dry_run");
    let device = Device::running(&project);
    let text = project.read("variables.nfvars");
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let output = device
        .run(&["pull", &project.file(), "--dry-run"])
        .expect(0);
    assert_eq!(output.out, "variables.nfvars: gen_amp 1 -> 2\n");
    assert_eq!(output.err, "[pull info]: No file written with --dry-run\n");
    assert_eq!(project.read("variables.nfvars"), text);
}

#[test]
fn a_value_goes_to_the_last_file_that_defines_it() {
    let project = Project::new("pull_files");
    project.edit(
        "bench.nfproj",
        "variables \"variables.nfvars\"",
        "variables \"variables.nfvars\"\nvariables \"tuned.nfvars\"\nvariables \"site.nfvars\"",
    );
    project.write(
        "tuned.nfvars",
        &format!("{HEADER}value gen_amp 3.0\nvalue lp_gain 5.0\n"),
    );
    project.write(
        "site.nfvars",
        &format!("{HEADER}\n// Limit\nvalue lp_gain 6.0\n"),
    );
    let first = project.read("variables.nfvars");
    let device = Device::running(project.build());
    let set = [
        "vars",
        "set",
        "gen_amp=4",
        "gen_offset=1",
        "lp_gain=7",
        "tf_scale=8",
    ];
    device.run(&set).expect(0);
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(
        output.out,
        "variables.nfvars: gen_offset 0 -> 1\n\
         tuned.nfvars: gen_amp 3 -> 4\n\
         site.nfvars: lp_gain 6 -> 7\n\
         site.nfvars: tf_scale 1000000 -> 8\n"
    );
    let first = first.replace("gen_offset 0.0", "gen_offset 1.0");
    assert_eq!(project.read("variables.nfvars"), first);
    let tuned = format!("{HEADER}value gen_amp 4.0\nvalue lp_gain 5.0\n");
    assert_eq!(project.read("tuned.nfvars"), tuned);
    // `tf_scale` had its default, which no file has.
    let site = format!("{HEADER}\n// Limit\nvalue lp_gain 7.0\nvalue tf_scale 8.0\n");
    assert_eq!(project.read("site.nfvars"), site);
}

#[test]
fn a_new_value_goes_before_the_comment_of_the_next() {
    let project = Project::new("pull_new");
    let text = format!("{HEADER}\nvalue gen_amp 1.0\n\n// Cut-off\nvalue lp_gain 10.0\n");
    project.write("variables.nfvars", &text);
    let device = Device::running(project.build());
    device.run(&["vars", "set", "gen_offset=1"]).expect(0);
    device.run(&["pull", &project.file()]).expect(0);
    let expected = text.replace("gen_amp 1.0\n", "gen_amp 1.0\nvalue gen_offset 1.0\n");
    assert_eq!(project.read("variables.nfvars"), expected);
}

#[test]
fn edits_of_the_project_survive() {
    let project = Project::new("pull_edited");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    // The project moved on since the deployment, in a value only.
    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables.nfvars: gen_amp 1 -> 2\n");
    assert_eq!(
        output.err,
        "[pull info]: Kept lp_gain 20 of project, 10 of device unchanged since its start, taken \
         with --all\n"
    );
    let output = device.run(&["pull", &project.file(), "--all"]).expect(0);
    assert_eq!(output.out, "variables.nfvars: lp_gain 20 -> 10\n");
    assert!(
        project
            .read("variables.nfvars")
            .contains("value lp_gain 10.0")
    );
}

#[test]
fn refuses_another_configuration() {
    let project = Project::new("pull_other");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let values = project.read("variables.nfvars");
    for (from, to, expected) in [
        (
            "frequency=1000",
            "frequency=500",
            "project: `mod fast_src sch_timer bench_tim fast 500`",
        ),
        (
            "max=500.0",
            "max=400.0",
            "device: `var lp_gain float * 0 500` in /ext/nf/vars.nfnet",
        ),
        (
            "gen_offset",
            "gen_shift",
            "project: `var gen_omega float * -1000 1000`",
        ),
    ] {
        let text = project.read("system.nfgraph");
        project.edit("system.nfgraph", from, to);
        let output = device.run(&["pull", &project.file()]).expect(1);
        let error = "[compatibility error]: Device runs other configuration than project\n";
        assert!(output.err.contains(error), "{}", output.err);
        assert!(output.err.contains(expected), "{}", output.err);
        assert_eq!(
            (output.out.as_str(), project.read("variables.nfvars")),
            ("", values.clone())
        );
        project.write("system.nfgraph", &text);
    }

    // A project that does not compile has the errors of the compiler.
    project.edit("system.nfgraph", "module=sin_f", "module=sine_f");
    let output = device.run(&["pull", &project.file()]).expect(1);
    assert!(output.err.starts_with("system.nfgraph:"), "{}", output.err);
}

#[test]
fn leaves_a_locked_file_as_it_is() {
    let project = Project::new("pull_lock");
    let values = project.read("variables.nfvars");
    let digest = Digest::of(&values);
    let text = project.read("bench.nfproj")
        + &format!("ai default=read {{\n    lock \"variables.nfvars\" sha256=\"{digest}\"\n}}\n");
    project.write("bench.nfproj", &text);
    let device = Device::running(project.build());
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    for option in [&[][..], &["--dry-run"]] {
        let file = project.file();
        let arguments = [&["pull", &file], option].concat();
        let output = device.run(&arguments).expect(1);
        assert!(
            output
                .err
                .contains("[ai error]: Changed file variables.nfvars, differs from lock"),
            "{}",
            output.err
        );
        assert_eq!(project.read("variables.nfvars"), values);
    }
}

#[test]
fn needs_the_build_when_the_files_changed_since_the_start() {
    let project = Project::new("pull_build");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let deployed = Project::new("pull_build_deployed");
    project
        .edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0")
        .build();
    for (path, bytes) in project.built() {
        device.simulator().put(&path, &bytes);
    }
    // The project gives the files of the card, not what the device runs.
    let output = device.run(&["pull", &project.file()]).expect(1);
    assert!(
        output
            .err
            .contains("other than files of device, comparison needs --build"),
        "{}",
        output.err
    );
    let output = device
        .run(&["pull", &project.file(), "--build", &project.out()])
        .expect(1);
    assert!(
        output.err.contains("other than build of --build"),
        "{}",
        output.err
    );
    let output = device
        .run(&["pull", &project.file(), "--build", &deployed.out()])
        .expect(0);
    assert_eq!(output.out, "variables.nfvars: gen_amp 1 -> 2\n");
}

#[test]
fn parameters_of_the_firmware_are_told_and_not_written() {
    let project = Project::new("pull_firmware");
    let device = Device::running(&project);
    let text = project.read("variables.nfvars");
    device
        .run(&["vars", "set", "test_kp=1.5", "nfcp_lock=false"])
        .expect(0);
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables: unchanged\n");
    assert_eq!(
        output.err,
        "[pull info]: Changed parameter test_kp of firmware, 0.5 -> 1.5, not in project\n"
    );
    assert_eq!(project.read("variables.nfvars"), text);
}

#[test]
fn needs_a_variables_file_and_a_loaded_device() {
    let project = Project::new("pull_errors");
    project
        .edit("bench.nfproj", "variables \"variables.nfvars\"\n", "")
        .build();
    let device = Device::running(&project);
    device.run(&["pull", &project.file()]).expect(0);
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let output = device.run(&["pull", &project.file()]).expect(1);
    assert!(
        output
            .err
            .starts_with("[pull error]: Missing variables file in ")
    );

    device.hold(&[("/ext/nf/main.nfnet".to_owned(), b"nonsense\n".to_vec())]);
    let output = device.run(&["pull", &project.file()]).expect(1);
    assert!(
        output
            .err
            .starts_with("[load error]: Load of device stopped at /ext/nf/main.nfnet:1: "),
        "{}",
        output.err
    );
    let output = device
        .run(&["pull", &project.path("gone.nfproj")])
        .expect(1);
    assert!(
        output.err.contains("error: [io error]: Cannot read "),
        "{}",
        output.err
    );
}

#[test]
fn keeps_the_sign_of_zero() {
    let project = Project::new("pull_zero");
    let device = Device::running(&project);
    device.run(&["vars", "set", "gen_offset=-0.0"]).expect(0);
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables.nfvars: gen_offset 0 -> -0\n");
    device.run(&["deploy", &project.build().out()]).expect(0);
    device.run(&["info", &project.out()]).expect(0);
}
