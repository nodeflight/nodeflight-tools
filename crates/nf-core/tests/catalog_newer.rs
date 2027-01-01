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

//! Catalog of a project beside the one of a newer firmware build.

mod common;

use std::collections::BTreeMap;

use common::descriptions::{INDEX, export_files, replace};
use nf_core::catalog::NewerDescriptions;

type Files = BTreeMap<String, Vec<u8>>;

const COMMIT: &str = "e059299000000000000000000000000000000000-dirty";
const OTHER: &str = "1111111111111111111111111111111111111111";
const OLD: &str = "2026-12-29T10:00:00Z";
const NEW: &str = "2026-12-31T22:32:28Z";

/// Returns a catalog of a commit at a time.
fn catalog(commit: &str, date: Option<&str>) -> Files {
    let date = date
        .map(|date| format!(" date=\"{date}\""))
        .unwrap_or_default();
    let index = replace(
        INDEX,
        &format!("\"{COMMIT}\""),
        &format!("\"{commit}\"{date}"),
    );
    let mut files = export_files();
    files.insert("catalog.nfcat".to_owned(), index.into_bytes());
    files
}

/// Changes the texts of a module, without an effect on its interface.
fn with_other_module(mut files: Files) -> Files {
    let module = files.get_mut("modules/m.nfmod").expect("module exists");
    module.extend(b"// other\n");
    files
}

fn found(catalog: &Files, build: &Files) -> Option<NewerDescriptions> {
    NewerDescriptions::find(catalog, |deployment| {
        assert_eq!(deployment.as_str(), "test-board");
        build.clone()
    })
}

#[test]
fn a_newer_build_with_other_descriptions_is_found() {
    let build = with_other_module(catalog(OTHER, Some(NEW)));
    for (date, expected) in [
        (Some(OLD), "2026-12-31, catalog of 2026-12-29"),
        (None, "2026-12-31, catalog without date"),
        (
            Some("2026-12-31T08:05:00Z"),
            "2026-12-31 22:32:28 UTC, catalog of 08:05:00 UTC",
        ),
    ] {
        let found = found(&catalog(COMMIT, date), &build).expect("build is newer");
        assert_eq!(
            found.headline(),
            format!("Newer descriptions in firmware build of {expected}")
        );
    }
}

#[test]
fn other_builds_are_not_found() {
    let old = catalog(COMMIT, Some(OLD));
    let other_deployment = || {
        let mut files = with_other_module(catalog(OTHER, Some(NEW)));
        let index = files.get_mut("catalog.nfcat").expect("index exists");
        let text = String::from_utf8(index.clone()).expect("index is UTF-8");
        *index = replace(&text, "test-board", "other-board").into_bytes();
        files
    };
    let without = |path: &str| {
        let mut files = with_other_module(catalog(OTHER, Some(NEW)));
        files.remove(path).expect("file exists");
        files
    };
    for (build, reason) in [
        (catalog(OTHER, Some(NEW)), "same descriptions"),
        (
            with_other_module(catalog(OTHER, Some("2026-12-28T00:00:00Z"))),
            "older",
        ),
        (with_other_module(catalog(OTHER, Some(OLD))), "same time"),
        (with_other_module(catalog(OTHER, None)), "no date"),
        (with_other_module(catalog(COMMIT, Some(NEW))), "same commit"),
        (other_deployment(), "another deployment"),
        (without("units.nfunits"), "incomplete"),
        (without("modules/m.nfmod"), "incomplete"),
        (without("catalog.nfcat"), "no catalog"),
        (Files::new(), "no build"),
    ] {
        assert_eq!(found(&old, &build), None, "{reason}");
    }
}

#[test]
fn the_differences_name_the_files_of_each_part() {
    let mut build = with_other_module(catalog(OTHER, Some(NEW)));
    for path in ["modules/a.nfmod", "modules/m.nfsym", "units.nfunits"] {
        build
            .entry(path.to_owned())
            .or_default()
            .extend(b"// new\n");
    }
    build.remove("hw/types.nfperiph").expect("file exists");
    // No description, so no difference.
    build.insert(
        "int/boot.nfnet".to_owned(),
        b"begin boot 0.1\n\nend boot\n".to_vec(),
    );
    let found = found(&catalog(COMMIT, Some(OLD)), &build).expect("build is newer");
    let parts = found.differences().map(|(part, names)| {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        format!("{}: {}", part.as_str(), names.join(" "))
    });
    assert_eq!(
        parts.collect::<Vec<_>>(),
        [
            "modules: a m",
            "symbols: m",
            "hardware: types",
            "quantities: units"
        ]
    );
}
