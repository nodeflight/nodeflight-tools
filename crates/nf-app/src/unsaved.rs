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

//! Difference between the saved files and the present state.

use nf_core::compile::WireTarget;
use nf_core::diagnostic::Diagnostic;
use nf_core::diff::{
    self, BlockChange, ContentEdit, Edit, GraphChange, GraphEntryChange, GraphVersion,
    HardwareChange, InportChange, LabelChange, LayoutChange, LibraryEntryChange, OutportChange,
    ParamChange, PeripheralChange, Placed, ProjectChange, ScheduleChange, StageChange,
    VariableChange, Versions,
};
use nf_core::model::{
    Graph, Hardware, HierarchicalName, Name, Project, ProjectPath, SourceFile, Variables,
    WireReference,
};

use crate::problem::{GraphItem, Site};
use crate::snapshot::Snapshot;

/// Own files with unsaved changes, each as it is in the storage and at present.
///
/// The comparison needs nothing of the workspace, so it can run in another thread.
#[derive(Debug, Clone)]
pub struct UnsavedFiles {
    /// State of the present texts; `None` while they do not load.
    pub(crate) snapshot: Option<Snapshot>,
    /// Both versions of the project file, which tells what the other files are.
    pub(crate) project: FileVersions,
    pub(crate) files: Vec<FileVersions>,
}

/// Contents of a file, `None` for no file.
#[derive(Debug, Clone)]
pub(crate) struct FileVersions {
    pub(crate) path: ProjectPath,
    pub(crate) saved: Option<Vec<u8>>,
    pub(crate) present: Option<Vec<u8>>,
}

/// Unsaved changes of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChanges {
    /// Project path.
    pub path: String,
    pub role: FileRole,
    /// Whether a save adds, removes or changes the file.
    pub edit: ContentEdit,
    pub content: ContentChanges,
}

/// What a file is for the project, in the order of the list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileRole {
    Project,
    Top,
    Hardware,
    Variables,
    /// Graph with the name that the project gives it.
    Graph(String),
}

/// Difference of the content of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentChanges {
    /// Changes of the meaning, then those of the layout of a graph. At least one.
    Items(Vec<ItemChange>),
    /// The text differs in its comments, its form or an order without a meaning.
    Text,
    /// A version has errors, so its items are not known.
    Invalid,
}

/// Change of an item, in the words of `nfutil diff`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemChange {
    pub text: String,
    pub site: ChangeSite,
}

/// Where the present state has what a change is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeSite {
    /// The change took it away.
    Removed,
    /// No graph and no panel has it, such as the name of the project.
    Unplaced,
    Present(ChangedItem),
}

/// Item of the present state that has changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangedItem {
    Site(Site),
    /// The stages of the project, whose panel shows all.
    Stages,
}

impl UnsavedFiles {
    /// Compares both versions of each file, the project file first.
    pub fn changes(&self) -> Vec<FileChanges> {
        let project = &self.project;
        let versions = [&project.saved, &project.present];
        let parsed = versions.map(|bytes| {
            let bytes = bytes.clone()?;
            let name = project.path.to_string();
            Project::parse(&SourceFile { name, bytes }).ok()
        });
        let mut changes: Vec<FileChanges> = Vec::new();
        for file in &self.files {
            let role = if file.path == project.path {
                Some(FileRole::Project)
            } else {
                // A file that the project no longer lists had its role before.
                let [saved, present] = parsed.each_ref().map(Option::as_ref);
                let role = |project: Option<&Project>| role(project?, &file.path);
                role(present).or_else(|| role(saved))
            };
            // Every own file is one that a version of the project lists.
            let Some(role) = role else { continue };
            let edit = match (&file.saved, &file.present) {
                (None, _) => ContentEdit::Added,
                (_, None) => ContentEdit::Removed,
                _ => ContentEdit::Changed,
            };
            changes.push(FileChanges {
                path: file.path.to_string(),
                content: match self.items(&role, file) {
                    Err(_) => ContentChanges::Invalid,
                    Ok(items) if items.is_empty() => ContentChanges::Text,
                    Ok(items) => ContentChanges::Items(items),
                },
                role,
                edit,
            });
        }
        changes.sort_by(|a, b| (&a.role, &a.path).cmp(&(&b.role, &b.path)));
        changes
    }

    fn items(
        &self,
        role: &FileRole,
        file: &FileVersions,
    ) -> Result<Vec<ItemChange>, Vec<Diagnostic>> {
        let path = file.path.as_str();
        Ok(match role {
            FileRole::Project => {
                let [old, new] = parse(file, Project::parse)?;
                let changes = diff::project(old.as_ref(), new.as_ref());
                let top = new.as_ref().map(|new| new.top.value.as_str());
                items(&changes, |change| project_site(change, top))
            }
            FileRole::Top | FileRole::Graph(_) => {
                let versions = parse(file, Graph::parse)?;
                let [old, new] = versions.map(|graph| graph.map(GraphVersion::from));
                let diff = diff::graph(old.as_ref(), new.as_ref());
                let site = |item: Option<GraphItem>| match item {
                    None => ChangeSite::Removed,
                    Some(item) => ChangeSite::item(path, item),
                };
                let meaning = diff.changes.iter().map(|change| ItemChange {
                    text: diff.line(change),
                    site: site(meant_item(change)),
                });
                let layout = diff.layout.iter().map(|change| ItemChange {
                    text: format!("layout {change}"),
                    site: site(drawn_item(change)),
                });
                meaning.chain(layout).collect()
            }
            FileRole::Hardware => {
                let [old, new] = parse(file, Hardware::parse)?;
                let changes = diff::hardware(old.as_ref(), new.as_ref());
                items(&changes, hardware_site)
            }
            FileRole::Variables => {
                let versions = parse(file, Variables::parse)?;
                let [old, new] = versions.each_ref().map(Vec::from_iter);
                items(&diff::variables(&old, &new), |change| {
                    self.value_site(change)
                })
            }
        })
    }

    fn value_site(&self, change: &VariableChange<'_>) -> ChangeSite {
        if let Edit::Removed(_) = change.edit {
            return ChangeSite::Removed;
        }
        // A value can exist without a param.
        let snapshot = self.snapshot.as_ref();
        let has_param = snapshot.is_some_and(|own| own.param_place(change.name).is_some());
        match HierarchicalName::new(change.name) {
            Some(name) if has_param => ChangeSite::Present(ChangedItem::Site(Site::Value(name))),
            _ => ChangeSite::Unplaced,
        }
    }
}

impl ChangeSite {
    fn item(graph: &str, item: GraphItem) -> Self {
        let graph = graph.to_owned();
        Self::Present(ChangedItem::Site(Site::Graph { graph, item }))
    }
}

/// Returns the name of an item, which the file gave.
fn owned(name: &str) -> Name {
    Name::new(name).expect("difference has names of items")
}

/// Returns what a file is for a project; `None` when the project does not list it.
fn role(project: &Project, path: &ProjectPath) -> Option<FileRole> {
    if project.top.value == *path {
        return Some(FileRole::Top);
    }
    if project.hardware.iter().any(|own| own.value == *path) {
        return Some(FileRole::Hardware);
    }
    if project.variables.iter().any(|own| own.value == *path) {
        return Some(FileRole::Variables);
    }
    let graph = project.graphs.iter().find(|own| own.path.value == *path)?;
    Some(FileRole::Graph(graph.name.value.to_string()))
}

fn parse<T>(
    file: &FileVersions,
    parse: fn(&SourceFile) -> Result<T, Vec<Diagnostic>>,
) -> Result<Versions<Option<T>>, Vec<Diagnostic>> {
    let read = |bytes: &Option<Vec<u8>>| {
        let source = bytes.clone().map(|bytes| SourceFile {
            name: file.path.to_string(),
            bytes,
        });
        source.as_ref().map(parse).transpose()
    };
    Ok([read(&file.saved)?, read(&file.present)?])
}

fn items<T: ToString>(changes: &[T], site: impl Fn(&T) -> ChangeSite) -> Vec<ItemChange> {
    let changes = changes.iter();
    changes
        .map(|change| ItemChange {
            text: change.to_string(),
            site: site(change),
        })
        .collect()
}

fn hardware_site(change: &HardwareChange<'_>) -> ChangeSite {
    let tag = match change {
        HardwareChange::Doc(ContentEdit::Removed) => return ChangeSite::Removed,
        HardwareChange::Doc(_) => return ChangeSite::Unplaced,
        HardwareChange::Peripheral { tag, change } => match change {
            PeripheralChange::Removed(_)
            | PeripheralChange::Slot {
                edit: Edit::Removed(_),
                ..
            } => return ChangeSite::Removed,
            PeripheralChange::Added(_)
            | PeripheralChange::Instance(_)
            | PeripheralChange::Slot { .. } => *tag,
        },
    };
    ChangeSite::Present(ChangedItem::Site(Site::Peripheral(owned(tag))))
}

/// Returns the site of a change of the project file. `top` is the path of the top graph.
fn project_site(change: &ProjectChange<'_>, top: Option<&str>) -> ChangeSite {
    let is_removed = match change {
        ProjectChange::Doc(edit) | ProjectChange::AiLock { edit, .. } => {
            *edit == ContentEdit::Removed
        }
        ProjectChange::Hardware(edit) => matches!(edit, Edit::Removed(_)),
        ProjectChange::Variables(edit) => matches!(edit, Edit::Removed(_)),
        ProjectChange::AiLevel { edit, .. } => matches!(edit, Edit::Removed(_)),
        ProjectChange::Library { change, .. } => matches!(change, LibraryEntryChange::Removed(_)),
        ProjectChange::Graph { name: _, change } => {
            let (GraphEntryChange::Added(path)
            | GraphEntryChange::Path(diff::Pair { new: path, .. })) = change
            else {
                return ChangeSite::Removed;
            };
            return ChangeSite::item(path, GraphItem::Graph);
        }
        ProjectChange::StageOrder(Edit::Removed(_)) => true,
        ProjectChange::StageOrder(_) => return ChangeSite::Present(ChangedItem::Stages),
        ProjectChange::Stage { name: _, change } => {
            return match (change, top) {
                (StageChange::Removed(_) | StageChange::BlockRemoved(_), _) => ChangeSite::Removed,
                (StageChange::BlockAdded(block), Some(top)) => {
                    ChangeSite::item(top, GraphItem::Block(owned(block)))
                }
                _ => ChangeSite::Present(ChangedItem::Stages),
            };
        }
        ProjectChange::Name(_)
        | ProjectChange::Catalog(_)
        | ProjectChange::Top(_)
        | ProjectChange::Output(_)
        | ProjectChange::AiDefault(_) => false,
    };
    if is_removed {
        ChangeSite::Removed
    } else {
        ChangeSite::Unplaced
    }
}

/// Returns the item of the present graph that a change of the meaning is about; `None`
/// when the change took it away.
fn meant_item(change: &GraphChange<'_>) -> Option<GraphItem> {
    let doc = |edit: &ContentEdit| *edit == ContentEdit::Removed;
    let (item, is_removed) = match change {
        GraphChange::Doc(edit) => (GraphItem::Graph, doc(edit)),
        GraphChange::Schedule { name, change } => {
            let is_removed = match change {
                ScheduleChange::Role(edit) => matches!(edit, Edit::Removed(_)),
                ScheduleChange::Doc(edit) => doc(edit),
            };
            (GraphItem::Schedule(owned(name)), is_removed)
        }
        GraphChange::Param { name, change } => {
            let is_removed = match change {
                ParamChange::Added(_) | ParamChange::Type(_) | ParamChange::Default(_) => false,
                ParamChange::Removed(_) => true,
                ParamChange::Quantity(edit) => matches!(edit, Edit::Removed(_)),
                ParamChange::Unit(edit) => matches!(edit, Edit::Removed(_)),
                ParamChange::Range(edit) => matches!(edit, Edit::Removed(_)),
                ParamChange::Doc(edit) => doc(edit),
            };
            (GraphItem::Param(owned(name)), is_removed)
        }
        GraphChange::Inport { name, change } => {
            let is_removed = match change {
                InportChange::Added(_) => false,
                InportChange::Removed(_) => true,
                InportChange::Quantity(edit) => matches!(edit, Edit::Removed(_)),
                InportChange::Doc(edit) => doc(edit),
            };
            (GraphItem::Inport(owned(name)), is_removed)
        }
        GraphChange::Outport { name, change } => {
            let is_removed = match change {
                OutportChange::Added(_) | OutportChange::Source(_) => false,
                OutportChange::Removed(_) => true,
                OutportChange::Doc(edit) => doc(edit),
            };
            (GraphItem::Outport(owned(name)), is_removed)
        }
        GraphChange::LabelDoc { name, edit } => (GraphItem::Label(owned(name)), doc(edit)),
        GraphChange::Block { name, change } => {
            let block = GraphItem::Block(owned(name));
            match change {
                BlockChange::Added(_) | BlockChange::Renamed { .. } | BlockChange::Kind(_) => {
                    (block, false)
                }
                BlockChange::Removed(_) => (block, true),
                BlockChange::Argument { edit, .. } => (block, matches!(edit, Edit::Removed(_))),
                BlockChange::Binding { edit, .. } => (block, matches!(edit, Edit::Removed(_))),
                BlockChange::Input { name: input, edit } => {
                    (input_item(name, input), matches!(edit, Edit::Removed(_)))
                }
                BlockChange::Doc(edit) => (block, doc(edit)),
            }
        }
    };
    (!is_removed).then_some(item)
}

/// Returns the item of the present graph that a change of the layout is about; `None`
/// when the change took it away.
fn drawn_item(change: &LayoutChange<'_>) -> Option<GraphItem> {
    let block = |name: &str| GraphItem::Block(owned(name));
    let (item, is_removed) = match change {
        LayoutChange::Position { item, .. } | LayoutChange::Orientation { item, .. } => {
            (placed_item(item), false)
        }
        LayoutChange::Size { block: name, edit } => (block(name), matches!(edit, Edit::Removed(_))),
        LayoutChange::Shown { block: name, edit } => {
            (block(name), matches!(edit, Edit::Removed(_)))
        }
        LayoutChange::InputSide { block, input, .. } | LayoutChange::Bends { block, input, .. } => {
            (input_item(block, input), false)
        }
        LayoutChange::OutputSide { block: name, .. } => (block(name), false),
        LayoutChange::Label { name, change } => {
            let is_removed = matches!(
                change,
                LabelChange::Removed(_)
                    | LabelChange::TagRemoved(_)
                    | LabelChange::Source(Edit::<&WireReference>::Removed(_))
            );
            let item = match change {
                LabelChange::TagAdded(tag) => GraphItem::Tag {
                    label: owned(name),
                    tag: owned(tag),
                },
                _ => GraphItem::Label(owned(name)),
            };
            (item, is_removed)
        }
        LayoutChange::Reference { target, .. } => {
            let item = match target {
                WireTarget::Input { block, input } => input_item(block, input),
                WireTarget::Outport(name) => GraphItem::Outport((*name).clone()),
            };
            (item, false)
        }
        LayoutChange::Note { text, edit } => match edit {
            Edit::Removed(_) => return None,
            Edit::Added(position) | Edit::Changed { new: position, .. } => {
                let (text, position) = ((*text).to_owned(), *position);
                (GraphItem::Note { text, position }, false)
            }
        },
    };
    (!is_removed).then_some(item)
}

fn placed_item(item: &Placed<'_>) -> GraphItem {
    match item {
        Placed::Inport(name) => GraphItem::Inport(owned(name)),
        Placed::Outport(name) => GraphItem::Outport(owned(name)),
        Placed::Label(name) => GraphItem::Label(owned(name)),
        Placed::Tag { label, tag } => GraphItem::Tag {
            label: owned(label),
            tag: owned(tag),
        },
        Placed::Block(name) => GraphItem::Block(owned(name)),
    }
}

fn input_item(block: &str, input: &str) -> GraphItem {
    GraphItem::Input {
        block: owned(block),
        input: owned(input),
    }
}
