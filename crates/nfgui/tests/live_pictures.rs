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

//! Pictures of a project with live values, for a look at the places of the values.
//!
//! `NF_LIVE_PROJECT` is a project file, whose directory has its top graph and its catalog.
//! The pictures go to the directory `NF_LIVE_PICTURES`, and the project stays as it is.
//! `NF_LIVE_INSTANCES` has names of blocks of the top graph, separated by commas.
//!
//! ```sh
//! cargo test -p nfgui --test live_pictures -- --ignored
//! ```

#[path = "support/device.rs"]
mod device;
mod support;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{Event, Pos2, ThemePreference, vec2};
use nf_app::Workspace;
use nf_core::catalog::{LinkType, ValueType};
use nf_core::compile::{Signal, signals};
use nf_core::netlist::Directory;
use nfcp::simulator::SignalOutput;
use nfgui::{PanelKind, Start, ViewCommand};

use device::{Bench, Device, Project};
use support::{Editor, Files, Place};

/// Outputs of different sizes that change with each sample.
const FLOATS: [SignalOutput; 6] = [
    SignalOutput::Float(|run| (run.at.as_secs_f32() * 3.0).sin()),
    SignalOutput::Float(|run| (run.at.as_secs_f32() * 2.0).cos() * 640.0),
    SignalOutput::Float(|run| (run.at.as_secs_f32() * 5.0).sin() * 0.002),
    SignalOutput::Float(|run| -12.0 - run.at.as_secs_f32().fract()),
    SignalOutput::Float(|run| (run.at.as_secs_f32() * 7.0).cos() * 32000.0),
    SignalOutput::Float(|_| 0.0),
];

/// Reads the files of the project, without the directories of its tools.
fn read(directory: &Path, below: &str, files: &mut Files) {
    for entry in fs::read_dir(directory.join(below)).expect("directory is readable") {
        let entry = entry.expect("entry is readable");
        let name = entry.file_name().into_string().expect("name is text");
        let path = if below.is_empty() {
            name.clone()
        } else {
            format!("{below}/{name}")
        };
        if entry.path().is_dir() {
            if !below.is_empty() || name == "catalog" {
                read(directory, &path, files);
            }
        } else if !below.is_empty() || name.contains(".nf") {
            files.insert(path, fs::read(entry.path()).expect("file is readable"));
        }
    }
}

/// Returns a value for every output that a wire of the project starts at.
fn outputs(place: &Place, name: &str) -> Vec<(String, SignalOutput)> {
    let workspace = Workspace::open(Directory(place.project.path().to_owned()), name);
    let snapshot = workspace.expect("project opens").snapshot();
    let snapshot = snapshot.expect("project loads");
    let computed = snapshot.analyse().computed;
    let signals = signals(snapshot.project());
    let names = computed.instances.values().flatten().map(|own| &own.name);
    let instances = std::iter::once(None).chain(names.map(Some));
    let found = instances.flat_map(|name| signals.iter(name));
    let mut seen = BTreeSet::new();
    let found = found.filter_map(|(_, signal)| {
        let Signal::Output { link_type, .. } = signal else {
            return None;
        };
        let name = signal.to_string();
        let kind = seen.len() % FLOATS.len();
        let output = match link_type {
            LinkType::Value(ValueType::Float) => FLOATS[kind],
            LinkType::Value(ValueType::Bool) => SignalOutput::Bool(|run| run.at.as_secs() % 2 == 0),
            LinkType::Value(ValueType::Int) => SignalOutput::Int(|run| run.number as i32 % 2000),
            LinkType::Floats(_) | LinkType::Arming | LinkType::Heartbeat => SignalOutput::NoValue,
        };
        seen.insert(name.clone()).then_some((name, output))
    });
    found.collect()
}

struct Pictures {
    bench: Bench,
    editor: Editor,
    directory: PathBuf,
}

impl Pictures {
    fn view(&mut self, command: ViewCommand) {
        let app = self.editor.harness.state_mut();
        app.view(command).expect("view is there");
        self.editor.settle();
    }

    /// Lets the device go on, and writes a picture for each theme.
    fn take(&mut self, name: &str) {
        for (theme, suffix) in [
            (ThemePreference::Light, "light"),
            (ThemePreference::Dark, "dark"),
        ] {
            self.editor.harness.ctx.set_theme(theme);
            for _ in 0..30 {
                self.bench.pass(Duration::from_millis(100));
                std::thread::sleep(Duration::from_millis(5));
                self.editor.steps(1);
            }
            let image = self.editor.harness.render().expect("window has a picture");
            let path = self.directory.join(format!("{name}-{suffix}.png"));
            image.save(path).expect("directory is writable");
        }
    }

    /// Makes the graph larger around a block.
    fn zoom(&mut self, block: &str, factor: f32) {
        let center = self.editor.center(block);
        self.editor.pointer(center);
        self.editor.harness.event(Event::Zoom(factor));
        self.editor.steps(3);
        // The tooltip of the block covers values.
        self.editor.pointer(Pos2::ZERO);
    }
}

#[test]
#[ignore = "writes pictures of a project of the user"]
fn pictures_of_live_values() {
    let project = PathBuf::from(env::var_os("NF_LIVE_PROJECT").expect("project is named"));
    let directory = PathBuf::from(env::var_os("NF_LIVE_PICTURES").expect("directory is named"));
    let instances = env::var("NF_LIVE_INSTANCES").unwrap_or_default();
    let name = project.file_name().and_then(|name| name.to_str());
    let name: &'static str = name.expect("name is text").to_owned().leak();
    let mut files = Files::new();
    read(
        project.parent().expect("file has a directory"),
        "",
        &mut files,
    );
    let place = Place::with(&files);
    let built = Project::of("gui_live_pictures", name, &files);
    let bench = Bench::new(Device::running(&built));
    let outputs = outputs(&place, name);
    let signals: Vec<(&str, SignalOutput)> = { outputs.iter() }
        .map(|(name, output)| (name.as_str(), *output))
        .collect();
    bench.monitor(&[16], &signals);

    let start = Some(Start::of(place.path(name)));
    let mut editor = Place::start_with(place.state.path(), start, Arc::new(bench.clone()));
    editor.harness.set_size(vec2(2560.0, 1440.0));
    bench.connect(&mut editor);
    let mut pictures = Pictures {
        bench,
        editor,
        directory,
    };
    pictures.view(ViewCommand::OpenPanel(PanelKind::Device));
    pictures.view(ViewCommand::ShowLiveValues(true));
    let is_shown = |editor: &Editor| !editor.has_part("Live values: ");
    pictures.bench.pass_until(&mut pictures.editor, is_shown);
    pictures.view(ViewCommand::Fit);
    pictures.take("top");
    for name in instances.split(',').filter(|name| !name.is_empty()) {
        pictures.zoom(name, 2.5);
        pictures.take(&format!("top-{name}"));
        pictures.editor.double_click(name);
        pictures.editor.settle();
        pictures.view(ViewCommand::Fit);
        pictures.bench.pass_until(&mut pictures.editor, is_shown);
        pictures.take(&format!("inside-{name}"));
        pictures.editor.press("Graph above");
        pictures.view(ViewCommand::Fit);
    }
}
