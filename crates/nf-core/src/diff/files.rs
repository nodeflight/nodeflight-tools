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

//! Difference of the files other than graphs and netlists.

use std::collections::BTreeSet;

use super::{Constant, ContentEdit, Edit, Pair, by_name};
use crate::model::{
    Access, Ai, BuildId, Commit, DevicePath, FileDigest, GraphEntry, Hardware, InnerPath, Items,
    Library, LibraryEntry, LibraryRequirement, Manifest, Name, Named, Peripheral, Project,
    ProjectPath, Release, Requirement, Stage, Tool, VariableValue, Variables, Word,
};

/// Change of the value of a param.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableChange<'a> {
    pub name: &'a str,
    pub edit: Edit<Constant<'a>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HardwareChange<'a> {
    Doc(ContentEdit),
    Peripheral {
        tag: &'a str,
        change: PeripheralChange<'a>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralChange<'a> {
    Added(&'a Peripheral),
    Removed(&'a Peripheral),
    Instance(Pair<&'a Name>),
    /// Resource of a slot. A slot with `pin_none` or `dma_none` has none.
    Slot {
        slot: &'a str,
        edit: Edit<&'a Name>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryChange<'a> {
    Name(Edit<&'a Name>),
    Version(Edit<Release>),
    Doc(ContentEdit),
    /// Lowest accepted version of a library that this one uses.
    Requirement {
        library: &'a str,
        edit: Edit<Requirement>,
    },
    Graph {
        name: &'a str,
        change: GraphEntryChange<'a, InnerPath>,
    },
}

/// Change of a graph that a library or a project lists. `P` is the type of
/// its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphEntryChange<'a, P> {
    Added(&'a P),
    Removed(&'a P),
    Path(Pair<&'a P>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectChange<'a> {
    Name(Edit<&'a Name>),
    Doc(ContentEdit),
    Catalog(Edit<&'a ProjectPath>),
    Top(Edit<&'a ProjectPath>),
    Hardware(Edit<&'a ProjectPath>),
    /// Every variables file in the order in which they apply.
    Variables(Edit<Vec<&'a ProjectPath>>),
    Library {
        name: &'a str,
        change: LibraryEntryChange<'a>,
    },
    Graph {
        name: &'a str,
        change: GraphEntryChange<'a, ProjectPath>,
    },
    /// Directory on the device.
    Output(Edit<&'a DevicePath>),
    /// Every stage in the order of loading.
    StageOrder(Edit<Vec<&'a Name>>),
    Stage {
        name: &'a str,
        change: StageChange<'a>,
    },
    /// Access of AI clients to every file without a level.
    AiDefault(Pair<Access>),
    AiLevel {
        path: &'a str,
        edit: Edit<Access>,
    },
    AiLock {
        path: &'a str,
        edit: ContentEdit,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryEntryChange<'a> {
    Added(&'a LibraryEntry),
    Removed(&'a LibraryEntry),
    Path(Pair<&'a ProjectPath>),
    /// Lowest accepted version.
    Version(Pair<Requirement>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageChange<'a> {
    Added(&'a Stage),
    Removed(&'a Stage),
    /// The stage names a block that it did not.
    BlockAdded(&'a str),
    BlockRemoved(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestChange<'a> {
    Project(Edit<&'a Name>),
    Tool(Edit<&'a Tool>),
    Deployment(Edit<&'a Word>),
    Commit(Edit<&'a Commit>),
    BuildId(Edit<&'a BuildId>),
    ConfigDigest(ContentEdit),
    ParamDigest(ContentEdit),
    /// Netlist file.
    File {
        path: &'a str,
        edit: ContentEdit,
    },
    /// Input file.
    Source {
        path: &'a str,
        edit: ContentEdit,
    },
}

/// Compares the values of params. Each version is a list of files in the order
/// in which they apply: the last value of a param counts.
pub fn variables<'a>(old: &[&'a Variables], new: &[&'a Variables]) -> Vec<VariableChange<'a>> {
    // A later value replaces an earlier one of the same name.
    let old = old.iter().flat_map(|file| &file.values);
    let new = new.iter().flat_map(|file| &file.values);
    let mut changes = Vec::new();
    for (name, versions) in by_name(old, new) {
        let edit = versions.map(|value: &'a VariableValue| Constant::from(&value.value.value));
        let edit = edit.differing(Constant::is_same);
        changes.extend(edit.map(|edit| VariableChange { name, edit }));
    }
    changes
}

/// Compares two versions of a hardware file.
pub fn hardware<'a>(
    old: Option<&'a Hardware>,
    new: Option<&'a Hardware>,
) -> Vec<HardwareChange<'a>> {
    let doc = |file: Option<&'a Hardware>| file.and_then(|file| file.doc.as_ref());
    let doc = ContentEdit::of(doc(old), doc(new)).map(HardwareChange::Doc);
    let mut changes: Vec<_> = doc.into_iter().collect();
    let [old, new] = [old, new].map(|file| slice(file, |file| &file.peripherals));
    for (tag, versions) in by_name(old, new) {
        let mut add = |change| changes.push(HardwareChange::Peripheral { tag, change });
        match versions {
            Edit::Added(new) => add(PeripheralChange::Added(new)),
            Edit::Removed(old) => add(PeripheralChange::Removed(old)),
            Edit::Changed { old, new } => {
                let instance = Pair::of(&old.instance.value, &new.instance.value);
                let instance = instance.map(PeripheralChange::Instance);
                instance.into_iter().for_each(&mut add);
                for (slot, versions) in by_name(old.assigned(), new.assigned()) {
                    let edit = versions.map(|slot| &slot.resource.value);
                    let edit = edit.differing(|old, new| old == new);
                    let edit = edit.map(|edit| PeripheralChange::Slot { slot, edit });
                    edit.into_iter().for_each(&mut add);
                }
            }
        }
    }
    changes
}

/// Compares two versions of a library file.
pub fn library<'a>(old: Option<&'a Library>, new: Option<&'a Library>) -> Vec<LibraryChange<'a>> {
    let versions = [old, new];
    let [old_name, new_name] = versions.map(|file| file.map(|file| &file.name.value));
    let [old_version, new_version] = versions.map(|file| file.map(|file| file.version.value));
    let [old_doc, new_doc] = versions.map(|file| file.and_then(|file| file.doc.as_ref()));
    let name = Edit::of(old_name, new_name).map(LibraryChange::Name);
    let version = Edit::of(old_version, new_version).map(LibraryChange::Version);
    let doc = ContentEdit::of(old_doc, new_doc).map(LibraryChange::Doc);
    let mut changes: Vec<_> = [name, version, doc].into_iter().flatten().collect();
    let [old, new] = versions.map(|file| slice(file, |file| &file.libraries));
    for (library, versions) in by_name(old, new) {
        let edit = versions.map(|needed: &LibraryRequirement| needed.version.value);
        let edit = edit.differing(is_same_requirement);
        changes.extend(edit.map(|edit| LibraryChange::Requirement { library, edit }));
    }
    let graphs = graphs(versions.map(|file| slice(file, |file| &file.graphs)));
    let graphs = graphs.into_iter();
    changes.extend(graphs.map(|(name, change)| LibraryChange::Graph { name, change }));
    changes
}

/// Compares two versions of a project file, without the files that it names.
pub fn project<'a>(old: Option<&'a Project>, new: Option<&'a Project>) -> Vec<ProjectChange<'a>> {
    type Path<'a> = Option<&'a ProjectPath>;
    let versions = [old, new];
    let path = |get: fn(&Project) -> Path<'_>, change: fn(Edit<&'a ProjectPath>) -> _| {
        let [old, new] = versions.map(|file| file.and_then(get));
        Edit::of(old, new).map(change)
    };
    let [old_name, new_name] = versions.map(|file| file.map(|file| &file.name.value));
    let [old_doc, new_doc] = versions.map(|file| file.and_then(|file| file.doc.as_ref()));
    let [old_variables, new_variables] = versions.map(|file| {
        let paths = file.into_iter().flat_map(|file| &file.variables);
        let paths: Vec<_> = paths.map(|path| &path.value).collect();
        (!paths.is_empty()).then_some(paths)
    });
    let mut changes: Vec<_> = [
        Edit::of(old_name, new_name).map(ProjectChange::Name),
        ContentEdit::of(old_doc, new_doc).map(ProjectChange::Doc),
        path(
            |file| Some(&file.catalog.path.value),
            ProjectChange::Catalog,
        ),
        path(|file| Some(&file.top.value), ProjectChange::Top),
        path(
            |file| file.hardware.as_ref().map(|path| &path.value),
            ProjectChange::Hardware,
        ),
        Edit::of(old_variables, new_variables).map(ProjectChange::Variables),
    ]
    .into_iter()
    .flatten()
    .collect();

    let [old_libraries, new_libraries] = versions.map(|file| slice(file, |file| &file.libraries));
    for (name, versions) in by_name(old_libraries, new_libraries) {
        let mut add = |change| changes.push(ProjectChange::Library { name, change });
        match versions {
            Edit::Added(new) => add(LibraryEntryChange::Added(new)),
            Edit::Removed(old) => add(LibraryEntryChange::Removed(old)),
            Edit::Changed { old, new } => {
                let path = Pair::of(&old.path.value, &new.path.value);
                path.map(LibraryEntryChange::Path)
                    .into_iter()
                    .for_each(&mut add);
                let (old, new) = (old.version.value, new.version.value);
                if !is_same_requirement(&old, &new) {
                    add(LibraryEntryChange::Version(Pair { old, new }));
                }
            }
        }
    }
    let graphs = graphs(versions.map(|file| slice(file, |file| &file.graphs)));
    let graphs = graphs.into_iter();
    changes.extend(graphs.map(|(name, change)| ProjectChange::Graph { name, change }));

    let [old_output, new_output] =
        versions.map(|file| file.map(|file| &file.output.directory.value));
    changes.extend(Edit::of(old_output, new_output).map(ProjectChange::Output));
    stages(
        versions.map(|file| slice(file, |file| &file.output.stages)),
        &mut changes,
    );
    ai(
        versions.map(|file| file.and_then(|file| file.ai.as_ref())),
        &mut changes,
    );
    changes
}

fn stages<'a>([old, new]: [&'a [Stage]; 2], changes: &mut Vec<ProjectChange<'a>>) {
    // The lines below are sorted by name, so the order needs one of its own,
    // except between a single stage and none or another one.
    let order = |stages: &'a [Stage]| -> Option<Vec<&'a Name>> {
        let names = stages.iter().map(|stage| &stage.name.value);
        (!stages.is_empty()).then(|| names.collect())
    };
    if old.len().max(new.len()) > 1 {
        let order = Edit::of(order(old), order(new));
        changes.extend(order.map(ProjectChange::StageOrder));
    }
    for (name, versions) in by_name(old, new) {
        let mut add = |change| changes.push(ProjectChange::Stage { name, change });
        match versions {
            Edit::Added(new) => add(StageChange::Added(new)),
            Edit::Removed(old) => add(StageChange::Removed(old)),
            Edit::Changed { old, new } => {
                let [old, new] = [old, new].map(blocks);
                for block in old.union(&new) {
                    match (old.contains(block), new.contains(block)) {
                        (true, false) => add(StageChange::BlockRemoved(block)),
                        (false, true) => add(StageChange::BlockAdded(block)),
                        _ => {}
                    }
                }
            }
        }
    }
}

/// Returns the blocks that a stage names.
fn blocks(stage: &Stage) -> BTreeSet<&str> {
    let blocks = stage.include.iter().flat_map(|include| &include.blocks);
    blocks.map(|block| block.value.as_str()).collect()
}

fn ai<'a>(versions: [Option<&'a Ai>; 2], changes: &mut Vec<ProjectChange<'a>>) {
    // A project without the node gives no access.
    let [old, new] = versions.map(|ai| ai.map_or(Access::Off, |ai| ai.default));
    changes.extend(Pair::of(old, new).map(ProjectChange::AiDefault));
    let [old, new] = versions.map(|ai| slice(ai, |ai| &ai.levels));
    for (path, versions) in by_name(old, new) {
        let edit = versions.map(|level| level.access);
        let edit = edit.differing(|old, new| old == new);
        changes.extend(edit.map(|edit| ProjectChange::AiLevel { path, edit }));
    }
    let [old, new] = versions.map(|ai| slice(ai, |ai| &ai.locks));
    for (path, versions) in by_name(old, new) {
        let edit = content(versions.map(|lock| lock.sha256.value));
        changes.extend(edit.map(|edit| ProjectChange::AiLock { path, edit }));
    }
}

/// Compares two versions of a manifest.
pub fn manifest<'a>(
    old: Option<&'a Manifest>,
    new: Option<&'a Manifest>,
) -> Vec<ManifestChange<'a>> {
    macro_rules! edit {
        ($edit:ident, $get:expr) => {
            $edit::of(old.map($get), new.map($get))
        };
    }
    let mut changes: Vec<_> = [
        edit!(Edit, |file| &file.project).map(ManifestChange::Project),
        edit!(Edit, |file| &file.tool).map(ManifestChange::Tool),
        edit!(Edit, |file| &file.firmware.deployment).map(ManifestChange::Deployment),
        edit!(Edit, |file| &file.firmware.commit).map(ManifestChange::Commit),
        edit!(Edit, |file| &file.firmware.build_id).map(ManifestChange::BuildId),
        edit!(ContentEdit, |file| file.config_digest).map(ManifestChange::ConfigDigest),
        edit!(ContentEdit, |file| file.param_digest).map(ManifestChange::ParamDigest),
    ]
    .into_iter()
    .flatten()
    .collect();
    let old_files = old.into_iter().flat_map(|file| &file.files);
    let new_files = new.into_iter().flat_map(|file| &file.files);
    for (path, versions) in by_name(old_files, new_files) {
        let edit = content(versions.map(|file| file.sha256));
        changes.extend(edit.map(|edit| ManifestChange::File { path, edit }));
    }
    let old_sources = old.into_iter().flat_map(|file| &file.sources);
    let new_sources = new.into_iter().flat_map(|file| &file.sources);
    for (path, versions) in by_name(old_sources, new_sources) {
        let edit = content(versions.map(|file| file.sha256));
        changes.extend(edit.map(|edit| ManifestChange::Source { path, edit }));
    }
    changes
}

impl<P: AsRef<str>> Named for FileDigest<P> {
    fn name(&self) -> &str {
        self.path.as_ref()
    }
}

/// Drops the versions of an edit; `None` when they are equal.
fn content<T: PartialEq>(edit: Edit<T>) -> Option<ContentEdit> {
    match edit {
        Edit::Added(new) => ContentEdit::of(None, Some(new)),
        Edit::Removed(old) => ContentEdit::of(Some(old), None),
        Edit::Changed { old, new } => ContentEdit::of(Some(old), Some(new)),
    }
}

/// Returns the items of a file, none for a version without one.
fn slice<F, T>(file: Option<&F>, items: fn(&F) -> &Items<T>) -> &[T] {
    file.map_or(&[], |file| items(file).as_slice())
}

fn graphs<'a, P: PartialEq>(
    [old, new]: [&'a [GraphEntry<P>]; 2],
) -> Vec<(&'a str, GraphEntryChange<'a, P>)>
where
    GraphEntry<P>: Named,
{
    let mut changes = Vec::new();
    for (name, versions) in by_name(old, new) {
        let change = match versions.map(|graph| &graph.path.value) {
            Edit::Added(path) => Some(GraphEntryChange::Added(path)),
            Edit::Removed(path) => Some(GraphEntryChange::Removed(path)),
            Edit::Changed { old, new } => Pair::of(old, new).map(GraphEntryChange::Path),
        };
        changes.extend(change.map(|change| (name, change)));
    }
    changes
}

/// Returns whether two requirements accept the same versions: a third number
/// that is left out is 0.
fn is_same_requirement(old: &Requirement, new: &Requirement) -> bool {
    let numbers = |version: &Requirement| {
        let patch = version.patch.unwrap_or(0);
        (version.major, version.minor, patch)
    };
    numbers(old) == numbers(new)
}
