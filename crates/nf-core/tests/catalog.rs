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

//! Catalogs of the fixtures, of a directory and of loose files, and their
//! comparison.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::descriptions::{
    FAMILY, INDEX, MODULES, TYPES, UNITS, errors, export_files, file, replace,
};
use nf_core::catalog::{
    ArgumentKind, Bounds, Catalog, Constant, Descriptions, InterfaceType, Listing, Module, Modules,
    Omission, PeripheralRequest, Quantity, Resource, ResourceKind, SchedulePort, Signal,
    read_board,
};
use nf_core::diagnostic::Diagnostic;
use nf_core::netlist::{
    DeviceDirectory, Directory, Files, Load, PathMap, ReadError, SourceFile, check, load,
};

fn read(path: &Path) -> SourceFile {
    SourceFile {
        name: path.display().to_string(),
        bytes: fs::read(path).expect("fixture is readable"),
    }
}

fn firmware() -> Descriptions {
    let paths = Descriptions::SUFFIXES.map(common::descriptions);
    let files: Vec<_> = paths.iter().flatten().map(|path| read(path)).collect();
    assert!(files.len() > 50, "{} files", files.len());
    Descriptions::read(&files).expect("fixtures are valid")
}

fn target(name: &str) -> Catalog {
    firmware().into_catalog(Some(name)).expect("target exists")
}

fn texts(diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics.iter().map(ToString::to_string).collect()
}

#[test]
fn fixtures_have_the_targets_of_the_firmware() {
    let targets = [
        "native",
        "nrf52840",
        "rp2350a_4m",
        "rp2354b",
        "stm32f405xg",
        "stm32f411xe",
        "stm32f446xe",
        "stm32f722xe",
        "stm32f745xg",
        "stm32f746xg",
        "stm32f765xi",
    ];
    for name in firmware().targets() {
        assert!(target(name).hardware().is_some_and(|h| h.target() == name));
    }
    assert_eq!(firmware().targets(), targets);
    assert!(firmware().into_catalog(Some("stm32")).is_none());
}

#[test]
fn modules_have_typed_arguments() {
    let catalog = target("native");
    let modules = catalog.modules().expect("fixtures have modules");
    let module = modules.get("int_wrap_f").expect("module exists");
    assert!(module.doc.starts_with("Integrates a float link"));
    let names: Vec<_> = module.arguments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["schedule", "in", "min", "max"]);
    assert_eq!(
        module.arguments[0].kind,
        ArgumentKind::Schedule {
            port: SchedulePort::In { any_stage: false },
            optional: false
        }
    );
    let ArgumentKind::Const(Constant::Float { numeric, omission }) = &module.arguments[2].kind
    else {
        panic!("min is a float");
    };
    assert_eq!(numeric.quantity.quantity().to_string(), "x*time");
    assert_eq!(
        numeric.range,
        Bounds {
            min: None,
            max: None
        }
    );
    assert_eq!(*omission, Omission::Invalid);
    let Signal::Float(output) = &module.outputs[0].signal else {
        panic!("out is a float");
    };
    assert_eq!(
        Quantity::parse("time*x"),
        Some(output.quantity.quantity().clone())
    );

    let port = modules.get("nfcp").expect("module exists");
    assert!(matches!(
        port.arguments[0].kind,
        ArgumentKind::Peripheral {
            request: PeripheralRequest::Serial,
            optional: false
        }
    ));
}

#[test]
fn a_target_has_its_own_peripherals() {
    let catalog = target("stm32f746xg");
    let hardware = catalog.hardware().expect("target has hardware");
    let spi = hardware.instance("spi1").expect("chip has spi1");
    assert_eq!(spi.peripheral_type().interface, InterfaceType::Spi);
    let slots: Vec<_> = spi.slots().map(|(slot, _)| slot.name.as_str()).collect();
    assert_eq!(
        slots,
        ["pin_sck", "pin_mosi", "pin_miso", "dma_tx", "dma_rx"]
    );
    let (slot, accepted) = spi.slots().next().expect("spi1 has slots");
    assert_eq!(slot.kind, ResourceKind::Pin);
    assert!(accepted.contains(&Resource::Claimed("pin_a05".to_owned())));
    let (_, accepted) = spi.slots().last().expect("spi1 has slots");
    assert!(accepted.contains(&Resource::None(ResourceKind::Dma)));

    let pin = hardware.instance("gpio_d14").expect("chip has port d");
    let (_, accepted) = pin.slots().next().expect("gpio has a slot");
    assert_eq!(accepted, [Resource::Claimed("pin_d14".to_owned())]);

    let native = target("native");
    let native = native.hardware().expect("target has hardware");
    assert!(native.instance("spi1").is_none());
    // The F722 has no port j.
    let small = target("stm32f722xe");
    assert!(
        small
            .hardware()
            .is_some_and(|h| h.instance("gpio_j00").is_none())
    );
}

/// Loads the boot file of a deployment with `card` as `/ext`.
fn check_boot(deployment: &str, target_name: &str, card: impl Files + 'static) -> Vec<String> {
    let directory = common::root().join("firmware/deployments").join(deployment);
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), Directory(directory.clone()));
    map.insert(DeviceDirectory::external(), card);
    let boot = read(&directory.join("boot.nfnet"));
    texts(&check(boot, &map, Some(&target(target_name))))
}

const F722: (&str, &str) = ("nucleo-f722ze", "stm32f722xe");
const F746: (&str, &str) = ("nucleo-f746zg", "stm32f746xg");

#[test]
fn netlists_of_the_firmware_match_its_catalog() {
    let none = || BTreeMap::<String, Vec<u8>>::new();
    assert_eq!(check_boot("native", "native", none()), [""; 0]);
    for (deployment, target) in [F722, F746] {
        let card = common::root().join("cards").join(deployment).join("ext");
        assert_eq!(check_boot(deployment, target, Directory(card)), [""; 0]);
    }
    // The chip has no USART3.
    let card = common::root().join("cards/nucleo-f746zg/ext");
    assert!(!check_boot(F746.0, "stm32f411xe", Directory(card)).is_empty());
}

#[test]
fn compiled_examples_match_the_catalog() {
    let build = |example: &str, names: &[&str]| -> BTreeMap<String, Vec<u8>> {
        let directory = common::root().join("examples").join(example).join("build");
        let entry = |name: &&str| (format!("nf/{name}"), read(&directory.join(name)).bytes);
        names.iter().map(entry).collect()
    };
    let bench = build("bench", &["main.nfnet", "vars.nfnet", "bench.nfnet"]);
    assert_eq!(check_boot(F746.0, F746.1, bench), [""; 0]);
    let names = ["main.nfnet", "vars.nfnet", "sensors.nfnet", "wave.nfnet"];
    assert_eq!(
        check_boot(F722.0, F722.1, build("servo-wave", &names)),
        [""; 0]
    );
    // The example has no main file.
    let mut library = build("bench-lib", &["vars.nfnet", "bench_lib.nfnet"]);
    let main = "inc /int/defaults.nfnet\ninc /ext/nf/vars.nfnet\ninc /ext/nf/bench_lib.nfnet\n";
    library.insert("nf/main.nfnet".to_owned(), main.as_bytes().to_vec());
    assert_eq!(check_boot(F746.0, F746.1, library), [""; 0]);
}

#[test]
fn boards_of_the_fixtures_are_valid() {
    let boards = common::descriptions("nfboard");
    let mut nucleos = 0;
    for path in boards {
        let board = read_board(&read(&path)).expect("board is valid");
        if !path.to_string_lossy().contains("/nucleo-") {
            continue;
        }
        nucleos += 1;
        assert_eq!(board.vendor, "STMicroelectronics");
        assert_eq!(board.nfcp, ["ser_usb"]);
        assert!(board.sd_cards.iter().eq(["ext"]));
        assert_eq!(board.chain.as_deref(), Some("/ext/nf/main.nfnet"));
    }
    assert_eq!(nucleos, 2);
}

/// Returns the errors of the valid catalog directory after `change`.
fn export_errors(change: impl FnOnce(&mut BTreeMap<String, Vec<u8>>)) -> Vec<String> {
    let mut files = export_files();
    change(&mut files);
    texts(&Catalog::export(&files).err().unwrap_or_default())
}

#[test]
fn an_export_has_every_part() {
    let mut files = export_files();
    // Files outside the table are not read.
    files.insert("modules/sub/x.nfmod".to_owned(), b"?".to_vec());
    files.insert("modules/README.md".to_owned(), b"?".to_vec());
    files.insert("int/sub/x.nfnet".to_owned(), b"?".to_vec());
    files.insert("int/notes.txt".to_owned(), b"?".to_vec());
    // Further netlists of `/int`, which nothing needs to include.
    files.insert("int/z.nfnet".to_owned(), Vec::new());
    files.insert("int/a.nfnet".to_owned(), Vec::new());
    let Ok(Catalog::Export(export)) = Catalog::export(&files) else {
        panic!("catalog is valid");
    };
    assert_eq!(export.index.deployment, "test-board");
    assert_eq!(export.index.format.to_string(), "0.1");
    assert!(export.index.commit.ends_with("-dirty"));
    assert_eq!(
        export.board.as_ref().map(|b| b.target.as_str()),
        Some("big")
    );
    assert_eq!(export.boot.name, "int/boot.nfnet");
    assert!(export.defaults.is_some());
    let netlists: Vec<_> = export.netlists().map(|(name, _)| name).collect();
    assert_eq!(
        netlists,
        ["boot.nfnet", "defaults.nfnet", "a.nfnet", "z.nfnet"]
    );
    assert!(export.units.get("time").is_some_and(|u| u.symbol == "s"));

    let optional = export_errors(|files| {
        files.remove("board.nfboard");
        files.remove("int/defaults.nfnet");
    });
    assert_eq!(optional, [""; 0]);
}

#[test]
fn an_export_needs_the_files_of_its_table() {
    let missing = export_errors(BTreeMap::clear);
    let expected = [
        "catalog.nfcat",
        "hw/*.nfchip",
        "int/boot.nfnet",
        "modules/*.nfmod",
        "units.nfunits",
    ]
    .map(|path| format!("catalog.nfcat:1:1: error: [catalog error]: Missing file {path}"));
    assert_eq!(missing, expected);

    let insert = |path: &'static str, text: String| {
        export_errors(move |files| {
            files.insert(path.to_owned(), text.into_bytes());
        })
    };
    assert_eq!(
        insert("hw/b.nfchip", FAMILY.to_owned()),
        ["catalog.nfcat:1:1: error: [catalog error]: Expected one .nfchip file, found 2"]
    );
    assert_eq!(
        insert("modules/n.nfmod", MODULES.to_owned()),
        ["modules/n.nfmod:2:8: error: [catalog error]: Duplicate module m, also modules/m.nfmod"]
    );
    assert_eq!(
        insert("hw/u.nfperiph", TYPES.to_owned())[0],
        "hw/u.nfperiph:2:12: error: [catalog error]: Duplicate peripheral uart, also hw/types.nfperiph"
    );
    assert_eq!(
        insert(
            "catalog.nfcat",
            replace(INDEX, "target big", "target small")
        ),
        ["board.nfboard:4:8: error: [catalog error]: Expected target small, found big"]
    );
    assert_eq!(
        insert(
            "catalog.nfcat",
            replace(INDEX, "target big", "target other")
        ),
        [
            "board.nfboard:4:8: error: [catalog error]: Expected target other, found big",
            "hw/fam.nfchip:1:1: error: [catalog error]: Unknown chip other",
        ]
    );
}

#[test]
fn invalid_indexes_are_errors() {
    let cases = [
        (
            "version=1",
            "version=2",
            "1:20: error: [format error]: Unknown version 2, expected 1",
        ),
        (
            "deployment test-board\n",
            "",
            "1:1: error: [schema error]: Missing node deployment",
        ),
        (
            "test-board",
            "1board",
            "2:12: error: [kdl error]: Unsupported KDL: number 1board",
        ),
        (
            "test-board",
            "\"a b\"",
            "2:12: error: [schema error]: Invalid word a b",
        ),
        (
            "test-board",
            "a b",
            "2:1: error: [schema error]: Expected 1 arguments, found 2",
        ),
        (
            "target big",
            "target big\ntarget big",
            "4:1: error: [schema error]: Duplicate node target",
        ),
        (
            "target big",
            "target big x=1",
            "3:12: error: [schema error]: Unknown property x",
        ),
        (
            "target big",
            "target big\nboard big",
            "4:1: error: [schema error]: Unknown node board",
        ),
        (
            "\"0.1\"",
            "\"0.01\"",
            "4:8: error: [schema error]: Invalid version 0.01",
        ),
        (
            "\"0.1\"",
            "0.1",
            "4:8: error: [schema error]: Invalid version 0.1",
        ),
        (
            "\"0.1\"",
            "\"0.1.2\"",
            "4:8: error: [schema error]: Invalid version 0.1.2",
        ),
        (
            "e059",
            "E059",
            "5:10: error: [schema error]: Invalid commit E059299000000000000000000000000000000000-dirty",
        ),
        (
            " build-id",
            " date=\"2026-02-30 10:00:00Z\" build-id",
            "5:66: error: [schema error]: Invalid time 2026-02-30 10:00:00Z",
        ),
        (
            " build-id",
            " date=\"2026-13-01T10:00:00Z\" build-id",
            "5:66: error: [schema error]: Invalid time 2026-13-01T10:00:00Z",
        ),
        (
            "5d0c",
            "",
            "5:66: error: [schema error]: Invalid hex 9a1f3be8e2e6a0f4d1c27b8a90e3f1c4b2d7",
        ),
        (
            "build-id",
            "build",
            "5:1: error: [schema error]: Missing property build-id",
        ),
    ];
    for (from, to, expected) in cases {
        let found = export_errors(|files| {
            let text = replace(INDEX, from, to);
            files.insert("catalog.nfcat".to_owned(), text.into_bytes());
        });
        assert_eq!(
            found[0],
            format!("catalog.nfcat:{expected}"),
            "{from} => {to}"
        );
    }
    let unknown = replace(
        INDEX,
        "e059299000000000000000000000000000000000-dirty",
        "unknown",
    );
    let found = export_errors(|files| {
        files.insert("catalog.nfcat".to_owned(), unknown.into_bytes());
    });
    assert_eq!(found, [""; 0]);
}

#[test]
fn an_unreadable_file_of_an_export_is_an_error() {
    struct Broken(BTreeMap<String, Vec<u8>>);
    impl Files for Broken {
        fn name(&self, path: &str) -> String {
            format!("c/{path}")
        }
        fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
            match path {
                "board.nfboard" => Err(ReadError::Unreadable),
                _ => self.0.read(path),
            }
        }
    }
    impl Listing for Broken {
        fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
            match directory {
                "hw" => Err(ReadError::Unreadable),
                _ => self.0.list(directory),
            }
        }
    }
    let errors = Catalog::export(&Broken(export_files())).expect_err("two paths are unreadable");
    let texts = texts(&errors);
    for path in ["c/board.nfboard", "c/hw"] {
        let expected = format!("{path}:1:1: error: [io error]: Cannot read {path}");
        assert!(texts.contains(&expected), "{texts:?}");
    }
}

#[test]
fn directories_are_read_from_the_file_system() {
    let list = |path: &str| {
        let root = Directory(common::root().join("firmware/src"));
        let mut names = root.list(path);
        if let Ok(names) = &mut names {
            names.sort_unstable();
        }
        names
    };
    // Directories in the directory are left out.
    assert_eq!(list("core"), Ok(vec!["units.nfunits".to_owned()]));
    assert_eq!(list("none"), Err(ReadError::Missing));
    assert_eq!(list("core/units.nfunits"), Err(ReadError::Missing));
}

#[test]
fn loose_files_conflict_across_files() {
    let read = |files: &[(&str, &str)]| {
        let files: Vec<_> = files.iter().map(|(name, text)| file(name, text)).collect();
        texts(&Descriptions::read(&files).err().unwrap_or_default())
    };
    let types = ("t.nfperiph", TYPES);
    // The order of the files does not matter.
    assert_eq!(
        read(&[("b/m.nfmod", MODULES), ("a/m.nfmod", MODULES)]),
        ["b/m.nfmod:2:8: error: [catalog error]: Duplicate module m, also a/m.nfmod"]
    );
    assert_eq!(
        read(&[types, ("a.nfchip", FAMILY), ("b.nfchip", FAMILY)]),
        [
            "b.nfchip:31:6: error: [catalog error]: Duplicate chip small, also a.nfchip",
            "b.nfchip:37:6: error: [catalog error]: Duplicate chip big, also a.nfchip",
        ]
    );
    assert_eq!(
        read(&[("a.nfunits", UNITS), ("b.nfunits", UNITS)]),
        ["b.nfunits:1:1: error: [catalog error]: Expected one .nfunits file, found 2"]
    );
    assert_eq!(
        read(&[("a.nfnet", ""), ("b", "")]),
        [
            "a.nfnet:1:1: error: [format error]: Unknown suffix .nfnet",
            "b:1:1: error: [format error]: Unknown suffix .",
        ]
    );
    // Without units, the names of quantities are not checked.
    assert_eq!(read(&[("m.nfmod", MODULES)]), [""; 0]);
    assert_eq!(read(&[]), [""; 0]);
}

#[test]
fn one_run_reports_the_errors_of_every_file() {
    let files = [
        ("a.nfmod", replace(MODULES, "kind=string", "kind=text")),
        (
            "b.nfmod",
            replace(
                &replace(MODULES, "module m", "module n"),
                "    doc \"M.\"\n",
                "",
            ),
        ),
        ("c.nfunits", replace(UNITS, " symbol=\"s\"", "")),
        ("d.nfperiph", replace(TYPES, "type=gpio", "type=pin")),
        ("e.nfchip", FAMILY.to_owned()),
    ];
    let files = files.map(|(name, text)| file(name, &text));
    let errors = Descriptions::read(&files).expect_err("four files have errors");
    let paths: Vec<_> = errors.iter().map(|e| e.path.as_str()).collect();
    // The chips are not checked against types with errors.
    assert_eq!(paths, ["a.nfmod", "b.nfmod", "c.nfunits", "d.nfperiph"]);
}

#[test]
fn text_errors_have_their_own_codes() {
    let read = |bytes: &[u8]| {
        let file = SourceFile {
            name: "m.nfmod".to_owned(),
            bytes: bytes.to_vec(),
        };
        texts(&Descriptions::read(&[file]).expect_err("text is invalid"))
    };
    assert_eq!(
        read(b"a\n \xff"),
        ["m.nfmod:2:2: error: [encoding error]: Invalid UTF-8"]
    );
    assert_eq!(
        read(b"\xef\xbb\xbfa"),
        ["m.nfmod:1:1: error: [encoding error]: Invalid byte order mark"]
    );
    assert_eq!(
        read(b""),
        ["m.nfmod:1:1: error: [format error]: Expected nodeflight-modules, found nothing"]
    );
    assert_eq!(
        errors("units.nfunits", ""),
        ["1:1: [format error]: Expected nodeflight-units, found nothing"]
    );
}

fn modules(text: &str) -> Modules {
    let files = [file("m.nfmod", text)];
    let read = Descriptions::read(&files).expect("description is valid");
    let catalog = read.into_catalog(None).expect("no target is asked for");
    catalog.modules().expect("text has a module").clone()
}

#[test]
fn compatibility_counts_what_a_firmware_contains() {
    let own = modules(MODULES);
    let compare = |from: &str, to: &str| {
        let found = modules(&replace(MODULES, from, to));
        let names = own.iter().map(|module: &Module| module.name.as_str());
        texts(&own.check_compatible(&found, names))
    };
    for (from, to) in [
        ("\"M.\"", "\"Other.\""),
        ("x/time", "x"),
        ("min=-1 max=1", ""),
        ("default=5", ""),
        ("max=10", "max=9"),
    ] {
        assert_eq!(compare(from, to), [""; 0], "{from} => {to}");
    }
    let cases = [
        (
            "module m",
            "module n",
            "2:8: error: [compatibility error]: Missing module m",
        ),
        (
            "arg p kind=peripheral type=any",
            "arg p kind=peripheral type=gpio",
            "4:9: error: [compatibility error]: Expected p peripheral any optional as argument 1 of m, found p peripheral gpio optional",
        ),
        (
            " optional=#true",
            "",
            "4:9: error: [compatibility error]: Expected p peripheral any optional as argument 1 of m, found p peripheral any",
        ),
        (
            "dir=in",
            "dir=out",
            "7:9: error: [compatibility error]: Expected s scheduler in as argument 2 of m, found s scheduler out",
        ),
        (
            "arg a kind=link",
            "arg z kind=link",
            "10:9: error: [compatibility error]: Expected a link float as argument 3 of m, found z link float",
        ),
        (
            "default=5",
            "optional=#true",
            "13:9: error: [compatibility error]: Expected c const int as argument 4 of m, found c const int optional",
        ),
        (
            "    arg t kind=string {\n        doc \"T.\"\n    }\n",
            "",
            "16:9: error: [compatibility error]: Expected t string as argument 5 of m, found nothing",
        ),
        (
            "    output b type=bool",
            "    output n type=bool {\n        doc \"N.\"\n    }\n    output b type=bool",
            "22:12: error: [compatibility error]: Expected b bool as output 2 of m, found n bool",
        ),
        (
            "        doc \"B.\"\n    }\n",
            "        doc \"B.\"\n    }\n    output c type=int quantity=\"1\" {\n        doc \"C.\"\n    }\n",
            "2:8: error: [compatibility error]: Expected nothing as output 3 of m, found c int",
        ),
    ];
    for (from, to, expected) in cases {
        assert_eq!(
            compare(from, to),
            [format!("m.nfmod:{expected}")],
            "{from} => {to}"
        );
    }
}

#[test]
fn quantities_are_compared_by_name() {
    let own = modules(MODULES);
    let compare = |from: &str, to: &str| {
        let found = modules(&replace(MODULES, from, to));
        texts(&own.check_quantities(&found, ["m", "other"]))
    };
    for (from, to) in [("min=-1 max=1", ""), ("arg a kind", "arg z kind")] {
        assert_eq!(compare(from, to), [""; 0], "{from} => {to}");
    }
    assert_eq!(
        compare("x/time", "x"),
        [
            "m.nfmod:10:9: error: [compatibility error]: Expected quantity x/time of argument a of m, found x"
        ]
    );
}

#[test]
fn compatibility_counts_the_modules_of_a_netlist() {
    let own = modules(&(MODULES.to_owned() + "module n {\n    doc \"N.\"\n}\n"));
    let found = modules(MODULES);
    let text = "begin s 0.1\nmod - m a b c d e\nmod - other\nend s\n";
    let Load::Complete(loaded) = load(file("main", text), &PathMap::default()) else {
        panic!("netlist is valid without a catalog");
    };
    assert_eq!(own.check_compatible(&found, loaded.module_types()), []);
    let missing = own.check_compatible(&found, ["n"]);
    assert_eq!(
        texts(&missing),
        ["m.nfmod:26:8: error: [compatibility error]: Missing module n"]
    );
}
