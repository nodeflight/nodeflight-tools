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

//! Disk images, read by a reader of the tests and by mtools.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use common::disk::{self, Listing};
use common::has_program;
use nf_sim::{Image, ImageError};

type Files = BTreeMap<String, Vec<u8>>;

fn image(files: &Files) -> Result<Image, ImageError> {
    Image::new(
        files
            .iter()
            .map(|(path, content)| (path.as_str(), &content[..])),
    )
}

/// Returns files with every kind of name and size.
fn files() -> Files {
    let pattern = |size: usize| (0..size).map(|index| (index * 7 % 251) as u8 + 1).collect();
    let mut files: Files = [
        ("boot.nfnet", 700),
        ("README.TXT", 511),
        ("EMPTY", 0),
        ("empty.txt", 0),
        ("exact", 512),
        ("thirteen_char", 1024),
        ("fourteen_chars", 1025),
        ("nf/main.nfnet", 13),
        ("nf/vars.nfnet", 1),
        ("nf/deep/er/a b+c.d.nfnet", 5000),
        ("nf/deep/BOOT~1.NFN", 3),
        ("nf/deep/boot.nfnet", 4),
        ("nf/deep/boot.nfneu", 5),
        (".hidden", 6),
        ("defaults.nfnet", 7),
        ("defaultx.nfnet", 8),
    ]
    .into_iter()
    .map(|(path, size)| (path.to_owned(), pattern(size)))
    .collect();
    files.insert(format!("many/{}", "n".repeat(255)), pattern(9));
    for index in 0..40 {
        files.insert(format!("many/file number {index}"), pattern(index));
    }
    files
}

/// Returns the files with their directories.
fn with_directories(files: &Files) -> Listing {
    let mut listing = files.clone();
    for path in files.keys() {
        for (index, _) in path.match_indices('/') {
            listing.insert(path[..=index].to_owned(), Vec::new());
        }
    }
    listing
}

#[test]
fn files_and_directories_are_on_the_disk() {
    let files = files();
    let image = image(&files).expect("files fit");
    assert_eq!(disk::read(image.as_bytes()), with_directories(&files));
}

#[test]
fn an_image_without_files_is_valid() {
    let image = image(&Files::new()).expect("image is empty");
    assert_eq!(disk::read(image.as_bytes()), Listing::new());
}

#[test]
fn the_order_of_the_files_does_not_matter() {
    let files = files();
    let forward = files
        .iter()
        .map(|(path, content)| (path.as_str(), &content[..]));
    let images = [
        Image::new(forward.clone()).expect("files fit"),
        Image::new(forward.rev()).expect("files fit"),
    ];
    assert!(images[0] == images[1]);
}

#[test]
fn a_disk_holds_files_up_to_its_last_sector() {
    // 256 sectors, of which the boot sector, two tables and the root directory
    // take one each.
    let largest = 252 * 512;
    let one = |size: usize| Files::from([("a".to_owned(), vec![1; size])]);
    let full = image(&one(largest)).expect("file fits");
    assert_eq!(disk::read(full.as_bytes()), one(largest));
    let error = image(&one(largest + 1)).expect_err("file is too large");
    assert_eq!(
        error.to_string(),
        "[image error]: Files too large, 131584 bytes on disk of 131072"
    );
}

#[test]
fn every_sector_of_a_directory_counts() {
    let many = |count: usize| -> Files {
        let paths = (0..count).map(|index| (format!("d/{index:04}"), Vec::new()));
        paths.collect()
    };
    // 252 sectors with 16 entries, 2 of which are `.` and `..`, less one for the
    // directory itself in the root.
    let largest = 252 * 16 - 2;
    let full = image(&many(largest)).expect("directory fits");
    assert_eq!(disk::read(full.as_bytes()).len(), largest + 1);
    let error = image(&many(largest + 1)).expect_err("directory is too large");
    assert!(matches!(error, ImageError::Size { .. }));
}

#[test]
fn paths_that_the_disk_cannot_hold_are_errors() {
    for path in [
        "", "/a", "a/", "a//b", "../a", "a/./b", "a:b", "a.", "å", "a\\b",
    ] {
        let error = Image::new([(path, &b""[..])]).expect_err("path is invalid");
        assert_eq!(error, ImageError::Path(path.to_owned()));
    }
    let error = Image::new([("a?\n", &b""[..])]).expect_err("path is invalid");
    assert!(!error.to_string().contains('\n'), "{error}");
}

#[test]
fn names_differ_in_more_than_case() {
    for [first, second] in [
        ["a", "a"],
        ["a.nfnet", "A.nfnet"],
        ["nf/a", "NF/A"],
        ["nf", "nf/a"],
        ["nf/a", "nf"],
    ] {
        let files = [(first, &b""[..]), (second, &b""[..])];
        let error = Image::new(files).expect_err("paths clash");
        assert_eq!(error, ImageError::Duplicate(second.to_owned()));
    }
    // One directory, spelled in two ways.
    let files = [("nf/a", &b"1"[..]), ("NF/b", &b"2"[..])];
    let image = Image::new(files).expect("paths differ");
    let listing = disk::read(image.as_bytes());
    let paths: Vec<_> = listing.keys().map(String::as_str).collect();
    assert_eq!(paths, ["nf/", "nf/a", "nf/b"]);
}

fn output(program: &str, arguments: &[&str], directory: &Path) -> String {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(directory)
        .env("TZ", "UTC")
        .output()
        .expect("program starts");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (out, err) = (text(&output.stdout), text(&output.stderr));
    assert!(output.status.success(), "{program}: {out}{err}");
    assert_eq!(err, "");
    out
}

#[test]
fn mtools_reads_the_same_files() {
    if !has_program("mtools_reads_the_same_files", "mcopy") {
        return;
    }
    let files = files();
    let scratch = tempfile::tempdir().expect("scratch directory");
    let root = scratch.path();
    let image = image(&files).expect("files fit");
    fs::write(root.join("disk.img"), image.as_bytes()).expect("image is written");

    let listing = output("mdir", &["-i", "disk.img", "-/", "-b", "-a", "::"], root);
    let mut found: Vec<_> = listing
        .lines()
        .map(|line| line.replace("::/", ""))
        .collect();
    found.sort();
    let expected: Vec<_> = with_directories(&files).into_keys().collect();
    assert_eq!(found, expected);

    fs::create_dir(root.join("copy")).expect("directory");
    output(
        "mcopy",
        &["-i", "disk.img", "-s", "-n", "::*", "copy"],
        root,
    );
    for (path, content) in &files {
        let copy = fs::read(root.join("copy").join(path)).expect("file is copied");
        assert!(copy == *content, "{path}");
    }

    let label = output("mlabel", &["-i", "disk.img", "-s", "::"], root);
    assert_eq!(label.trim(), "Volume label is NFL1CONF");
    let root_listing = output("mdir", &["-i", "disk.img", "::"], root);
    assert!(root_listing.contains("Volume Serial Number is 4E46-4C31"));
    assert!(root_listing.contains("1980-01-02"));
}
