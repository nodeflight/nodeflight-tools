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

//! Comparison of the device with the open project.

use std::borrow::Cow;
use std::sync::Arc;

use nf_app::{GraphItem, ParamPlace, Problem, Site, Snapshot};
use nf_core::diagnostic::{Diagnostic, Severity, at_start};
use nf_core::digest::Digest;
use nf_core::model::{BlockKind, HierarchicalName, Name, Source};
use nf_device::build::{Build, Origin, OriginItem};
use nf_device::load::Stop;
use nf_device::state::{Compared, Comparison, Digests, State};
use nfcp::identity::Configuration;
use nfcp::state::LoadStatus;

use super::values::Match;
use super::{Contents, DeviceFile};
use crate::bars::counted;
use crate::document::{Compiled, Document, Marks};

/// What the state of a device means for the open project.
pub struct Verdict {
    pub relation: Relation,
    /// Build IDs of the device and of the catalog of the project, when they differ.
    pub firmware: Option<OtherFirmware>,
    /// Line at which the load has stopped, in the project.
    pub place: Option<Place>,
    /// Blocks with a param whose value differs.
    notes: Vec<Problem>,
}

/// Configuration of the device beside the one of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relation {
    NoProject,
    /// The load of the device runs.
    Loading,
    /// The load has stopped, so the digests are those of a part.
    Stopped,
    /// The compiler runs.
    Checking,
    ProjectErrors,
    /// The compiler has no output that can be compared, for these reasons.
    NoOutput(Vec<String>),
    Same(Basis),
    /// Same netlist, and params of the device have been set to other values since its load.
    OtherValues(Basis),
    /// Same netlist, and the device reports no digest of its values.
    UnknownValues(Basis),
    /// Same configuration apart from the values, which are known. This number of them, at
    /// least one, differs from the project.
    Differs(Basis, usize),
    /// Same configuration with the values of the project. The device has started with others,
    /// or values of its firmware have changed.
    SameValues(Basis),
    /// Another netlist, whose lines or values the window does not know yet.
    Comparing(Basis),
    OtherConfiguration(Basis),
}

/// Files of the project behind a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Saved,
    /// Texts of the window that differ from the saved files.
    Unsaved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherFirmware {
    pub device: String,
    pub catalog: String,
}

/// Item behind the line at which a load has stopped.
pub enum Place {
    /// The finding has the site.
    Item { problem: Box<Problem>, site: Site },
    /// Reason why there is none, as a sentence without a period.
    Unknown(String),
}

impl Relation {
    /// Returns the text for the panel.
    pub fn text(&self) -> String {
        match self {
            Self::NoProject => "No open project to compare with".to_owned(),
            Self::Loading => "Load still runs, comparison follows".to_owned(),
            Self::Stopped => "Load stopped, device runs no complete configuration".to_owned(),
            Self::Checking => "Checking the project, comparison follows".to_owned(),
            Self::ProjectErrors => "Project has errors, so it cannot be compared".to_owned(),
            Self::NoOutput(reasons) => {
                format!("Project cannot be compared:\n{}", reasons.join("\n"))
            }
            Self::Same(_) => "Device runs this project".to_owned(),
            Self::OtherValues(_) => "Device runs this configuration with other values".to_owned(),
            Self::UnknownValues(_) => {
                "Device runs this configuration, its values are not known".to_owned()
            }
            Self::Differs(_, count) => {
                let verb = if *count == 1 { "differs" } else { "differ" };
                let values = counted(*count, "value");
                format!("Device runs this configuration, {values} {verb}")
            }
            Self::SameValues(_) => {
                "Device runs this configuration with the values of the project".to_owned()
            }
            Self::Comparing(_) => {
                "Reading the configuration of the device, comparison follows".to_owned()
            }
            Self::OtherConfiguration(_) => {
                "Device runs another configuration: blocks, wires or start values differ".to_owned()
            }
        }
    }

    /// Returns the text for the status bar, after the name of the target.
    pub fn short(&self) -> Cow<'static, str> {
        let text = match self {
            Self::Differs(_, 1) => return "1 value differs".into(),
            Self::Differs(_, count) => return format!("{count} values differ").into(),
            Self::NoProject => "connected",
            Self::Loading => "loading",
            Self::Stopped => "load stopped",
            Self::Checking => "comparing",
            Self::ProjectErrors => "project has errors",
            Self::NoOutput(_) => "not comparable",
            Self::Same(_) => "runs the project",
            Self::OtherValues(_) => "other values",
            Self::UnknownValues(_) => "values not known",
            Self::SameValues(_) => "same values",
            Self::Comparing(_) => "comparing",
            Self::OtherConfiguration(_) => "other configuration",
        };
        text.into()
    }

    /// Returns the texts that the result is for; `None` without a comparison.
    pub fn basis(&self) -> Option<Basis> {
        match self {
            Self::Same(basis)
            | Self::OtherValues(basis)
            | Self::UnknownValues(basis)
            | Self::Differs(basis, _)
            | Self::SameValues(basis)
            | Self::Comparing(basis)
            | Self::OtherConfiguration(basis) => Some(*basis),
            _ => None,
        }
    }

    fn new(state: &State, contents: &Contents, document: Option<&Document>) -> Self {
        match state.load {
            _ if state.identity.configuration == Configuration::Loading => return Self::Loading,
            LoadStatus::Loading => return Self::Loading,
            LoadStatus::Complete => {}
            LoadStatus::StoppedAtFile { .. }
            | LoadStatus::StoppedAtLine { .. }
            | LoadStatus::StoppedAtLink { .. }
            | LoadStatus::StoppedAtSchedule { .. } => return Self::Stopped,
        }
        let Some(document) = document else {
            return Self::NoProject;
        };
        let build = match document.compiled() {
            Compiled::Checking(_) => return Self::Checking,
            Compiled::Errors => return Self::ProjectErrors,
            Compiled::Invalid(reasons) => return Self::NoOutput(reasons.to_vec()),
            Compiled::Built(build) => build,
        };
        let basis = if document.unsaved().is_empty() {
            Basis::Saved
        } else {
            Basis::Unsaved
        };
        let compared = Comparison::new(&build.manifest, &state.identity).configuration;
        if compared.is_equal() {
            return Self::Same(basis);
        }
        let has_config = compared.config.is_equal();
        match contents.values.state() {
            Match::Same(difference) if !difference.project.is_empty() => {
                return Self::Differs(basis, difference.project.len());
            }
            Match::Same(_) => return Self::SameValues(basis),
            Match::Unknown if !has_config => return Self::Comparing(basis),
            Match::None(_) if !has_config => return Self::OtherConfiguration(basis),
            Match::Unknown | Match::None(_) => {}
        }
        let has_values = Digests::of(&state.identity).is_some_and(|own| own.parameters.is_some());
        if has_values {
            Self::OtherValues(basis)
        } else {
            Self::UnknownValues(basis)
        }
    }
}

impl Verdict {
    pub(super) fn new(
        state: &State,
        contents: &Contents,
        document: Option<&Document>,
        origins: &mut Origins,
    ) -> Self {
        let build = document.and_then(last_build);
        let firmware = build.and_then(|build| {
            match Comparison::new(&build.manifest, &state.identity).firmware {
                Compared::Equal => None,
                Compared::Differs { expected, found } => Some(OtherFirmware {
                    device: found.to_string(),
                    catalog: expected.to_string(),
                }),
            }
        });
        Self {
            relation: Relation::new(state, contents, document),
            firmware,
            place: Place::new(state, contents, document, origins),
            notes: notes(contents, document),
        }
    }

    /// Returns the marks for the blocks that the comparison is about.
    pub fn marks(&self) -> Marks {
        let problem = match &self.place {
            Some(Place::Item { problem, .. }) => Some(Problem::clone(problem)),
            Some(Place::Unknown(_)) | None => None,
        };
        Marks {
            problem,
            notes: self.notes.clone(),
        }
    }
}

/// Returns a finding for each block with a value that differs. It has no value: pictures for
/// AI clients can have its text.
fn notes(contents: &Contents, document: Option<&Document>) -> Vec<Problem> {
    let Match::Same(difference) = contents.values.state() else {
        return Vec::new();
    };
    let Some(project) = document.and_then(Document::shown) else {
        return Vec::new();
    };
    let names = difference.project.iter().map(|own| &own.change.name);
    let notes = names.flat_map(|name| {
        let sites = concerned(project, name).into_iter();
        sites.map(move |site| Problem {
            diagnostic: Diagnostic {
                severity: Severity::Info,
                ..at_start(
                    project.project().top().path().to_owned(),
                    "device info",
                    format!("Other value on device, {name}"),
                )
            },
            site: Ok(site),
        })
    });
    notes.collect()
}

/// Returns the blocks of the top graph that a param of the project is about: the instance that
/// has it, or those that take a param of the top graph.
fn concerned(project: &Snapshot, name: &str) -> Vec<Site> {
    if name.contains('/') {
        return HierarchicalName::new(name)
            .map(Site::Value)
            .into_iter()
            .collect();
    }
    let top = project.project().top();
    let blocks = top.content().blocks.iter().filter(|block| {
        let mut inputs = block.inputs.iter();
        let is_input = inputs.any(
            |input| matches!(&input.source, Source::Param(param) if param.value.as_str() == name),
        );
        let is_bound = match &block.kind {
            BlockKind::Graph { bindings, .. } => {
                let mut bindings = bindings.iter();
                bindings.any(|binding| binding.from.value.as_str() == name)
            }
            BlockKind::Module(_) => false,
        };
        is_input || is_bound
    });
    let sites = blocks.map(|block| Site::Graph {
        graph: top.path().to_owned(),
        item: GraphItem::Block(block.name.value.clone()),
    });
    sites.collect()
}

/// Returns the output of the compiler, or the one of the last state while it runs. The
/// digests of its files tell whether it fits the device.
pub(super) fn last_build(document: &Document) -> Option<&Arc<Build>> {
    match document.compiled() {
        Compiled::Built(build) => Some(build),
        Compiled::Checking(last) => last,
        Compiled::Errors | Compiled::Invalid(_) => None,
    }
}

/// Returns why an open project is not compared with the values of a device yet.
pub(super) fn waiting(document: &Document) -> &'static str {
    match document.compiled() {
        Compiled::Checking(None) => "Checking the project, comparison follows",
        Compiled::Errors | Compiled::Invalid(_) => "Project has errors, so it cannot be compared",
        Compiled::Checking(Some(_)) | Compiled::Built(_) => {
            "Reading the configuration of the device, comparison follows"
        }
    }
}

/// Returns the digest that a file of the device has in a build of the project.
fn digest_of(build: &Build, path: &str) -> Option<Digest> {
    let mut files = build.manifest.files.iter();
    let file = files.find(|file| file.path.as_str() == path)?;
    Some(file.sha256)
}

/// Returns the file whose content tells whether the line of a stop is one of the project.
pub fn wanted_file<'a>(state: &'a State, document: Option<&Document>) -> Option<&'a str> {
    let LoadStatus::StoppedAtLine { path, .. } = &state.load else {
        return None;
    };
    let build = document.and_then(last_build)?;
    digest_of(build, path).map(|_| path.as_str())
}

/// Stop that the window shows, with the origin of its line. The search reads a netlist, which
/// takes too long for every frame.
#[derive(Default)]
pub struct Origins(Option<(LoadStatus, Digest, Option<Origin>)>);

impl Origins {
    /// Returns the origin of the line of a stop. `digest` is that of the file in the build.
    fn find(&mut self, stop: &LoadStatus, digest: Digest, build: &Build) -> Option<&Origin> {
        let is_known = matches!(&self.0, Some((own, of, _)) if own == stop && *of == digest);
        if !is_known {
            let origin = match Stop::of(stop.clone(), build) {
                Some(Stop::AtLine { origin, .. }) => origin,
                _ => None,
            };
            self.0 = Some((stop.clone(), digest, origin));
        }
        self.0.as_ref().and_then(|(_, _, origin)| origin.as_ref())
    }
}

impl Place {
    /// Finds the item for the line of a stop; `None` for a stop without a line.
    fn new(
        state: &State,
        contents: &Contents,
        document: Option<&Document>,
        origins: &mut Origins,
    ) -> Option<Self> {
        let LoadStatus::StoppedAtLine { path, reason, .. } = &state.load else {
            return None;
        };
        let unknown = |text: String| Some(Self::Unknown(text));
        let Some(document) = document else {
            return unknown("No open project has the line".to_owned());
        };
        let Some((build, project)) = last_build(document).zip(document.shown()) else {
            return unknown(match document.compiled() {
                Compiled::Checking(_) => "Checking the project for the line".to_owned(),
                _ => "Project has errors, so the item of the line is not known".to_owned(),
            });
        };
        let Some(expected) = digest_of(build, path) else {
            return unknown(format!("Project has no file {path}"));
        };
        match contents.digests.get(path) {
            None | Some(DeviceFile::Asked) => {
                return unknown(format!("Comparing {path} with the project"));
            }
            Some(DeviceFile::Unreadable(error)) => {
                return unknown(format!("Cannot compare {path} with the project: {error}"));
            }
            Some(DeviceFile::Read(found)) if *found != expected => {
                return unknown(format!(
                    "File {path} of the device differs from the one of the project, so the item \
                     of the line is not known"
                ));
            }
            Some(DeviceFile::Read(_)) => {}
        }
        let origin = origins.find(&state.load, expected, build);
        let Some((origin, site)) = origin.and_then(|own| Some((own, site(own, project)?))) else {
            return unknown("Line comes from no item of the project".to_owned());
        };
        let instance = origin.instance();
        let instance = instance.map(|instance| format!(", instance {instance}"));
        let headline = format!(
            "Load of device stopped, {reason}{}",
            instance.unwrap_or_default()
        );
        let problem = Problem {
            diagnostic: at_start(path.clone(), "load error", headline),
            site: Ok(site.clone()),
        };
        Some(Self::Item {
            problem: Box::new(problem),
            site,
        })
    }
}

/// Returns the item of a project that a line comes from; `None` when the project does not
/// have it.
fn site(origin: &Origin, project: &Snapshot) -> Option<Site> {
    match origin.item()? {
        OriginItem::Block(block) => {
            let graph = match origin.instance() {
                Some(instance) => project.instances_to(instance)?.last()?.1,
                None => *project.graphs_of(origin.file()?).first()?,
            };
            project.graph(graph)?.1.blocks.get(block)?;
            Some(Site::Graph {
                graph: graph.to_owned(),
                item: GraphItem::Block(Name::new(block)?),
            })
        }
        OriginItem::Param(param) => {
            let name = match origin.instance() {
                Some(instance) => format!("{instance}/{param}"),
                None => param.to_owned(),
            };
            match project.param_place(&name)? {
                ParamPlace::Top { param } => Some(Site::Graph {
                    graph: project.project().top().path().to_owned(),
                    item: GraphItem::Param(Name::new(param)?),
                }),
                ParamPlace::Instance { .. } => Some(Site::Value(HierarchicalName::new(&name)?)),
            }
        }
        OriginItem::Peripheral(tag) => Some(Site::Peripheral(Name::new(tag)?)),
    }
}
