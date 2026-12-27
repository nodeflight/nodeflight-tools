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

//! State of the workspace at one time.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use nf_core::catalog::{INDEX_FILE, Listing};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format};
use nf_core::netlist::{Files, ReadError};

use super::analysis::{Analysis, scenario_diagnostics};
use super::catalog::{CatalogSet, CatalogSource};
use super::document::Document;
use super::load::{LoadKey, LoadView};
use super::memo::{Memo, lock};
use super::path;
use super::project::{LibraryView, ProjectView, ScenarioView, Scope};
use super::scan::Scan;
use super::storage::{EntryKind, Storage};
use super::symbol::Occurrence;

/// Settings of the client.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Workspace folders.
    pub folders: Vec<String>,
    /// Exported catalog, or directory or file with descriptions, for the files
    /// without a project.
    pub catalog: Option<String>,
    /// Target of the peripherals, where no board names one.
    pub target: Option<String>,
}

/// Documents and settings of the workspace at one time, with everything that
/// was computed from them.
///
/// A snapshot does not change. A change of a document gives a new one, which
/// takes over what the change does not affect. Files on disk are read once per
/// snapshot, so that all of its results come from the same content.
pub struct Snapshot {
    storage: Arc<dyn Storage>,
    settings: Settings,
    open: BTreeMap<String, Arc<Document>>,
    scans: Arc<Memo<String, Arc<Scan>>>,
    cache: Arc<Cache>,
    documents: Memo<String, Result<Arc<Document>, ReadError>>,
    /// Results of `search_root`, by directory.
    roots: Memo<String, Option<String>>,
    views: Memo<String, Arc<ProjectView>>,
    covering: Memo<String, Arc<Vec<Arc<ProjectView>>>>,
    /// Projects as the scenarios of a file run them, by path of the file.
    scenarios: Memo<String, Arc<Vec<ScenarioView>>>,
    scenario_findings: Memo<String, Arc<Vec<Diagnostic>>>,
    analyses: Memo<String, Arc<Analysis>>,
    sources: Memo<String, Option<CatalogSource>>,
    catalogs: Memo<CatalogSource, Arc<CatalogSet>>,
    loads: Memo<LoadKey, Arc<LoadView>>,
    occurrences: Memo<String, Arc<Vec<Occurrence>>>,
}

/// Results of earlier snapshots. Each is used only with the bytes that it was
/// computed from.
#[derive(Default)]
struct Cache {
    documents: Mutex<BTreeMap<String, Arc<Document>>>,
    catalogs: Mutex<BTreeMap<CatalogSource, Arc<CatalogSet>>>,
}

impl Snapshot {
    /// Builds the state without open documents.
    pub fn new(storage: Arc<dyn Storage>, settings: Settings) -> Self {
        let folders = settings.folders.iter();
        let folders = folders.map(|folder| path::normalize(folder)).collect();
        let settings = Settings {
            folders,
            ..settings
        };
        Self::build(
            storage,
            settings,
            BTreeMap::new(),
            Arc::default(),
            Arc::default(),
        )
    }

    fn build(
        storage: Arc<dyn Storage>,
        settings: Settings,
        open: BTreeMap<String, Arc<Document>>,
        scans: Arc<Memo<String, Arc<Scan>>>,
        cache: Arc<Cache>,
    ) -> Self {
        Self {
            storage,
            settings,
            open,
            scans,
            cache,
            documents: Memo::default(),
            roots: Memo::default(),
            views: Memo::default(),
            covering: Memo::default(),
            scenarios: Memo::default(),
            scenario_findings: Memo::default(),
            analyses: Memo::default(),
            sources: Memo::default(),
            catalogs: Memo::default(),
            loads: Memo::default(),
            occurrences: Memo::default(),
        }
    }

    /// Returns the state after the editor opens or changes documents.
    pub fn with_texts<'t>(&self, texts: impl IntoIterator<Item = (&'t str, String)>) -> Self {
        let mut open = self.open.clone();
        for (path, text) in texts {
            let document = Document::new(path, text.into_bytes());
            open.insert(path.to_owned(), Arc::new(document));
        }
        self.with_open(open)
    }

    /// Returns the state after the editor closes a document: the file on disk
    /// counts again.
    pub fn without(&self, path: &str) -> Self {
        let mut open = self.open.clone();
        open.remove(path);
        self.with_open(open)
    }

    fn with_open(&self, open: BTreeMap<String, Arc<Document>>) -> Self {
        Self::build(
            Arc::clone(&self.storage),
            self.settings.clone(),
            open,
            Arc::clone(&self.scans),
            Arc::clone(&self.cache),
        )
    }

    /// Returns the state after files on disk or settings change.
    pub fn refreshed(&self, settings: Settings) -> Self {
        let mut result = Self::new(Arc::clone(&self.storage), settings);
        result.open.clone_from(&self.open);
        result.cache = Arc::clone(&self.cache);
        result
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Returns the open documents, sorted by path.
    pub fn open_documents(&self) -> impl Iterator<Item = &Arc<Document>> {
        self.open.values()
    }

    /// Returns the open document or the file on disk.
    pub fn document(&self, path: &str) -> Result<Arc<Document>, ReadError> {
        if let Some(document) = self.open.get(path) {
            return Ok(Arc::clone(document));
        }
        self.documents.get(&path.to_owned(), || {
            let bytes = self.storage.read(path)?;
            let mut known = lock(&self.cache.documents);
            if let Some(document) = known.get(path)
                && document.bytes() == bytes
            {
                return Ok(Arc::clone(document));
            }
            let document = Arc::new(Document::new(path, bytes));
            known.insert(path.to_owned(), Arc::clone(&document));
            Ok(document)
        })
    }

    /// Returns the names of the files in a directory, those that only the
    /// editor has included, sorted.
    pub fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let entries = self.storage.list(directory);
        let mut names: BTreeSet<String> = BTreeSet::new();
        for path in self.open.keys() {
            if path::parent(path) == Some(directory) {
                names.insert(path::name(path).to_owned());
            }
        }
        match entries {
            Ok(entries) => {
                let files = entries.into_iter().filter(|e| e.kind == EntryKind::File);
                names.extend(files.map(|entry| entry.name));
            }
            Err(error) if names.is_empty() => return Err(error),
            Err(_) => {}
        }
        Ok(names.into_iter().collect())
    }

    /// Returns the names of the directories in a directory, sorted.
    pub fn directories(&self, directory: &str) -> Vec<String> {
        let entries = self.storage.list(directory).unwrap_or_default();
        let entries = entries.into_iter();
        let directories = entries.filter(|entry| entry.kind != EntryKind::File);
        let mut names: Vec<String> = directories.map(|entry| entry.name).collect();
        names.sort();
        names
    }

    /// Returns whether a directory exists.
    pub fn has_directory(&self, directory: &str) -> bool {
        self.list(directory).is_ok()
    }

    /// Returns the files in and below a directory of the storage.
    pub fn tree(&self, root: &str) -> Tree<'_> {
        Tree {
            snapshot: self,
            root: root.to_owned(),
        }
    }

    /// Returns the workspace folder that contains `path`, the innermost one.
    pub fn folder(&self, path: &str) -> Option<&str> {
        let folders = self.settings.folders.iter().map(String::as_str);
        folders
            .filter(|folder| path::below(folder, path).is_some())
            .max_by_key(|folder| folder.len())
    }

    /// Returns the directory in which files that belong to `path` are
    /// searched: the innermost repository in the workspace folder, or the
    /// folder. A file outside of every folder has none.
    fn search_root(&self, path: &str) -> Option<String> {
        let directory = path::parent(path)?;
        self.roots.get(&directory.to_owned(), || {
            let folder = self.folder(path)?;
            let is_repository = |directory: &&str| {
                let entries = self.storage.list(directory).unwrap_or_default();
                entries.iter().any(|entry| entry.name == ".git")
            };
            let mut inside = path::ancestors(path)
                .take_while(|directory| path::below(folder, directory).is_some());
            Some(inside.find(is_repository).unwrap_or(folder).to_owned())
        })
    }

    /// Returns the files of the repository or workspace folder of `path`,
    /// sorted, without output and copies. Those that only the editor has are
    /// included.
    pub fn neighbours(&self, path: &str) -> Vec<String> {
        let Some(root) = self.search_root(path) else {
            return Vec::new();
        };
        let scan = self.scan(&root);
        let mut files: BTreeSet<String> = scan.files().iter().cloned().collect();
        let open = self.open.keys();
        files.extend(open.filter(|path| scan.covers(path)).cloned());
        files.into_iter().collect()
    }

    /// Returns the files that a search below `root` finds on disk.
    pub fn scan(&self, root: &str) -> Arc<Scan> {
        self.scans.get(&root.to_owned(), || {
            Arc::new(Scan::read(&*self.storage, root))
        })
    }

    /// Returns what the project file at `path` names.
    pub fn view(&self, path: &str) -> Arc<ProjectView> {
        self.views
            .get(&path.to_owned(), || Arc::new(ProjectView::read(self, path)))
    }

    /// Returns the projects that contain a file, the nearest one first.
    pub fn projects_of(&self, path: &str) -> Arc<Vec<Arc<ProjectView>>> {
        self.covering.get(&path.to_owned(), || {
            let is_project =
                |path: &str| FileKind::of_path(path) == Some(FileKind::Kdl(Format::Project));
            let mut projects: BTreeSet<String> = self.projects_above(path).collect();
            let neighbours = self.neighbours(path).into_iter();
            projects.extend(neighbours.filter(|path| is_project(path)));
            if let Some(FileKind::Kdl(
                Format::Graph | Format::Library | Format::Hardware | Format::Variables,
            )) = FileKind::of_path(path)
            {
                for root in self.outer_roots(path) {
                    let scan = self.scan(&root);
                    projects.extend(scan.files().iter().filter(|path| is_project(path)).cloned());
                }
                projects.extend(self.open.keys().filter(|path| is_project(path)).cloned());
            }
            let views = projects.iter().map(|project| self.view(project));
            let mut views: Vec<_> = views.filter(|view| view.contains(path)).collect();
            views.sort_by_key(|view| path::relative(&view.directory, path).split('/').count());
            Arc::new(views)
        })
    }

    /// Returns the scenario at `path`, or for a graph file the scenarios of the
    /// repository or workspace folder that list it, each with its project as the
    /// scenario runs it.
    pub fn scenarios_of(&self, path: &str) -> Arc<Vec<ScenarioView>> {
        self.scenarios.get(&path.to_owned(), || {
            let is_scenario =
                |path: &str| FileKind::of_path(path) == Some(FileKind::Kdl(Format::Scenario));
            let read = |path: &str| {
                let project = ProjectView::of_scenario(self, path)?;
                Some(ScenarioView {
                    path: path.to_owned(),
                    project: Arc::new(project),
                })
            };
            if is_scenario(path) {
                return Arc::new(read(path).into_iter().collect());
            }
            if FileKind::of_path(path) != Some(FileKind::Kdl(Format::Graph)) {
                return Arc::default();
            }
            let files = self.neighbours(path).into_iter();
            let scenarios = files.filter(|file| {
                let document = is_scenario(file)
                    .then(|| self.document(file).ok())
                    .flatten();
                document.is_some_and(|document| lists_graph(&document, path))
            });
            Arc::new(scenarios.filter_map(|file| read(&file)).collect())
        })
    }

    /// Returns the diagnostics of the scenario at `path`, with absolute paths.
    pub fn scenario_diagnostics(&self, path: &str) -> Arc<Vec<Diagnostic>> {
        self.scenario_findings.get(&path.to_owned(), || {
            Arc::new(scenario_diagnostics(self, path))
        })
    }

    /// Returns the directories beside the repository of `path` that can hold a
    /// project with a file there: the workspace folders, the repositories
    /// around `path`, of which it can be a submodule, and those of the open
    /// documents.
    fn outer_roots(&self, path: &str) -> BTreeSet<String> {
        let mut roots: BTreeSet<String> = self.settings.folders.iter().cloned().collect();
        let mut inner = self.search_root(path);
        while let Some(root) = inner {
            inner = self.search_root(&root);
            roots.insert(root);
        }
        roots.extend(self.open.keys().filter_map(|path| self.search_root(path)));
        roots
    }

    /// Returns what gives the names in a file their meaning: the projects that
    /// contain it, the nearest one first, else those of its scenarios, else the
    /// library that lists it.
    pub fn scopes_of(&self, path: &str) -> Vec<Scope> {
        let projects = self.projects_of(path);
        if !projects.is_empty() {
            return projects.iter().cloned().map(Scope::Project).collect();
        }
        let scenarios = self.scenarios_of(path);
        if !scenarios.is_empty() {
            let views = scenarios.iter().map(|view| Arc::clone(&view.project));
            return views.map(Scope::Project).collect();
        }
        let folder = self.folder(path).unwrap_or("/").to_owned();
        let directories =
            path::ancestors(path).take_while(|d| *d == folder || path::below(&folder, d).is_some());
        let mut libraries = directories.map(|d| LibraryView::read(self, d.to_owned()));
        let library = libraries.find(|library| library.files().any(|file| file == path));
        library
            .map(|library| Scope::Library(Arc::new(library)))
            .into_iter()
            .collect()
    }

    /// Returns the project files in the directories above `path`, innermost
    /// first, up to the workspace folder.
    pub fn projects_above(&self, path: &str) -> impl Iterator<Item = String> {
        let folder = self.folder(path).unwrap_or("/").to_owned();
        let directories = path::ancestors(path)
            .take_while(move |d| *d == folder || path::below(&folder, d).is_some());
        directories.flat_map(|directory| {
            let names = self.list(directory).unwrap_or_default().into_iter();
            let kind = Some(FileKind::Kdl(Format::Project));
            let names = names.filter(move |name| FileKind::of_path(name) == kind);
            names.map(move |name| path::join(directory, &name))
        })
    }

    /// Returns the project at `path` as the compiler sees it.
    pub fn analysis(&self, path: &str) -> Arc<Analysis> {
        self.analyses
            .get(&path.to_owned(), || Arc::new(Analysis::read(self, path)))
    }

    /// Returns the place of the catalog of a file.
    pub fn catalog_source(&self, path: &str) -> Option<CatalogSource> {
        self.sources
            .get(&path.to_owned(), || CatalogSource::find(self, path))
    }

    /// Returns the catalog of a file.
    pub fn catalog_of(&self, path: &str) -> Option<Arc<CatalogSet>> {
        Some(self.catalog(&self.catalog_source(path)?))
    }

    /// Returns the catalog that `source` names.
    pub fn catalog(&self, source: &CatalogSource) -> Arc<CatalogSet> {
        self.catalogs.get(source, || {
            let documents = source.documents(self);
            let known = lock(&self.cache.catalogs).get(source).cloned();
            if let Some(known) = known.filter(|known| known.is_of(&documents)) {
                return known;
            }
            let set = Arc::new(CatalogSet::read(self, source, documents));
            lock(&self.cache.catalogs).insert(source.clone(), Arc::clone(&set));
            set
        })
    }

    /// Returns the load of `key`.
    pub fn load(&self, key: &LoadKey) -> Arc<LoadView> {
        self.loads.get(key, || Arc::new(LoadView::read(self, key)))
    }

    /// Returns the names in a file and their places, sorted by place.
    pub fn occurrences(&self, path: &str) -> Arc<Vec<Occurrence>> {
        self.occurrences.get(&path.to_owned(), || {
            let document = self.document(path);
            Arc::new(document.map_or_else(
                |_| Vec::new(),
                |document| super::symbol::collect(self, &document),
            ))
        })
    }

    /// Returns whether a directory holds an exported catalog.
    pub fn is_export(&self, directory: &str) -> bool {
        let names = self.list(directory).unwrap_or_default();
        names.iter().any(|name| name == INDEX_FILE)
    }
}

/// Returns whether a scenario lists the graph file `graph`.
fn lists_graph(scenario: &Document, graph: &str) -> bool {
    let directory = path::parent(scenario.path()).unwrap_or("/");
    let mut nodes = scenario.nodes().iter();
    nodes.any(|node| {
        let path = node.args().nth(1).and_then(|path| path.value.as_text());
        node.name().value.as_str() == "graph"
            && path.is_some_and(|path| path::join(directory, &path) == graph)
    })
}

/// Files below a directory, with the text that the editor has.
pub struct Tree<'s> {
    snapshot: &'s Snapshot,
    root: String,
}

impl Files for Tree<'_> {
    fn name(&self, path: &str) -> String {
        path::join(&self.root, path)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let document = self.snapshot.document(&self.name(path))?;
        Ok(document.bytes().to_vec())
    }
}

impl Listing for Tree<'_> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.snapshot.list(&self.name(directory))
    }
}
