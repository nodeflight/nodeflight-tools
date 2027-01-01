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

//! Dialog for a deployment and a restart in the editor, with a simulated device.

mod support;

#[path = "support/ai.rs"]
mod ai;
#[path = "support/device.rs"]
mod device;

use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, Rect, ViewportCommand, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use image::RgbImage;
use nfcp::param::Value;
use nfcp::simulator::SignalOutput;
use nfgui::Start;
use serde_json::json;

use device::common::Held;
use device::{Bench, Project};
use support::{Editor, Place};

const DEPLOY: &str = "Deploy...";
const RESTART: &str = "Restart device...";
const START: &str = "Deploy and restart";
const START_RESTART: &str = "Restart device";
const DEPLOYED: &str = "Device runs this project";
const CHANGED: &str = "Project changed since this question";
const NO_KEY: &str = "Click with the pointer. No key starts this";

/// Requests by class and operation.
const RESET: (u8, u8) = (0, 4);
const LIST: (u8, u8) = (2, 1);
const WRITE: (u8, u8) = (2, 4);
const RENAME: (u8, u8) = (2, 6);

/// Editor with a project, and a device that runs the project from before the last changes.
struct Window {
    bench: Bench,
    project: Project,
    old: Held,
    new: Held,
    editor: Editor,
    /// Has the state of the editor.
    _state: Place,
}

/// Lets the device answer, as the drop of the editor waits for its connection.
impl Drop for Window {
    fn drop(&mut self) {
        self.bench.release();
    }
}

/// Changes the schedule and a value of the project.
fn change(project: &Project) {
    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    project.edit("system.nfgraph", "frequency=1000", "frequency=500");
}

impl Window {
    /// Opens the editor with a changed project, and connects the device.
    fn new(name: &str) -> Self {
        Self::with(name, change)
    }

    fn with(name: &str, change: impl FnOnce(&Project)) -> Self {
        let mut window = Self::apart(name, change);
        window.bench.connect(&mut window.editor);
        window
    }

    /// Opens the editor, and does not connect the device.
    fn apart(name: &str, change: impl FnOnce(&Project)) -> Self {
        let project = Project::new(&format!("gui_deployment_{name}"));
        let bench = Bench::new(device::Device::running(&project));
        let old = project.built();
        change(&project);
        let new = project.build().built();
        let state = Place::new();
        let start = Start::of(project.file().into());
        let access = std::sync::Arc::new(bench.clone());
        let editor = Place::start_with(state.state.path(), Some(start), access);
        Self {
            bench,
            project,
            old,
            new,
            editor,
            _state: state,
        }
    }

    #[track_caller]
    fn until(&mut self, is_shown: impl Fn(&Editor) -> bool) {
        self.bench.pass_until(&mut self.editor, is_shown);
    }

    /// Waits for the end of a deployment. A step of it has the text of the title as well, so
    /// the note about the log tells the end.
    #[track_caller]
    fn until_deployed(&mut self) {
        let note = "Log lines from the time of the restart can be missing.";
        self.until(|editor| editor.has(note));
        assert!(self.editor.has(DEPLOYED) && has_button(&self.editor, "Close"));
    }

    /// Waits for what the device has after a failure. The questions to a device out of reach
    /// take minutes of the simulation, too many for steps of it between the frames.
    #[track_caller]
    fn until_examined(&mut self) {
        let end = Instant::now() + Duration::from_secs(60);
        while !(self.editor.has("Deployment failed") && has_button(&self.editor, "Try again")) {
            assert!(Instant::now() < end, "{}", self.editor.texts());
            self.bench.run_on();
            thread::sleep(Duration::from_millis(1));
            self.editor.steps(1);
        }
    }

    /// Opens the question, and waits until it can be confirmed.
    #[track_caller]
    fn ask(&mut self, open: &str, start: &str) {
        self.editor.press(open);
        self.until_ready(start);
    }

    #[track_caller]
    fn until_ready(&mut self, start: &str) {
        self.until(|editor| has_button(editor, start) && editor.is_enabled(start));
    }

    /// Sets a value on the device.
    fn set(&self, name: &str, value: f32) {
        let simulator = self.bench.device().simulator();
        simulator.set_parameter(name, Value::Float(value));
    }

    fn count(&self, operation: (u8, u8)) -> usize {
        let operations = self.bench.device().operations(0);
        operations.iter().filter(|own| **own == operation).count()
    }

    /// Asserts that the device has its old files and was not asked for a change.
    #[track_caller]
    fn assert_untouched(&self) {
        assert!(self.bench.device().holds(&self.old));
        for operation in [WRITE, RENAME, RESET] {
            assert_eq!(self.count(operation), 0, "{operation:?}");
        }
    }

    /// Lets time pass, in which something could start by itself.
    fn pass(&mut self) {
        for _ in 0..100 {
            self.bench.pass(std::time::Duration::from_millis(200));
            self.editor.steps(1);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Starts a deployment that the thread holds at an operation.
    #[track_caller]
    fn hold_at(&mut self, operation: (u8, u8)) {
        self.ask(DEPLOY, START);
        self.bench.hold(operation.0, operation.1);
        self.editor.press(START);
        let count = self.count(operation);
        let bench = self.bench.clone();
        self.until(|_| {
            let operations = bench.device().operations(0);
            operations.iter().filter(|own| **own == operation).count() > count
        });
        self.editor.steps(3);
    }

    /// Returns whether a button stays dimmed. Each one is after a move, for a moment.
    fn is_dimmed(&mut self, button: &str) -> bool {
        self.editor.wait(1.0);
        !self.editor.is_enabled(button)
    }

    /// Closes the dialog at its end.
    #[track_caller]
    fn close(&mut self) {
        let place = rect(&self.editor, "Close");
        self.editor.click_at(place.center());
        self.editor.steps(3);
    }

    #[track_caller]
    fn hint(&mut self, button: &str) -> String {
        let place = rect(&self.editor, button);
        self.editor.pointer(place.center());
        self.editor.wait(1.5);
        let text = self.editor.texts();
        self.editor.pointer(eframe::egui::pos2(3.0, 3.0));
        self.editor.wait(0.5);
        text
    }
}

fn has_button(editor: &Editor, name: &str) -> bool {
    let nodes = editor.harness.query_all_by_role(Role::Button);
    let mut names = nodes.filter_map(|node| node.accesskit_node().label());
    names.any(|own| own == name)
}

fn rect(editor: &Editor, button: &str) -> Rect {
    // The dialog comes last. A tab can have a button of the same name.
    let nodes = editor.harness.query_all_by_label(button);
    let mut nodes = nodes.filter(|node| node.accesskit_node().role() == Role::Button);
    nodes.next_back().expect("button is in the window").rect()
}

/// Asks the window to close. Returns whether it does.
fn closes(editor: &mut Editor) -> bool {
    let input = editor.harness.input_mut();
    let viewport = input.viewports.get_mut(&input.viewport_id);
    let events = &mut viewport.expect("window has a state").events;
    events.push(eframe::egui::ViewportEvent::Close);
    editor.harness.step();
    let output = editor.harness.output().viewport_output.values();
    let mut commands = output.flat_map(|viewport| &viewport.commands);
    let is_closed = commands.any(|command| *command == ViewportCommand::Close);
    for viewport in editor.harness.input_mut().viewports.values_mut() {
        viewport.events.clear();
    }
    editor.steps(2);
    is_closed
}

#[test]
fn the_question_tells_what_changes_and_starts_nothing() {
    let mut window = Window::new("question");
    window.set("gen_amp", 2.5);
    window.set("lp_gain", 12.0);
    window.ask(DEPLOY, START);
    let editor = &window.editor;
    for text in [
        "Deploy bench to device?",
        "B2A1",
        "sim",
        "3 of 4 files change, ",
        "/ext/nf/bench.nfnet: changed, ",
        "/ext/nf/vars.nfnet: changed, ",
        "2 values set since the start of the device",
        "Device 2.5, at its start 1.0, project 1.0",
        "The restart loses 2 values.",
        "Everything on the board stops, then it starts again with the files of the project. \
         Vehicle has to be safe to approach: no propellers, or no motor power",
    ] {
        assert!(editor.has_part(text), "{text}\n{}", editor.texts());
    }
    assert!(has_button(editor, "Keep gen_amp in project"));
    assert!(has_button(editor, "Keep lp_gain in project"));
    assert!(has_button(editor, "Keep all 2 in project"));
    assert!(window.hint(START).contains(NO_KEY));
    window.pass();
    window.assert_untouched();
    window.editor.press("Cancel");
    assert!(!window.editor.has_part("Deploy bench to device?"));
    window.pass();
    window.assert_untouched();
}

/// Only a click of the pointer starts the work.
#[test]
fn no_key_starts_the_work() {
    let mut window = Window::new("keys");
    for (open, start) in [(DEPLOY, START), (RESTART, START_RESTART)] {
        window.ask(open, start);
        let button = window
            .editor
            .harness
            .get_by_role_and_label(Role::Button, start);
        button.focus();
        window.editor.steps(2);
        for key in [Key::Enter, Key::Space] {
            window.editor.key(Modifiers::NONE, key);
        }
        window.pass();
        window.assert_untouched();
        assert!(has_button(&window.editor, start));
        window.editor.key(Modifiers::NONE, Key::Escape);
        assert!(!has_button(&window.editor, start));
    }
}

#[test]
fn a_deployment_ends_with_what_the_device_runs() {
    let mut window = Window::new("deploy");
    window.set("gen_amp", 2.5);
    window.ask(DEPLOY, START);
    window.editor.press(START);
    window.until_deployed();
    assert!(window.bench.device().holds(&window.new));
    assert_eq!(window.count(RESET), 1);
    for text in [
        "Values that were set on the device before the restart are gone.",
        "Log lines from the time of the restart can be missing.",
        "bench",
        "Upload of /ext/nf/bench.nfnet, ",
        "All files on the device",
    ] {
        assert!(window.editor.has_part(text), "{text}");
    }
    assert!(!has_button(&window.editor, "Try again"));
    window.editor.wait(1.0);
    window.close();
    assert!(
        !window
            .editor
            .has("Values that were set on the device before the restart are gone.")
    );

    // Another deployment has nothing to do.
    window.until(|editor| editor.is_enabled(DEPLOY));
    window.editor.press(DEPLOY);
    window.until(|editor| editor.has_part("Device runs this project already. There is nothing"));
    assert!(!has_button(&window.editor, START));
    window.pass();
    assert_eq!(window.count(RESET), 1);
}

#[test]
fn a_restart_asks_with_the_same_list_of_values() {
    let mut window = Window::new("restart");
    window.set("gen_amp", 2.5);
    window.ask(RESTART, START_RESTART);
    for text in [
        "Restart device?",
        "B2A1",
        "Device 2.5, at its start 1.0, project 1.0",
        "The restart loses 1 value.",
        "then it starts again with the files that it has. Vehicle has to be safe",
    ] {
        assert!(window.editor.has_part(text), "{text}");
    }
    assert!(!window.editor.has_part("files change"));
    window.assert_untouched();
    window.editor.press(START_RESTART);
    window.until(|editor| editor.has("Device restarted"));
    assert!(window.editor.has("Configuration loaded"));
    assert_eq!(window.count(RESET), 1);
    assert_eq!(window.count(WRITE), 0);
    assert!(window.bench.device().holds(&window.old));
}

#[test]
fn a_kept_value_needs_another_question() {
    let mut window = Window::new("keep");
    window.set("gen_amp", 2.5);
    window.ask(DEPLOY, START);
    window.editor.press("Keep gen_amp in project");
    window.until(|editor| editor.has("The project has this value"));
    window.editor.settle();
    assert!(window.is_dimmed(START));
    assert!(window.editor.has(CHANGED));
    window.pass();
    window.assert_untouched();
    assert!(
        window
            .project
            .read("variables.nfvars")
            .contains("gen_amp 1.0")
    );

    window.editor.wait(1.0);
    window.editor.press("Look again");
    assert!(window.editor.has("Save changes of bench to deploy?"));
    assert!(
        window
            .editor
            .has("A deployment uses the saved files. These have unsaved changes:")
    );
    // Without a save, the question is still the old one.
    window.editor.press("Cancel");
    assert!(window.is_dimmed(START));
    window.editor.wait(1.0);
    window.editor.press("Look again");
    window.editor.press("Save and continue");
    assert!(
        window
            .project
            .read("variables.nfvars")
            .contains("gen_amp 2.5")
    );
    window.until_ready(START);
    assert!(window.editor.has("The restart loses no value."));
    window.pass();
    window.assert_untouched();
    window.editor.press(START);
    window.until_deployed();
    let new = window.project.build().built();
    assert!(window.bench.device().holds(&new));
}

/// All values are one step for Undo.
#[test]
fn an_undo_takes_back_all_kept_values() {
    let mut window = Window::new("undo");
    window.set("gen_amp", 2.5);
    window.set("lp_gain", 12.0);
    window.ask(DEPLOY, START);
    window.editor.press("Keep all 2 in project");
    window.until(|editor| editor.has(CHANGED));
    window.editor.wait(1.0);
    window.editor.press("Cancel");
    window.editor.save();
    let text = window.project.read("variables.nfvars");
    assert!(
        text.contains("gen_amp 2.5") && text.contains("lp_gain 12.0"),
        "{text}"
    );
    window.editor.undo();
    window.editor.save();
    let text = window.project.read("variables.nfvars");
    assert!(
        text.contains("gen_amp 1.0") && text.contains("lp_gain 20.0"),
        "{text}"
    );
}

/// Opens the question for a project, with 2.5 as the amplitude of the device, and asserts why
/// the value of a param cannot be kept.
#[track_caller]
fn assert_not_kept(name: &str, change: impl FnOnce(&Project), param: &str, reasons: &[&str]) {
    let mut window = Window::with(name, change);
    window.set(param, 2.5);
    window.ask(DEPLOY, START);
    for reason in reasons {
        assert!(
            window.editor.has_part(reason),
            "{reason}\n{}",
            window.editor.texts()
        );
    }
    assert!(!has_button(
        &window.editor,
        &format!("Keep {param} in project")
    ));
}

#[test]
fn a_param_of_the_firmware_is_not_kept() {
    let reason = "Cannot be kept: belongs to the firmware, not to the project";
    assert_not_kept("firmware", change, "test_kp", &[reason]);
}

#[test]
fn a_param_that_the_project_lacks_is_not_kept() {
    let rename = |project: &Project| {
        project.edit("variables.nfvars", "gen_amp", "gen_other");
        project.edit("system.nfgraph", "param=gen_amp", "param=gen_other");
        project.edit("system.nfgraph", "param gen_amp", "param gen_other");
    };
    let reasons = [
        "Cannot be kept: the project has no param of this name",
        "A renamed block counts as another one.",
    ];
    assert_not_kept("missing", rename, "gen_amp", &reasons);
}

#[test]
fn a_param_of_another_type_is_not_kept() {
    let retype = |project: &Project| {
        let text = project.read("system.nfgraph");
        let text = text.replace("input b param=gen_amp", "input b param=gen_offset");
        let declaration =
            "param gen_amp type=float quantity=\"1\" default=1.0 min=-100.0 max=100.0";
        let block = "block inverted module=not_b {\n    at 40 480\n    arg schedule=fast\n    \
                     input in param=gen_amp\n}\n";
        let text = text.replace(declaration, "param gen_amp type=bool default=#true");
        project.write("system.nfgraph", &format!("{text}\n{block}"));
        project.edit("variables.nfvars", "value gen_amp 1.0\n", "");
    };
    let reason = "Cannot be kept: the param has another type in the project, value true";
    assert_not_kept("type", retype, "gen_amp", &[reason]);
}

#[test]
fn a_param_of_another_module_is_not_kept() {
    let rename = |project: &Project| {
        let text = project.read("system.nfgraph");
        project.write("system.nfgraph", &text.replace("gen_amp_m", "scaled"));
    };
    let reasons = [
        "Cannot be kept: used by gen_amp_m (mul_f, argument 3) on the device, \
         by scaled (mul_f, argument 3) in the project",
        "A renamed block counts as another one.",
    ];
    assert_not_kept("use", rename, "gen_amp", &reasons);
}

#[test]
fn a_param_without_a_module_is_not_kept() {
    let mut window = Window::apart("module", |project| {
        project.edit("system.nfgraph", "param=gen_amp", "param=gen_offset");
    });
    let path = "/ext/nf/bench.nfnet";
    let file = window.old.iter().find(|(own, _)| own == path);
    let text = String::from_utf8(file.unwrap().1.clone()).unwrap();
    let text = text.replace("gen_sin.out @gen_amp", "gen_sin.out @gen_offset");
    let files = [(path.to_owned(), text.into_bytes())];
    window.bench.device().hold(&files);
    window.bench.connect(&mut window.editor);
    window.set("gen_amp", 2.5);
    window.editor.press(DEPLOY);
    let reason = "Cannot be kept: the module that uses it is not known";
    window.until(|editor| editor.has(reason));
}

#[test]
fn a_value_outside_of_the_range_is_not_kept() {
    let narrow = |project: &Project| {
        let text = project.read("system.nfgraph");
        let (before, after) = text.split_once("default=1.0 min=-100.0 max=").unwrap();
        let (_, after) = after.split_once(' ').unwrap();
        let text = format!("{before}default=1.0 min=-100.0 max=1.5 {after}");
        project.write("system.nfgraph", &text);
    };
    let reason = "Cannot be kept: outside of the range in the project, -100.0 to 1.5";
    assert_not_kept("range", narrow, "gen_amp", &[reason]);
}

#[test]
fn unknown_values_are_told_with_their_reason() {
    let mut window = Window::new("unknown");
    window
        .bench
        .device()
        .stop_at("/ext/nf/bench.nfnet", 5, "test");
    window.bench.device().restart();
    window.until(|editor| editor.has_part("stopped at") && editor.is_enabled(DEPLOY));
    window.ask(DEPLOY, START);
    assert!(
        window
            .editor
            .has("[load error]: Load of device not complete")
    );
    window.editor.press("Cancel");
}

#[test]
fn unsaved_changes_are_saved_first() {
    let mut window = Window::new("unsaved");
    window.set("gen_amp", 2.5);
    window.ask(DEPLOY, START);
    window.editor.press("Keep gen_amp in project");
    window.until(|editor| editor.has(CHANGED));
    window.editor.wait(1.0);
    window.editor.press("Cancel");
    window.editor.settle();
    window.editor.press(DEPLOY);
    assert!(window.editor.has("Save changes of bench to deploy?"));
    window.editor.press("Cancel");
    window.pass();
    assert!(!has_button(&window.editor, START));
    assert!(
        window
            .project
            .read("variables.nfvars")
            .contains("gen_amp 1.0")
    );

    // A restart needs no file of the project.
    window.ask(RESTART, START_RESTART);
    window.assert_untouched();
}

#[test]
fn files_that_others_have_changed_come_before_a_deployment() {
    let mut window = Window::new("conflict");
    window.ask(DEPLOY, START);
    window
        .project
        .edit("variables.nfvars", "lp_gain 20.0", "lp_gain 30.0");
    window.editor.press(START);
    window.pass();
    window.assert_untouched();
    assert!(!has_button(&window.editor, START) || !window.editor.is_enabled(START));
}

#[test]
fn a_project_with_errors_is_not_deployed() {
    let mut window = Window::with("errors", |_| {});
    let text = window.project.read("system.nfgraph");
    let broken = text.replace("module=sin_f", "module=missing_f");
    assert_ne!(text, broken);
    window.project.write("system.nfgraph", &broken);
    window.editor.signal();
    window.editor.press("Reload");
    window.editor.settle();
    window.until(|editor| !editor.is_enabled(DEPLOY));
    assert!(window.hint(DEPLOY).contains("The project has errors"));
    assert!(!window.editor.is_enabled("Deploy to device"));
    assert!(window.editor.is_enabled(RESTART));
    window.ask(RESTART, START_RESTART);
    assert!(
        window
            .editor
            .has("[deploy error]: Missing build of project")
    );
    assert!(window.editor.has("The restart loses no value."));
}

#[test]
fn dimmed_buttons_have_their_reason() {
    let mut window = Window::apart("reasons", change);
    let dimmed = ["Deploy to device", "Restart connected device"];
    for button in dimmed {
        assert!(!window.editor.is_enabled(button));
        assert!(
            window.hint(button).contains("No connected device"),
            "{button}"
        );
    }
    window.bench.connect(&mut window.editor);
    for button in [DEPLOY, RESTART].into_iter().chain(dimmed) {
        assert!(window.editor.is_enabled(button), "{button}");
    }
    window.bench.device().unplug(Some(0));
    window.until(|editor| editor.has_part("Link to device lost"));
    window.editor.steps(2);
    for button in [DEPLOY, RESTART].into_iter().chain(dimmed) {
        assert!(!window.editor.is_enabled(button), "{button}");
        assert!(
            window.hint(button).contains("Link to the device lost"),
            "{button}"
        );
    }
}

#[test]
fn the_button_of_the_bar_asks_first() {
    let mut window = Window::new("bar");
    window.ask("Deploy to device", START);
    window.editor.press("Cancel");
    window.ask("Restart connected device", START_RESTART);
    window.assert_untouched();
}

#[test]
fn a_cancel_leaves_the_old_files() {
    let mut window = Window::new("cancel");
    window.hold_at(WRITE);
    assert!(window.editor.has_part("Uploading file 1 of 3: "));
    assert!(window.editor.has("0 of 3 files uploaded"));
    window.editor.wait(1.0);
    // The keys and a click beside the dialog do nothing.
    window.editor.key(Modifiers::NONE, Key::Escape);
    window.editor.click_at(eframe::egui::pos2(5.0, 750.0));
    assert!(window.editor.is_enabled("Cancel"));
    window.editor.press("Cancel");
    assert!(window.is_dimmed("Cancel"));
    assert!(
        window
            .hint("Cancel")
            .contains("Stops after the present file")
    );
    window.bench.release();
    window.until(|editor| editor.has("Deployment cancelled"));
    assert!(window.bench.device().holds(&window.old));
    assert_eq!((window.count(RENAME), window.count(RESET)), (0, 0));

    window.until(|editor| editor.is_enabled("Try again"));
    window.editor.wait(1.0);
    window.editor.press("Try again");
    window.until_ready(START);
    assert_eq!(window.count(RESET), 0);
}

/// A small project is uploaded within the time that other buttons wait after they appear.
#[test]
fn a_cancel_acts_in_the_first_frames_of_the_work() {
    let mut window = Window::new("cancel_early");
    window.ask(DEPLOY, START);
    let (class, operation) = WRITE;
    window.bench.hold(class, operation);
    let question = [START, "Look again", "Cancel"].map(|name| rect(&window.editor, name));
    let place = question[0].center();
    window.editor.click_at(place);
    window.until(|editor| editor.has("Deploying bench"));
    let cancel = rect(&window.editor, "Cancel");
    for button in question {
        assert!(button.right() < cancel.left(), "{button} beside {cancel}");
    }
    // The second click of a double click.
    window.editor.click_at(place);
    assert!(window.editor.is_enabled("Cancel"));
    window.editor.click_at(cancel.center());
    assert!(window.is_dimmed("Cancel"));
    window.bench.release();
    window.until(|editor| editor.has("Deployment cancelled"));
    assert!(window.bench.device().holds(&window.old));
}

#[test]
fn no_cancel_and_no_end_within_the_renames() {
    let mut window = Window::new("renames");
    window.hold_at(RENAME);
    assert!(window.editor.has_part("Replacing 3 files"));
    assert!(window.is_dimmed("Cancel"));
    assert!(window.hint("Cancel").contains("Files are being replaced"));
    assert!(!window.editor.is_enabled("Disconnect"));
    assert!(!closes(&mut window.editor));
    assert!(window.editor.has("Files of the device are being replaced"));
    assert!(!has_button(&window.editor, "End program"));
    window.editor.press("Back");
    assert!(window.editor.has_part("Replacing 3 files"));
    window.bench.release();
    window.until_deployed();
    assert!(window.bench.device().holds(&window.new));
    assert!(closes(&mut window.editor));
}

#[test]
fn the_program_does_not_end_during_a_deployment() {
    let mut window = Window::new("end");
    window.hold_at(WRITE);
    assert!(!closes(&mut window.editor));
    assert!(window.editor.has("Deployment runs"));
    assert!(
        window
            .editor
            .has("Cancel the deployment before the end of the program.")
    );
    window.editor.press("Back");
    assert!(window.editor.has("Deploying bench"));
    window.bench.release();
    window.until_deployed();
}

#[test]
fn the_program_does_not_end_during_a_restart() {
    let mut window = Window::new("end_restart");
    window.ask(RESTART, START_RESTART);
    window.bench.hold(RESET.0, RESET.1);
    window.editor.press(START_RESTART);
    window.until(|editor| editor.has("Restarting device"));
    assert!(window.is_dimmed("Cancel"));
    assert!(!closes(&mut window.editor));
    assert!(window.editor.has("Device restarts"));
    window.editor.press("Back");
    window.bench.release();
    window.until(|editor| editor.has("Device restarted"));
    assert!(closes(&mut window.editor));
}

/// The message comes before the device is asked for what it has.
#[test]
fn a_failure_shows_at_once_and_can_be_closed() {
    let mut window = Window::new("failure");
    window.hold_at(WRITE);
    window.bench.device().unplug(Some(0));
    window.bench.release();
    window.until(|editor| editor.has("Deployment failed"));
    let is_asked = "The device is asked for what it has. This can take minutes.";
    window.until(|editor| editor.has(is_asked));
    assert!(window.editor.has_part("error]: "));
    window.editor.wait(1.0);
    window.close();
    assert!(!window.editor.has("Deployment failed"));
    let summary = "Deployment failed. The device is asked for its state, which can take minutes";
    assert!(window.editor.has(summary));
    assert!(!window.editor.is_enabled(DEPLOY));
    window.bench.device().unplug(None);
    window.until(|editor| editor.is_enabled(DEPLOY));
    assert!(!window.editor.has(summary));
}

#[test]
fn a_failure_tells_what_the_device_has() {
    let mut window = Window::new("left");
    window.hold_at(RENAME);
    window.bench.device().unplug(Some(0));
    window.bench.release();
    window.until_examined();
    for text in [
        "Device out of reach. State before the failure:",
        "Restart unknown",
        ": unknown",
        ": old",
    ] {
        assert!(
            window.editor.has_part(text),
            "{text}\n{}",
            window.editor.texts()
        );
    }
    assert!(window.is_dimmed("Try again"));
}

#[test]
fn a_lost_restart_is_possibly_requested() {
    let mut window = Window::new("possible");
    window.hold_at(RESET);
    window.bench.device().unplug(Some(0));
    window.bench.release();
    window.until_examined();
    assert!(window.editor.has("Restart possibly requested, end unknown"));
}

/// The user has not seen a value from after the question.
#[test]
fn a_changed_device_leads_to_another_question() {
    let mut window = Window::new("changed");
    window.ask(DEPLOY, START);
    window.set("gen_amp", 2.5);
    window.editor.press(START);
    window.until(|editor| editor.has("The device was no longer as in the last question:"));
    assert!(
        window
            .editor
            .has("[device error]: Changed parameters since look")
    );
    window.until_ready(START);
    assert!(window.editor.has_part("Device 2.5, at its start 1.0"));
    window.pass();
    window.assert_untouched();
    window.editor.press(START);
    window.until_deployed();
}

#[test]
fn a_restarted_device_needs_another_question() {
    let mut window = Window::new("run");
    window.ask(DEPLOY, START);
    let restarts = window.bench.device().simulator().restarts();
    window.bench.device().restart();
    let reason = "Device restarted or was gone since this question";
    window.until(|editor| editor.has(reason));
    assert!(window.is_dimmed(START));
    window.until(|editor| editor.is_enabled("Look again"));
    window.editor.press("Look again");
    window.until_ready(START);
    assert_eq!(window.bench.device().simulator().restarts(), restarts + 1);
    window.assert_untouched();
}

#[test]
fn a_failed_look_ends_without_a_question() {
    let mut window = Window::new("look");
    window.bench.hold(LIST.0, LIST.1);
    window.editor.press(DEPLOY);
    window.until(|editor| editor.has("Reading the device. Nothing changes yet."));
    window.bench.device().unplug(Some(0));
    window.bench.release();
    window.until(|editor| editor.has("No deployment possible"));
    window.assert_untouched();
}

/// Neither the end of an action nor a reason moves a button of the panel.
#[test]
fn a_deployment_moves_no_button_of_the_panel() {
    let head = |editor: &Editor| {
        [
            "Disconnect",
            "Update firmware...",
            "Live values",
            DEPLOY,
            RESTART,
        ]
        .map(|name| editor.harness.get_by_label(name).rect())
    };
    let mut window = Window::new("steady");
    let before = head(&window.editor);
    window.hold_at(WRITE);
    assert_eq!(head(&window.editor), before);
    window.bench.release();
    window.until_deployed();
    assert_eq!(head(&window.editor), before);
    window.editor.wait(1.0);
    window.close();
    assert_eq!(head(&window.editor), before);
}

/// Neither an update of the values nor a change of the reason moves a button of the question.
#[test]
fn the_buttons_of_the_question_stay() {
    let mut window = Window::new("place");
    window.set("gen_amp", 2.5);
    window.ask(DEPLOY, START);
    let places = |editor: &Editor| [START, "Look again", "Cancel"].map(|name| rect(editor, name));
    let before = places(&window.editor);
    window.editor.press("Keep gen_amp in project");
    window.until(|editor| editor.has(CHANGED));
    assert_eq!(places(&window.editor), before);
}

/// The dialog fits into the smallest window.
#[test]
fn the_smallest_window_has_the_whole_dialog() {
    let mut window = Window::new("small");
    window.editor.harness.set_size(vec2(720.0, 440.0));
    for param in ["gen_amp", "lp_gain", "test_kp"] {
        window.set(param, 2.5);
    }
    window.ask("Deploy to device", START);
    for button in [START, "Look again", "Cancel"] {
        let place = rect(&window.editor, button);
        assert!(place.bottom() < 440.0 && place.right() < 720.0, "{place}");
    }
    let warning = window.editor.painted("Everything on the board stops");
    assert!(warning.place.top() > 0.0 && !warning.is_cut);
}

fn shoot(editor: &mut Editor, client: &ai::client::Client) -> RgbImage {
    let result = ai::during(editor, || client.result("get_screenshot", &json!({})));
    let result = result.expect("server answers");
    let data = result["content"][1]["data"].as_str().expect("picture");
    let data = BASE64_STANDARD.decode(data).expect("picture is Base64");
    let picture = image::load_from_memory(&data).expect("data is a PNG");
    picture.to_rgb8()
}

/// Returns whether a place of the picture is covered. A tooltip or a frame can be at its edge.
fn is_covered(picture: &RgbImage, place: Rect) -> bool {
    let place = place.shrink(2.0);
    let (left, right) = (place.left() as u32, place.right() as u32);
    let (top, bottom) = (place.top() as u32, place.bottom() as u32);
    (top..bottom).all(|y| (left..right).all(|x| picture.get_pixel(x, y).0 == [160; 3]))
}

#[test]
fn a_client_learns_nothing_of_a_deployment() {
    let mut window = Window::apart("client", |project| {
        change(project);
        let text = project.read("bench.nfproj") + "ai default=edit\n";
        project.write("bench.nfproj", &text);
    });
    // The harness starts its renderer with the first picture, which can take seconds.
    window
        .editor
        .harness
        .render()
        .expect("window has a picture");
    let client = ai::admit(&mut window.editor, "Edit");
    ai::switch_device(&mut window.editor);
    window.bench.connect(&mut window.editor);
    window.editor.wait(10.0);
    window.set("gen_amp", 2.5);
    window.ask(DEPLOY, START);
    for name in [START, "Keep gen_amp in project", "Cancel"] {
        let place = rect(&window.editor, name);
        assert!(
            is_covered(&shoot(&mut window.editor, &client), place),
            "{name}"
        );
    }
    window.editor.press("Cancel");

    window.hold_at(WRITE);
    let place = rect(&window.editor, "Cancel");
    assert!(is_covered(&shoot(&mut window.editor, &client), place));
    assert!(!closes(&mut window.editor));
    let place = rect(&window.editor, "Back");
    assert!(is_covered(&shoot(&mut window.editor, &client), place));
    window.editor.press("Back");
    let link = ai::during(&mut window.editor, || client.json("get_device", &json!({})));
    assert_eq!(link, json!({"link": "deployment"}));
    // An edit of the project during the work does not change what is written.
    let moved = r#"[{"op": "move_block", "in": "system.nfgraph", "name": "gen", "at": [530, 70]}]"#;
    ai::edit(&mut window.editor, &client, &["system.nfgraph"], moved);
    window.bench.release();
    window.until_deployed();
    assert!(
        window
            .editor
            .has("The project has changed since this deployment.")
    );
    assert!(window.bench.device().holds(&window.new));
    window.editor.wait(1.0);
    let place = rect(&window.editor, "Close");
    assert!(is_covered(&shoot(&mut window.editor, &client), place));
}

/// No tool of the server names the work, and no view opens its dialog.
#[test]
fn a_client_starts_no_deployment() {
    let mut window = Window::apart("client_act", change);
    let client = ai::admit(&mut window.editor, "Edit");
    window.bench.connect(&mut window.editor);
    let list = json!({"jsonrpc": "2.0", "id": 900, "method": "tools/list"});
    let reply = ai::during(&mut window.editor, || client.post(&list));
    let tools = reply.expect("server answers").message();
    let tools = tools["result"]["tools"].as_array().expect("list of tools");
    let names = tools.iter().map(|tool| tool["name"].as_str());
    let names: Vec<_> = names.map(|name| name.expect("tool has a name")).collect();
    assert!(names.contains(&"get_screenshot"));
    let is_work = |name: &&str| name.contains("deploy") || name.contains("restart");
    assert!(!names.iter().any(is_work), "{names:?}");
    window.assert_untouched();
}

/// The work of the user comes before a read of a client, which needs the same port.
#[test]
fn a_deployment_and_a_restart_end_a_read_of_a_client() {
    for (name, open, start, error) in [
        (
            "client_restart",
            RESTART,
            START_RESTART,
            "[device error]: Read ended by restart of device",
        ),
        (
            "client_deploy",
            DEPLOY,
            START,
            "[device error]: Read ended by deployment",
        ),
    ] {
        let mut window = Window::apart(name, |project| {
            project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
        });
        window
            .bench
            .monitor(&[16], &[("gen.out", SignalOutput::Float(|_| 1.5))]);
        let client = ai::admit(&mut window.editor, "Read");
        ai::switch_device(&mut window.editor);
        window.editor.wait(10.0);
        window.bench.connect(&mut window.editor);
        window.until(|editor| editor.has_part("1 value differs"));
        window.ask(open, start);

        let arguments = json!({"sources": ["gen.out"], "seconds": 10});
        let call = || client.call("get_device_values", &arguments);
        let bench = window.bench.clone();
        let mut is_begun = false;
        let answer = ai::during_with(&mut window.editor, call, |editor| {
            bench.pass(Duration::from_millis(10));
            if editor.has_part("AI client reads") && !is_begun {
                is_begun = true;
                editor.press(start);
            }
        });
        let answer = answer.expect("server answers");
        assert_eq!(answer, Err(error.to_owned()), "{name}");
        assert!(!window.editor.has_part("AI client reads"));
    }
}
