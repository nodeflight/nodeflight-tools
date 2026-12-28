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

//! Build of the saved files into a directory, as `nfbuild` does it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::{fs, thread};

use eframe::egui::{Button, Context, Id, Label, Modal, RichText, Ui};
use nf_app::{Snapshot, Version};
use nf_core::compile::{Compiled, MANIFEST_FILE, compile};
use nf_core::diagnostic::Diagnostic;
use nf_core::digest::Digest;
use nf_core::model::{LoadedProject, Manifest, SourceFile};
use nf_core::output::BuildDirectory;

use crate::bars::counted;
use crate::host::Wake;
use crate::kept::ProjectKey;

/// Suffix of a project file.
const PROJECT: &str = "nfproj";
const WIDTH: f32 = 440.0;

/// Returns the directory of the output that is offered first: `build` beside the project
/// file. Projects that share a directory get separate ones.
pub fn default_directory(project: &Path) -> PathBuf {
    let directory = project.parent().unwrap_or(Path::new(""));
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    let is_other = |path: &Path| {
        path.extension().is_some_and(|suffix| suffix == PROJECT)
            && path.file_name() != project.file_name()
    };
    if entries
        .map(|entry| entry.path())
        .any(|path| is_other(&path))
    {
        let mut name = std::ffi::OsString::from("build-");
        name.push(project.file_stem().unwrap_or_default());
        directory.join(name)
    } else {
        directory.join("build")
    }
}

/// Project that a build is for, in the state that the window shows.
pub struct Subject {
    pub key: ProjectKey,
    /// Absolute path of the project file.
    pub path: PathBuf,
    /// Name for messages.
    pub name: String,
    pub shown: Snapshot,
}

/// Build that runs beside the window.
pub struct Build {
    pub key: ProjectKey,
    pub name: String,
    /// State of the project that the output is from.
    pub version: Version,
    pub directory: PathBuf,
    result: Receiver<Result<Built, BuildError>>,
}

/// Written output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// Number of files, with the manifest.
    pub files: usize,
    /// Config digest of the manifest, as `nfutil digest` prints it.
    pub digest: Digest,
}

/// Reason why there is no output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// The saved files have errors.
    Project(Vec<Diagnostic>),
    /// A saved file is not the one of the state that the build is for.
    Changed(String),
    /// Text of the error of the directory or a file in it.
    Output(String),
    /// The thread has ended without a result.
    Lost,
}

impl BuildError {
    /// Returns the text for the user. `project` is the name of the project.
    pub fn text(&self, project: &str) -> String {
        let error = |headline: String| format!("[build error]: {headline}");
        match self {
            Self::Project(errors) => {
                let count = counted(errors.len(), "error");
                let first = errors.first().map(|found| format!("\n{found}"));
                error(format!(
                    "Cannot build {project}, {count}{}",
                    first.unwrap_or_default()
                ))
            }
            Self::Changed(file) => error(format!(
                "Cannot build {project}, changed file on disk {file}"
            )),
            Self::Output(text) => text.clone(),
            Self::Lost => error(format!("Cannot build {project}, compiler ended early")),
        }
    }
}

impl Build {
    /// Starts a build into a directory. `wake` runs when it ends.
    pub fn start(subject: Subject, directory: BuildDirectory, wake: Wake) -> Self {
        let Subject {
            key,
            path,
            name,
            shown,
        } = subject;
        let (sender, result) = channel();
        let version = shown.version();
        let target = directory.path().to_owned();
        thread::spawn(move || {
            let built = run(&path, &shown, &directory);
            // The window can be closed by now.
            let _ = sender.send(built);
            wake();
        });
        Self {
            key,
            name,
            version,
            directory: target,
            result,
        }
    }

    /// Returns the result; `None` while the build runs.
    pub fn poll(&self) -> Option<Result<Built, BuildError>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(BuildError::Lost)),
        }
    }

    /// Waits for the end, so that the program does not leave a part of the output.
    pub fn finish(self) {
        let _ = self.result.recv();
    }
}

/// Compiles the files on the disk, which have to be those of `shown`, and writes the output.
fn run(path: &Path, shown: &Snapshot, directory: &BuildDirectory) -> Result<Built, BuildError> {
    let saved = LoadedProject::open(path).map_err(BuildError::Project)?;
    if let Some(file) = differing(&saved, shown.project()) {
        return Err(BuildError::Changed(file));
    }
    let compiled = compile(&saved).map_err(BuildError::Project)?;
    let digest = config_digest(&compiled).ok_or(BuildError::Lost)?;
    let files = &compiled.files;
    directory.write(files).map_err(BuildError::Output)?;
    Ok(Built {
        files: files.len(),
        digest,
    })
}

/// Returns the first input file that differs between two states of a project.
fn differing(a: &LoadedProject, b: &LoadedProject) -> Option<String> {
    let inputs = [a, b].map(|project| {
        let files = project.inputs();
        let files = files.map(|file| (file.name.as_str(), file.bytes.as_slice()));
        files.collect::<BTreeMap<_, _>>()
    });
    let names = inputs.iter().flat_map(BTreeMap::keys);
    let mut names = names.filter(|name| inputs[0].get(*name) != inputs[1].get(*name));
    names.next().map(|name| (*name).to_owned())
}

/// Returns the config digest that the manifest of an output has.
fn config_digest(compiled: &Compiled) -> Option<Digest> {
    let mut files = compiled.files.iter();
    let file = files.find(|file| file.name == MANIFEST_FILE)?;
    let file = SourceFile {
        name: file.name.clone(),
        bytes: file.bytes.clone(),
    };
    Some(Manifest::parse(&file).ok()?.config_digest)
}

/// Answer to the question about a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildAnswer {
    Build,
    /// The user wants another directory.
    Choose,
    Cancel,
}

/// Question where the output goes.
pub struct BuildQuestion {
    project: String,
    pub path: PathBuf,
    /// What the directory has, or why it takes no output.
    pub directory: Result<BuildDirectory, String>,
    /// A button gets the focus in the next frame.
    is_new: bool,
}

impl BuildQuestion {
    pub fn new(project: String, path: PathBuf) -> Self {
        let directory = BuildDirectory::read(&path);
        Self {
            project,
            path,
            directory,
            is_new: true,
        }
    }

    /// Reads the directory again. Returns whether it still has what the question shows.
    pub fn refresh(&mut self) -> bool {
        let present = BuildDirectory::read(&self.path);
        let is_same = present == self.directory;
        if !is_same {
            self.directory = present;
            self.is_new = true;
        }
        is_same
    }

    pub fn ask(&mut self, ctx: &Context) -> Option<BuildAnswer> {
        let is_new = std::mem::take(&mut self.is_new);
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading(format!("Build {}", self.project));
            ui.add_space(8.0);
            ui.label("Directory of the output:");
            let path = RichText::new(self.path.display().to_string()).strong();
            ui.add(Label::new(path).wrap());
            ui.add_space(8.0);
            content(ui, &self.directory);
            ui.add_space(12.0);
            let mut answer = None;
            ui.horizontal(|ui| {
                let (verb, hint) = match &self.directory {
                    Ok(BuildDirectory::Earlier(_)) => ("Replace", "Remove the earlier output"),
                    Ok(BuildDirectory::Free(_)) | Err(_) => ("Build here", "Write the files"),
                };
                let build = ui.add_enabled(self.directory.is_ok(), Button::new(verb));
                let build = build.on_hover_text(hint);
                let build = build.on_disabled_hover_text("The directory takes no output");
                let choose = ui.button("Other directory...");
                let cancel = ui.button("Cancel").on_hover_text("Escape");
                if is_new {
                    match &self.directory {
                        Ok(BuildDirectory::Free(_)) => build.request_focus(),
                        Ok(BuildDirectory::Earlier(_)) => cancel.request_focus(),
                        Err(_) => choose.request_focus(),
                    }
                }
                for (button, chosen) in [
                    (build, BuildAnswer::Build),
                    (choose, BuildAnswer::Choose),
                    (cancel, BuildAnswer::Cancel),
                ] {
                    if button.clicked() {
                        answer = Some(chosen);
                    }
                }
            });
            answer
        });
        let closed = modal.should_close().then_some(BuildAnswer::Cancel);
        modal.inner.or(closed)
    }
}

/// Tells what the directory has.
fn content(ui: &mut Ui, directory: &Result<BuildDirectory, String>) {
    let (text, colour) = match directory {
        Ok(BuildDirectory::Free(_)) => (
            "The directory is new or empty.".to_owned(),
            ui.visuals().text_color(),
        ),
        Ok(BuildDirectory::Earlier(earlier)) => {
            let files: Vec<&str> = earlier.files().collect();
            let text = format!(
                "The directory has the output of an earlier build. The new output replaces \
                 these files: {}",
                files.join(", ")
            );
            (text, ui.visuals().warn_fg_color)
        }
        Err(reason) => {
            let text = format!(
                "{reason}\nA build writes into a new or empty directory, or replaces the output \
                 of an earlier build."
            );
            (text, ui.visuals().error_fg_color)
        }
    };
    ui.add(Label::new(RichText::new(text).color(colour)).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_that_share_a_directory_have_separate_outputs() {
        let directory = tempfile::tempdir().expect("directory is new");
        let project = directory.path().join("a.nfproj");
        fs::write(&project, "").expect("file is written");
        fs::write(directory.path().join("a.nfgraph"), "").expect("file is written");
        assert_eq!(default_directory(&project), directory.path().join("build"));
        fs::write(directory.path().join("b.nfproj"), "").expect("file is written");
        assert_eq!(
            default_directory(&project),
            directory.path().join("build-a")
        );
    }
}
