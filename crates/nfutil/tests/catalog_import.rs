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

//! `nfutil catalog import`.

mod common;

use std::fs;
use std::path::Path;

use common::{export_board, export_to, run, scratch, text, tree};

fn import(source: &Path, target: &Path) -> (Option<i32>, String, String) {
    run(&["catalog", "import", text(source), text(target)], "")
}

fn silent() -> (Option<i32>, String, String) {
    (Some(0), String::new(), String::new())
}

fn edit(path: &Path, from: &str, to: &str) {
    let content = fs::read_to_string(path).expect("file is readable");
    assert!(content.contains(from), "{from}");
    fs::write(path, content.replacen(from, to, 1)).expect("file is written");
}

#[test]
fn a_new_catalog_has_the_files_of_the_table() {
    let root = scratch("catalog-new");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&source);
    let expected = tree(&source);
    // Files that a catalog does not have are left out.
    fs::write(source.join("README.md"), "a").expect("file is written");
    fs::write(source.join("modules/a.txt"), "a").expect("file is written");
    assert_eq!(import(&source, &target), silent());
    assert_eq!(tree(&target), expected);

    let empty = root.join("empty");
    fs::create_dir(&empty).expect("directory is writable");
    assert_eq!(import(&source, &empty), silent());
    assert_eq!(tree(&empty), expected);
    // The same catalog again, and a catalog onto itself.
    assert_eq!(import(&source, &target), silent());
    assert_eq!(import(&target, &target), silent());
    assert_eq!(tree(&target), expected);
}

#[test]
fn further_netlists_of_int_are_copied() {
    let root = scratch("catalog-further");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&source);
    let boot = source.join("int/boot.nfnet");
    let content = fs::read_to_string(&boot).expect("file is readable");
    fs::write(&boot, format!("{content}inc /int/extra.nfnet\n")).expect("file is written");
    let extra = source.join("int/extra.nfnet");
    fs::write(&extra, "begin extra 0.1\nend extra\n").expect("file is written");
    fs::write(source.join("int/unused.nfnet"), "# Unused\n").expect("file is written");
    assert_eq!(import(&source, &target), silent());
    assert_eq!(tree(&target), tree(&source));

    // An included netlist is checked.
    fs::write(&extra, "per a b\n").expect("file is written");
    let (code, _, err) = import(&source, &target);
    assert_eq!(code, Some(1));
    let expected = format!(
        "{}:1:1: error: [config error]: Not in stage\n",
        text(&extra)
    );
    assert!(err.contains(&expected), "{err}");

    // A replacement removes the netlists that the new catalog does not have.
    export_to(&root.join("plain"));
    assert_eq!(import(&root.join("plain"), &target), silent());
    assert_eq!(tree(&target), tree(&root.join("plain")));
}

#[test]
fn a_replacement_reports_the_changed_modules() {
    let root = scratch("catalog-replace");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&target);
    export_board(&source, "nucleo-f722ze", "stm32f722xe");
    fs::remove_file(source.join("modules/fport.nfmod")).expect("file is removed");
    fs::write(
        source.join("modules/zero.nfmod"),
        "nodeflight-modules version=1\nmodule zero { doc \"A.\"; }\n",
    )
    .expect("file is written");
    let trigonometry = source.join("modules/trigonometry.nfmod");
    edit(&trigonometry, "arg in kind", "arg angle kind");
    // Documentation does not count.
    edit(
        &source.join("modules/stdout.nfmod"),
        "doc \"",
        "doc \"New: ",
    );

    let (code, out, err) = import(&source, &target);
    assert_eq!((code, out.as_str()), (Some(0), ""));
    let shown = text(&target);
    let content = fs::read_to_string(&trigonometry).expect("file is readable");
    let line = content
        .lines()
        .position(|line| line.starts_with("module sin_f"));
    let line = line.expect("module exists") + 1;
    assert_eq!(
        err,
        format!(
            "{shown}/catalog.nfcat:1:1: info: [compatibility info]: Removed module fport\n\
             {shown}/modules/trigonometry.nfmod:{line}:8: info: [compatibility info]: Expected in link float as argument 2 of sin_f, found angle link float\n\
             {shown}/modules/zero.nfmod:2:8: info: [compatibility info]: Added module zero\n"
        )
    );
    assert_eq!(tree(&target), tree(&source));
    // Nothing is left beside the catalog.
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 2);
}

#[test]
fn an_invalid_previous_catalog_is_replaced() {
    let root = scratch("catalog-invalid-previous");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&source);
    fs::create_dir(&target).expect("directory is writable");
    fs::write(target.join("catalog.nfcat"), "nonsense").expect("file is written");
    let (code, _, err) = import(&source, &target);
    assert_eq!(code, Some(0));
    assert_eq!(
        err,
        format!(
            "{}/catalog.nfcat:1:1: info: [compatibility info]: Invalid previous catalog, not compared\n",
            text(&target)
        )
    );
    assert_eq!(tree(&target), tree(&source));
}

#[test]
fn a_directory_with_other_files_is_refused() {
    let root = scratch("catalog-foreign");
    let source = root.join("source");
    export_to(&source);
    let foreign = root.join("foreign");
    fs::create_dir(&foreign).expect("directory is writable");
    fs::write(foreign.join("notes.txt"), "a").expect("file is written");
    // A single file of a catalog is none.
    let partial = root.join("partial");
    fs::create_dir(&partial).expect("directory is writable");
    fs::write(partial.join("units.nfunits"), "a").expect("file is written");
    for target in [&foreign, &partial] {
        let before = tree(target);
        let expected = format!(
            "[output error]: Expected catalog or empty directory, found files in {}\n",
            text(target)
        );
        assert_eq!(import(&source, target), (Some(2), String::new(), expected));
        assert_eq!(tree(target), before);
    }
    for path in ["modules/notes.md", "extra", "hw/a.nfmod", "int/notes.txt"] {
        let target = root.join("catalog");
        let _ = fs::remove_dir_all(&target);
        export_to(&target);
        fs::write(target.join(path), "a").expect("file is written");
        let before = tree(&target);
        let expected = format!(
            "[output error]: Unexpected {path} in catalog {}\n",
            text(&target)
        );
        assert_eq!(import(&source, &target), (Some(2), String::new(), expected));
        assert_eq!(tree(&target), before);
    }
    let file = source.join("catalog.nfcat");
    let expected = format!("[io error]: Cannot read {}\n", text(&file));
    assert_eq!(import(&source, &file), (Some(2), String::new(), expected));
}

#[test]
fn an_invalid_source_leaves_the_target() {
    let root = scratch("catalog-invalid-source");
    let target = root.join("catalog");
    export_board(&target, "nucleo-f722ze", "stm32f722xe");
    let before = tree(&target);
    let source = root.join("source");
    let shown = text(&source).to_owned();
    type Break = fn(&Path);
    let cases: [(Break, String); 5] = [
        (
            |source| fs::remove_file(source.join("units.nfunits")).expect("file is removed"),
            format!(
                "{shown}/catalog.nfcat:1:1: error: [catalog error]: Missing file units.nfunits\n"
            ),
        ),
        (
            |source| edit(&source.join("catalog.nfcat"), "stm32f746xg", "none"),
            format!("{shown}/board.nfboard:"),
        ),
        (
            |source| {
                fs::write(source.join("int/boot.nfnet"), "begin a 9.0\nend a\n").expect("file")
            },
            format!("{shown}/int/boot.nfnet:1:9: error: [config error]: "),
        ),
        (
            |source| fs::write(source.join("int/defaults.nfnet"), "per a b\n").expect("file"),
            format!("{shown}/int/defaults.nfnet:1:1: error: [config error]: Not in stage\n"),
        ),
        (
            |source| {
                let modules = source.join("modules");
                fs::rename(modules.join("nfcp.nfmod"), modules.join("n f.nfmod")).expect("file");
            },
            format!(
                "{shown}/modules/n f.nfmod:1:1: error: [path error]: Invalid file name {shown}/modules/n f.nfmod\n"
            ),
        ),
    ];
    for (break_source, expected) in cases {
        let _ = fs::remove_dir_all(&source);
        export_to(&source);
        break_source(&source);
        for target in [target.clone(), root.join("missing")] {
            let (code, out, err) = import(&source, &target);
            assert_eq!((code, out.as_str()), (Some(1), ""), "{err}");
            assert!(err.contains(&expected), "{err}\n{expected}");
        }
        assert_eq!(tree(&target), before);
        assert!(!root.join("missing").exists());
    }
}

#[test]
fn the_files_of_a_device_are_no_source() {
    let root = scratch("catalog-device");
    let source = root.join("int");
    export_to(&source);
    fs::rename(source.join("int/boot.nfnet"), source.join("boot.nfnet")).expect("file is moved");
    fs::remove_file(source.join("catalog.nfcat")).expect("file is removed");
    let expected = format!(
        "{}/catalog.nfcat:1:1: error: [catalog error]: Expected catalog of firmware build, found /int of device\n",
        text(&source)
    );
    let target = root.join("catalog");
    assert_eq!(import(&source, &target), (Some(1), String::new(), expected));
    assert!(!target.exists());

    let missing = root.join("missing");
    let expected = format!("[io error]: Cannot read {}\n", text(&missing));
    assert_eq!(
        import(&missing, &target),
        (Some(2), String::new(), expected)
    );
    let (code, _, err) = run(&["catalog", "import"], "");
    assert_eq!(code, Some(2));
    assert!(err.starts_with("[usage error]: Missing argument"), "{err}");
}

#[test]
fn a_warning_of_a_module_does_not_refuse_a_catalog() {
    let root = scratch("catalog-warning");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&source);
    let module = "nodeflight-modules version=2
module force {
    doc \"Grants the permit at all times.\"
    class dangerous
    warning \"Motors can start at power on.\"
    output out type=arming { doc \"Permit.\"; }
}
";
    fs::write(source.join("modules/force.nfmod"), module).expect("file is written");
    edit(
        &source.join("int/boot.nfnet"),
        "end boot",
        "mod f force\nend boot",
    );
    assert_eq!(import(&source, &target), silent());
    assert_eq!(tree(&target), tree(&source));
}

/// Adds the symbol `sine` to a catalog, which `sin_f` names.
fn add_symbol(catalog: &Path) {
    let modules = catalog.join("modules/trigonometry.nfmod");
    edit(&modules, "version=1", "version=2");
    let content = fs::read_to_string(&modules).expect("file is readable");
    let start = content.find("module sin_f").expect("module exists");
    let line = content[start..]
        .find("    arg ")
        .expect("module has an argument")
        + start;
    let content = format!("{}    symbol sine\n{}", &content[..line], &content[line..]);
    fs::write(modules, content).expect("file is written");
    let symbols = "nodeflight-symbols version=1\n\nsymbol sine width=40 height=40 {\n    circle 0 0 radius=20\n}\n";
    fs::write(catalog.join("modules/trigonometry.nfsym"), symbols).expect("file is written");
}

#[test]
fn symbols_are_a_part_of_the_catalog() {
    let root = scratch("catalog-symbols");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&source);
    export_to(&target);
    add_symbol(&source);
    // Neither the new symbol nor one that changes is a difference of a module.
    assert_eq!(import(&source, &target), silent());
    assert_eq!(tree(&target), tree(&source));
    let symbols = source.join("modules/trigonometry.nfsym");
    edit(&symbols, "circle 0 0 radius=20", "rectangle -20 -20 20 20");
    assert_eq!(import(&source, &target), silent());
    assert_eq!(tree(&target), tree(&source));

    // An error in a symbol is a warning, and the file is copied.
    edit(&symbols, "-20 -20 20 20", "-20 -20 20 19");
    let warning = format!(
        "{}:4:5: warning: [symbol warning]: Invalid outline, expected to touch all sides of 40 x 40 around 0 0\n",
        text(&symbols)
    );
    assert_eq!(import(&source, &target), (Some(0), String::new(), warning));
    assert_eq!(tree(&target), tree(&source));

    // A replacement removes the symbols that the new catalog does not have.
    let plain = root.join("plain");
    export_to(&plain);
    assert_eq!(import(&plain, &target), silent());
    assert_eq!(tree(&target), tree(&plain));
}
