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

//! Exit codes and output of the commands.

mod common;

use std::fs;

use common::{export, run, scratch};

const F722: &str = "firmware/deployments/nucleo-f722ze/boot.nfnet";
const F722_CARD: &str = "/ext=cards/nucleo-f722ze/ext";

#[test]
fn digest_prints_hex() {
    let (code, out, err) = run(&["digest", "--map", F722_CARD, F722], "");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(
        out,
        "df5e0a51b6b6503198d270bbb4919695f3e9ad43944573de76d87d058edbd09a\n"
    );
}

#[test]
fn digest_prints_the_outcome() {
    let (code, out, _) = run(&["digest", "--outcome", "--map", F722_CARD, F722], "");
    assert_eq!(code, Some(0));
    assert!(out.ends_with("\nload: complete\n"), "{out}");
    let (code, out, _) = run(&["digest", "--outcome", F722], "");
    assert_eq!(code, Some(0));
    let end = "\nload: stopped outside a stage at /ext/nf/main.nfnet, line 0\n";
    assert!(out.ends_with(end), "{out}");
}

#[test]
fn digest_reads_stdin() {
    let input = "begin b 0.1\n# c\nvar  kp float 1.5\nvar count int 3\nvar armed bool false\nend b";
    let (code, out, _) = run(&["digest", "--stream", "-"], input);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        "begin b 0.1\nvar kp float 1.5\nvar count int 3\nvar armed bool false\nend b\n"
    );
    let (_, out, _) = run(&["digest", "--params", "-"], input);
    assert_eq!(
        out,
        "e5e9f8ebae8be7563acab214e4591eb48e4381c646f8253764198a8274f3585b\n"
    );
}

#[test]
fn digest_of_invalid_input_prints_diagnostics_only() {
    let (code, out, err) = run(&["digest", "-"], "foo\ninc /int/x\n");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        err,
        "-:1:1: error: [config error]: Unknown instr foo\n\
         -:2:5: error: [io error]: Cannot read /int/x\n"
    );
}

#[test]
fn check_accepts_valid_files() {
    let map = ["--map", F722_CARD];
    let files = [F722, "firmware/deployments/native/boot.nfnet"];
    let arguments = [&["check"][..], &files, &map].concat();
    assert_eq!(run(&arguments, ""), (Some(0), String::new(), String::new()));
    let arguments = ["check", "--format", "json", F722];
    assert_eq!(
        run(&arguments, ""),
        (Some(0), "[]\n".to_owned(), String::new())
    );
}

#[test]
fn check_sorts_the_diagnostics_of_all_files() {
    let (code, out, err) = run(&["check", "none.nfnet", "-"], "end\nmod\n");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        err,
        "-:1:1: error: [config error]: Not in stage\n\
         -:2:1: error: [config error]: Not in stage\n\
         none.nfnet:1:1: error: [io error]: Cannot read none.nfnet\n"
    );
}

#[test]
fn check_names_included_files_by_their_local_path() {
    let input = "inc /int/boot.nfnet\ninc /int/boot.nfnet\ninc /ext/none.nfnet\n";
    let int = "/int=firmware/deployments/native";
    let arguments = ["check", "-", "--map", F722_CARD, "--map", int];
    let (code, _, err) = run(&arguments, input);
    assert_eq!(code, Some(1));
    assert_eq!(
        err,
        "-:3:5: error: [io error]: Cannot read /ext/none.nfnet\n\
         firmware/deployments/native/boot.nfnet:3:7: error: [config error]: Dup stage boot\n"
    );
}

const SOURCES: [&str; 2] = ["--catalog", "firmware/src"];

const STAGE: &str = "\
begin s 0.1
sch s 1
per t tim4_ch1 pin_none dma_none
mod - sch_timer t s 0
per p uart3 pin_x pin_none dma_none dma_none
mod - nfcp p @x
end s
";

#[test]
fn check_uses_the_descriptions_of_a_source_tree() {
    let f722 = ["check", F722, "--map", F722_CARD, "--target", "stm32f722xe"];
    let arguments = [&f722[..], &SOURCES].concat();
    assert_eq!(run(&arguments, ""), (Some(0), String::new(), String::new()));

    let bad_resource = "-:5:13: error: [config error]: Bad resource pin_x\n";
    let unknown = "-:6:14: error: [link error]: Unknown @x\n";
    let target = ["check", "-", "--target", "stm32f746xg"];
    let (code, _, err) = run(&[&target[..], &SOURCES].concat(), STAGE);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("-:4:21: error: [range error]: Invalid value 0 of "),
        "{err}"
    );
    assert!(err.ends_with(&format!("{bad_resource}{unknown}")), "{err}");
    // Without a target, resources are not checked.
    let (_, _, err) = run(&["check", "-", "--catalog", "firmware/src"], STAGE);
    assert!(
        !err.contains(bad_resource) && err.ends_with(unknown),
        "{err}"
    );
}

#[test]
fn check_uses_single_description_files() {
    let module = "firmware/src/common/timer_pin/sch_timer.nfmod";
    let input = "begin s 0.1\nsch s 1\nper t x\nmod - sch_timer t s 100\nmod - stdout p\nend s\n";
    // A file counts once, also when a directory contains it.
    let scheduler = "firmware/src/common/timer_pin";
    let arguments = ["check", "-", "--catalog", module, "--catalog", scheduler];
    let (code, _, err) = run(&arguments, input);
    assert_eq!(code, Some(1));
    assert_eq!(err, "-:5:7: error: [config error]: Unknown type stdout\n");
}

#[test]
fn check_uses_a_catalog_directory() {
    let root = export("catalog-directory");
    fs::remove_file(format!("{root}/modules/nfcp.nfmod")).expect("module is exported");
    let index = format!("{root}/catalog.nfcat");
    let input = STAGE.replace("0.1", "0.2");
    for path in [&root, &index] {
        let (code, _, err) = run(&["check", "-", "--catalog", path], &input);
        assert_eq!(code, Some(1));
        let lines: Vec<_> = err.lines().collect();
        assert_eq!(
            lines[0],
            "-:1:9: error: [config error]: Version 0.2, need 0.1"
        );
        assert_eq!(lines[3], "-:6:7: error: [config error]: Unknown type nfcp");
    }
    for (arguments, other) in [
        (["--target", "stm32f746xg"], "--target"),
        (SOURCES, "further --catalog"),
    ] {
        let arguments = [&["check", "-", "--catalog", &root][..], &arguments].concat();
        let (code, _, err) = run(&arguments, "");
        assert_eq!(code, Some(2));
        let expected = format!("[usage error]: Unexpected {other} with catalog directory {root}\n");
        assert_eq!(err, expected);
    }
}

#[test]
fn errors_of_the_catalog_leave_the_other_checks() {
    let root = scratch("invalid-catalog");
    fs::write(root.join("a.nfmod"), "nodeflight-modules version=3\n").expect("file is written");
    let root = root.to_str().expect("path is UTF-8");
    let (code, _, err) = run(&["check", "-", "--catalog", root], "end\nmod - x\n");
    assert_eq!(code, Some(1));
    let expected = format!(
        "-:1:1: error: [config error]: Not in stage\n\
         -:2:1: error: [config error]: Not in stage\n\
         {root}/a.nfmod:1:20: error: [format error]: Unknown version 3, expected 1 or 2\n"
    );
    assert_eq!(err, expected);
}

#[test]
fn paths_of_options_must_exist() {
    let cases: [(&[&str], &str); 7] = [
        (
            &["check", "-", "--map", "/ext=none"],
            "[io error]: Cannot read none",
        ),
        (
            &["digest", "-", "--map", "/ext=none"],
            "[io error]: Cannot read none",
        ),
        // A file cannot serve a directory.
        (
            &["check", "-", "--map", "/ext=README.md"],
            "[io error]: Cannot read README.md",
        ),
        (
            &["check", "-", "--catalog", "none"],
            "[io error]: Cannot read none",
        ),
        (
            &["check", "-", "--catalog", "cards"],
            "[usage error]: Missing description files in cards",
        ),
        (
            &[
                "check",
                "-",
                "--catalog",
                "firmware/src/management/usb",
                "--target",
                "x",
            ],
            "[usage error]: Unknown target x, expected .nfchip file in --catalog",
        ),
        (
            &[
                "check",
                "-",
                "--catalog",
                "firmware/src",
                "--target",
                "stm32",
            ],
            "[usage error]: Unknown target stm32, expected one of native, nrf52840, rp2350a_4m, rp2354b, \
             stm32f405xg, \
             stm32f411xe, stm32f446xe, stm32f722xe, stm32f745xg, stm32f746xg, stm32f765xi",
        ),
    ];
    for (arguments, expected) in cases {
        let (code, out, err) = run(arguments, "");
        assert_eq!((code, out.as_str()), (Some(2), ""), "{arguments:?}");
        assert_eq!(err, format!("{expected}\n"));
    }
}

#[test]
fn check_writes_json_to_stdout() {
    let (code, out, err) = run(&["check", "--format", "json", "-"], "\nfoo \"\n");
    assert_eq!((code, err.as_str()), (Some(1), ""));
    assert_eq!(
        out,
        "[{\"code\":\"config error\",\"column\":1,\"headline\":\"Unknown instr foo\",\
         \"line\":2,\"path\":\"-\",\"severity\":\"error\"}]\n"
    );
}

#[test]
fn usage_errors_exit_with_2() {
    let cases: [(&[&str], &str); 12] = [
        (&[], "Missing command"),
        (&["foo"], "Unknown command `foo`"),
        (&["check"], "Missing argument `<FILE>...`"),
        (&["digest", "a", "b"], "Unknown argument `b`"),
        (
            &["check", "a", "--target", "x"],
            "Missing argument `--catalog <PATH>`",
        ),
        (&["digest", "--x", "a"], "Unknown argument `--x`"),
        (
            &["digest", "--params", "--stream", "a"],
            "Invalid argument `--params` with `--stream`",
        ),
        (
            &["digest", "--stream", "--stream", "a"],
            "Duplicate argument `--stream`",
        ),
        (
            &["check", "a", "--map"],
            "Missing value of `--map <DEVICE_DIR=DIR>`",
        ),
        (
            &["check", "a", "--map", "/ext"],
            "Invalid value `/ext` of `--map <DEVICE_DIR=DIR>`, \
             expected <device directory>=<directory>",
        ),
        (
            &["check", "a", "--map", "/ext/nf=x"],
            "Invalid value `/ext/nf=x` of `--map <DEVICE_DIR=DIR>`, \
             expected device directory of one component, such as /ext",
        ),
        (
            &["check", "a", "--format", "xml"],
            "Invalid value `xml` of `--format <FORMAT>`, expected text or json",
        ),
    ];
    for (arguments, headline) in cases {
        let (code, out, err) = run(arguments, "");
        assert_eq!((code, out.as_str()), (Some(2), ""), "{arguments:?}");
        let first = err.lines().next();
        assert_eq!(first, Some(format!("[usage error]: {headline}").as_str()));
    }
}

#[test]
fn help_and_version_go_to_stdout() {
    for arguments in [&["--help"][..], &["check", "--help"], &["--version"]] {
        let (code, out, err) = run(arguments, "");
        assert_eq!((code, err.as_str()), (Some(0), ""));
        assert!(out.contains("nfutil"), "{out}");
    }
}
