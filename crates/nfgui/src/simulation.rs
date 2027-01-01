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

//! Panel with the scenarios of the project, which runs one at a time with the native firmware.

mod curves;
mod draft;
mod form;
mod run;
mod view;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use nf_app::ScenarioList;
use nf_core::Shown;
use nf_core::model::{GraphReference, ProjectPath, SignalReference, SourceFile};
use nf_core::netlist::Directory;
use nf_sim::SimulationError;

use crate::document::Document;
use crate::host::{FirmwareStart, Wake};
use draft::{Drafting, Sketch};
use run::{Failure, Finished, Origin, Run, Subject};

pub use curves::{Curves, Recorded, is_type};
pub use draft::Beginning;
pub use view::show;

const NO_DRAFT: &str = "[scenario error]: Missing draft";

/// Scenarios of the open project, and the last result of one.
pub struct SimulationPanel {
    /// Native firmware that the user has chosen on this computer.
    program: Option<PathBuf>,
    start: FirmwareStart,
    wake: Wake,
    /// Scenarios as of the last search, by path relative to the directory of the project.
    scenarios: ScenarioList,
    search: Search,
    /// Selected scenario.
    chosen: Option<Choice>,
    drafting: Drafting,
    activity: Activity,
    /// Last run that has ended, unless another one runs.
    last: Option<Finished>,
}

/// Scenario of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Path relative to the directory of the project.
    File(String),
    Draft,
}

/// End of a run.
pub enum Ended {
    Completed(Curves),
    /// The run has no results.
    Failed,
}

/// State of the list.
enum Search {
    /// The files can be others by now. The search begins when the panel shows the list.
    Due,
    Running(Receiver<ScenarioList>),
    Done,
}

/// What the thread beside the window does.
enum Activity {
    Idle,
    Running(Run),
    /// The project of the run is closed, and the firmware can still be there.
    Leaving(Run),
}

impl SimulationPanel {
    /// `wake` runs after each result of a thread.
    pub fn new(program: Option<PathBuf>, start: FirmwareStart, wake: Wake) -> Self {
        Self {
            program,
            start,
            wake,
            scenarios: ScenarioList::default(),
            search: Search::Due,
            chosen: None,
            drafting: Drafting::None,
            activity: Activity::Idle,
            last: None,
        }
    }

    pub fn program(&self) -> Option<&Path> {
        self.program.as_deref()
    }

    pub fn set_program(&mut self, program: PathBuf) {
        self.program = Some(program);
    }

    /// Searches again when the panel shows the list for the next time.
    pub fn outdate(&mut self) {
        self.search = Search::Due;
        if let Drafting::Open(sketch) = &mut self.drafting {
            sketch.outdate();
        }
    }

    /// Begins a draft in place of the present one.
    pub fn begin(&mut self, beginning: Beginning) {
        self.drafting = Drafting::Catalog(beginning);
        self.chosen = Some(Choice::Draft);
    }

    /// Returns whether the end of the draft loses work of the user.
    pub fn has_draft_changes(&self) -> bool {
        matches!(&self.drafting, Drafting::Open(sketch) if sketch.has_changes())
    }

    pub fn drop_draft(&mut self) {
        self.drafting = Drafting::None;
        self.chosen = self.chosen.take().filter(|chosen| *chosen != Choice::Draft);
    }

    /// Returns the graph of the draft, `None` in it for the top graph.
    pub fn draft_graph(&self) -> Option<Option<GraphReference>> {
        match &self.drafting {
            Drafting::None => None,
            Drafting::Catalog(beginning) => Some(beginning.graph.clone()),
            Drafting::Open(sketch) => Some(sketch.draft.graph.clone()),
        }
    }

    /// Lets the draft record a signal, and selects the draft.
    pub fn record(&mut self, signal: &SignalReference) -> Result<(), &'static str> {
        let Drafting::Open(sketch) = &mut self.drafting else {
            return Err("The draft has no catalog");
        };
        sketch.record(signal)?;
        self.chosen = Some(Choice::Draft);
        Ok(())
    }

    /// Takes the directory of a catalog for the draft. Fails for one without a path from the
    /// project.
    pub fn choose_catalog(&mut self, document: &Document, directory: &Path) -> Result<(), String> {
        let storage = Directory(document.directory().to_owned());
        let path = directory.to_str();
        let path = path.and_then(|path| document.scenarios().path_to(&storage, path));
        let path = path.ok_or("[path error]: Cannot name catalog in scenario")?;
        self.set_catalog(path);
        Ok(())
    }

    /// Writes the draft to the file that it has. Returns the path of the file.
    pub fn save(&mut self, document: &Document) -> Result<String, String> {
        let Drafting::Open(sketch) = &mut self.drafting else {
            return Err(NO_DRAFT.to_owned());
        };
        let saved = sketch.save(document);
        self.outdate();
        saved
    }

    /// Writes the draft to the file `path`, in place of its content. Returns the path relative to
    /// the directory of the project. The list finds no scenario elsewhere.
    pub fn save_as(&mut self, document: &Document, path: &Path) -> Result<String, String> {
        const SUFFIX: &str = "nfscen";
        let Drafting::Open(sketch) = &mut self.drafting else {
            return Err(NO_DRAFT.to_owned());
        };
        if path.extension().is_none_or(|suffix| suffix != SUFFIX) {
            return Err("[path error]: Expected suffix .nfscen".to_owned());
        }
        let storage = Directory(document.directory().to_owned());
        let path = path.to_str();
        let path = path.and_then(|path| document.scenarios().path_to(&storage, path));
        let path = path.filter(|path| !path.as_str().starts_with(".."));
        let path = path.ok_or("[path error]: Expected place below directory of project")?;
        let saved = sketch.save_to(document, path);
        self.outdate();
        saved
    }

    /// Gives an input of the draft the values of a record. Fails for a record that has no channel
    /// of its type.
    pub fn choose_record(
        &mut self,
        document: &Document,
        signal: &SignalReference,
        record: &Path,
    ) -> Result<(), String> {
        let Drafting::Open(sketch) = &mut self.drafting else {
            return Ok(());
        };
        let storage = Directory(document.directory().to_owned());
        let path = record.to_str();
        let path = path.and_then(|path| document.scenarios().path_to(&storage, path));
        let path = path.ok_or("[path error]: Cannot name record in scenario")?;
        let channels = draft::channels(record)?;
        sketch.play(signal, path, channels)
    }

    fn set_catalog(&mut self, catalog: ProjectPath) {
        self.drafting = match std::mem::replace(&mut self.drafting, Drafting::None) {
            Drafting::None => Drafting::None,
            Drafting::Catalog(beginning) => {
                Drafting::Open(Box::new(Sketch::new(beginning, catalog)))
            }
            Drafting::Open(mut sketch) => {
                sketch.draft.catalog = catalog;
                Drafting::Open(sketch)
            }
        };
    }

    /// Takes the only catalog of the scenarios for a draft without one, and looks at the project
    /// for the draft.
    fn follow_draft(&mut self, document: &Document) {
        if matches!(self.drafting, Drafting::Catalog(_))
            && matches!(self.search, Search::Done)
            && let [catalog] = &self.scenarios.catalogs()[..]
        {
            self.set_catalog(catalog.clone());
        }
        if let Drafting::Open(sketch) = &mut self.drafting {
            sketch.follow(document, &self.wake);
        }
    }

    /// Ends the run and forgets everything about the project.
    pub fn end_project(&mut self) {
        self.stop();
        self.activity = match std::mem::replace(&mut self.activity, Activity::Idle) {
            Activity::Idle => Activity::Idle,
            Activity::Running(run) | Activity::Leaving(run) => Activity::Leaving(run),
        };
        self.scenarios = ScenarioList::default();
        self.search = Search::Due;
        self.chosen = None;
        self.drafting = Drafting::None;
        self.last = None;
    }

    /// Ends the run and waits for that, so that the program leaves no temporary directory.
    pub fn finish(&mut self) {
        self.stop();
        match std::mem::replace(&mut self.activity, Activity::Idle) {
            Activity::Idle => {}
            Activity::Running(run) | Activity::Leaving(run) => run.finish(),
        }
    }

    /// Asks the run to end.
    pub fn stop(&self) {
        if let Activity::Running(run) = &self.activity {
            run.stop();
        }
    }

    /// Takes what the threads have done. Returns the end of a run of the open project.
    pub fn poll(&mut self) -> Option<Ended> {
        let mut ended = None;
        match &self.activity {
            Activity::Idle => {}
            Activity::Running(run) => {
                if let Some((finished, curves)) = run.poll() {
                    ended = Some(curves.map_or(Ended::Failed, Ended::Completed));
                    self.last = Some(finished);
                    self.activity = Activity::Idle;
                }
            }
            Activity::Leaving(run) => {
                if run.poll().is_some() {
                    self.activity = Activity::Idle;
                }
            }
        }
        if let Search::Running(result) = &self.search {
            match result.try_recv() {
                Ok(scenarios) => {
                    self.scenarios = scenarios;
                    self.search = Search::Done;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.search = Search::Done,
            }
        }
        ended
    }

    /// Returns whether the last result is of the present project and scenario.
    pub fn is_current(&self, document: &Document) -> bool {
        let last = self.last.as_ref();
        last.is_some_and(|last| !self.is_outdated(document, &last.subject))
    }

    /// Runs a scenario with the present texts of the project, unless another one runs. Returns
    /// the end of a run that does not start.
    pub fn run(&mut self, document: &Document, choice: &Choice) -> Option<Ended> {
        if !matches!(self.activity, Activity::Idle) || self.program.is_none() {
            return None;
        }
        match choice {
            Choice::File(path) => self.run_file(document, path),
            Choice::Draft => {
                let Drafting::Open(sketch) = &self.drafting else {
                    return None;
                };
                // The text of a field can have come with the click.
                if sketch.barrier(document).is_some() {
                    return None;
                }
                let subject = Subject {
                    origin: Origin::Draft(sketch.title()),
                    file: sketch.file(document)?,
                    version: document.version(),
                };
                self.start(document, subject);
                None
            }
        }
    }

    fn run_file(&mut self, document: &Document, path: &str) -> Option<Ended> {
        let scenarios = document.scenarios();
        let version = scenarios.version();
        let read = fs::read(document.directory().join(path));
        let bytes = read.as_ref().map_or_else(|_| Vec::new(), Clone::clone);
        let name = path.to_owned();
        let file = SourceFile { name, bytes };
        let subject = Subject {
            origin: Origin::File,
            file,
            version,
        };
        if let Err(error) = read {
            let error = format!("[io error]: Cannot read {}: {error}", Shown(path));
            let outcome = Err(Failure::Simulation(SimulationError::Other(error)));
            self.last = Some(Finished { subject, outcome });
            return Some(Ended::Failed);
        }
        // The list has the text that runs. A search that is under way can have read an older one.
        for listed in self.scenarios.iter_mut().filter(|own| own.name == path) {
            listed.bytes.clone_from(&subject.file.bytes);
        }
        if matches!(self.search, Search::Running(_)) {
            self.search = Search::Due;
        }
        self.start(document, subject);
        None
    }

    fn start(&mut self, document: &Document, subject: Subject) {
        let Some(program) = &self.program else {
            return;
        };
        self.last = None;
        self.activity = Activity::Running(Run::start(
            subject,
            document.scenarios(),
            document.directory().to_owned(),
            program.clone(),
            self.start.clone(),
            self.wake.clone(),
        ));
    }

    /// Begins a search that is due.
    fn search(&mut self, document: &Document) {
        if !matches!(self.search, Search::Due) {
            return;
        }
        let scenarios = document.scenarios();
        let storage = Directory(document.directory().to_owned());
        let wake = self.wake.clone();
        let (sender, result) = channel();
        thread::spawn(move || {
            // The project can be closed in the meantime.
            let _ = sender.send(scenarios.list(&storage));
            wake();
        });
        self.search = Search::Running(result);
    }

    /// Returns whether the project or the scenario is another one since a run.
    fn is_outdated(&self, document: &Document, subject: &Subject) -> bool {
        if subject.version != document.version() {
            return true;
        }
        match &subject.origin {
            Origin::File => {
                let mut listed = self.scenarios.iter();
                match listed.find(|listed| listed.name == subject.file.name) {
                    Some(listed) => listed.bytes != subject.file.bytes,
                    None => matches!(self.search, Search::Done),
                }
            }
            Origin::Draft(_) => {
                let Drafting::Open(sketch) = &self.drafting else {
                    return true;
                };
                sketch.file(document).as_ref() != Some(&subject.file)
            }
        }
    }
}
