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

//! `nfutil diff`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{fixtures, run, scratch, text};

const SYSTEM: &str = "examples/bench/system.nfgraph";
const LOWPASS: &str = "examples/nf-wave/lowpass1.nfgraph";

fn fixture(path: &str) -> String {
    fs::read_to_string(fixtures().join(path)).expect("fixture is readable")
}

fn write(root: &Path, path: &str, content: &str) -> String {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("file has a directory")).expect("directory");
    fs::write(&path, content).expect("file is written");
    text(&path).to_owned()
}

/// Checks exit code and stdout of a comparison without messages.
#[track_caller]
fn assert_diff(arguments: &[&str], code: i32, lines: &[&str]) {
    let result = run(&[&["diff"], arguments].concat(), "");
    let expected: String = lines.iter().map(|line| format!("{line}\n")).collect();
    assert_eq!(result, (Some(code), expected, String::new()));
}

/// Checks a comparison that fails.
#[track_caller]
fn assert_error(arguments: &[&str], expected: &str) {
    let result = run(&[&["diff"], arguments].concat(), "");
    assert_eq!(result, (Some(2), String::new(), expected.to_owned()));
}

#[test]
fn changes_of_a_graph() {
    let root = scratch("diff-graph");
    let new = fixture(LOWPASS)
        .replace("default=10.0", "default=12.5")
        .replace("err", "sum")
        .replace("from=\"int.out\"", "from=\"rate.out\"")
        .replace("at 260 50", "at 260 80");
    let new = write(&root, "new.nfgraph", &new);
    let changes = [
        "interface param gain default: 10.0 -> 12.5",
        "outport out: int.out -> rate.out",
        "block err: removed sub_f(schedule=loop, neg=int.out, pos=in)",
        "rate.a: err.out -> sum.out",
        "block sum: added sub_f(schedule=loop, neg=rate.out, pos=in)",
    ];
    let summary = [&changes[..], &["layout: also changed"]].concat();
    assert_diff(&[LOWPASS, &new], 1, &summary);
    let listed = [&changes[..], &["layout block rate at: 260 50 -> 260 80"]].concat();
    assert_diff(&["--layout", LOWPASS, &new], 1, &listed);
}

#[test]
fn a_renamed_block_is_one_line() {
    let root = scratch("diff-rename");
    let new = fixture(SYSTEM).replace("gen_ph", "gen_phase");
    let new = write(&root, "new.nfgraph", &new);
    assert_diff(&[SYSTEM, &new], 1, &["block gen_ph: renamed to gen_phase"]);
}

#[test]
fn layout_alone_is_no_difference() {
    let root = scratch("diff-layout");
    let new = fixture(SYSTEM)
        .replace("at 520 60", "at 520 70")
        .replace("via 680 150", "via 670 150");
    let new = write(&root, "new.nfgraph", &new);
    assert_diff(&[SYSTEM, &new], 0, &["layout: only layout changed"]);
    let listed = [
        "layout block gen at: 520 60 -> 520 70",
        "layout lp_err.neg via: 1200 87, 1200 150, 680 150, 680 93 -> 1200 87, 1200 150, 670 150, 680 93",
    ];
    assert_diff(&[SYSTEM, &new, "--layout"], 0, &listed);

    // The side of a port.
    let new = fixture(LOWPASS).replace(" side=bottom", "").replace(
        "input b param=gain\n",
        "input b param=gain\n    output out side=top\n",
    );
    let new = write(&root, "sides.nfgraph", &new);
    assert_diff(&[LOWPASS, &new], 0, &["layout: only layout changed"]);
    let listed = [
        "layout err.neg side: bottom -> left",
        "layout block rate output out side: right -> top",
    ];
    assert_diff(&["--layout", LOWPASS, &new], 0, &listed);
}

#[test]
fn equal_files_print_nothing() {
    let root = scratch("diff-equal");
    // Without comments, on other lines and with other spellings.
    let text = fixture(SYSTEM);
    let lines = text.lines().filter(|line| !line.starts_with("//"));
    let text: String = lines.map(|line| format!("  {line}\r\n\n")).collect();
    let text = text.replace("default=10.0", "default=1e1");
    let new = write(&root, "new.nfgraph", &text);
    assert_diff(&[SYSTEM, &new], 0, &[]);
    for path in [
        "examples/bench/bench.nfproj",
        "examples/nf-wave/wave.nflib",
        "examples/servo-wave/servo-wave.nfhw",
        "examples/bench/variables.nfvars",
        "examples/bench/build/main.nfman",
        "examples/bench/build/bench.nfnet",
    ] {
        assert_diff(&[path, path], 0, &[]);
    }
}

#[test]
fn bench_against_its_version_from_the_library() {
    let changes = [
        "doc: changed",
        "param gen_amp: removed float, quantity 1, default 1.0, range -100.0 to 100.0",
        "param gen_offset: removed float, quantity 1, default 0.0, range -100.0 to 100.0",
        "param gen_omega: removed float, quantity angle/time, default 6.2831855, range -1000.0 to 1000.0",
        "param lp_gain: removed float, quantity 1/time, default 10.0, range 0.0 to 500.0",
        "param tf_scale: removed float, quantity 1, default 1000000.0",
        "block dt: removed print_f(every=1000, schedule=fast, in=tf_us.out)",
        "block gen: add_f -> graph wave/sine_gen",
        "block gen arg loop: added slow",
        "block gen arg schedule: removed slow",
        "gen.a: removed gen_amp_m.out",
        "gen.b: removed @gen_offset",
        "block gen_amp_m: removed mul_f(schedule=slow, a=gen_sin.out, b=@gen_amp)",
        "block gen_ph: removed int_wrap_f(max=3.1415927, min=-3.1415927, schedule=slow, in=@gen_omega)",
        "block gen_sin: removed sin_f(schedule=slow, in=gen_ph.out)",
        "block lp: int_f -> graph wave/lowpass1",
        "block lp arg loop: added fast",
        "block lp arg schedule: removed fast",
        "lp.in: lp_rate.out -> gen.out",
        "block lp_err: removed sub_f(schedule=fast, neg=lp.out, pos=gen.out)",
        "block lp_rate: removed mul_f(schedule=fast, a=lp_err.out, b=@lp_gain)",
        "block tf: removed time_diff_f(schedule=fast)",
        "block tf_us: removed mul_f(schedule=fast, a=tf.out, b=@tf_scale)",
        "layout: also changed",
    ];
    let new = "examples/bench-lib/system.nfgraph";
    assert_diff(&[SYSTEM, new], 1, &changes);

    let top = changes.map(|line| format!("top: {line}"));
    let mut lines = vec![
        "name: bench -> bench_lib",
        "doc: changed",
        "library wave: added lib/nf-wave, version 0.1",
        "ai default: off -> read",
        "ai level system.nfgraph: added edit",
    ];
    lines.extend(top.iter().map(String::as_str));
    lines.extend([
        "hardware: doc: changed",
        "variables: value gen/amp: added 1.0",
        "variables: value gen/omega: added 6.2831855",
        "variables: value gen_amp: removed 1.0",
        "variables: value gen_offset: removed 0.0",
        "variables: value gen_omega: removed 6.2831855",
        "variables: value lp/gain: added 10.0",
        "variables: value lp_gain: removed 10.0",
    ]);
    let projects = [
        "examples/bench/bench.nfproj",
        "examples/bench-lib/bench-lib.nfproj",
    ];
    assert_diff(&projects, 1, &lines);
}

#[test]
fn dev_null_is_a_version_without_a_file() {
    let lines = |change: &str| {
        [
            format!("doc: {change}"),
            format!("interface schedule loop: {change}"),
            format!(
                "interface param gain: {change} float, quantity 1/time, default 10.0, range 0.0 to 500.0"
            ),
            format!("interface inport in: {change} quantity x"),
            format!("interface outport out: {change} int.out"),
            format!("block err: {change} sub_f(schedule=loop, neg=int.out, pos=in)"),
            format!("block int: {change} int_f(schedule=loop, in=rate.out)"),
            format!("block rate: {change} mul_f(schedule=loop, a=err.out, b=@gain)"),
        ]
    };
    let added = lines("added");
    let removed = lines("removed");
    assert_diff(
        &["/dev/null", LOWPASS],
        1,
        &added.each_ref().map(String::as_str),
    );
    assert_diff(
        &[LOWPASS, "/dev/null"],
        1,
        &removed.each_ref().map(String::as_str),
    );
    assert_diff(&["/dev/null", "/dev/null"], 0, &[]);
    // The files of a project are not read when it has one version.
    assert_diff(
        &["/dev/null", "examples/bench/bench.nfproj"],
        1,
        &[
            "name: added bench",
            "doc: added",
            "catalog path: added catalog",
            "top path: added system.nfgraph",
            "hardware path: added bench.nfhw",
            "variables paths: added variables.nfvars",
            "output dir: added /ext/nf",
        ],
    );
}

/// Writes a project with its library, and returns the path of its file.
fn project(root: &Path, requirement: &str) -> String {
    let project = format!(
        "nodeflight-project version=1\nname p\ncatalog catalog\ntop \"system.nfgraph\"\n\
         hardware \"p.nfhw\"\nvariables \"a.nfvars\"\nvariables \"b.nfvars\"\n\
         library wave path=\"lib/wave\" version=\"{requirement}\"\n\
         graph pi \"pi.nfgraph\"\noutput dir=\"/ext/nf\"\n"
    );
    write(
        root,
        "system.nfgraph",
        &fixture("examples/loop-sim/system.nfgraph"),
    );
    write(root, "pi.nfgraph", &fixture("examples/loop-sim/pi.nfgraph"));
    write(root, "p.nfhw", &fixture("examples/bench/bench.nfhw"));
    write(
        root,
        "a.nfvars",
        "nodeflight-vars version=1\nvalue a 1\nvalue b 2\n",
    );
    write(root, "b.nfvars", "nodeflight-vars version=1\nvalue a 3\n");
    for name in ["wave.nflib", "lowpass1.nfgraph", "sine_gen.nfgraph"] {
        let content = fixture(&format!("examples/nf-wave/{name}"));
        write(root, &format!("lib/wave/{name}"), &content);
    }
    write(root, "p.nfproj", &project)
}

fn change(root: &Path, path: &str, from: &str, to: &str) {
    let path = root.join(path);
    let content = fs::read_to_string(&path).expect("file is readable");
    assert!(content.contains(from), "{from}");
    fs::write(path, content.replace(from, to)).expect("file is written");
}

#[test]
fn projects_compare_the_files_that_both_name() {
    let root = scratch("diff-project");
    let (old_root, new_root) = (root.join("old"), root.join("new"));
    let (old, new) = (project(&old_root, "0.1"), project(&new_root, "0.1.0"));
    assert_diff(&[&old, &new], 0, &[]);

    change(&new_root, "system.nfgraph", "block ctrl", "block control");
    change(&new_root, "system.nfgraph", "ctrl.", "control.");
    change(&new_root, "pi.nfgraph", "param kp", "param gain");
    change(&new_root, "p.nfhw", "tim4_ch1", "tim3_ch1");
    // The later file replaces the first value, the second one stays.
    change(&new_root, "a.nfvars", "value a 1", "value a 7");
    change(&new_root, "b.nfvars", "value a 3", "value a 4");
    change(&new_root, "lib/wave/wave.nflib", "0.1.0", "0.1.1");
    change(
        &new_root,
        "lib/wave/lowpass1.nfgraph",
        "max=500.0",
        "max=200.0",
    );
    change(
        &new_root,
        "lib/wave/lowpass1.nfgraph",
        "at 420 50",
        "at 420 80",
    );
    let (code, out, err) = run(&["diff", &old, &new], "");
    assert_eq!((code, err.as_str()), (Some(1), ""));
    let pi = "graph pi: ";
    let (graph, others): (Vec<&str>, Vec<&str>) = out.lines().partition(|l| l.starts_with(pi));
    assert!(graph[0].starts_with("graph pi: interface param gain: added float, "));
    assert_eq!(
        others,
        [
            "top: block ctrl: renamed to control",
            "hardware: peripheral bench_tim instance: tim4_ch1 -> tim3_ch1",
            "variables: value a: 3 -> 4",
            "library wave: version: 0.1.0 -> 0.1.1",
            "library wave graph lowpass1: interface param gain range: 0.0 to 500.0 -> 0.0 to 200.0",
            "library wave graph lowpass1: layout: also changed",
        ]
    );
}

#[test]
fn files_of_a_project_that_cannot_be_read_are_left_out() {
    let root = scratch("diff-project-unreadable");
    let old = project(&root.join("old"), "0.1");
    let content = fs::read_to_string(&old).expect("file is readable");
    let new = write(&root, "new/p.nfproj", &content.replace("name p", "name q"));
    let (code, out, err) = run(&["diff", &old, &new], "");
    assert_eq!((code, out.as_str()), (Some(1), "name: p -> q\n"));
    assert_eq!(
        err,
        format!(
            "{new}:1:1: info: [diff info]: Cannot read a.nfvars, b.nfvars, lib/wave, p.nfhw, pi.nfgraph, system.nfgraph: not compared\n"
        )
    );
    // An info does not change the exit code.
    fs::write(&new, content).expect("file is written");
    let (code, out, _) = run(&["diff", &old, &new], "");
    assert_eq!((code, out.as_str()), (Some(0), ""));
}

#[test]
fn errors() {
    let root = scratch("diff-errors");
    let nodes = write(&root, "a.nfvars", "nodeflight-vars version=1\nvalue a\n");
    let kdl = write(&root, "b.nfvars", "nodeflight-vars version=1\nvalue \"a\n");
    let empty = write(&root, "c.nfvars", "");
    let variables = "examples/bench/variables.nfvars";
    assert_error(
        &[&kdl, &nodes],
        &format!(
            "{nodes}:2:1: error: [schema error]: Expected 2 arguments, found 1\n\
             {kdl}:2:7: error: [kdl error]: Unterminated string\n"
        ),
    );
    assert_error(
        &[variables, &empty],
        &format!("{empty}:1:1: error: [format error]: Expected nodeflight-vars, found nothing\n"),
    );
    assert_error(
        &["none.nfvars", variables],
        "none.nfvars:1:1: error: [io error]: Cannot read none.nfvars\n",
    );
    let netlist = write(
        &root,
        "a.nfnet",
        "begin s 0.1\nfoo\nvar x float 1e3\nend s\n",
    );
    assert_error(
        &["/dev/null", &netlist],
        &format!(
            "{netlist}:2:1: error: [config error]: Unknown instr foo\n\
             {netlist}:3:13: error: [config error]: Bad float 1e3\n"
        ),
    );
    for suffix in [
        "nfmod", "nfunits", "nfperiph", "nfchip", "nfboard", "nfcat", "nfscen",
    ] {
        let path = format!("a.{suffix}");
        let expected = format!("{path}:1:1: error: [format error]: Unsupported suffix .{suffix}\n");
        assert_error(&["/dev/null", &path], &expected);
    }
    assert_error(
        &["a.txt", "/dev/null"],
        "a.txt:1:1: error: [format error]: Unknown suffix .txt\n",
    );
    assert_error(
        &[variables, SYSTEM],
        "[usage error]: Expected files of one format, found .nfvars and .nfgraph\n",
    );
    // A file that a project names.
    let old = project(&root.join("old"), "0.1");
    let new = project(&root.join("new"), "0.1");
    change(&root.join("new"), "a.nfvars", "value a 1", "value a");
    let path = root.join("new/a.nfvars");
    assert_error(
        &[&old, &new],
        &format!(
            "{}:2:1: error: [schema error]: Expected 2 arguments, found 1\n",
            text(&path)
        ),
    );
}

#[test]
fn rules_across_nodes_do_not_matter() {
    let root = scratch("diff-rules");
    let new = fixture(SYSTEM).replace("param=lp_gain", "param=gain");
    let new = write(&root, "new.nfgraph", &new);
    let (code, _, _) = run(&["check", &new], "");
    assert_eq!(code, Some(1));
    assert_diff(&[SYSTEM, &new], 1, &["lp_rate.b: @lp_gain -> @gain"]);
}

/// Returns a command of git that no configuration of the user affects.
fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(root);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_EXTERNAL_DIFF",
    ] {
        command.env_remove(name);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("HOME", root)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ]);
    command
}

/// Runs git and returns its stdout; `None` without git on the host.
fn git_output(root: &Path, arguments: &[&str]) -> Option<String> {
    let output = git(root).args(arguments).output().ok()?;
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {error}");
    Some(String::from_utf8(output.stdout).expect("output is UTF-8"))
}

#[test]
fn git_difftool_runs_the_command() {
    let root: PathBuf = scratch("diff-git");
    if git_output(&root, &["init", "-q"]).is_none() {
        eprintln!("git is missing, test left out");
        return;
    }
    let commit = |message: &str| {
        git_output(&root, &["add", "-A"]);
        git_output(&root, &["commit", "-q", "-m", message]);
    };
    write(&root, "system.nfgraph", &fixture(SYSTEM));
    write(&root, "old.nfhw", &fixture("examples/bench/bench.nfhw"));
    write(
        &root,
        "bench.nfproj",
        &fixture("examples/bench/bench.nfproj"),
    );
    commit("old");
    change(
        &root,
        "system.nfgraph",
        "from=\"gen.out\"",
        "from=\"ref.out\"",
    );
    change(&root, "bench.nfproj", "name bench", "name bench_2");
    fs::remove_file(root.join("old.nfhw")).expect("file is removed");
    write(
        &root,
        "sub/new.nfvars",
        "nodeflight-vars version=1\nvalue a 1\n",
    );
    commit("new");

    let tool = format!("echo \"# $BASE\"; '{}' diff", env!("CARGO_BIN_EXE_nfutil"));
    let expected = "\
        # bench.nfproj\n\
        name: bench -> bench_2\n\
        # old.nfhw\n\
        doc: removed\n\
        peripheral bench_tim: removed tim4_ch1\n\
        # sub/new.nfvars\n\
        value a: added 1\n\
        # system.nfgraph\n\
        lp_err.pos: gen.out -> ref.out\n\
        sine.in: gen.out -> ref.out\n";
    // Between two commits, and between a commit and the working tree.
    for commits in [&["HEAD~1", "HEAD"][..], &["HEAD~1"]] {
        let arguments = [&["difftool", "-y", "-x", &tool][..], commits].concat();
        assert_eq!(git_output(&root, &arguments).as_deref(), Some(expected));
    }
}

/// Wires through a label count as direct ones, in a file and in a project.
#[test]
fn a_label_changes_the_drawing_alone() {
    let root = scratch("diff-label");
    let (old_root, new_root) = (root.join("old"), root.join("new"));
    let (old, new) = (project(&old_root, "0.1"), project(&new_root, "0.1"));
    let label = "\nlabel cut from=\"rate.out\" {\n    at 0 0\n    tag t {\n        at 0 0\n    }\n}\nblock int ";
    let graph = "lib/wave/lowpass1.nfgraph";
    change(&new_root, graph, "\nblock int ", label);
    change(
        &new_root,
        graph,
        "in from=\"rate.out\"",
        "in from=\"cut.t\"",
    );
    let files = [&old_root, &new_root].map(|root| text(&root.join(graph)).to_owned());
    let layout = "layout: only layout changed";
    assert_diff(&[&files[0], &files[1]], 0, &[layout]);
    let layout = format!("library wave graph lowpass1: {layout}");
    assert_diff(&[&old, &new], 0, &[&layout]);
    let listed = [
        "layout label cut: added rate.out",
        "layout int.in from: rate.out -> cut.t",
    ];
    assert_diff(&["--layout", &files[0], &files[1]], 0, &listed);
    change(
        &new_root,
        graph,
        "cut from=\"rate.out\"",
        "cut from=\"err.out\"",
    );
    let line = "int.in: rate.out -> err.out";
    let also = "layout: also changed";
    assert_diff(&[&files[0], &files[1]], 1, &[line, also]);
    let line = format!("library wave graph lowpass1: {line}");
    let also = format!("library wave graph lowpass1: {also}");
    assert_diff(&[&old, &new], 1, &[&line, &also]);
}
