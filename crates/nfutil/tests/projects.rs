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

//! `nfutil fmt`, and `nfutil check` for project files.

mod common;
#[path = "../../nf-core/tests/common/mod.rs"]
mod core;

use std::fs;
use std::path::Path;

use common::{arithmetic_of_bench, export_to, fixtures, run, scratch};

const VARIABLES: &str = "nodeflight-vars version=1;value b 1e1;value a 2\n";
const CANONICAL: &str = "nodeflight-vars version=1\n\nvalue a 2\nvalue b 10.0\n";

const SYMBOLS: &str = "nodeflight-symbols version=1

symbol a width=40 height=40 {
    circle 0 0 radius=20
}
";

fn write(root: &Path, path: &str, text: &str) -> String {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("file has a directory")).expect("directory");
    fs::write(&path, text).expect("file is written");
    path.to_str().expect("path is UTF-8").to_owned()
}

fn read(path: &str) -> String {
    fs::read_to_string(path).expect("file is readable")
}

fn silent(code: i32) -> (Option<i32>, String, String) {
    (Some(code), String::new(), String::new())
}

#[test]
fn fmt_rewrites_files_in_place() {
    let root = scratch("fmt-in-place");
    let file = write(&root, "a.nfvars", VARIABLES);
    let module = write(
        &root,
        "m.nfmod",
        "nodeflight-modules version=1\n\n\n  x 1e1 ;y\n",
    );
    assert_eq!(run(&["fmt", &file, &module, &file], ""), silent(0));
    assert_eq!(read(&file), CANONICAL);
    // The layout-only form.
    assert_eq!(read(&module), "nodeflight-modules version=1\n\nx 1e1\ny\n");
    assert_eq!(run(&["fmt", "--check", &file, &module], ""), silent(0));
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 2);
    let symbols = write(&root, "m.nfsym", &SYMBOLS.replace("    circle", " circle"));
    let directory = root.to_str().expect("path is UTF-8");
    assert_eq!(run(&["fmt", directory], ""), silent(0));
    assert_eq!(read(&symbols), SYMBOLS);
}

#[test]
fn fmt_check_reports_the_first_line_that_differs() {
    let root = scratch("fmt-check");
    let file = write(&root, "a.nfvars", VARIABLES);
    let last = write(&root, "b.nfvars", CANONICAL.trim_end());
    let sorted = write(
        &root,
        "c.nfvars",
        "nodeflight-vars version=1\n\nvalue b 10.0\nvalue a 2\n",
    );
    let (code, out, err) = run(&["fmt", "--check", &sorted, &last, &file], "");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    let line = |path: &str, line| {
        format!("{path}:{line}:1: error: [format error]: Expected canonical form\n")
    };
    let expected = [line(&file, 1), line(&last, 4), line(&sorted, 3)].concat();
    assert_eq!(err, expected);
    assert_eq!(read(&file), VARIABLES);
}

#[test]
fn fmt_searches_directories() {
    let root = scratch("fmt-search");
    let inner = write(&root, "sub/dir/a.nfvars", VARIABLES);
    let kept = [
        write(&root, ".hidden/a.nfvars", VARIABLES),
        write(&root, "a.nfvars.orig", VARIABLES),
        write(&root, "main.nfman", "nodeflight-manifest  version=1\n"),
        write(&root, "main.nfnet", "inc  /ext/a\n"),
    ];
    let before: Vec<_> = kept.iter().map(|path| read(path)).collect();
    let root = root.to_str().expect("path is UTF-8");
    assert_eq!(run(&["fmt", root], ""), silent(0));
    assert_eq!(read(&inner), CANONICAL);
    let after: Vec<_> = kept.iter().map(|path| read(path)).collect();
    assert_eq!(after, before);
    // A hidden directory that the command line names is searched.
    assert_eq!(run(&["fmt", &format!("{root}/.hidden")], ""), silent(0));
    assert_eq!(read(&kept[0]), CANONICAL);
}

#[test]
fn fmt_leaves_out_catalogs() {
    let root = scratch("fmt-catalog");
    let index = write(&root, "sub/catalog/catalog.nfcat", VARIABLES);
    let module = "nodeflight-modules  version=1\n";
    let below = write(&root, "sub/catalog/modules/m.nfmod", module);
    let beside = write(&root, "sub/m.nfmod", module);
    let directory = root.to_str().expect("path is UTF-8");
    assert_eq!(run(&["fmt", directory], ""), silent(0));
    assert_eq!(read(&index), VARIABLES);
    assert_eq!(read(&below), module);
    assert_eq!(read(&beside), "nodeflight-modules version=1\n");
    // Also when the command line names the catalog, but not for a file.
    let catalog = format!("{directory}/sub/catalog");
    assert_eq!(run(&["fmt", "--check", &catalog], ""), silent(0));
    assert_eq!(run(&["fmt", &below], ""), silent(0));
    assert_eq!(read(&below), "nodeflight-modules version=1\n");
}

#[test]
fn fixtures_pass_fmt_check() {
    assert_eq!(run(&["fmt", "--check", "."], ""), silent(0));
}

#[test]
fn fmt_reads_stdin() {
    let printed = (Some(0), CANONICAL.to_owned(), String::new());
    assert_eq!(run(&["fmt", "-"], VARIABLES), printed);
    for (arguments, input, expected) in [
        (
            &["fmt", "--check", "-"][..],
            VARIABLES,
            "-:1:1: error: [format error]: Expected canonical form\n",
        ),
        (
            &["fmt", "-"],
            "",
            "-:1:1: error: [format error]: Expected format node, found nothing\n",
        ),
        (
            &["fmt", "-"],
            "// a\nfoo",
            "-:2:1: error: [format error]: Expected format node, found foo\n",
        ),
        (
            &["fmt", "-"],
            "nodeflight-manifest version=1",
            "-:1:1: error: [format error]: Unsupported format nodeflight-manifest\n",
        ),
        (
            &["fmt", "-"],
            "nodeflight-vars version=1;value a",
            "-:1:27: error: [schema error]: Expected 2 arguments, found 1\n",
        ),
    ] {
        let (code, out, err) = run(arguments, input);
        assert_eq!((code, out.as_str(), err.as_str()), (Some(1), "", expected));
    }
}

#[test]
fn fmt_leaves_files_with_errors() {
    let root = scratch("fmt-errors");
    let invalid = write(
        &root,
        "a.nfvars",
        "nodeflight-vars version=1;value a;value b 1 \n",
    );
    let valid = write(&root, "b.nfvars", VARIABLES);
    let netlist = write(&root, "c.nfnet", "inc  /ext/a\n");
    let manifest = write(&root, "d.nfman", "");
    let text = write(&root, "e.txt", "");
    let none = format!("{}/none.nfhw", root.display());
    let paths = [&invalid, &valid, &netlist, &manifest, &text, &none].map(String::as_str);
    let (code, out, err) = run(&[&["fmt"][..], &paths].concat(), "");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    let expected = [
        format!("{invalid}:1:27: error: [schema error]: Expected 2 arguments, found 1\n"),
        format!("{netlist}:1:1: error: [format error]: Unsupported suffix .nfnet\n"),
        format!("{manifest}:1:1: error: [format error]: Unsupported suffix .nfman\n"),
        format!("{text}:1:1: error: [format error]: Unknown suffix .txt\n"),
        format!("{none}:1:1: error: [io error]: Cannot read {none}\n"),
    ];
    assert_eq!(err, expected.concat());
    assert!(read(&invalid).ends_with("value b 1 \n"));
    assert_eq!(read(&valid), CANONICAL);
}

#[cfg(unix)]
#[test]
fn fmt_keeps_permissions_links_and_canonical_files() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    let root = scratch("fmt-permissions");
    let file = write(&root, "a.nfvars", VARIABLES);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).expect("mode is set");
    let link = root.join("link.nfvars");
    symlink("a.nfvars", &link).expect("link is made");
    symlink(".", root.join("loop")).expect("link is made");

    // A search does not follow links; a path of the command line is one.
    let outside = scratch("fmt-links");
    symlink(&file, outside.join("b.nfvars")).expect("link is made");
    let outside = outside.to_str().expect("path is UTF-8");
    assert_eq!(run(&["fmt", outside], ""), silent(0));
    assert_eq!(read(&file), VARIABLES);
    let link = link.to_str().expect("path is UTF-8");
    assert_eq!(run(&["fmt", link], ""), silent(0));
    assert_eq!(read(&file), CANONICAL);
    assert!(
        fs::symlink_metadata(link)
            .expect("link exists")
            .is_symlink()
    );

    let metadata = || fs::metadata(&file).expect("file exists");
    assert_eq!(metadata().permissions().mode() & 0o777, 0o640);
    let inode = metadata().ino();
    let root = root.to_str().expect("path is UTF-8");
    assert_eq!(run(&["fmt", root], ""), silent(0));
    assert_eq!(metadata().ino(), inode);
}

#[test]
fn check_takes_single_project_files() {
    let root = scratch("check-single");
    let graph = write(
        &root,
        "a.nfgraph",
        "nodeflight-graph version=1\noutport o from=\"b.out\" { at 0 0; }\n",
    );
    let module = write(&root, "m.nfmod", "");
    let (code, out, err) = run(&["check", &graph, &module, "README.md"], "");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        err,
        format!(
            "{graph}:2:11: error: [reference error]: Unknown source b.out\n\
             {module}:1:1: error: [format error]: Unsupported suffix .nfmod\n\
             README.md:1:1: error: [format error]: Unknown suffix .md\n"
        )
    );
    let valid = [
        "check",
        "examples/nf-wave/wave.nflib",
        "examples/nf-wave/lowpass1.nfgraph",
        "examples/bench/bench.nfhw",
        "examples/bench/variables.nfvars",
        "examples/bench/build/main.nfman",
        "examples/bench/catalog/catalog.nfcat",
        "examples/bench/scenarios/lowpass.nfscen",
        &write(&root, "valid.nfsym", SYMBOLS),
    ];
    assert_eq!(run(&valid, ""), silent(0));
    // An error in a symbol fails the check of its file.
    let symbols = SYMBOLS.replace("radius=20", "radius=10");
    let symbols = write(&root, "m.nfsym", &symbols);
    let (code, _, err) = run(&["check", &symbols], "");
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        format!(
            "{symbols}:4:5: error: [range error]: Invalid outline, expected to touch all sides of 40 x 40 around 0 0\n"
        )
    );
    // The example has neither its catalog nor its library.
    let (code, _, err) = run(&["check", "examples/loop-sim/step.nfscen"], "");
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        "loop-sim.nfproj:11:14: error: [io error]: Cannot read lib/nf-wave\n\
         step.nfscen:6:9: error: [io error]: Cannot read catalog\n"
    );
}

#[test]
fn check_compiles_a_project() {
    let root = scratch("check-project");
    for name in [
        "bench.nfproj",
        "bench.nfhw",
        "variables.nfvars",
        "system.nfgraph",
    ] {
        let from = fixtures().join("examples/bench").join(name);
        fs::copy(from, root.join(name)).expect("fixture is copied");
    }
    let project = format!("{}/bench.nfproj", root.display());
    let (code, _, err) = run(&["check", &project], "");
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        "bench.nfproj:6:9: error: [io error]: Cannot read catalog\n"
    );

    export_to(&root.join("catalog"));
    arithmetic_of_bench(&root.join("catalog"));
    let (code, out, err) = run(&["check", &project], "");
    // A warning gives the exit code of a finding.
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        err,
        "system.nfgraph:36:5: info: [heartbeat info]: filt.in on slow reads lp.out on fast, slow stops with fast\n\
         system.nfgraph:36:5: warning: [rate warning]: filt.in reads lp.out at 100 Hz from 1000 Hz without low-pass\n\
         system.nfgraph:69:5: info: [rate info]: lp_err.pos reads gen.out at 1000 Hz from 100 Hz\n\
         system.nfgraph:70:5: info: [feedback info]: lp_err.neg reads lp.out of the previous run\n"
    );
    // The check writes nothing.
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 5);

    let graph = root.join("system.nfgraph");
    let text = fs::read_to_string(&graph).expect("file is readable");
    let text = text.replace("param=lp_gain", "param=gain");
    fs::write(&graph, text).expect("file is written");
    let (code, _, err) = run(&["check", &project], "");
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        "system.nfgraph:81:13: error: [reference error]: Unknown parameter gain\n"
    );

    // A lock is compared, and has its error beside the others.
    let source = fs::read_to_string(&project).expect("file is readable");
    let line = source.lines().count() + 2;
    let digest = "0".repeat(64);
    let node = format!("ai default=read {{\n    lock \"bench.nfhw\" sha256=\"{digest}\"\n}}\n");
    fs::write(&project, source + &node).expect("file is written");
    let (code, _, found) = run(&["check", &project], "");
    assert_eq!(code, Some(1));
    let lock = format!(
        "bench.nfproj:{line}:10: error: [ai error]: Changed file bench.nfhw, differs from lock\n"
    );
    assert_eq!(found, lock + &err);
}

#[test]
fn symbols_do_not_fail_the_check_of_a_project() {
    let root = scratch("check-symbols");
    for (path, bytes) in core::symbols::files() {
        write(
            &root,
            &path,
            &String::from_utf8(bytes).expect("file is UTF-8"),
        );
    }
    let project = format!("{}/flat.nfproj", root.display());
    assert_eq!(run(&["check", &project], ""), silent(0));
    let path = "catalog/modules/m.nfsym";
    write(&root, path, "nodeflight-symbols version=1\nsymbol {\n");
    let (code, out, err) = run(&["check", &project], "");
    assert_eq!((code, out.as_str()), (Some(0), ""));
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(
        err.starts_with(path) && err.contains(": warning: [symbol warning]: "),
        "{err}"
    );
}
