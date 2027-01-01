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

//! Open project.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_core::Shown;
use nf_core::catalog::Listing;
use nf_core::compile::{Compiled, compile};
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::model::{Access, LoadedProject, Name, Project, ProjectPath, SourceFile};
use nf_core::netlist::{Files, ReadError};

use crate::additions::{Additions, Confirmation, additions};
use crate::change::{Change, Direction};
use crate::command::Command;
use crate::edit::{self, LockError, Locked, Relock, own_files};
use crate::error::{ACCESS, BatchError, CONFLICT, Error, HISTORY, IO, PROJECT, RECOVERY, SAVE};
use crate::external::{Content, Dependency, Reads, Recorder, StorageChanges, known_names};
use crate::policy::{Origin, Policy};
use crate::problem::{Problem, Unplaced};
use crate::recovery::{self, Recovery, UnsavedFile, UnsavedText};
use crate::revision::{Basis, Revision, Revisions, StepId};
use crate::scenario::{ScenarioSearch, ScenarioUse};
use crate::snapshot::{Snapshot, Version};
use crate::storage::{ChangeError, Storage};
use crate::unsaved::{FileVersions, UnsavedFiles};
use crate::view::View;

/// Project with its present texts, its undo history, and the rules for AI
/// clients.
///
/// The project file and the files that it lists, other than libraries and the
/// catalog, are the own files of the project. Commands change own files only:
/// a library belongs to its own repository and can be in use by several
/// projects, also when its directory is below the one of the project.
///
/// The methods without an [`Origin`] are for the user. An AI client reads
/// through [`view`](Self::view).
#[derive(Debug, Clone)]
pub struct Workspace<S> {
    pub(crate) storage: S,
    /// Path of the project file.
    pub(crate) project: ProjectPath,
    /// Access that the user grants to AI clients at most; `None` for none.
    consent: Option<Access>,
    pub(crate) files: BTreeMap<ProjectPath, OpenFile>,
    pub(crate) state: State,
    version: Version,
    /// Inputs that are no own files, as of the last read.
    foreign: Reads,
    undo: Vec<Step>,
    /// Undone steps, the next one to redo last.
    redo: Vec<Step>,
}

/// Contents of an own file, `None` for no file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct OpenFile {
    /// Content in the storage as of the last read or write.
    saved: Option<Vec<u8>>,
    pub(crate) present: Option<Vec<u8>>,
}

/// Result of loading the present texts.
#[derive(Debug, Clone)]
pub(crate) enum State {
    Loaded(Arc<LoadedProject>),
    /// Errors of the texts, or of references between the files.
    Invalid(Vec<Diagnostic>),
}

/// Batch in the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    id: StepId,
    label: String,
    origin: Origin,
    cause: Cause,
    change: Change,
}

/// What a step came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cause {
    Commands {
        /// Names that the batch gives to blocks, labels and inports. An item that had one
        /// of them before is another one.
        names: BTreeSet<Name>,
        /// Stages that the batch renames, with the new name, or removes. A stage that
        /// went and came back in the batch is removed.
        stages: BTreeMap<Name, Option<Name>>,
    },
    /// Contents of the storage or of a recovery, which can replace any item.
    Texts,
}

/// Who applies a batch.
enum Author<'a> {
    Unconfirmed(Origin),
    /// The maker of a batch whose additions the user agrees to.
    Confirmed(Origin, &'a Confirmation),
}

impl Author<'_> {
    fn origin(&self) -> Origin {
        match self {
            Self::Unconfirmed(origin) | Self::Confirmed(origin, _) => *origin,
        }
    }

    fn has_confirmed(&self, additions: &Additions) -> bool {
        match self {
            Self::Unconfirmed(_) => false,
            Self::Confirmed(_, confirmation) => confirmation.covers(additions),
        }
    }
}

impl Cause {
    fn of(commands: &[Command], stages: BTreeMap<Name, Option<Name>>) -> Self {
        let names = commands.iter().filter_map(|command| match command {
            Command::AddBlock(block) => Some(&block.name),
            Command::CreateSubsystem { name, .. }
            | Command::AddInport { name, .. }
            | Command::AddOutport { name, .. } => Some(name),
            Command::RenameBlock { to, .. }
            | Command::RenameInport { to, .. }
            | Command::RenameOutport { to, .. }
            | Command::RenameLabel { to, .. } => Some(to),
            Command::AddLabel(label) => Some(&label.name),
            Command::WiresToLabel { name, .. } => Some(name),
            _ => None,
        });
        Self::Commands {
            names: names.cloned().collect(),
            stages,
        }
    }
}

impl Step {
    pub fn id(&self) -> StepId {
        self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    pub(crate) fn cause(&self) -> &Cause {
        &self.cause
    }

    /// Returns the contents of the changed files before the step. `after` has those
    /// after it.
    pub(crate) fn before(
        &self,
        after: &BTreeMap<ProjectPath, Option<Vec<u8>>>,
    ) -> Option<BTreeMap<ProjectPath, Option<Vec<u8>>>> {
        let read = |path: &ProjectPath| after.get(path)?.as_deref();
        self.change.applied(read, Direction::Backward)
    }

    /// Returns the paths of the files that the step changes.
    pub fn files(&self) -> impl Iterator<Item = &ProjectPath> {
        self.change.paths()
    }
}

/// Present texts of a project. The files that are no own files come from the
/// last load, as far as it had them, so that an edit does not mix two states
/// of a library.
pub(crate) struct Overlay<'a, S> {
    storage: &'a S,
    files: &'a BTreeMap<ProjectPath, OpenFile>,
    foreign: BTreeMap<&'a str, &'a SourceFile>,
    recorder: Recorder,
}

impl<'a, S> Overlay<'a, S> {
    pub(crate) fn new(
        storage: &'a S,
        files: &'a BTreeMap<ProjectPath, OpenFile>,
        base: Option<&'a LoadedProject>,
    ) -> Self {
        let known = base.into_iter().flat_map(LoadedProject::files);
        Self {
            storage,
            files,
            foreign: known.map(|file| (file.name.as_str(), file)).collect(),
            recorder: Recorder::default(),
        }
    }

    /// Returns what was read from the storage.
    fn into_reads(self) -> Reads {
        self.recorder.finish()
    }
}

impl<S: Storage> Files for Overlay<'_, S> {
    fn name(&self, path: &str) -> String {
        // Not the one of the storage, which can tell the directory.
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let own = self.files.iter().find(|(own, _)| own.as_str() == path);
        if let Some((_, file)) = own {
            return file.present.clone().ok_or(ReadError::Missing);
        }
        match self.foreign.get(path) {
            Some(file) => Ok(file.bytes.clone()),
            None => {
                let read = self.storage.read(path);
                self.recorder.file(path, &read);
                read
            }
        }
    }
}

impl<S: Storage> Listing for Overlay<'_, S> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let below = |path: &str| -> Option<String> {
            let name = path.strip_prefix(directory)?.strip_prefix('/')?;
            (!name.contains('/')).then(|| name.to_owned())
        };
        let known: Vec<String> = self.foreign.keys().filter_map(|path| below(path)).collect();
        if known.is_empty() {
            let listed = self.storage.list(directory);
            self.recorder.directory(directory, &listed);
            return listed;
        }
        Ok(known)
    }
}

/// Result of a batch that changed something, an undo or a redo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// Files with another content than before, sorted.
    pub files: Vec<ProjectPath>,
    /// Search for the scenarios with the old name of an item, since no scenario changes
    /// with a project. `None` without a rename, and for an undo, a redo and a reload.
    pub search: Option<ScenarioSearch>,
}

impl Applied {
    fn of(files: Vec<ProjectPath>) -> Self {
        Self {
            files,
            search: None,
        }
    }

    /// Runs the search, if there is one. It takes about a second in a directory with some
    /// ten thousand others.
    pub fn scenarios(&self, storage: &impl Storage) -> Vec<ScenarioUse> {
        let search = self.search.as_ref();
        search.map(|search| search.run(storage)).unwrap_or_default()
    }
}

impl<S: Storage> Workspace<S> {
    /// Opens the project file `name` of a storage. A project with errors
    /// opens, and [`diagnostics`](Self::diagnostics) reports them. Fails
    /// when the project file cannot be read.
    ///
    /// AI clients have no access until [`set_ai_consent`](Self::set_ai_consent).
    pub fn open(storage: S, name: &str) -> Result<Self, Error> {
        let error = || Error::new(IO, format!("Invalid project file name {}", Shown(name)));
        let project = ProjectPath::new(name).ok_or_else(error)?;
        if name.contains('/') {
            return Err(error());
        }
        let mut workspace = Self {
            storage,
            project,
            consent: None,
            files: BTreeMap::new(),
            state: State::Invalid(Vec::new()),
            version: Version::default(),
            foreign: Reads::default(),
            undo: Vec::new(),
            redo: Vec::new(),
        };
        workspace.files = workspace.read_files()?;
        workspace.refresh(false);
        Ok(workspace)
    }

    /// Sets the access that the user gives AI clients at most, `None` for no
    /// consent. With it, they read the whole project. They change a file when
    /// its level in the `ai` node allows that as well.
    pub fn set_ai_consent(&mut self, consent: Option<Access>) {
        self.consent = consent;
    }

    pub fn ai_consent(&self) -> Option<Access> {
        self.consent
    }

    /// Checks that the project lets AI clients change any of its files, with the consent
    /// `edit`, which this does not give. The error is the one that a change gets.
    pub fn check_ai_edits(&self) -> Result<(), Error> {
        let policy = self.client_policy(Access::Edit);
        policy.check_known()?;
        let paths = self.files.keys();
        let mut results = paths.map(|path| policy.check_edit(path, &self.storage));
        let first = results.next().unwrap_or(Ok(()));
        if results.any(|result| result.is_ok()) {
            return Ok(());
        }
        first
    }

    /// Returns the loaded project; `None` while a file has an error that
    /// hinders it. For the user only.
    pub fn loaded(&self) -> Option<&LoadedProject> {
        match &self.state {
            State::Loaded(project) => Some(project),
            State::Invalid(_) => None,
        }
    }

    /// Returns the number of the loaded state.
    pub fn version(&self) -> Version {
        self.version
    }

    /// Returns the loaded project with its version; `None` while a file has an
    /// error that hinders it. For the user only.
    pub fn snapshot(&self) -> Option<Snapshot> {
        match &self.state {
            State::Loaded(project) => Some(Snapshot::new(self.version, project.clone())),
            State::Invalid(_) => None,
        }
    }

    /// Returns the errors that hinder the load; empty for a loaded project. The
    /// compiler does not run.
    pub fn load_errors(&self) -> &[Diagnostic] {
        match &self.state {
            State::Loaded(_) => &[],
            State::Invalid(errors) => errors,
        }
    }

    /// Returns the errors that hinder the load with their items in `shown`, an earlier
    /// state of the workspace. A file that has another text by now gives none.
    pub fn load_problems(&self, shown: Option<&Snapshot>) -> Vec<Problem> {
        let errors = self.load_errors().iter().cloned();
        let Some(shown) = shown else {
            let problems = errors.map(|diagnostic| Problem {
                diagnostic,
                site: Err(Unplaced::Text),
            });
            return problems.collect();
        };
        shown.problems(errors, |path| {
            let mut files = self.files.iter();
            let file = files.find(|(own, _)| own.as_str() == path);
            let text = file.and_then(|(_, file)| file.present.as_deref());
            text.is_some_and(|text| shown.revision(path) == Some(Revision::of(text)))
        })
    }

    /// Returns the project for `origin` to read. Fails for an AI client without consent.
    pub fn view(&self, origin: Origin) -> Result<View<'_, S>, Error> {
        Ok(View::new(self, self.policy(origin)?))
    }

    /// Returns the diagnostics of the compiler, sorted.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        match &self.state {
            State::Loaded(project) => match compile(project) {
                Ok(compiled) => compiled.diagnostics,
                Err(diagnostics) => diagnostics,
            },
            State::Invalid(errors) => errors.clone(),
        }
    }

    /// Compiles the present texts.
    pub fn compile(&self) -> Result<Compiled, Vec<Diagnostic>> {
        match &self.state {
            State::Loaded(project) => compile(project),
            State::Invalid(errors) => Err(errors.clone()),
        }
    }

    /// Returns the steps that can be undone, the last one first.
    pub fn undo_steps(&self) -> impl Iterator<Item = &Step> {
        self.undo.iter().rev()
    }

    /// Returns the steps that can be redone, the next one first.
    pub fn redo_steps(&self) -> impl Iterator<Item = &Step> {
        self.redo.iter().rev()
    }

    /// Returns the own files whose content differs from the one in the
    /// storage, as of the last read or write.
    pub fn unsaved(&self) -> impl Iterator<Item = &ProjectPath> {
        let files = self.files.iter();
        let files = files.filter(|(_, file)| file.present != file.saved);
        files.map(|(path, _)| path)
    }

    /// Returns the files of [`unsaved`](Self::unsaved) with both contents, to compare them.
    /// For the user only.
    pub fn unsaved_files(&self) -> UnsavedFiles {
        let versions = |path: &ProjectPath| {
            let file = self.files.get(path).cloned().unwrap_or_default();
            FileVersions {
                path: path.clone(),
                saved: file.saved,
                present: file.present,
            }
        };
        UnsavedFiles {
            snapshot: self.snapshot(),
            project: versions(&self.project),
            files: self.unsaved().map(versions).collect(),
        }
    }

    /// Returns the storage with the files of the project.
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// Returns the own files whose content in the storage is no longer the one
    /// that the workspace has read or written.
    pub fn changed_in_storage(&self) -> Vec<ProjectPath> {
        let files = self.files.iter();
        let changed =
            files.filter(|(path, file)| self.stored(path).ok() != Some(file.saved.clone()));
        changed.map(|(path, _)| path.clone()).collect()
    }

    /// Returns the parts of the storage that the present state was read from,
    /// also when it does not load, for a watch.
    pub fn dependencies(&self) -> BTreeSet<Dependency> {
        let own = self.files.keys().map(ToString::to_string);
        let foreign = self.foreign.files.keys().cloned();
        let files = own.chain(foreign).map(Dependency::File);
        let directories = self.foreign.directories.keys().cloned();
        files
            .chain(directories.map(Dependency::Directory))
            .collect()
    }

    /// Compares the storage with the contents that the workspace has read or
    /// written.
    pub fn storage_changes(&self) -> StorageChanges {
        let own = self.files.iter().filter_map(|(path, file)| {
            let stored = Content::of(&self.storage.read(path));
            let known = Content::of_known(file.saved.as_deref());
            (stored != known).then(|| (path.clone(), stored))
        });
        let foreign = self.foreign.files.iter().filter_map(|(path, known)| {
            // A file that the project got since the load is an own file.
            if self.files.keys().any(|own| own.as_str() == path) {
                return None;
            }
            let stored = Content::of(&self.storage.read(path));
            (stored != *known).then(|| (path.clone(), stored))
        });
        let directories = self.foreign.directories.iter();
        let directories = directories.filter_map(|(path, known)| {
            let stored = known_names(self.storage.list(path));
            (stored != *known).then(|| (path.clone(), stored))
        });
        StorageChanges {
            own: own.collect(),
            foreign: foreign.collect(),
            directories: directories.collect(),
        }
    }

    /// Applies commands, all or none, as one step of the history. `label`
    /// describes the step to the user. A batch without effect adds no step.
    pub fn apply(
        &mut self,
        origin: Origin,
        label: &str,
        commands: &[Command],
    ) -> Result<Applied, BatchError> {
        self.apply_from(origin, label, commands, Basis::Partial(&Revisions::new()))
    }

    /// Applies commands as [`apply`](Self::apply) does, when the files of
    /// `basis` are those that its maker has read. Refuses a batch that adds a block of a
    /// module with a warning.
    pub fn apply_from(
        &mut self,
        origin: Origin,
        label: &str,
        commands: &[Command],
        basis: Basis<'_>,
    ) -> Result<Applied, BatchError> {
        self.apply_as(Author::Unconfirmed(origin), label, commands, basis)
    }

    /// Applies commands as [`apply_from`](Self::apply_from) does. The batch may add the
    /// blocks that the user has confirmed, also when `origin` is an AI client, whose levels
    /// count as before. When it adds others, or some of them only, it is refused with the
    /// present list.
    pub fn apply_confirmed(
        &mut self,
        origin: Origin,
        label: &str,
        commands: &[Command],
        basis: Basis<'_>,
        confirmation: &Confirmation,
    ) -> Result<Applied, BatchError> {
        let author = Author::Confirmed(origin, confirmation);
        self.apply_as(author, label, commands, basis)
    }

    fn apply_as(
        &mut self,
        author: Author<'_>,
        label: &str,
        commands: &[Command],
        basis: Basis<'_>,
    ) -> Result<Applied, BatchError> {
        let origin = author.origin();
        let policy = self.policy(origin)?;
        policy.check_known()?;
        let project = match &self.state {
            State::Loaded(project) => project,
            State::Invalid(errors) => return Err(invalid_project(errors).into()),
        };
        self.view(origin)?.check_revisions(basis.revisions())?;
        let present = Overlay::new(&self.storage, &self.files, Some(project));
        let result = edit::apply(project, &policy, &self.storage, &present, commands, basis)?;
        let after = Arc::new(result.project);
        let [old, new] = [project, &after].map(|p| Snapshot::new(self.version, p.clone()));
        if let Some(additions) = additions(&old, &new, commands)
            && !author.has_confirmed(&additions)
        {
            return Err(BatchError::Unconfirmed(additions));
        }
        let reads = present.into_reads();
        let texts = result
            .texts
            .into_iter()
            .map(|(path, text)| (path, Some(text)));
        let texts: BTreeMap<_, _> = texts.collect();
        let change = self.change_to(&texts);
        let mut applied = Applied::of(change.paths().cloned().collect());
        if !change.is_empty() {
            applied.search = ScenarioSearch::of(&self.project, commands, &self.files, &texts);
            self.set_present(texts);
            self.foreign.extend(reads);
            self.version.advance();
            self.state = State::Loaded(after);
            self.push(label, origin, Cause::of(commands, result.stages), change);
        }
        Ok(applied)
    }

    /// Writes the digests of the present contents into locks of the project file, and
    /// adds locks of the files `added`, all or none, as one step of the user. Returns
    /// these locks, sorted by path. Locks that stay as they are add no step.
    pub fn lock(
        &mut self,
        present: Relock<'_>,
        added: &[String],
    ) -> Result<Vec<Locked>, LockError> {
        let project = match &self.state {
            State::Loaded(project) => project,
            State::Invalid(errors) => return Err(invalid_project(errors).into()),
        };
        let result = edit::lock(project, present, added)?;
        let texts = BTreeMap::from([(result.project, Some(result.text))]);
        let change = self.change_to(&texts);
        if !change.is_empty() {
            self.set_present(texts);
            self.refresh(true);
            let cause = Cause::of(&[], BTreeMap::new());
            self.push("Lock", Origin::User, cause, change);
        }
        Ok(result.locks)
    }

    /// Takes back the last step. An AI client can take back its own steps
    /// only, while it may still change their files.
    pub fn undo(&mut self, origin: Origin) -> Result<Applied, Error> {
        self.step_back(origin, None)
    }

    /// Takes back the step `id`, which must be the last one.
    pub fn undo_step(&mut self, origin: Origin, id: StepId) -> Result<Applied, Error> {
        self.step_back(origin, Some(id))
    }

    fn step_back(&mut self, origin: Origin, id: Option<StepId>) -> Result<Applied, Error> {
        let applied = self.travel(origin, Direction::Backward, id)?;
        self.redo.extend(self.undo.pop());
        Ok(applied)
    }

    /// Applies the last undone step again, under the rules of
    /// [`undo`](Self::undo).
    pub fn redo(&mut self, origin: Origin) -> Result<Applied, Error> {
        self.step_forward(origin, None)
    }

    /// Applies the undone step `id` again, which must be the next one.
    pub fn redo_step(&mut self, origin: Origin, id: StepId) -> Result<Applied, Error> {
        self.step_forward(origin, Some(id))
    }

    fn step_forward(&mut self, origin: Origin, id: Option<StepId>) -> Result<Applied, Error> {
        let applied = self.travel(origin, Direction::Forward, id)?;
        self.undo.extend(self.redo.pop());
        Ok(applied)
    }

    /// Writes the changed files, each at once, and removes those that a step
    /// has removed. Returns their paths.
    ///
    /// Nothing is written when the content of one of them in the storage is
    /// not the one that the workspace knows. After an error of the storage, or a change
    /// by another program during the save, the files before it are written.
    pub fn save(&mut self, origin: Origin) -> Result<Vec<ProjectPath>, Error> {
        let policy = self.policy(origin)?;
        policy.check_known()?;
        let mut paths: Vec<ProjectPath> = self.unsaved().cloned().collect();
        for path in &paths {
            policy.check_edit(path, &self.storage)?;
            if self
                .files
                .get(path)
                .is_some_and(|file| file.saved.is_none())
            {
                policy.check_create(path, &self.storage)?;
            }
        }
        for path in &paths {
            let stored = self.stored(path)?;
            if self.files.get(path).map(|file| &file.saved) != Some(&stored) {
                return Err(changed_in_storage(path));
            }
        }
        // First new files, then those that can refer to them, then removals:
        // an interrupted save leaves no reference to a missing file.
        paths.sort_by_key(|path| match self.files.get(path) {
            Some(OpenFile { saved: None, .. }) => 0,
            Some(OpenFile {
                present: Some(_), ..
            }) => 1,
            _ => 2,
        });
        for path in &paths {
            let Some(file) = self.files.get_mut(path) else {
                continue;
            };
            // Another program can have changed a file since the check of all of them.
            let result = match (&file.saved, &file.present) {
                (None, Some(text)) => self.storage.create(path, text),
                (Some(old), Some(text)) => self.storage.replace(path, old, text),
                (Some(old), None) => self.storage.remove(path, old),
                (None, None) => Ok(()),
            };
            result.map_err(|error| match error {
                ChangeError::Changed => changed_in_storage(path),
                ChangeError::Io(error) => {
                    Error::new(IO, format!("Cannot write {path}, {}", error.kind()))
                }
            })?;
            file.saved.clone_from(&file.present);
        }
        self.files.retain(|_, file| *file != OpenFile::default());
        paths.sort();
        Ok(paths)
    }

    /// Reads every file again. The difference to the present texts, including
    /// unsaved changes that get lost, is a step of the user with the label
    /// `Reload`.
    pub fn reload(&mut self) -> Result<Applied, Error> {
        let files = self.read_files()?;
        let all = self.files.keys().chain(files.keys());
        let texts = all.map(|path| {
            let file = files.get(path);
            (path.clone(), file.and_then(|file| file.present.clone()))
        });
        let texts: BTreeMap<_, _> = texts.collect();
        let change = self.change_to(&texts);
        self.files = files;
        self.refresh(false);
        let applied = Applied::of(change.paths().cloned().collect());
        if !change.is_empty() {
            self.push("Reload", Origin::User, Cause::Texts, change);
        }
        Ok(applied)
    }

    /// Loads the changed files of the storage, which are `seen`.
    ///
    /// With an own file among them, this is [`reload`](Self::reload). Otherwise the
    /// own files keep their present texts, and the history has no new step.
    pub fn reload_from(&mut self, seen: &StorageChanges) -> Result<Applied, Error> {
        self.check_seen(seen)?;
        if seen.own.is_empty() {
            self.refresh(false);
            return Ok(Applied::of(Vec::new()));
        }
        self.reload()
    }

    /// Takes the changed contents of the storage, which are `seen`, as known
    /// without loading them. The present texts stay, and the next save overwrites
    /// the own files among the changed ones. A further change in the storage is a
    /// change again.
    pub fn keep_present(&mut self, seen: &StorageChanges) -> Result<(), Error> {
        self.check_seen(seen)?;
        let mut known = Vec::new();
        for (path, content) in &seen.own {
            let stored = self.stored(path)?;
            if Content::of_known(stored.as_deref()) != *content {
                return Err(changed_again());
            }
            known.push((path, stored));
        }
        for (path, stored) in known {
            self.files.entry(path.clone()).or_default().saved = stored;
        }
        self.files.retain(|_, file| *file != OpenFile::default());
        self.foreign.extend(Reads {
            files: seen.foreign.clone(),
            directories: seen.directories.clone(),
        });
        Ok(())
    }

    fn check_seen(&self, seen: &StorageChanges) -> Result<(), Error> {
        if self.storage_changes() == *seen {
            Ok(())
        } else {
            Err(changed_again())
        }
    }

    /// Returns the unsaved texts; `None` when there are none.
    pub fn recovery(&self) -> Option<Recovery> {
        let files = self.files.iter();
        let files = files.filter(|(_, file)| file.present != file.saved);
        let files = files.map(|(path, file)| {
            let file = UnsavedFile {
                base: recovery::digest(file.saved.as_deref()),
                text: UnsavedText::of(file.present.as_deref()),
            };
            (path.to_string(), file)
        });
        let files: BTreeMap<_, _> = files.collect();
        (!files.is_empty()).then_some(Recovery { files })
    }

    /// Returns whether the present texts are those of `recovery`.
    pub fn has_texts(&self, recovery: &Recovery) -> bool {
        recovery.files.iter().all(|(path, file)| {
            let mut own = self.files.iter().filter(|(own, _)| own.as_str() == *path);
            let present = own.next().and_then(|(_, own)| own.present.as_deref());
            present == file.text.bytes().as_deref()
        })
    }

    /// Returns the files of `recovery` whose last known content in the storage is
    /// not the one that their unsaved texts started from, sorted.
    pub fn changed_since<'r>(&self, recovery: &'r Recovery) -> Vec<&'r str> {
        let files = recovery.files.iter().filter(|(path, file)| {
            let mut own = self.files.iter().filter(|(own, _)| own.as_str() == *path);
            let saved = own.next().and_then(|(_, own)| own.saved.as_deref());
            recovery::digest(saved) != file.base
        });
        files.map(|(path, _)| path.as_str()).collect()
    }

    /// Makes the texts of `recovery` the present ones, as a step of the user with
    /// the label `Restore`. Texts that are present already add no step.
    pub fn restore(&mut self, recovery: &Recovery) -> Result<Applied, Error> {
        let mut texts = BTreeMap::new();
        for (path, file) in &recovery.files {
            let Some(own) = recovery::path(path) else {
                let headline = format!("Invalid path {} of unsaved file", Shown(path));
                return Err(Error::new(RECOVERY, headline));
            };
            texts.insert(own, file.text.bytes());
        }
        let change = self.change_to(&texts);
        let applied = Applied::of(change.paths().cloned().collect());
        if !change.is_empty() {
            self.set_present(texts);
            self.refresh(true);
            self.push("Restore", Origin::User, Cause::Texts, change);
        }
        Ok(applied)
    }

    /// Returns the rules for `origin`. Fails without access.
    fn policy(&self, origin: Origin) -> Result<Policy, Error> {
        if origin == Origin::User {
            return Ok(Policy::Unrestricted);
        }
        let Some(consent) = self.consent else {
            let headline = "Cannot access project, access off";
            return Err(Error::new(ACCESS, headline.to_owned()));
        };
        Ok(self.client_policy(consent))
    }

    /// Returns the rules for an AI client with a consent.
    fn client_policy(&self, consent: Access) -> Policy {
        let client = |project| Policy::of_client(project, consent, &self.storage);
        match &self.state {
            State::Loaded(project) => client(Some(project.project().content())),
            State::Invalid(_) => client(self.parsed_project().as_ref()),
        }
    }

    fn project_file(&self) -> SourceFile {
        let present = self.present(&self.project).unwrap_or_default();
        SourceFile {
            name: self.project.to_string(),
            bytes: present.to_vec(),
        }
    }

    fn parsed_project(&self) -> Option<Project> {
        Project::parse(&self.project_file()).ok()
    }

    pub(crate) fn present(&self, path: &ProjectPath) -> Option<&[u8]> {
        self.files.get(path)?.present.as_deref()
    }

    pub(crate) fn present_texts(&self) -> BTreeMap<ProjectPath, Option<Vec<u8>>> {
        let files = self.files.iter();
        files
            .map(|(path, file)| (path.clone(), file.present.clone()))
            .collect()
    }

    /// Reads a file of the storage, `None` when there is none.
    fn stored(&self, path: &ProjectPath) -> Result<Option<Vec<u8>>, Error> {
        match self.storage.read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ReadError::Missing) => Ok(None),
            Err(ReadError::Unreadable) => Err(Error::new(IO, format!("Cannot read {path}"))),
        }
    }

    /// Reads the own files. One that is missing or unreadable is left out,
    /// and an error of the load names it.
    fn read_files(&self) -> Result<BTreeMap<ProjectPath, OpenFile>, Error> {
        let read = |bytes: Vec<u8>| OpenFile {
            saved: Some(bytes.clone()),
            present: Some(bytes),
        };
        let project = &self.project;
        let missing = || Error::new(IO, format!("Missing file {project}"));
        let bytes = self.stored(project)?.ok_or_else(missing)?;
        let source = SourceFile {
            name: project.to_string(),
            bytes: bytes.clone(),
        };
        let mut files = BTreeMap::from([(project.clone(), read(bytes))]);
        if let Ok(content) = Project::parse(&source) {
            for (path, _) in own_files(&content) {
                if let Ok(Some(bytes)) = self.stored(path) {
                    files.insert(path.clone(), read(bytes));
                }
            }
        }
        Ok(files)
    }

    /// Loads the present texts, with the libraries and the catalog of the last
    /// load when `keeps_foreign`.
    fn refresh(&mut self, keeps_foreign: bool) {
        let base = match &self.state {
            State::Loaded(project) if keeps_foreign => Some(&**project),
            _ => None,
        };
        let files = Overlay::new(&self.storage, &self.files, base);
        let state = match LoadedProject::load(self.project_file(), &files) {
            Ok(project) => State::Loaded(Arc::new(project)),
            Err(errors) => State::Invalid(errors),
        };
        let reads = files.into_reads();
        if base.is_some() {
            self.foreign.extend(reads);
        } else {
            self.foreign = reads;
        }
        self.version.advance();
        self.state = state;
    }

    fn change_to(&self, texts: &BTreeMap<ProjectPath, Option<Vec<u8>>>) -> Change {
        Change::between(
            texts
                .iter()
                .map(|(path, text)| (path, self.present(path), text.as_deref())),
        )
    }

    fn set_present(&mut self, texts: BTreeMap<ProjectPath, Option<Vec<u8>>>) {
        for (path, text) in texts {
            self.files.entry(path).or_default().present = text;
        }
        self.files.retain(|_, file| *file != OpenFile::default());
    }

    fn push(&mut self, label: &str, origin: Origin, cause: Cause, change: Change) {
        self.redo.clear();
        // The step before it tells two equal changes apart.
        let before = self.undo.last();
        let before = before.map(|step| step.id.to_string());
        let before = before.unwrap_or_default();
        let mut identity = format!("{before} {label}\0").into_bytes();
        identity.extend(change.to_bytes());
        let id = StepId::of(identity);
        self.undo.push(Step {
            id,
            label: label.to_owned(),
            origin,
            cause,
            change,
        });
    }

    /// Applies the next step in a direction, without moving it. Refuses
    /// another one than `id`.
    fn travel(
        &mut self,
        origin: Origin,
        direction: Direction,
        id: Option<StepId>,
    ) -> Result<Applied, Error> {
        let policy = self.policy(origin)?;
        policy.check_known()?;
        let (steps, word) = match direction {
            Direction::Backward => (&self.undo, "undo"),
            Direction::Forward => (&self.redo, "redo"),
        };
        let error = |headline| Err(Error::new(HISTORY, headline));
        if let Some(id) = id {
            let is_known = |step: &Step| origin == Origin::User || step.origin == origin;
            let place = steps.iter().rposition(|s| s.id == id && is_known(s));
            match place {
                None => return error(format!("Unknown step {id} to {word}")),
                Some(place) if place + 1 != steps.len() => {
                    return error(format!("Cannot {word} step {id}, other step first"));
                }
                Some(_) => {}
            }
        }
        let Some(step) = steps.last() else {
            return error(format!("Missing step to {word}"));
        };
        if origin == Origin::Ai && step.origin != Origin::Ai {
            return error(format!("Cannot {word} step of user"));
        }
        for path in step.change.paths() {
            policy.check_edit(path, &self.storage)?;
            if step.change.creates(path, direction) {
                policy.check_create(path, &self.storage)?;
            }
        }
        let files = step.change.paths().cloned().collect();
        let texts = step.change.applied(|path| self.present(path), direction);
        let Some(texts) = texts else {
            // Every change of a text is a step, so the texts fit.
            return error(format!("Cannot {word} step, changed files"));
        };
        self.set_present(texts);
        self.refresh(true);
        Ok(Applied::of(files))
    }
}

fn changed_in_storage(path: &ProjectPath) -> Error {
    Error::new(SAVE, format!("Cannot save {path}, changed in storage"))
}

/// Builds the error of a choice that was made for other contents.
fn changed_again() -> Error {
    let headline = "Cannot apply choice, files changed again";
    Error::new(CONFLICT, headline.to_owned())
}

/// Builds the error of an edit of a project that does not load.
fn invalid_project(errors: &[Diagnostic]) -> Error {
    let mut errors = errors.iter();
    let error = errors.find(|error| error.severity == Severity::Error);
    match error {
        Some(error) => {
            let Diagnostic { path, headline, .. } = error;
            let headline = format!("Cannot edit project with errors, {headline} in {path}");
            Error::new(PROJECT, headline)
        }
        None => Error::new(PROJECT, "Cannot edit project with errors".to_owned()),
    }
}
