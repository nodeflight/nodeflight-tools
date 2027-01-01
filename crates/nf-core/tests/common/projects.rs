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

//! Projects of the fixtures as files in memory.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use nf_core::format::{FileKind, Format};
use nf_core::model::{
    Graph, Hardware, Library, LoadedProject, Manifest, Project, Scenario, SourceFile, Variables,
};

use nf_core::catalog::Index;
use nf_core::diagnostic::Diagnostic;

/// Files by project path.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Suffixes of the formats with a canonical form.
pub const SUFFIXES: [&str; 8] = [
    "nfproj", "nflib", "nfgraph", "nfhw", "nfvars", "nfman", "nfcat", "nfscen",
];

/// Returns the canonical text of the typed model of a file, which has every
/// value of the model.
pub fn model_text(file: &SourceFile) -> Result<String, Vec<Diagnostic>> {
    Ok(match format(file) {
        Format::Project => Project::parse(file)?.to_text(),
        Format::Library => Library::parse(file)?.to_text(),
        Format::Graph => Graph::parse(file)?.to_text(),
        Format::Hardware => Hardware::parse(file)?.to_text(),
        Format::Variables => Variables::parse(file)?.to_text(),
        Format::Manifest => Manifest::parse(file)?.to_text(),
        Format::Catalog => Index::parse(file)?.to_text(),
        Format::Scenario => Scenario::parse(file)?.to_text(),
        format => panic!("{format:?} has no model"),
    })
}

/// Checks that two files have equal models.
pub fn assert_same_model(a: &SourceFile, b: &SourceFile) {
    macro_rules! compare {
        ($($format:ident => $type:ty),+) => {
            match format(a) {
                $(Format::$format => assert_eq!(<$type>::parse(a), <$type>::parse(b)),)+
                format => panic!("{format:?} has no model"),
            }
        };
    }
    compare!(
        Project => Project, Library => Library, Graph => Graph, Hardware => Hardware,
        Variables => Variables, Manifest => Manifest, Catalog => Index, Scenario => Scenario
    );
}

/// Returns the format that the suffix of a file gives.
pub fn format(file: &SourceFile) -> Format {
    match FileKind::of_path(&file.name) {
        Some(FileKind::Kdl(format)) => format,
        kind => panic!("{} is {kind:?}", file.name),
    }
}

/// Returns the files of the fixtures in the project formats.
pub fn sources() -> Vec<SourceFile> {
    let paths = SUFFIXES.into_iter().flat_map(|s| super::files("", s));
    let read = |path: std::path::PathBuf| SourceFile {
        bytes: fs::read(&path).expect("fixture is readable"),
        name: path.display().to_string(),
    };
    let files: Vec<_> = paths.map(read).collect();
    assert!(files.len() > 15, "{} files", files.len());
    files
}

fn insert(files: &mut Files, directory: &str, path: &Path) {
    let name = path.file_name().and_then(|name| name.to_str());
    let name = name.expect("fixture has a name");
    let bytes = fs::read(path).expect("fixture is readable");
    files.insert(format!("{directory}{name}"), bytes);
}

/// Returns the files that a project reads: all but the symbols of the modules,
/// which no netlist depends on.
pub fn inputs(files: &Files) -> impl Iterator<Item = (&String, &Vec<u8>)> {
    files.iter().filter(|(path, _)| !path.ends_with(".nfsym"))
}

/// Returns the project `name` of the examples, with the library in its place
/// and the catalog of `bench`.
pub fn project(name: &str) -> Files {
    let mut files = Files::new();
    let root = super::root();
    let mut add = |directory: &str, source: &str| {
        for entry in fs::read_dir(root.join(source)).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            if path.is_file() {
                insert(&mut files, directory, &path);
            }
        }
    };
    add("", &format!("examples/{name}"));
    if name != "bench" {
        add("lib/nf-wave/", "examples/nf-wave");
    }
    for directory in ["", "hw/", "int/", "modules/"] {
        let source = format!("examples/bench/catalog/{directory}");
        add(&format!("catalog/{directory}"), &source);
    }
    files
}

/// Returns the files of a project that has its catalog in its directory, such as `sim`.
pub fn complete(name: &str) -> Files {
    fn add(files: &mut Files, prefix: &str, directory: &Path) {
        for entry in fs::read_dir(directory).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            if path.is_dir() {
                let name = path.file_name().and_then(|name| name.to_str());
                let name = name.expect("fixture has a name");
                add(files, &format!("{prefix}{name}/"), &path);
            } else {
                insert(files, prefix, &path);
            }
        }
    }
    let mut files = Files::new();
    add(&mut files, "", &super::root().join(name));
    files
}

/// Returns the project `servo-wave` of the examples with a catalog of the
/// NUCLEO-F722ZE, assembled from the copies of the firmware sources.
pub fn servo_wave() -> Files {
    let mut files = project("servo-wave");
    files.retain(|path, _| !path.starts_with("catalog/"));
    let root = super::root();
    let deployment = "firmware/deployments/nucleo-f722ze";
    insert(
        &mut files,
        "catalog/",
        &root.join(format!("{deployment}/board.nfboard")),
    );
    for name in ["boot.nfnet", "defaults.nfnet"] {
        insert(
            &mut files,
            "catalog/int/",
            &root.join(format!("{deployment}/{name}")),
        );
    }
    insert(
        &mut files,
        "catalog/",
        &root.join("firmware/src/core/units.nfunits"),
    );
    for path in super::descriptions("nfmod") {
        insert(&mut files, "catalog/modules/", &path);
    }
    for path in super::descriptions("nfsym") {
        insert(&mut files, "catalog/modules/", &path);
    }
    // Those of the STM32 and of USB, which every family has.
    for path in ["target/stm32f", "management"]
        .map(|directory| super::files(&format!("firmware/src/{directory}"), "nfperiph"))
        .concat()
    {
        insert(&mut files, "catalog/hw/", &path);
    }
    let chips = super::descriptions("nfchip").into_iter();
    for path in chips.filter(|path| path.ends_with("stm32f7xx.nfchip")) {
        insert(&mut files, "catalog/hw/", &path);
    }
    let index = "nodeflight-catalog version=1
deployment nucleo-f722ze
target stm32f722xe
format \"0.1\"
firmware commit=\"0123456789abcdef0123456789abcdef01234567\" build-id=\"0123456789abcdef0123456789abcdef01234567\"
";
    files.insert("catalog/catalog.nfcat".to_owned(), index.into());
    files
}

/// Loads the project file `name` of `files`.
pub fn load(files: &Files, name: &str) -> Result<LoadedProject, Vec<String>> {
    let project = SourceFile {
        name: name.to_owned(),
        bytes: files[name].clone(),
    };
    LoadedProject::load(project, files).map_err(|errors| texts(&errors))
}

/// Returns the lines of diagnostics.
pub fn texts(diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics.iter().map(ToString::to_string).collect()
}

/// Removes the marks of the arguments that take a schedule of an earlier stage, as in the
/// catalog of an older firmware.
pub fn unmark_stages(files: &mut Files) {
    const MARK: &str = " any_stage=#true";
    let mut count = 0;
    for (_, bytes) in files
        .iter_mut()
        .filter(|(path, _)| path.ends_with(".nfmod"))
    {
        let text = String::from_utf8(bytes.clone()).expect("descriptions are UTF-8");
        count += text.matches(MARK).count();
        *bytes = text.replace(MARK, "").into_bytes();
    }
    assert!(count > 0);
}

/// Replaces the first `from` in the file `path`, which must be there.
pub fn edit(files: &mut Files, path: &str, from: &str, to: &str) {
    let bytes = files.get_mut(path).expect("file exists");
    let text = std::str::from_utf8(bytes).expect("file is UTF-8");
    *bytes = super::descriptions::replace(text, from, to).into_bytes();
}
