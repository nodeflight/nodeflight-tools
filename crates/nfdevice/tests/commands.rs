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

//! Output and exit codes of the commands apart from `deploy` and `pull`.

mod common;

use std::ffi::OsString;
use std::fs;
use std::process::Command;
use std::time::Duration;

use common::{Device, Output, Project, bench, bench_id, bench_manifest, scratch};
use nfcp::simulator::{Fault, Trigger};

fn device() -> Device {
    let device = Device::new(&bench().join("catalog"));
    let files = ["main.nfnet", "vars.nfnet", "bench.nfnet", "main.nfman"].map(|name| {
        let bytes = fs::read(bench().join("build").join(name)).unwrap();
        (format!("/ext/nf/{name}"), bytes)
    });
    device.hold(&files);
    device
}

fn bench_build() -> String {
    bench().join("build").to_str().unwrap().to_owned()
}

#[track_caller]
fn assert_output(output: Output, code: u8, out: &str, err: &str) {
    let expected = Output {
        code,
        out: out.to_owned(),
        err: err.to_owned(),
    };
    assert_eq!(output, expected);
}

#[test]
fn info_shows_the_device_and_compares() {
    let device = device();
    let manifest = bench_manifest();
    let config = manifest.config_digest;
    let parameters = manifest.param_digest;
    let head = format!(
        "\
target: nodeflight-stm32f746xg
version: 0.1
build: {}
commit: abababababababababababababababababababab
load: complete
stages: 1
config: {config}
parameters: {parameters}
uptime: ",
        bench_id()
    );
    let output = device.run(&["info"]).expect(0);
    assert!(output.out.starts_with(&head), "{}", output.out);
    assert!(
        output.out.ends_with(
            " s
reset: software
heap: 1024 of 65536 bytes
schedule  runs  period us  max  exec us  max
fast      0     -          -    -        -
slow      0     -          -    -        -
files of /ext/nf/main.nfman: equal
"
        ),
        "{}",
        output.out
    );
    let equal = "firmware of build: equal\nconfig of build: equal\nparameters of build: equal\n";
    for path in [bench_build(), format!("{}/main.nfman", bench_build())] {
        let output = device.run(&["info", &path]).expect(0);
        assert!(output.out.ends_with(equal), "{}", output.out);
    }
    device.run(&["vars", "set", "gen_amp=2"]).expect(0);
    let output = device.run(&["info", &bench_build()]).expect(1);
    assert!(
        output.out.ends_with(&format!(
            "config of build: equal\nparameters of build: differs, {parameters}\n"
        )),
        "{}",
        output.out
    );
}

#[test]
fn an_old_firmware_is_named() {
    let device = device();
    let simulator = device.simulator();
    simulator.configure(|setup| setup.reports_reset_cause = false);
    let restarts = simulator.restarts();
    let message = "[protocol error]: Firmware too old for this program\n";
    for command in ["info", "reset"] {
        assert_output(device.run(&[command]), 1, "", message);
    }
    let message = format!("{message}device: no file written\n");
    assert_output(device.run(&["deploy", &bench_build()]), 1, "", &message);
    assert_eq!(simulator.restarts(), restarts);
}

#[test]
fn info_and_reset_report_a_stopped_load() {
    let device = device();
    device.stop_at("/ext/nf/bench.nfnet", 12, "Cannot start timer");
    assert_output(
        device.run(&["reset"]),
        1,
        "load: stopped at /ext/nf/bench.nfnet:12: Cannot start timer\n\
         log: loader: /ext/nf/bench.nfnet:12: Cannot start timer\n",
        "",
    );
    let output = device.run(&["info"]).expect(1);
    let load = "\nload: stopped at /ext/nf/bench.nfnet:12: Cannot start timer\n";
    assert!(output.out.contains(load), "{}", output.out);
    device.stop_no_more();
    assert_output(device.run(&["reset"]), 0, "load: complete\n", "");
    device.simulator().set_prohibit_write(true);
    assert_output(
        device.run(&["reset"]),
        1,
        "",
        "[reset error]: Blocked by prohibit-write input\n",
    );
}

#[test]
fn log_prints_until_its_time_ends() {
    let device = device();
    // A line outside of a session is lost.
    device.simulator().log("lost", "text");
    device.simulator().log_every(Duration::from_secs(1));
    let output = device.run(&["log", "--for", "4.5"]);
    assert_output(
        output,
        0,
        "timer: tick 0\ntimer: tick 1\ntimer: tick 2\ntimer: tick 3\n",
        "",
    );
}

#[test]
fn log_survives_a_restart() {
    let device = device();
    device.simulator().log_every(Duration::from_secs(1));
    let restart = Trigger::any().after(8);
    device.simulator().inject(Fault::RestartBefore, restart);
    let output = device.run(&["log", "--for", "10"]).expect(0);
    let missed = "[session warning]: Session opened anew, log lines missed\n";
    assert!(output.err.ends_with(missed), "{}", output.err);
    assert!(output.out.starts_with("timer: tick 0\n"), "{}", output.out);
    assert!(output.out.ends_with("timer: tick 9\n"), "{}", output.out);
}

#[test]
fn output_escapes_control_characters() {
    let device = device();
    device.simulator().put("/ext/\u{1b}[31m", b"x");
    let output = device.run(&["ls", "/ext"]).expect(0);
    assert!(!output.out.contains('\u{1b}'), "{:?}", output.out);
}

#[test]
fn ls_lists_volumes_and_directories() {
    let device = device();
    assert_output(
        device.run(&["ls", "/"]),
        0,
        "dir  rw  -  ext\ndir  ro  -  int\n",
        "",
    );
    let manifest = bench().join("build/main.nfman");
    let size = fs::metadata(manifest).unwrap().len();
    let files = &format!(
        "\
file  rw  1443  bench.nfnet
file  rw  {size}  main.nfman
file  rw  130   main.nfnet
file  rw  509   vars.nfnet
"
    );
    assert_output(device.run(&["ls", "/ext/nf"]), 0, files, "");
    assert_output(device.run(&["ls", "/ext/nf/"]), 0, files, "");
    let output = device.run(&["ls", "/ext/gone"]);
    assert_output(output, 1, "", "[device error]: FILE LIST: Not found\n");
    let output = device.run(&["ls", "ext"]).expect(2);
    assert!(
        output
            .err
            .starts_with("[usage error]: Invalid value `ext` of "),
        "{}",
        output.err
    );
}

#[test]
fn get_never_replaces_a_file_unasked() {
    let device = device();
    let directory = scratch("commands_get");
    let local = directory.join("vars.nfnet");
    let held = device.simulator().file("/ext/nf/vars.nfnet").unwrap();
    let get = |options: &[&str]| {
        let target = directory.to_str().unwrap();
        device.run(&[&["get", "/ext/nf/vars.nfnet", target], options].concat())
    };
    let line = format!("/ext/nf/vars.nfnet -> {}, 509 bytes\n", local.display());
    assert_output(get(&[]), 0, &line, "");
    assert_eq!(fs::read(&local).unwrap(), held);
    fs::write(&local, "mine").unwrap();
    let error = format!(
        "[output error]: Existing file {}, not replaced without --force\n",
        local.display()
    );
    assert_output(get(&[]), 2, "", &error);
    assert_eq!(fs::read(&local).unwrap(), b"mine");
    assert_output(get(&["--force"]), 0, &line, "");
    assert_eq!(fs::read(&local).unwrap(), held);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);

    let output = device.run(&["get", "/ext/nf/vars.nfnet", "-"]).expect(0);
    assert_eq!(output.out.into_bytes(), held);
    let other = directory.join("other");
    let output = device.run(&["get", "/ext/gone", other.to_str().unwrap()]);
    assert_output(output, 1, "", "[device error]: FILE OPEN: Not found\n");
    assert!(!other.exists());
}

#[test]
fn put_replaces_a_file() {
    let device = device();
    let local = scratch("commands_put").join("note.txt");
    let local_text = local.to_str().unwrap();
    fs::write(&local, "text").unwrap();
    for content in ["text", "other text"] {
        fs::write(&local, content).unwrap();
        let line = format!("{local_text} -> /ext/note.txt, {} bytes\n", content.len());
        assert_output(
            device.run(&["put", local_text, "/ext/note.txt"]),
            0,
            &line,
            "",
        );
        let held = device.simulator().file("/ext/note.txt").unwrap();
        assert_eq!(held, content.as_bytes());
    }
    assert_eq!(device.simulator().file("/ext/note.tmp"), None);
    let output = device.run(&["put", local_text, "/int/note.txt"]).expect(1);
    assert!(output.err.starts_with("[device error]: "), "{}", output.err);
    let gone = local.with_file_name("gone");
    let output = device
        .run(&["put", gone.to_str().unwrap(), "/ext/a"])
        .expect(1);
    assert!(
        output.err.starts_with("[io error]: Cannot read "),
        "{}",
        output.err
    );
}

#[test]
fn vars_lists_reads_and_writes() {
    let device = device();
    let list = "\
name        type   value      min    max
gen_amp     float  1          -100   100
gen_offset  float  0          -100   100
gen_omega   float  6.2831855  -1000  1000
lp_gain     float  10         0      500
nfcp_lock   bool   false      -      -
test_kp     float  0.5        0      2
tf_scale    float  1000000    -      -
";
    assert_output(device.run(&["vars"]), 0, list, "");
    let output = device.run(&["vars", "set", "gen_amp=0.1", "nfcp_lock=true"]);
    assert_output(
        output,
        0,
        "gen_amp: 1 -> 0.1\nnfcp_lock: false -> true\n",
        "",
    );
    assert_output(device.run(&["vars", "get", "gen_amp"]), 0, "0.1\n", "");
    let output = device.run(&["vars", "get", "gone"]);
    assert_output(output, 1, "", "[parameter error]: Unknown parameter gone\n");
    device.run(&["reset"]).expect(0);
    assert_output(device.run(&["vars"]), 0, list, "");
}

#[test]
fn vars_values_read_back_to_the_same_bits() {
    let device = device();
    let mut random = 0x1234_5678_u32;
    for _ in 0..200 {
        // Every bit pattern of a finite float within the range of tf_scale.
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let value = f32::from_bits(random);
        if !value.is_finite() {
            continue;
        }
        device
            .run(&["vars", "set", &format!("tf_scale={value}")])
            .expect(0);
        let printed = device.run(&["vars", "get", "tf_scale"]).expect(0).out;
        let read: f32 = printed.trim().parse().unwrap();
        assert_eq!(read.to_bits(), value.to_bits(), "{printed}");
        device
            .run(&["vars", "set", &format!("tf_scale={}", printed.trim())])
            .expect(0);
        assert_eq!(
            device.run(&["vars", "get", "tf_scale"]).expect(0).out,
            printed
        );
    }
}

#[test]
fn vars_checks_every_value_before_it_writes_any() {
    let device = device();
    let output = device.run(&[
        "vars",
        "set",
        "gen_amp=2",
        "gen_offset=101",
        "nfcp_lock=1",
        "lp_gain=fast",
        "gone=1",
        "gen_amp=3",
        "tf_scale=1 2",
    ]);
    let errors = "\
[parameter error]: gen_offset: Invalid value 101, range -100 to 100
[parameter error]: nfcp_lock: Invalid bool 1
[parameter error]: lp_gain: Invalid float fast
[parameter error]: Unknown parameter gone
[parameter error]: Duplicate parameter gen_amp
[parameter error]: tf_scale: Invalid float 1 2
";
    assert_output(output, 1, "", errors);
    assert_output(device.run(&["vars", "get", "gen_amp"]), 0, "1\n", "");
    device.run(&["vars", "set", "gen_amp"]).expect(2);
    device.run(&["vars", "set"]).expect(2);
}

#[test]
fn usage_errors_and_help() {
    let device = device();
    let run = |arguments: &[&str]| {
        let arguments = arguments.iter().map(OsString::from);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = nfdevice::run(arguments, &device, &mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (code, text(out), text(err))
    };
    let (code, out, err) = run(&["nfdevice", "info"]);
    let error = "[usage error]: Missing argument `--port <PORT>`\n";
    assert_eq!((code, out.as_str(), err.as_str()), (2, "", error));
    let (code, _, err) = run(&["nfdevice"]);
    assert_eq!(code, 2);
    assert!(err.starts_with("[usage error]: Missing command\n"), "{err}");
    let (code, _, err) = run(&["nfdevice", "deplyo"]);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("[usage error]: Unknown command `deplyo`\n"),
        "{err}"
    );
    let (code, out, err) = run(&["nfdevice", "--help"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.contains("Usage: nfdevice"), "{out}");
    let (code, _, err) = run(&["nfdevice", "--port", "other", "info"]);
    assert_eq!(
        (code, err.as_str()),
        (2, "[port error]: Missing port other\n")
    );
}

#[test]
fn a_silent_device_is_an_io_error() {
    let device = device();
    device
        .simulator()
        .inject(Fault::LoseRequest, Trigger::any().times(u32::MAX));
    let project = Project::new("commands_silent");
    let (out, file) = (project.out(), project.file());
    for arguments in [
        &["info"][..],
        &["ls", "/"],
        &["vars"],
        &["reset"],
        &["deploy", &out],
        &["pull", &file],
        &["log", "--for", "1"],
        &["monitor"],
        &["monitor", "fast", "a.b"],
        &["record", &project.path("a.nfrec"), "fast", "a.b"],
    ] {
        let output = device.run(arguments).expect(2);
        assert_eq!(output.out, "", "{arguments:?}");
        assert!(output.err.starts_with('['), "{arguments:?}: {}", output.err);
    }
}

#[test]
fn the_program_reports_a_missing_port() {
    let output = Command::new(env!("CARGO_BIN_EXE_nfdevice"))
        .args(["--port", "/nonexistent/port", "info"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let error = String::from_utf8(output.stderr).unwrap();
    let expected = "[port error]: Cannot open /nonexistent/port, ";
    assert!(error.starts_with(expected), "{error}");
}
