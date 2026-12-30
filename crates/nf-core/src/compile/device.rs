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

//! Files of the device: the `/int` netlists of the catalog, and a tree that
//! serves them together with the output.

use std::collections::BTreeMap;

use nf_kdl::LineIndex;

use super::allocation::Demand;
use crate::catalog::{ArgumentKind, Catalog, Export, Instance, Resource, components};
use crate::diagnostic::{Detail, Diagnostic, Severity};
use crate::model::LoadedProject;
use crate::netlist::{
    self, DeviceDirectory, Files, Instruction, Load, Netlist, PathMap, ReadError, SourceFile, Word,
};
use crate::reader::{IO, OUTPUT, STAGE};

/// Path of the boot file on the device.
pub(super) const BOOT: &str = "/int/boot.nfnet";
/// Path of the defaults of the board on the device.
pub(super) const DEFAULTS: &str = "/int/defaults.nfnet";

/// `/int` netlists of a catalog.
pub(super) struct Internal<'p> {
    export: &'p Export,
    /// The netlists that the load reaches, in the order of loading.
    loaded: Vec<InternalFile<'p>>,
}

struct InternalFile<'p> {
    /// Path on the device.
    path: String,
    source: &'p SourceFile,
    netlist: Netlist,
}

/// Kind of a name that a netlist defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Definition {
    Stage,
    Schedule,
    Param,
    Block,
}

/// Instance of the chip with one resource per slot of its type.
#[derive(Debug, Clone)]
pub(super) struct Wiring<'p> {
    /// Name of the instance.
    pub(super) name: &'p str,
    pub(super) instance: &'p Instance,
    pub(super) resources: Vec<&'p Resource>,
}

impl<'p> InternalFile<'p> {
    fn new(name: &str, source: &'p SourceFile) -> Self {
        Self {
            path: device_path(name),
            source,
            netlist: Netlist::parse(source.bytes.as_slice()),
        }
    }

    /// Returns the valid lines.
    fn instructions(&self) -> impl Iterator<Item = Instruction<'_>> {
        let statements = self.netlist.statements();
        statements.filter_map(|statement| statement.instruction().ok())
    }
}

impl<'p> Internal<'p> {
    pub(super) fn read(export: &'p Export) -> Self {
        let netlists = export.loaded_netlists().into_iter();
        Self {
            export,
            loaded: netlists
                .map(|(name, source)| InternalFile::new(name, source))
                .collect(),
        }
    }

    /// Returns whether the catalog has defaults of the board.
    pub(super) fn has_defaults(&self) -> bool {
        self.export.defaults.is_some()
    }

    fn files(&self) -> impl Iterator<Item = &InternalFile<'p>> {
        self.loaded.iter()
    }

    /// Returns the paths on the device of the files that the load reaches.
    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.files().map(|file| file.path.as_str())
    }

    /// Returns the project path of the file that defines a name.
    pub(super) fn definition(&self, kind: Definition, name: &str) -> Option<&'p str> {
        let defines = |instruction: Instruction<'_>| {
            let word = match (kind, instruction) {
                (Definition::Stage, Instruction::Begin { name, .. })
                | (Definition::Schedule, Instruction::Sch { name, .. })
                | (Definition::Param, Instruction::Var { name, .. }) => Some(name),
                (Definition::Block, Instruction::Mod { name, .. }) => name,
                _ => None,
            };
            word.is_some_and(|word| word.value == name)
        };
        let mut files = self.files();
        let file = files.find(|file| file.instructions().any(defines))?;
        Some(file.source.name.as_str())
    }

    /// Returns the names of the blocks.
    pub(super) fn blocks(&self) -> impl Iterator<Item = &str> {
        let instructions = self.files().flat_map(InternalFile::instructions);
        instructions.filter_map(|instruction| match instruction {
            Instruction::Mod { name, .. } => name.map(|name| name.value.as_str()),
            _ => None,
        })
    }

    /// Returns the peripherals of the `per` lines of the defaults by tag. A
    /// later line replaces an earlier one, and an invalid line is left out.
    pub(super) fn board_peripherals(&self) -> BTreeMap<String, Wiring<'p>> {
        let mut result = BTreeMap::new();
        if let Some(file) = self.files().find(|file| file.path == DEFAULTS) {
            for instruction in file.instructions() {
                self.apply_per(instruction, &mut result);
            }
        }
        result
    }

    /// Returns the peripherals that the modules of the files use, each with its tag and
    /// what the module asks, in the order of loading. One that two modules use is there
    /// twice.
    pub(super) fn used_peripherals(&self) -> Vec<(String, Wiring<'p>, Demand)> {
        let mut peripherals = BTreeMap::new();
        let mut used = Vec::new();
        for instruction in self.files().flat_map(InternalFile::instructions) {
            self.apply_per(instruction, &mut peripherals);
            let Instruction::Mod {
                module, arguments, ..
            } = instruction
            else {
                continue;
            };
            let Some(module) = self.export.modules.get(&module.value) else {
                continue;
            };
            for (argument, word) in module.arguments.iter().zip(arguments) {
                if let ArgumentKind::Peripheral { request, .. } = &argument.kind
                    && let Some(wiring) = peripherals.get(&word.value)
                {
                    let value = |name: &str| {
                        let mut names = module.arguments.iter();
                        let index = names.position(|argument| argument.name == name)?;
                        arguments.get(index)?.value.parse().ok()
                    };
                    let demand = Demand::of(request, value);
                    used.push((word.value.clone(), wiring.clone(), demand));
                }
            }
        }
        used
    }

    fn apply_per(
        &self,
        instruction: Instruction<'_>,
        peripherals: &mut BTreeMap<String, Wiring<'p>>,
    ) {
        if let Instruction::Per {
            tag,
            peripheral,
            resources,
        } = instruction
            && let Some(wiring) = self.wiring(peripheral, resources)
        {
            peripherals.insert(tag.value.clone(), wiring);
        }
    }

    fn wiring(&self, instance: &Word, words: &[Word]) -> Option<Wiring<'p>> {
        let (name, instance) = self.export.hardware.named_instance(&instance.value)?;
        let slots = instance.slots();
        if slots.len() != words.len() {
            return None;
        }
        let find = |((_, accepted), word): ((_, &'p [Resource]), &Word)| {
            accepted.iter().find(|r| r.is_named(&word.value))
        };
        Some(Wiring {
            name,
            instance,
            resources: slots.zip(words).map(find).collect::<Option<_>>()?,
        })
    }

    /// Checks the files by themselves and their `inc` lines against the output
    /// of the project.
    pub(super) fn check(
        &self,
        project: &LoadedProject,
        output: &OutputPaths,
        catalog: &Catalog,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let missing = self.missing_files(output);
        // The place of the output is taken by a file that includes the
        // defaults, as `main.nfnet` does, and by empty ones.
        let main = output.main();
        let text = if self.has_defaults() {
            format!("inc {DEFAULTS}\n")
        } else {
            String::new()
        };
        let mut device = Device::new(self);
        device.insert(main.clone(), text.into_bytes());
        for path in output.0.iter().skip(1) {
            device.insert(path.clone(), Vec::new());
        }
        let mut found = device.check(BOOT, catalog);
        let loads_main = device.loads(BOOT, &main);
        if loads_main == Some(false) && self.has_defaults() {
            found.extend(device.check(DEFAULTS, catalog));
        }
        found.retain(|finding| {
            let is_same = |other: &Diagnostic| {
                finding.path == other.path && finding.position == other.position
            };
            // A line that names a missing file has one error.
            finding.path != main && !(finding.code == IO && missing.iter().any(is_same))
        });

        if loads_main == Some(false) && missing.is_empty() {
            let headline = format!("Missing inc {main} in int/boot.nfnet");
            let place = project.project().content().output.directory.span;
            diagnostics.push(project.project().diagnostic(
                place,
                Severity::Warning,
                "output warning",
                headline,
            ));
        }
        // Every netlist has this stage, so no name of the project is at fault.
        if self.definition(Definition::Stage, "vars").is_some() {
            let place = project.project().content().catalog.path.span;
            let headline = "Duplicate stage vars".to_owned();
            diagnostics.push(project.project().error(place, STAGE, headline));
        }
        diagnostics.extend(missing);
        diagnostics.extend(found);
    }

    /// Reports the `inc` lines of files that neither the catalog nor the
    /// output has.
    fn missing_files(&self, output: &OutputPaths) -> Vec<Diagnostic> {
        let mut missing = Vec::new();
        for file in self.files() {
            let lines = LineIndex::new(&file.source.bytes);
            for instruction in file.instructions() {
                let Instruction::Inc { path } = instruction else {
                    continue;
                };
                let wanted = components(&path.value);
                let mut netlists = self.export.netlists();
                let is_known = netlists.any(|(name, _)| components(&device_path(name)) == wanted)
                    || output.0.iter().any(|path| components(path) == wanted);
                if !is_known {
                    missing.push(Diagnostic {
                        path: file.source.name.clone(),
                        position: lines.position(path.span.start),
                        severity: Severity::Error,
                        code: OUTPUT,
                        headline: format!(
                            "Missing file {}, included by {}",
                            nf_kdl::Shown(&path.value),
                            file.path
                        ),
                        detail: Detail::None,
                    });
                }
            }
        }
        missing
    }
}

/// Returns the path on the device of a netlist of `/int`.
fn device_path(name: &str) -> String {
    format!("/int/{name}")
}

/// Paths on the device of the netlists of a project, in the order of loading.
/// The first one is `main.nfnet`.
pub(super) struct OutputPaths(pub(super) Vec<String>);

impl OutputPaths {
    pub(super) fn main(&self) -> String {
        self.0.first().cloned().unwrap_or_default()
    }
}

/// Files of a device, by path.
pub(super) struct Device {
    files: BTreeMap<String, SourceFile>,
}

impl Device {
    /// Builds a device with the files of the catalog.
    pub(super) fn new(internal: &Internal<'_>) -> Self {
        let netlists = internal.export.netlists();
        Self {
            files: netlists
                .map(|(name, source)| (device_path(name), source.clone()))
                .collect(),
        }
    }

    /// Adds a file of the output. Its name in diagnostics is its path on the
    /// device.
    pub(super) fn insert(&mut self, path: String, bytes: Vec<u8>) {
        let name = path.clone();
        self.files.insert(path, SourceFile { name, bytes });
    }

    /// Checks a load that starts at the file `start`.
    pub(super) fn check(&self, start: &str, catalog: &Catalog) -> Vec<Diagnostic> {
        let start = self.files.get(start).cloned();
        let check = |start| netlist::check(start, &self.map(), Some(catalog));
        start.map(check).unwrap_or_default()
    }

    /// Loads the configuration that starts at the file `start`; `None` when
    /// the device does not have the file.
    pub(super) fn load(&self, start: &str) -> Option<Load> {
        let start = self.files.get(start).cloned();
        start.map(|start| netlist::load(start, &self.map()))
    }

    /// Returns whether a load that starts at `start` reaches the output file
    /// `path`; `None` when the load has errors.
    pub(super) fn loads(&self, start: &str, path: &str) -> Option<bool> {
        match self.load(start)? {
            Load::Complete(loaded) | Load::Stopped { loaded, .. } => {
                Some(loaded.files().iter().any(|file| file.name == path))
            }
            Load::Failed(_) => None,
        }
    }

    fn map(&self) -> PathMap<'_> {
        let mut map = PathMap::default();
        for path in self.files.keys() {
            let top = components(path).first().map(|top| format!("/{top}"));
            if let Some(top) = top.and_then(|top| DeviceDirectory::new(&top)) {
                let device = self;
                map.insert(top.clone(), Below { device, top });
            }
        }
        map
    }
}

/// Files of a [`Device`] below a top directory.
struct Below<'d> {
    device: &'d Device,
    top: DeviceDirectory,
}

impl Below<'_> {
    fn path(&self, path: &str) -> String {
        format!("{}/{path}", self.top.as_str())
    }
}

impl Files for Below<'_> {
    fn name(&self, path: &str) -> String {
        let path = self.path(path);
        match self.device.files.get(&path) {
            Some(file) => file.name.clone(),
            None => path,
        }
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let file = self.device.files.get(&self.path(path));
        file.map(|file| file.bytes.clone())
            .ok_or(ReadError::Missing)
    }
}
