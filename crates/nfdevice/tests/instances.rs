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

//! Projects with instances of graphs, libraries and several stages.

mod common;

use common::core::projects::{Files, edit, project, servo_wave};
use common::{Device, Project};

const HEADER: &str = "nodeflight-vars version=1\n";

fn bench_lib(name: &str) -> Project {
    Project::of(name, "bench-lib.nfproj", &project("bench-lib"))
}

fn servo(name: &str, edit: impl Fn(&mut Files)) -> Project {
    let mut files = servo_wave();
    edit(&mut files);
    Project::of(name, "servo-wave.nfproj", &files)
}

/// Starts a device and deploys the build of a project to it.
fn deployed(project: &Project) -> Device {
    let device = Device::new(&project.root.join("catalog"));
    device.run(&["deploy", &project.out()]).expect(0);
    assert!(device.holds(&project.built()));
    device.run(&["info", &project.out()]).expect(0);
    device
}

/// Returns the lines of `deploy` that name a file.
fn written(project: &Project, device: &Device) -> Vec<String> {
    let output = device
        .run(&["deploy", &project.build().out()])
        .expect(0)
        .out;
    let lines = output.lines().filter(|line| line.starts_with('/'));
    lines.map(str::to_owned).collect()
}

#[test]
fn values_of_library_instances_make_the_round_trip() {
    let project = bench_lib("instances_bench");
    let device = deployed(&project);
    assert_eq!(
        device.run(&["vars"]).expect(0).out,
        "\
name        type   value      min    max
gen/amp     float  1          -100   100
gen/offset  float  0          -100   100
gen/omega   float  6.2831855  -1000  1000
lp/gain     float  10         0      500
nfcp_lock   bool   false      -      -
test_kp     float  0.5        0      2
"
    );
    let set = ["vars", "set", "gen/amp=0.25", "gen/offset=-1", "lp/gain=20"];
    assert_eq!(
        device.run(&set).expect(0).out,
        "gen/amp: 1 -> 0.25\ngen/offset: 0 -> -1\nlp/gain: 10 -> 20\n"
    );
    let output = device.run(&["vars", "get", "gen/amp"]).expect(0);
    assert_eq!(output.out, "0.25\n");
    device.run(&["info", &project.out()]).expect(1);

    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.err, "");
    assert_eq!(
        output.out,
        "variables.nfvars: gen/amp 1 -> 0.25\n\
         variables.nfvars: gen/offset 0 -> -1\n\
         variables.nfvars: lp/gain 10 -> 20\n"
    );
    // `gen/offset` had its default, which no file has.
    assert_eq!(
        project.read("variables.nfvars"),
        "\
// Variables of bench_lib, by hierarchical name: <instance>/<parameter>
nodeflight-vars version=1

value \"gen/amp\" 0.25
value \"gen/offset\" -1.0
value \"gen/omega\" 6.2831855
value \"lp/gain\" 20.0
"
    );
    assert_eq!(
        written(&project, &device),
        [
            "/ext/nf/main.nfman: written",
            "/ext/nf/vars.nfnet: written",
            "/ext/nf/bench_lib.nfnet: unchanged",
            "/ext/nf/main.nfnet: unchanged",
        ]
    );
    device.run(&["info", &project.out()]).expect(0);
    let output = device.run(&["vars", "get", "gen/offset"]).expect(0);
    assert_eq!(output.out, "-1\n");
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables: unchanged\n");
}

#[test]
fn hierarchical_names_have_errors_of_their_own() {
    let project = bench_lib("instances_errors");
    let device = deployed(&project);
    let set = ["vars", "set", "gen/amp=x", "gen_amp=1", "lp/gain=501"];
    let output = device.run(&set).expect(1);
    assert_eq!(output.out, "");
    let lines: Vec<&str> = output.err.lines().collect();
    assert_eq!(
        lines[..2],
        [
            "[parameter error]: gen/amp: Invalid float x",
            "[parameter error]: Unknown parameter gen_amp",
        ]
    );
    assert!(
        lines[2].starts_with("[parameter error]: lp/gain: "),
        "{lines:?}"
    );
    let output = device.run(&["vars", "get", "lp/gain"]).expect(0);
    assert_eq!(output.out, "10\n");
}

/// Project with two stages and three variables files.
fn several_files(name: &str) -> Project {
    servo(name, |files| {
        let mut set = |path: &str, text: String| files.insert(path.to_owned(), text.into_bytes());
        set(
            "tuned.nfvars",
            format!("{HEADER}\n// Servo limit\nvalue \"gen/amp\" 0.5 // measured\n"),
        );
        set(
            "site.nfvars",
            format!("{HEADER}value \"gen/a\" 1.0\nvalue \"gen/omega\" 3.0\nvalue gen_rate 2.0\n"),
        );
        edit(
            files,
            "servo-wave.nfproj",
            "variables \"variables.nfvars\"",
            "variables \"variables.nfvars\"\nvariables \"tuned.nfvars\"\nvariables \"site.nfvars\"",
        );
        // Names before and after those of the instance.
        edit(
            files,
            "lib/nf-wave/sine_gen.nfgraph",
            "param amp ",
            "param a type=float quantity=\"1\" default=0.0\nparam amp ",
        );
        edit(
            files,
            "system.nfgraph",
            "block accel_map",
            "param gen_rate type=float quantity=\"1\" default=0.0\n\nblock accel_map",
        );
    })
}

#[test]
fn every_value_goes_into_its_file_with_several_stages() {
    let project = several_files("instances_files");
    let first = project.read("variables.nfvars");
    let device = deployed(&project);
    let set = [
        "vars",
        "set",
        "gen/amp=0.6",
        "gen/offset=0.5",
        "gen/omega=4",
    ];
    device.run(&set).expect(0);
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(
        output.out,
        "tuned.nfvars: gen/amp 0.5 -> 0.6\n\
         site.nfvars: gen/offset 0 -> 0.5\n\
         site.nfvars: gen/omega 3 -> 4\n"
    );
    assert_eq!(project.read("variables.nfvars"), first);
    assert_eq!(
        project.read("tuned.nfvars"),
        format!("{HEADER}\n// Servo limit\nvalue \"gen/amp\" 0.6 // measured\n")
    );
    assert_eq!(
        project.read("site.nfvars"),
        format!(
            "{HEADER}value \"gen/a\" 1.0\nvalue \"gen/offset\" 0.5\nvalue \"gen/omega\" 4.0\n\
             value gen_rate 2.0\n"
        )
    );
    assert_eq!(
        written(&project, &device),
        [
            "/ext/nf/main.nfman: written",
            "/ext/nf/vars.nfnet: written",
            "/ext/nf/sensors.nfnet: unchanged",
            "/ext/nf/wave.nfnet: unchanged",
            "/ext/nf/main.nfnet: unchanged",
        ]
    );
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables: unchanged\n");
}

#[test]
fn an_edited_value_of_an_instance_stays() {
    let project = servo("instances_edited", |_| {});
    let device = deployed(&project);
    device.run(&["vars", "set", "gen/amp=0.6"]).expect(0);
    project.edit(
        "variables.nfvars",
        "\"gen/omega\" 6.2831855",
        "\"gen/omega\" 3.0",
    );
    let output = device.run(&["pull", &project.file()]).expect(0);
    assert_eq!(output.out, "variables.nfvars: gen/amp 0.8 -> 0.6\n");
    assert_eq!(
        output.err,
        "[pull info]: Kept gen/omega 3 of project, 6.2831855 of device unchanged since its \
         start, taken with --all\n"
    );
    let text = project.read("variables.nfvars");
    assert!(
        text.ends_with("value \"gen/amp\" 0.6\nvalue \"gen/omega\" 3.0\n"),
        "{text}"
    );
    let output = device.run(&["pull", &project.file(), "--all"]).expect(0);
    assert_eq!(output.out, "variables.nfvars: gen/omega 3 -> 6.2831855\n");
}

#[test]
fn another_instance_or_stage_is_another_configuration() {
    let project = servo("instances_other", |_| {});
    let device = deployed(&project);
    device.run(&["vars", "set", "gen/amp=0.6"]).expect(0);
    let values = project.read("variables.nfvars");
    let error = "[compatibility error]: Device runs other configuration than project\n";
    for (path, from, to, expected) in [
        (
            "lib/nf-wave/sine_gen.nfgraph",
            "module=mul_f",
            "module=add_f",
            "project: `mod gen/amp add_f pid gen/sin.out @gen/amp` in /ext/nf/wave.nfnet\n\
             device: `mod gen/amp mul_f pid gen/sin.out @gen/amp` in /ext/nf/wave.nfnet\n",
        ),
        (
            "servo-wave.nfproj",
            "stage wave",
            "stage sine",
            "project: `inc /ext/nf/sine.nfnet` in /ext/nf/main.nfnet\n\
             device: `inc /ext/nf/wave.nfnet` in /ext/nf/main.nfnet\n",
        ),
    ] {
        let text = project.read(path);
        project.edit(path, from, to);
        let output = device.run(&["pull", &project.file()]).expect(1);
        assert_eq!(output.err, format!("{error}{expected}"));
        assert_eq!(project.read("variables.nfvars"), values);
        project.write(path, &text);
    }
}

#[test]
fn a_renamed_stage_leaves_its_old_file() {
    let project = servo("instances_stage", |_| {});
    let device = deployed(&project);
    project.edit("servo-wave.nfproj", "stage wave", "stage sine");
    let output = device.run(&["deploy", &project.build().out()]).expect(0);
    assert_eq!(
        output.err,
        "[deploy info]: Unused file /ext/nf/wave.nfnet\n"
    );
    device.run(&["info", &project.out()]).expect(0);
}

#[test]
fn a_stopped_stage_names_the_block_of_the_library() {
    let project = servo("instances_stopped", |_| {});
    let device = Device::new(&project.root.join("catalog"));
    device.stop_at("/ext/nf/wave.nfnet", 21, "No memory");
    let output = device.run(&["deploy", &project.out()]).expect(1);
    let expected = "\
[load error]: Load stopped at /ext/nf/wave.nfnet:21: No memory
origin: nf-wave/sine_gen.nfgraph block=sin instance=gen
log: loader: /ext/nf/wave.nfnet:21: No memory
device: /ext/nf/main.nfman: new
device: /ext/nf/vars.nfnet: new
device: /ext/nf/sensors.nfnet: new
device: /ext/nf/wave.nfnet: new
device: /ext/nf/main.nfnet: new
";
    assert!(output.err.contains(expected), "{}", output.err);

    device.stop_no_more();
    device.run(&["deploy", &project.out()]).expect(0);
    device.run(&["info", &project.out()]).expect(0);
}
