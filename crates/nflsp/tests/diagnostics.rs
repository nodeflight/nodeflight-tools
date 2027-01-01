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

//! Diagnostics and the look-up of catalogs.

mod common;

use common::core::projects::texts;
use common::core::symbols;
use common::{add, example, firmware, flat, opened, snapshot, text, tree};
use nf_core::compile::compile;
use nf_core::diagnostic::Diagnostic;
use nf_core::digest::Digest;
use nf_core::netlist::SourceFile;
use nflsp::language::catalog::CatalogSource;
use nflsp::language::diagnostics::check;
use nflsp::language::snapshot::{Settings, Snapshot};
use nflsp::language::storage::Memory;

/// Returns the findings as `<path>: <text of the range>: <headline>`.
fn findings(snapshot: &Snapshot) -> Vec<String> {
    let mut lines = Vec::new();
    for (path, findings) in check(snapshot) {
        let document = snapshot.document(&path).expect("file exists");
        for finding in findings {
            let place = document.slice(finding.span);
            lines.push(format!("{path}: {place}: {}", finding.headline));
        }
    }
    lines
}

#[test]
fn a_project_has_the_findings_of_the_compiler() {
    let memory = flat();
    for (path, from, to, expected) in [
        ("/w/top.nfgraph", "s=fast f", "s=fast f", &[][..]),
        ("/w/top.nfgraph", "time.t", "scaled.out", &[]),
        (
            "/w/top.nfgraph",
            "module=gain",
            "module=gian",
            &["/w/top.nfgraph: module=gian: Unknown module gian"],
        ),
        ("/w/top.nfgraph", "priority=4", "priority=9", &[]),
        (
            "/w/flat.nfproj",
            "a.nfvars",
            "c.nfvars",
            &["/w/flat.nfproj: \"c.nfvars\": Cannot read c.nfvars"],
        ),
    ] {
        let (state, _) = opened(&memory, path, from, to);
        let found = findings(&state);
        if !expected.is_empty() {
            assert_eq!(found, expected, "{to}");
        }
        // The same function gives the findings of `nfutil check`.
        let mut files = common::core::projects::Files::new();
        for (path, bytes) in &memory {
            let document = state.document(path).expect("file exists");
            assert!(!bytes.is_empty());
            files.insert(path["/w/".len()..].to_owned(), document.bytes().to_vec());
        }
        let project = SourceFile {
            name: "flat.nfproj".to_owned(),
            bytes: files["flat.nfproj"].clone(),
        };
        let project = nf_core::model::LoadedProject::load(project, &files);
        let compiled = project.and_then(|project| compile(&project));
        let compiled = compiled.map_or_else(|errors| errors, |c| c.diagnostics);
        let headline = |d: &Diagnostic| format!("/w/{}: {}", d.path, d.headline);
        let compiled: Vec<String> = compiled.iter().map(headline).collect();
        let short = |line: &String| {
            let (path, rest) = line.split_once(": ").expect("line has a path");
            let (_, headline) = rest.split_once(": ").expect("line has a place");
            format!("{path}: {headline}")
        };
        let found: Vec<String> = found.iter().map(short).collect();
        assert_eq!(found, compiled, "{to}");
    }
}

#[test]
fn findings_are_at_the_file_with_the_mistake() {
    let memory = flat();
    // The open graph is right; the hardware file on disk is not.
    let mut broken = memory.clone();
    let hardware = text(&memory, "/w/flat.nfhw").replace("pin_a02", "pin_x99");
    broken.insert("/w/flat.nfhw".to_owned(), hardware.into_bytes());
    let graph = text(&broken, "/w/top.nfgraph");
    let state = snapshot(&broken).with_texts([("/w/top.nfgraph", graph)]);
    let found = findings(&state);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("/w/flat.nfhw: pin_tx=pin_x99: "),
        "{found:?}"
    );
    // An unsaved change of the other file repairs it.
    let fixed = state.with_texts([("/w/flat.nfhw", text(&memory, "/w/flat.nfhw"))]);
    assert!(findings(&fixed).is_empty());
    // The text of the editor counts until the document is closed.
    assert_eq!(findings(&fixed.without("/w/flat.nfhw")), found);
}

#[test]
fn a_lock_covers_the_text_of_an_open_document() {
    let mut memory = flat();
    let lock = Digest::of(&memory["/w/a.nfvars"]);
    let project = text(&memory, "/w/flat.nfproj")
        + &format!("ai default=read {{\n    lock \"a.nfvars\" sha256=\"{lock}\"\n}}\n");
    memory.insert("/w/flat.nfproj".to_owned(), project.into_bytes());
    let values = text(&memory, "/w/a.nfvars");
    let state = snapshot(&memory).with_texts([("/w/a.nfvars", values.clone())]);
    assert!(findings(&state).is_empty());

    let changed = format!("{values}// Comment\n");
    let state = state.with_texts([("/w/a.nfvars", changed.clone())]);
    let expected = "/w/flat.nfproj: \"a.nfvars\": Changed file a.nfvars, differs from lock";
    assert_eq!(findings(&state), [expected]);

    // The other way round, the document has the accepted text.
    memory.insert("/w/a.nfvars".to_owned(), changed.into_bytes());
    let state = snapshot(&memory).with_texts([("/w/a.nfvars", values)]);
    assert!(findings(&state).is_empty());
    assert_eq!(findings(&state.without("/w/a.nfvars")).len(), 0);
}

#[test]
fn an_error_of_one_file_does_not_hide_those_of_an_open_one() {
    let memory = flat();
    let (state, _) = opened(&memory, "/w/top.nfgraph", "priority=4", "priority=4 x=1");
    let state = state.with_texts([("/w/a.nfvars", "nodeflight-vars \"".to_owned())]);
    let found = findings(&state);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with("/w/a.nfvars: nodeflight-vars \": "),
        "{found:?}"
    );
    assert!(found[1].starts_with("/w/top.nfgraph: x=1: "), "{found:?}");
}

#[test]
fn missing_text_has_a_visible_range() {
    let memory = flat();
    for (from, to, place) in [
        ("\nparam", "\nschedule\nparam", "schedule"),
        ("arg count=3; }", "arg count=; }", "count="),
        ("arg count=3; }", "arg count=3;", ""),
    ] {
        let (state, _) = opened(&memory, "/w/top.nfgraph", from, to);
        for (path, findings) in check(&state) {
            let document = state.document(&path).expect("file exists");
            for finding in findings {
                let found = document.slice(finding.span);
                assert!(found.len() > 1, "{to}: {found:?} {}", finding.headline);
                assert!(found.contains(place), "{to}: {found:?}");
            }
        }
    }
}

#[test]
fn a_netlist_is_checked_in_its_load() {
    let memory = firmware();
    let boot = "/fw/deployments/nucleo-f722ze/boot.nfnet";
    let (state, _) = opened(&memory, boot, "stdout uart_st", "stdout uart_st");
    assert!(findings(&state).is_empty(), "{:?}", findings(&state));
    for (from, to, expected) in [
        (
            "stdout uart_st",
            "stdout uart_xy",
            "uart_xy: Unknown per uart_xy",
        ),
        (
            "mod - stdout uart_st",
            "mod - stdin uart_st",
            "stdin: Unknown type stdin",
        ),
        ("@nfcp_lock", "@nfcp_look", "@nfcp_look: Unknown @nfcp_look"),
        ("pin_d08", "pin_d09", "pin_d09: Bad resource pin_d09"),
        ("end boot", "end boots", "boots: End boots, open boot"),
    ] {
        let (state, _) = opened(&memory, boot, from, to);
        let found = findings(&state);
        let expected = format!("{boot}: {expected}");
        assert_eq!(found.len(), 1, "{to}: {found:?}");
        assert!(found[0].starts_with(&expected), "{found:?}");
    }
}

#[test]
fn description_files_are_checked_as_a_whole() {
    let memory = firmware();
    let path = "/fw/src/fundamentals/math/calculus.nfmod";
    let (state, _) = opened(&memory, path, "x*time", "x*tame");
    let found = findings(&state);
    assert_eq!(
        found,
        [format!(
            "{path}: quantity=\"x*tame\": Unknown quantity tame"
        )]
    );
    let (state, _) = opened(&memory, path, "module int_f ", "module sin_f ");
    let found = findings(&state);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("Duplicate module sin_f"), "{found:?}");
    let board = "/fw/deployments/nucleo-f722ze/board.nfboard";
    let (state, _) = opened(&memory, board, "usb-msc \"ext\"", "usb-msc \"sd\"");
    assert_eq!(
        findings(&state),
        [format!("{board}: \"sd\": Unknown disk sd")]
    );
}

/// Shows the place of the catalog of a file.
fn catalog(snapshot: &Snapshot, path: &str) -> String {
    match snapshot.catalog_source(path) {
        None => "none".to_owned(),
        Some(CatalogSource::Export(directory)) => directory,
        Some(CatalogSource::Descriptions { files, target }) => {
            format!(
                "{} files, {}",
                files.len(),
                target.as_deref().unwrap_or("-")
            )
        }
    }
}

#[test]
fn every_file_finds_its_catalog() {
    let mut memory = example("bench");
    add(&mut memory, "/fw", tree("firmware"));
    // Copies that a build of the firmware writes.
    for (path, bytes) in tree("firmware/src/fundamentals") {
        memory.insert(format!("/fw/out/nucleo/modules/{path}"), bytes);
    }
    let copy = memory["/fw/src/fundamentals/math/calculus.nfmod"].clone();
    memory.insert("/fw/docs/calculus.nfmod".to_owned(), copy);
    let state = snapshot(&memory);
    let count = |suffixes: &[&str]| {
        let of_kind = |path: &&String| {
            let suffix = path.rsplit('.').next().expect("path has a suffix");
            path.starts_with("/fw/src") && suffixes.contains(&suffix)
        };
        memory.keys().filter(of_kind).count()
    };
    let count = count(&["nfmod", "nfunits", "nfperiph", "nfchip"]);
    for (path, expected) in [
        ("/w/system.nfgraph", "/w/catalog".to_owned()),
        ("/w/build/main.nfnet", "/w/catalog".to_owned()),
        ("/w/notes/test.nfnet", "/w/catalog".to_owned()),
        ("/w/catalog/int/boot.nfnet", "/w/catalog".to_owned()),
        (
            "/fw/src/management/usb/usb_msc.nfmod",
            format!("{count} files, -"),
        ),
        (
            "/fw/deployments/nucleo-f722ze/boot.nfnet",
            format!("{count} files, stm32f722xe"),
        ),
        ("/elsewhere/a.nfnet", "none".to_owned()),
    ] {
        assert_eq!(catalog(&state, path), expected, "{path}");
    }
    let with = |catalog: &str| {
        state.refreshed(Settings {
            catalog: Some(catalog.to_owned()),
            target: Some("stm32f746xx".to_owned()),
            ..state.settings().clone()
        })
    };
    let state = with("/w/catalog");
    assert_eq!(catalog(&state, "/elsewhere/a.nfnet"), "/w/catalog");
    let state = with("/fw/src");
    let expected = format!("{count} files, stm32f746xx");
    assert_eq!(catalog(&state, "/elsewhere/a.nfnet"), expected);
}

#[test]
fn a_fault_in_a_description_leaves_the_rest_usable() {
    let memory = firmware();
    let path = "/fw/src/fundamentals/math/calculus.nfmod";
    let (state, _) = opened(&memory, path, "module int_f {", "module int_f }");
    let set = state.catalog_of(path).expect("catalog is found");
    assert!(set.valid().is_none());
    assert!(set.module("int_f").is_none());
    assert!(set.module("sin_f").is_some());
    let boot = "/fw/deployments/nucleo-f722ze/boot.nfnet";
    let hardware = state.catalog_of(boot).expect("catalog is found");
    let hardware = hardware
        .known()
        .and_then(|c| c.hardware()?.instance("uart3").cloned());
    assert!(hardware.is_some());
}

#[test]
fn the_output_of_a_project_has_the_names_of_its_load() {
    let mut memory = example("bench");
    add(&mut memory, "/w/build", tree("examples/bench/build"));
    let memory: Memory = memory;
    for file in ["main", "vars", "bench"] {
        let path = format!("/w/build/{file}.nfnet");
        let state = snapshot(&memory).with_texts([(path.as_str(), text(&memory, &path))]);
        let load = state.load_of(&path);
        assert_eq!(load.start, "/w/catalog/int/boot.nfnet");
        assert!(load.files().contains(&"/w/build/bench.nfnet"));
        let diagnostics: Vec<Diagnostic> = load.diagnostics().to_vec();
        assert_eq!(texts(&diagnostics), [""; 0]);
    }
}

#[test]
fn symbols_of_a_catalog_give_warnings() {
    let mut memory = Memory::new();
    add(&mut memory, "/w", symbols::files());
    let path = format!("/w/{}", symbols::PATH);
    let (state, _) = opened(&memory, &path, "radius=20", "radius=20");
    assert_eq!(findings(&state), [""; 0]);
    let (state, _) = opened(&memory, &path, "radius=20", "radius=19");
    let expected = "Invalid outline, expected to touch all sides of 40 x 40 around 0 0";
    let found = findings(&state);
    assert_eq!(found, [format!("{path}: circle: {expected}")]);
    let modules = format!("/w/{}", symbols::MODULES);
    let (state, _) = opened(&memory, &modules, "symbol sum", "symbol som");
    assert_eq!(
        findings(&state),
        [
            format!("{modules}: som: Unknown symbol som, expected in {path}"),
            format!("{path}: sum: Unused symbol sum"),
        ]
    );
    // A file outside of a catalog has the errors of its own.
    let symbols = symbols::SYMBOLS.into();
    let alone = Memory::from([("/w/a.nfsym".to_owned(), symbols)]);
    let (state, _) = opened(&alone, "/w/a.nfsym", "radius=20", "radius=19");
    assert_eq!(
        findings(&state),
        [format!("/w/a.nfsym: circle: {expected}")]
    );
}
