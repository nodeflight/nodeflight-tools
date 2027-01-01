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

//! Open project with everything that belongs to it.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nf_app::command::Command;
use nf_app::{
    Basis, BatchError, Confirmation, Dependency, Error, GraphOwner, Origin, PastedCut, Problem,
    ProjectScenarios, Recovery, RestoredCut, Scope, Snapshot, Step, StepId, StorageChanges,
    Version, Workspace,
};
use nf_core::compile::{Computed, Signals};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::FileKind;
use nf_core::model::Graph;
use nf_core::netlist::Directory;
use nf_device::build::Build;
use nf_diagram::{Edit, Mode, Picture};
use nf_mcp::{Held, Sight};
use nf_watch::{Status, Target, Watch};

use crate::analyst::{Analysed, Analyst};
use crate::builds::NewerBuild;
use crate::changes::{Changes, Comparison};
use crate::claim::Lease;
use crate::client::{self, ClientAccess, EditAnswer, Inquiry, Level, Project, Proposal};
use crate::consent::Consent;
use crate::host::{Host, Wake};
use crate::kept::{KeepError, Kept, LeftTexts, ProjectKey};
use crate::picture::DueShot;
use crate::renames::{Renamed, Searches};

/// Time between a change and the recovery file that has it, in seconds.
const BACKUP_DELAY: f64 = 3.0;

/// Open project.
pub struct Document {
    /// Absolute path of the project file.
    path: PathBuf,
    /// Keeps other editors away for as long as the document lives.
    lease: Lease,
    directory: PathBuf,
    /// AI clients read the same state, which a change replaces by a copy then.
    workspace: Arc<Project>,
    /// Ends with the document.
    client: ClientAccess,
    wake: Wake,
    /// Last state that loaded.
    shown: Option<Snapshot>,
    /// Findings that keep the present texts from loading.
    load_problems: Vec<Problem>,
    /// Last result of the compiler, which can belong to an earlier state.
    analysis: Option<Analysed>,
    analyst: Analyst,
    marks: Marks,
    newer_build: Option<NewerBuild>,
    comparison: Comparison,
    searches: Searches,
    watcher: Box<dyn Watch>,
    disk: Disk,
    backup: Backup,
    pictures: HashMap<String, CachedPicture>,
}

/// What is known about changes by others.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Disk {
    Unchanged,
    /// The user has not answered.
    Changed(StorageChanges),
    /// The user has put the answer off. A save or a further change asks again.
    PutOff(StorageChanges),
}

/// State of the recovery file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Backup {
    /// The file has the present unsaved texts, or there are none.
    Current,
    /// The file gets the present texts at this time of the window.
    Due(f64),
    /// The user has not chosen what happens with the texts of an earlier run,
    /// which the file has.
    Held,
}

/// What a connected device adds to the marks of the blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// Finding about an item of the project, beside those of the compiler.
    pub problem: Option<Problem>,
    /// Blocks and values that are other ones on the device.
    pub notes: Vec<Problem>,
}

struct CachedPicture {
    /// States of the texts and of the values of the compiler.
    versions: (Version, Option<Version>),
    place: Place,
    picture: Arc<Picture>,
}

/// Instances of a graph whose values its picture shows, as in a [`Scope`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Project path of the graph that a tab began with.
    pub root: String,
    /// Names of the blocks from there on, joined by `/`.
    pub instance: String,
}

/// Graph as the window shows it.
#[derive(Clone)]
pub struct ShownGraph {
    pub picture: Arc<Picture>,
    pub access: Access,
}

/// What the user may do with a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Edit,
    /// The graph belongs to a library.
    Library,
    /// The present texts do not load, and the picture shows an earlier state.
    Outdated,
}

impl Access {
    pub fn mode(self) -> Mode {
        match self {
            Self::Edit => Mode::Edit,
            Self::Library | Self::Outdated => Mode::ReadOnly,
        }
    }
}

/// Reason why a project does not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The path does not name a file, or has characters that are no Unicode text.
    Path(PathBuf),
    Project(Error),
}

/// Returns a step with its label for the user, who has to know which steps are of an AI
/// client.
fn described(step: &Step) -> (StepId, String) {
    let label = match step.origin() {
        Origin::User => step.label().to_owned(),
        Origin::Ai => format!("{} (AI client)", step.label()),
    };
    (step.id(), label)
}

/// Returns whether the picture of a graph depends on the [`Place`].
fn has_values(graph: &Graph) -> bool {
    graph.blocks.iter().any(|block| !block.shown.is_empty())
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => write!(f, "[path error]: Invalid path {}", path.display()),
            Self::Project(error) => error.fmt(f),
        }
    }
}

/// Files that others have changed, and what the user is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question<'a> {
    /// A reload loses nothing.
    Offer(&'a StorageChanges),
    /// The own files among the changed ones have unsaved changes beside them.
    Conflict(&'a StorageChanges),
}

/// Findings of the compiler.
pub struct Problems<'a> {
    /// The list is the one of the present texts.
    pub is_current: bool,
    /// Shown state of the project that has the sites of the findings. `None` while they
    /// belong to an earlier state.
    pub version: Option<Version>,
    /// Errors, warnings and infos, in this order.
    pub list: &'a [Problem],
}

/// Output of the compiler for the present state of the project.
pub enum Compiled<'a> {
    /// The compiler runs. The output of an earlier state is there when that had one.
    Checking(Option<&'a Arc<Build>>),
    /// There is none, since the project has errors.
    Errors,
    /// The files do not belong together, for these reasons.
    Invalid(&'a [String]),
    Built(&'a Arc<Build>),
}

/// Reason why a save does not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Others have changed own files, which waits for a choice.
    Conflict,
    Failed(Error),
}

impl Document {
    /// Opens the project file at `path`, which `lease` is for. The texts of an earlier
    /// run are returned beside it, and the document writes none until
    /// [`restore`](Self::restore) or [`discard_left`](Self::discard_left).
    pub fn open(
        host: &dyn Host,
        kept: &Kept,
        path: &Path,
        lease: Lease,
        wake: Wake,
    ) -> Result<(Self, LeftTexts), OpenError> {
        let error = || OpenError::Path(path.to_owned());
        let path = std::path::absolute(path).map_err(|_| error())?;
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or_else(error)?;
        let directory = path.parent().ok_or_else(error)?.to_owned();
        let workspace = Workspace::open(Directory(directory.clone()), name);
        let workspace = workspace.map_err(OpenError::Project)?;
        let left = match kept.left_texts(lease.key()) {
            // The texts have reached the files.
            LeftTexts::Found(texts) if workspace.has_texts(&texts) => LeftTexts::None,
            left => left,
        };
        let backup = match left {
            LeftTexts::Found(_) => Backup::Held,
            LeftTexts::None | LeftTexts::Damaged(_) => Backup::Current,
        };
        let mut document = Self {
            directory,
            workspace: Arc::new(workspace),
            client: ClientAccess::Off,
            wake: wake.clone(),
            shown: None,
            load_problems: Vec::new(),
            analysis: None,
            analyst: Analyst::new(wake.clone()),
            marks: Marks::default(),
            newer_build: None,
            comparison: Comparison::new(wake.clone()),
            searches: Searches::new(wake.clone()),
            watcher: host.watcher(wake),
            disk: Disk::Unchanged,
            backup,
            pictures: HashMap::new(),
            path,
            lease,
        };
        document.follow();
        Ok((document, left))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the directory of the project file.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Returns the version of the present texts, also when these do not load.
    pub fn version(&self) -> Version {
        self.workspace.version()
    }

    /// Returns the access to the scenarios with the present texts.
    pub fn scenarios(&self) -> ProjectScenarios {
        self.workspace.project_scenarios()
    }

    pub fn key(&self) -> &ProjectKey {
        self.lease.key()
    }

    /// Returns whether `path` leads to the project file.
    pub fn is_at(&self, path: &Path) -> bool {
        self.path == path || ProjectKey::of(path) == *self.key()
    }

    /// Returns the name of the project file without suffix.
    pub fn name(&self) -> String {
        let stem = self.path.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }

    /// Returns the last state that loaded; `None` when none has.
    pub fn shown(&self) -> Option<&Snapshot> {
        self.shown.as_ref()
    }

    /// Returns whether the present texts load, so that commands apply to them.
    pub fn is_editable(&self) -> bool {
        self.workspace.load_errors().is_empty()
    }

    /// Returns the paths of the own files with unsaved changes.
    pub fn unsaved(&self) -> Vec<String> {
        self.workspace.unsaved().map(ToString::to_string).collect()
    }

    /// Returns the differences between the saved files and the present texts, as far as
    /// they are known.
    pub fn changes(&mut self) -> Changes {
        let workspace = &*self.workspace;
        self.comparison.changes(|| workspace.unsaved_files())
    }

    /// Returns the step that an undo takes back, with its label.
    pub fn undo_step(&self) -> Option<(StepId, String)> {
        self.workspace.undo_steps().next().map(described)
    }

    /// Returns the steps that can be undone, the last one first.
    pub fn undo_steps(&self) -> impl Iterator<Item = StepId> {
        self.workspace.undo_steps().map(Step::id)
    }

    /// Returns the step that a redo applies again, with its label.
    pub fn redo_step(&self) -> Option<(StepId, String)> {
        self.workspace.redo_steps().next().map(described)
    }

    /// Returns the values of the last result of the compiler, which can belong to an
    /// earlier state.
    pub fn computed(&self) -> Option<&Computed> {
        self.analysis.as_ref().map(|own| &own.findings.computed)
    }

    /// Returns the sources of the wires in the last result of the compiler, as
    /// [`computed`](Self::computed) does. `None` for a project with errors.
    pub fn signals(&self) -> Option<&Signals> {
        self.analysis.as_ref()?.signals()
    }

    /// Returns the findings for the present texts, or those of an earlier state
    /// while the compiler runs.
    pub fn problems(&self) -> Problems<'_> {
        let shown = self.shown.as_ref().map(Snapshot::version);
        if !self.load_problems.is_empty() {
            return Problems {
                is_current: true,
                version: shown,
                list: &self.load_problems,
            };
        }
        let analysis = self.analysis.as_ref().map(|own| &own.findings);
        Problems {
            is_current: analysis.is_some_and(|a| a.version == self.workspace.version()),
            version: shown.filter(|shown| analysis.is_some_and(|a| a.version == *shown)),
            list: analysis.map_or(&[], |analysis| &analysis.problems),
        }
    }

    /// Looks in the output directory `builds` of the firmware for a newer build than the
    /// catalog. The files are those on the disk.
    pub fn look_for_build(&mut self, builds: Option<&Path>) {
        let project = builds.zip(self.shown.as_ref());
        self.newer_build =
            project.and_then(|(builds, shown)| NewerBuild::find(builds, &self.directory, shown));
    }

    /// Returns the newer build that the last look has found, with its finding.
    pub fn newer_build(&self) -> Option<(&NewerBuild, Diagnostic)> {
        let build = self.newer_build.as_ref()?;
        Some((build, build.diagnostic(self.shown.as_ref()?)))
    }

    /// Returns the output of the compiler for the present texts.
    pub fn compiled(&self) -> Compiled<'_> {
        if !self.load_problems.is_empty() {
            return Compiled::Errors;
        }
        let Some(analysed) = &self.analysis else {
            return Compiled::Checking(None);
        };
        let is_current = analysed.findings.version == self.workspace.version();
        match analysed.build(&self.path) {
            Some(Ok(build)) if is_current => Compiled::Built(build),
            Some(Ok(build)) => Compiled::Checking(Some(build)),
            _ if !is_current => Compiled::Checking(None),
            None => Compiled::Errors,
            Some(Err(reasons)) => Compiled::Invalid(reasons),
        }
    }

    /// Returns whether a connected device has marked something.
    pub fn has_marks(&self) -> bool {
        self.marks != Marks::default()
    }

    /// Marks the blocks of a connected device, in place of the last marks.
    pub fn set_marks(&mut self, marks: Marks) {
        if self.marks != marks {
            self.marks = marks;
            self.pictures.clear();
        }
    }

    /// Returns the graph at a project path; `None` when the project does not have
    /// it.
    ///
    /// The marks and quantities are those of the last result of the compiler, so
    /// that they do not vanish for a moment after each edit.
    pub fn graph(&mut self, path: &str) -> Option<ShownGraph> {
        // The place is the one of the tab that shows the graph, so that a change draws it
        // once.
        let place = match self.pictures.get(path) {
            Some(cached) => cached.place.clone(),
            None => Place {
                root: path.to_owned(),
                instance: String::new(),
            },
        };
        self.graph_at(path, &place)
    }

    /// Returns the graph at a project path with the values that params have at `place`.
    pub fn graph_at(&mut self, path: &str, place: &Place) -> Option<ShownGraph> {
        let shown = self.shown.as_ref()?;
        let (file, graph) = shown.graph(path)?;
        let access = if !self.is_editable() {
            Access::Outdated
        } else if matches!(file.owner, GraphOwner::Library { .. }) {
            Access::Library
        } else {
            Access::Edit
        };
        let analysis = self.analysis.as_ref().map(|own| &own.findings);
        let versions = (shown.version(), analysis.map(|analysis| analysis.version));
        if let Some(cached) = self.pictures.get(path)
            && cached.versions == versions
            && (cached.place == *place || !has_values(graph))
        {
            let picture = cached.picture.clone();
            return Some(ShownGraph { picture, access });
        }
        let annotations = analysis.map(|a| shown.annotations(path, &a.computed));
        let annotations = annotations.unwrap_or_default();
        let scope = Scope {
            root: &place.root,
            instance: &place.instance,
        };
        let mut picture = Picture::in_scope(shown, path, scope, &annotations)?;
        if let Some(analysis) = analysis {
            let faults = if !self.has_marks() {
                Cow::Borrowed(&analysis.faults)
            } else {
                let Marks { problem, notes } = &self.marks;
                let problems = analysis.problems.iter().chain(problem);
                let problems: Vec<Problem> = problems.cloned().collect();
                Cow::Owned(shown.faults_with(&problems, notes))
            };
            picture = picture.with_faults(&faults);
        }
        let picture = Arc::new(picture);
        let cached = CachedPicture {
            versions,
            place: place.clone(),
            picture: picture.clone(),
        };
        self.pictures.insert(path.to_owned(), cached);
        Some(ShownGraph { picture, access })
    }

    /// Applies an edit that the user made in a picture. Fails when one of its files
    /// has another revision by now. The user made one change, so the error does not
    /// name one of its commands. Returns the step, `None` when the edit changes no file.
    ///
    /// Without `confirmation`, an edit that adds blocks of modules with a warning is
    /// refused with the list that a confirmation has to have.
    pub fn edit(
        &mut self,
        edit: &Edit,
        confirmation: Option<&Confirmation>,
        now: f64,
    ) -> Result<Option<StepId>, BatchError> {
        let basis = Basis::Complete(&edit.revisions);
        let (label, commands) = (&edit.label, &edit.commands);
        let workspace = self.workspace_mut();
        let applied = match confirmation {
            None => workspace.apply_from(Origin::User, label, commands, basis),
            Some(given) => workspace.apply_confirmed(Origin::User, label, commands, basis, given),
        }?;
        self.changed(now);
        if applied.files.is_empty() {
            return Ok(None);
        }
        let step = self.undo_steps().next();
        if let (Some(step), Some(search)) = (step, applied.search) {
            let storage = Directory(self.directory.clone());
            self.searches.start(step, label, search, storage);
        }
        Ok(step)
    }

    /// Takes the results of the searches for scenarios with an old name.
    pub fn renamed(&mut self) -> Vec<Renamed> {
        let workspace = &*self.workspace;
        let is_undoable = |step| workspace.undo_steps().any(|other| other.id() == step);
        self.searches.finished(is_undoable)
    }

    /// Finds the wires and the stages of a cut that come back with a paste.
    pub fn restore_cut(&self, cut: &PastedCut) -> RestoredCut {
        self.workspace.restore_cut(cut)
    }

    /// Applies commands that no picture is behind, as one step.
    pub fn apply(&mut self, label: &str, commands: &[Command], now: f64) -> Result<(), Error> {
        self.workspace_mut()
            .apply(Origin::User, label, commands)
            .map_err(BatchError::into_error)?;
        self.changed(now);
        Ok(())
    }

    /// Takes back a step, which must be the last one.
    pub fn undo(&mut self, step: StepId, now: f64) -> Result<(), Error> {
        self.workspace_mut().undo_step(Origin::User, step)?;
        self.changed(now);
        Ok(())
    }

    /// Applies an undone step again, which must be the next one.
    pub fn redo(&mut self, step: StepId, now: f64) -> Result<(), Error> {
        self.workspace_mut().redo_step(Origin::User, step)?;
        self.changed(now);
        Ok(())
    }

    /// Writes the changed files. Returns how many there were.
    pub fn save(&mut self, now: f64) -> Result<usize, SaveError> {
        self.compare_with_disk();
        if let Some(Question::Conflict(changes)) = self.question() {
            self.disk = Disk::Changed(changes.clone());
            return Err(SaveError::Conflict);
        }
        let saved = self.workspace_mut().save(Origin::User);
        self.comparison.outdate();
        self.update_backup(now);
        saved.map(|files| files.len()).map_err(SaveError::Failed)
    }

    /// Loads the files that others have changed, as `seen`.
    pub fn reload(&mut self, seen: &StorageChanges, now: f64) -> Result<(), Error> {
        let result = self.workspace_mut().reload_from(seen);
        self.compare_with_disk();
        result?;
        self.changed(now);
        Ok(())
    }

    /// Lets the next save overwrite the files that others have changed, as `seen`.
    pub fn keep_mine(&mut self, seen: &StorageChanges, now: f64) -> Result<(), Error> {
        let result = self.workspace_mut().keep_present(seen);
        self.comparison.outdate();
        self.compare_with_disk();
        result?;
        self.update_backup(now);
        Ok(())
    }

    /// Stops asking about the changes `seen`. Others are asked about.
    pub fn put_off(&mut self, seen: StorageChanges) {
        if self.disk == Disk::Changed(seen.clone()) {
            self.disk = Disk::PutOff(seen);
        }
    }

    /// Asks again about changes that were put off.
    pub fn ask_again(&mut self) {
        if let Disk::PutOff(changes) = &self.disk {
            self.disk = Disk::Changed(changes.clone());
        }
    }

    /// Returns the changes by others that wait for a choice.
    pub fn question(&self) -> Option<Question<'_>> {
        let changes = match &self.disk {
            Disk::Unchanged => return None,
            Disk::Changed(changes) | Disk::PutOff(changes) => changes,
        };
        let has_unsaved = self.workspace.unsaved().next().is_some();
        Some(if has_unsaved && changes.own().len() > 0 {
            Question::Conflict(changes)
        } else {
            Question::Offer(changes)
        })
    }

    /// Returns whether the user has put the choice off.
    pub fn is_put_off(&self) -> bool {
        matches!(self.disk, Disk::PutOff(_))
    }

    /// Compares the files with those that the project was read from.
    pub fn compare_with_disk(&mut self) {
        let changes = self.workspace.storage_changes();
        self.disk = match std::mem::replace(&mut self.disk, Disk::Unchanged) {
            _ if changes.is_empty() => Disk::Unchanged,
            Disk::PutOff(last) if last == changes => Disk::PutOff(last),
            _ => Disk::Changed(changes),
        };
    }

    /// Returns the project for a change. While AI clients have the present state, the change
    /// goes to a copy, and [`show_to_client`](Self::show_to_client) hands that out.
    fn workspace_mut(&mut self) -> &mut Project {
        Arc::make_mut(&mut self.workspace)
    }

    /// Returns the server for AI clients.
    pub fn client(&self) -> &ClientAccess {
        &self.client
    }

    /// Returns what the user allows AI clients at most; `None` without access.
    pub fn client_level(&self) -> Option<Level> {
        self.workspace.ai_consent()
    }

    /// Returns why the project itself lets AI clients change nothing.
    pub fn client_limit(&self) -> Option<String> {
        client::limit(&self.workspace)
    }

    /// Writes the consent of the user into the project. Nothing else does.
    fn set_level(&mut self, level: Option<Level>) {
        if level != self.client_level() {
            self.workspace_mut().set_ai_consent(level);
        }
    }

    /// Lets AI clients in with a level. A server that runs goes on with it; a new one
    /// listens at `port`. Without the right to edit, an edit has nothing to wait for.
    pub fn admit_client(&mut self, level: Level, port: u16, kept: &Kept) {
        self.set_level(Some(level));
        if level != Level::Edit {
            self.end_consent();
        }
        if self.client.link().is_none() {
            self.client = ClientAccess::start(&self.workspace, level, port, kept, &self.wake);
            self.close_failed();
        }
    }

    /// Returns whether AI clients read the connected device.
    pub fn is_device_shared(&self) -> bool {
        self.client.link().is_some_and(|link| link.reads_device)
    }

    /// Lets AI clients read the connected device, until the access ends. Does nothing without
    /// access.
    pub fn share_device(&mut self, is_shared: bool) {
        if let Some(link) = self.client.link_mut() {
            link.reads_device = is_shared;
        }
    }

    /// Ends the access of AI clients.
    pub fn dismiss_client(&mut self) {
        self.client = ClientAccess::Off;
        self.set_level(None);
    }

    /// Ends every session, and listens again at the same port.
    pub fn restart_client(&mut self, kept: &Kept) {
        if let ClientAccess::Running { address, .. } = &self.client
            && let Some(level) = self.client_level()
        {
            let port = address.port();
            self.client = ClientAccess::Off;
            self.admit_client(level, port, kept);
        }
    }

    /// Lets clients see the present state, and what the window shows of it.
    pub fn show_to_client(&self, sight: Sight) {
        if let Some(link) = self.client.link() {
            link.show(&self.workspace, sight);
        }
    }

    /// Takes the result of a start of the server.
    pub fn poll_client(&mut self) {
        if let Some(level) = self.client_level() {
            self.client.poll(level);
            self.close_failed();
        }
    }

    /// Takes the consent back when there is no server.
    fn close_failed(&mut self) {
        if self.client.link().is_none() {
            self.set_level(None);
        }
    }

    /// Takes an edit of an AI client. `is_asked` tells that a question about the present
    /// changes is open.
    pub fn take_client_edit(&mut self, edit: Proposal, is_asked: bool, now: f64) -> EditAnswer {
        if self.question().is_some() {
            return EditAnswer::Held(Held::ChangedFiles);
        }
        if is_asked {
            return EditAnswer::Held(Held::Question);
        }
        let answer = edit.apply(&mut self.workspace);
        if answer == EditAnswer::Taken {
            self.changed(now);
        }
        answer
    }

    /// Takes an edit of an AI client that needs the consent of the user. `is_asked` is that
    /// of [`take_client_edit`](Self::take_client_edit).
    pub fn take_inquiry(&mut self, inquiry: Inquiry, is_asked: bool) -> EditAnswer {
        let is_changed = self.question().is_some();
        let Some(link) = self.client.link_mut() else {
            return EditAnswer::Outdated;
        };
        if link.consent.is_some() {
            return EditAnswer::Held(Held::Confirmation);
        }
        if is_changed {
            return EditAnswer::Held(Held::ChangedFiles);
        }
        if is_asked {
            return EditAnswer::Held(Held::Question);
        }
        let Some(question) = inquiry.question(&self.workspace) else {
            return EditAnswer::Outdated;
        };
        link.consent = Some(Consent::new(question));
        EditAnswer::Taken
    }

    /// Returns the pictures that AI clients wait for.
    pub fn shots_mut(&mut self) -> Option<&mut Vec<DueShot>> {
        self.client.link_mut().map(|link| &mut link.shots)
    }

    /// Returns the edit of an AI client that waits for the consent of the user.
    pub fn consent(&self) -> Option<&Consent> {
        self.client.link()?.consent.as_ref()
    }

    pub fn consent_mut(&mut self) -> Option<&mut Consent> {
        self.client.link_mut()?.consent.as_mut()
    }

    /// Ends the question about the edit of an AI client, which changes nothing.
    pub fn end_consent(&mut self) {
        if let Some(link) = self.client.link_mut() {
            link.consent = None;
        }
    }

    /// Returns whether the files of the edit that waits for a consent are those that the
    /// client has read.
    pub fn is_consent_current(&self) -> bool {
        self.consent().is_some_and(|consent| {
            let view = self.workspace.view(Origin::User);
            let revisions = &consent.question().revisions;
            self.is_editable() && view.is_ok_and(|view| view.check_revisions(revisions).is_ok())
        })
    }

    /// Applies the edit that waits for a consent, which the user has given, as a step of the
    /// AI client. When the edit adds other blocks by now, the user is asked again.
    pub fn apply_consent(&mut self, now: f64) -> Result<(), BatchError> {
        let consent = self.client.link_mut().and_then(|link| link.consent.take());
        let Some(mut consent) = consent else {
            return Ok(());
        };
        let question = consent.question();
        let (label, commands) = (&question.label, &question.commands);
        let basis = Basis::Complete(&question.revisions);
        let confirmation = question.additions.clone().confirm();
        let workspace = self.workspace_mut();
        match workspace.apply_confirmed(Origin::Ai, label, commands, basis, &confirmation) {
            Ok(_) => self.changed(now),
            Err(BatchError::Unconfirmed(additions)) => {
                consent.renew(additions);
                if let Some(link) = self.client.link_mut() {
                    link.consent = Some(consent);
                }
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// Takes the results of the watch and of the compiler. Returns whether files of the
    /// project have changed on the disk.
    pub fn poll(&mut self) -> bool {
        let has_changed = self.watcher.poll().is_some();
        if has_changed {
            self.compare_with_disk();
        }
        if let Some(analysis) = self.analyst.poll() {
            self.analysis = Some(analysis);
        }
        has_changed
    }

    /// Returns whether changes by others are noticed.
    pub fn watch_status(&self) -> Status {
        self.watcher.status()
    }

    /// Returns the files of `texts` that others have changed since.
    pub fn changed_since(&self, texts: &Recovery) -> Vec<String> {
        let paths = self.workspace.changed_since(texts).into_iter();
        paths.map(str::to_owned).collect()
    }

    /// Makes the texts of an earlier run the present ones.
    pub fn restore(&mut self, texts: &Recovery, now: f64) -> Result<(), Error> {
        self.workspace_mut().restore(texts)?;
        self.backup = Backup::Current;
        self.changed(now);
        Ok(())
    }

    /// Drops the unsaved texts of an earlier run.
    pub fn discard_left(&mut self, now: f64) {
        self.backup = Backup::Current;
        self.update_backup(now);
    }

    /// Adapts everything to a new state of the texts.
    fn changed(&mut self, now: f64) {
        self.comparison.outdate();
        self.follow();
        self.update_backup(now);
    }

    fn follow(&mut self) {
        if let Some(snapshot) = self.workspace.snapshot() {
            self.analyst.analyse(snapshot.clone());
            let paths = snapshot.graphs().into_iter().map(|file| file.path);
            let paths: BTreeSet<&str> = paths.collect();
            self.pictures
                .retain(|path, _| paths.contains(path.as_str()));
            self.shown = Some(snapshot);
        }
        self.load_problems = self.workspace.load_problems(self.shown.as_ref());
        let targets = self.workspace.dependencies().into_iter();
        let targets = targets.flat_map(|dependency| match dependency {
            Dependency::File(path) => vec![Target::File(self.directory.join(path))],
            Dependency::Directory(path) => {
                let path = self.directory.join(path);
                let kinds = FileKind::ALL.into_iter();
                let targets = kinds.map(|kind| Target::Directory {
                    path: path.clone(),
                    extension: kind.suffix().to_owned(),
                });
                targets.collect()
            }
        });
        self.watcher.set_targets(targets.collect());
    }

    fn update_backup(&mut self, now: f64) {
        self.backup = match self.backup {
            Backup::Held => Backup::Held,
            Backup::Due(time) => Backup::Due(time),
            Backup::Current => Backup::Due(now + BACKUP_DELAY),
        };
    }

    /// Returns the time of the window at which [`write_backup`](Self::write_backup)
    /// has something to do.
    pub fn backup_time(&self) -> Option<f64> {
        match self.backup {
            Backup::Due(time) => Some(time),
            Backup::Current | Backup::Held => None,
        }
    }

    /// Writes the recovery file when it is due, or removes it when nothing is
    /// unsaved.
    pub fn write_backup(&mut self, kept: &Kept, now: f64) -> Result<(), KeepError> {
        let Backup::Due(time) = self.backup else {
            return Ok(());
        };
        let texts = self.workspace.recovery();
        // Nobody needs the file of a saved project until then.
        if texts.is_some() && now < time {
            return Ok(());
        }
        self.backup = Backup::Current;
        match texts {
            Some(texts) => kept.write_texts(self.key(), texts),
            None => kept.remove_texts(self.key()),
        }
    }

    /// Ends the document without its unsaved changes.
    pub fn discard(self, kept: &Kept) -> Result<(), KeepError> {
        match self.backup {
            // The user has not seen the texts of the earlier run.
            Backup::Held => Ok(()),
            Backup::Current | Backup::Due(_) => kept.remove_texts(self.key()),
        }
    }
}
