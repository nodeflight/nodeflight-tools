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

//! Compiled project on the disk, and the identity of its records.

mod common;

use std::fs;

use common::{disk, fixture, name};
use nf_core::compile::compile;
use nf_core::digest::Digest;
use nf_core::model::{Manifest, SourceFile};
use nf_core::netlist::Netlist;
use nf_record::{BuildId, Channel, Channels, Header, Type, Writer};
use nf_sim::{Configuration, ConfigurationError, Identity, RecordError};

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).expect("netlist is ASCII")
}

#[test]
fn the_disk_has_the_project_and_a_boot_file_for_it() {
    let configuration = Configuration::compile(fixture()).expect("fixture compiles");
    assert_eq!(configuration.diagnostics, []);
    let files = disk::read(configuration.image.as_bytes());
    let paths: Vec<_> = files.keys().map(String::as_str).collect();
    let expected = [
        "boot.nfnet",
        "nf/",
        "nf/main.nfnet",
        "nf/sim.nfnet",
        "nf/vars.nfnet",
    ];
    assert_eq!(paths, expected);
    assert_eq!(text(&files["boot.nfnet"]), "inc /int/nf/main.nfnet\n");

    // The output of `nfbuild` differs in the `inc` lines alone.
    let built = compile(&fixture()).expect("fixture compiles").files;
    let built = |name: &str| {
        let file = built.iter().find(|file| file.name == name);
        text(&file.expect("file is in the output").bytes).to_owned()
    };
    for name in ["sim.nfnet", "vars.nfnet"] {
        assert_eq!(text(&files[&format!("nf/{name}")]), built(name));
    }
    let main = built("main.nfnet").replace("/ext/nf/", "/int/nf/");
    assert_eq!(text(&files["nf/main.nfnet"]), main);

    // The digests cover the files in the order of the load.
    let load = [
        "boot.nfnet",
        "nf/main.nfnet",
        "nf/vars.nfnet",
        "nf/sim.nfnet",
    ];
    let stream: String = load
        .iter()
        .map(|path| Netlist::parse(&files[*path][..]).canonical_stream())
        .collect();
    let identity = configuration.identity;
    assert_eq!(identity.config_digest, Digest::of(stream));
    // Name, 0x00, type and big-endian value of the only param.
    assert_eq!(
        identity.parameter_digest,
        Digest::of(b"gain\0\x01\x40\x20\0\0")
    );
    let manifest = Manifest::parse(&SourceFile {
        name: "main.nfman".to_owned(),
        bytes: built("main.nfman").into_bytes(),
    });
    let manifest = manifest.expect("manifest is valid");
    assert_eq!(identity.build_id, manifest.firmware.build_id);
    assert_ne!(identity.config_digest, manifest.config_digest);
}

#[test]
fn errors_of_the_project_are_returned() {
    let root = tempfile::tempdir().expect("scratch directory");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sim");
    let copy = std::process::Command::new("cp")
        .args(["-R".as_ref(), source.as_os_str(), root.path().as_os_str()])
        .status();
    assert!(copy.expect("cp starts").success());
    let graph = root.path().join("sim/top.nfgraph");
    let content = fs::read_to_string(&graph).expect("graph is readable");
    fs::write(
        &graph,
        content.replace("module=sim_in_f", "module=sim_inn_f"),
    )
    .expect("graph");
    let project = nf_core::model::LoadedProject::open(&root.path().join("sim/sim.nfproj"));
    let error =
        Configuration::compile(project.expect("files load")).expect_err("module is missing");
    assert!(matches!(&error, ConfigurationError::Project(errors) if errors.len() == 3));
    assert!(error.to_string().starts_with("top.nfgraph:"), "{error}");
}

/// Returns an identity and the header of a record with it.
fn identified() -> (Identity, Header) {
    let identity = Configuration::compile(fixture())
        .expect("fixture compiles")
        .identity;
    let build_id: Vec<u8> = (0..20)
        .map(|index| u8::from_str_radix(&identity.build_id[2 * index..2 * index + 2], 16))
        .collect::<Result<_, _>>()
        .expect("build ID is hexadecimal");
    let channel = Channel {
        name: name("u"),
        value_type: Type::Float,
    };
    let digest = |digest: &Digest| nf_record::Digest::new(*digest.as_bytes());
    let header = Header {
        build_id: BuildId::new(&build_id),
        config_digest: digest(&identity.config_digest),
        parameter_digest: digest(&identity.parameter_digest),
        ..Header::new(Channels::new(vec![channel]).expect("channel is valid"))
    };
    (identity, header)
}

#[test]
fn records_of_another_origin_are_refused() {
    let (identity, good) = identified();
    assert_eq!(identity.mismatches(&good), []);
    let other = nf_record::Digest::new([0xab; 32]);
    let changed = [
        (
            Header {
                build_id: BuildId::new(&[1, 2]),
                ..good.clone()
            },
            format!("Expected build ID {}, found 0102", identity.build_id),
        ),
        (
            Header {
                config_digest: other,
                ..good.clone()
            },
            format!(
                "Expected config digest {}, found {}",
                identity.config_digest,
                "ab".repeat(32)
            ),
        ),
        (
            Header {
                parameter_digest: None,
                ..good.clone()
            },
            format!(
                "Expected parameter digest {}, found none",
                identity.parameter_digest
            ),
        ),
    ];
    for (header, text) in changed {
        let mismatches = identity.mismatches(&header);
        let texts: Vec<_> = mismatches.iter().map(ToString::to_string).collect();
        assert_eq!(texts, [text]);
    }
}

#[test]
fn every_record_of_a_run_is_checked() {
    let (identity, good) = identified();
    let bad = Header {
        build_id: None,
        parameter_digest: None,
        ..good.clone()
    };
    let root = tempfile::tempdir().expect("scratch directory");
    let write = |file: &str, header: &Header| {
        let path = root.path().join(file);
        let record = Writer::new(Vec::new(), header).and_then(Writer::finish);
        fs::write(&path, record.expect("vector is writable")).expect("record is written");
        path
    };
    let (good, bad) = (write("good.nfrec", &good), write("bad.nfrec", &bad));
    assert!(identity.check(std::slice::from_ref(&good)).is_ok());
    let error = identity
        .check(&[&good, &bad])
        .expect_err("second record differs");
    let text = error.to_string();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    for (line, value) in lines.iter().zip(["build ID", "parameter digest"]) {
        assert!(
            line.starts_with(&format!("[identity error]: Expected {value} ")),
            "{line}"
        );
        assert!(
            line.ends_with(&format!(", found none in {}", bad.display())),
            "{line}"
        );
    }

    let none: [&std::path::Path; 0] = [];
    assert!(matches!(identity.check(&none), Err(RecordError::Missing)));
    fs::write(&bad, "no record").expect("file is written");
    assert!(matches!(
        identity.check(&[bad]),
        Err(RecordError::Read { .. })
    ));
}
