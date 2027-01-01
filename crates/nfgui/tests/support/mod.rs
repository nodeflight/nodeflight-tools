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

//! The editor without a display, on a project in a temporary directory.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

#[path = "../../../nf-core/tests/common/mod.rs"]
pub mod common;

use std::cell::{Cell, RefCell};
use std::fs;
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, ThemePreference, Vec2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT, Queryable};
use nf_device::connect::{ConnectError, PortInfo};
use nf_watch::{Change, ManualWatcher, Watch};
use nfgui::{
    App, Assignment, DeviceAccess, DirectoryUse, FileChoice, FirmwareStart, Host, Line, Start, Wake,
};
use tempfile::TempDir;

pub use common::projects::Files;

/// Name of the project file.
pub const PROJECT: &str = "bench-lib.nfproj";
/// Path of the top graph.
pub const TOP: &str = "system.nfgraph";

/// Returns the lines that differ, `-` before a removed and `+` before a new one.
pub fn changes(before: &str, after: &str) -> Vec<String> {
    let only = |a: &str, b: &str, sign: &str| {
        let mut other: Vec<&str> = b.lines().collect();
        let mut lines = Vec::new();
        for line in a.lines() {
            match other.iter().position(|l| *l == line) {
                Some(index) => drop(other.remove(index)),
                None => lines.push(format!("{sign}{}", line.trim())),
            }
        }
        lines
    };
    let mut lines = only(before, after, "-");
    lines.extend(only(after, before, "+"));
    lines
}

/// Project and state directories that outlive an editor.
pub struct Place {
    pub project: TempDir,
    pub state: TempDir,
}

/// Computer without a port.
struct NoPorts;

impl DeviceAccess for NoPorts {
    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Ok(Vec::new())
    }

    fn serve(&self, port: &PortInfo, _line: Line) {
        panic!("{} is no port", port.path.display());
    }

    fn work(&self, assignment: Assignment) {
        panic!("{assignment:?} has no board");
    }
}

struct TestHost {
    devices: Arc<dyn DeviceAccess>,
    state: PathBuf,
    watcher: ManualWatcher,
    /// Answer of a dialog of the system.
    choice: Rc<RefCell<Option<PathBuf>>>,
    is_choosing: Rc<Cell<bool>>,
    directory_use: Rc<Cell<Option<DirectoryUse>>>,
    copy_name: Rc<RefCell<Option<String>>>,
}

impl Host for TestHost {
    fn watcher(&self, _wake: Wake) -> Box<dyn Watch> {
        Box::new(self.watcher.clone())
    }

    fn choose_project(&self, _directory: Option<&Path>) -> FileChoice {
        let choice = self.choice.borrow_mut().take();
        let is_choosing = self.is_choosing.clone();
        Box::pin(poll_fn(move |_| {
            if is_choosing.get() {
                Poll::Pending
            } else {
                Poll::Ready(choice.clone())
            }
        }))
    }

    fn choose_directory(&self, purpose: DirectoryUse, directory: Option<&Path>) -> FileChoice {
        self.directory_use.set(Some(purpose));
        self.choose_project(directory)
    }

    fn choose_backup(&self, directory: Option<&Path>) -> FileChoice {
        self.choose_project(directory)
    }

    fn choose_record(&self) -> FileChoice {
        self.choose_project(None)
    }

    fn choose_firmware(&self, _directory: Option<&Path>) -> FileChoice {
        self.choose_project(None)
    }

    fn choose_scenario(&self, _directory: &Path) -> FileChoice {
        self.choose_project(None)
    }

    fn firmware_start(&self) -> FirmwareStart {
        // The tests in the library have no program, and run no simulation.
        let launcher = option_env!("CARGO_BIN_EXE_nfgui").unwrap_or_default();
        FirmwareStart {
            launcher: PathBuf::from(launcher),
            limit: Duration::from_secs(5),
        }
    }

    fn choose_copy(&self, name: &str) -> FileChoice {
        self.copy_name.replace(Some(name.to_owned()));
        self.choose_project(None)
    }

    fn devices(&self) -> Arc<dyn DeviceAccess> {
        self.devices.clone()
    }

    fn state_directory(&self) -> Option<PathBuf> {
        Some(self.state.clone())
    }

    fn backup_directory(&self) -> Option<PathBuf> {
        Some(self.state.join("backups"))
    }
}

impl Place {
    /// Writes the project of the examples with two library instances.
    pub fn new() -> Self {
        Self::with(&common::projects::project("bench-lib"))
    }

    pub fn with(files: &Files) -> Self {
        let directory = || tempfile::tempdir().expect("directory is new");
        let place = Self {
            project: directory(),
            state: directory(),
        };
        for (path, bytes) in files {
            let path = place.path(path);
            let parent = path.parent().expect("file has a directory");
            fs::create_dir_all(parent).expect("directory is writable");
            fs::write(path, bytes).expect("directory is writable");
        }
        place
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.project.path().join(path)
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).expect("file is readable")
    }

    /// Replaces a part of a file, as another program does.
    pub fn edit(&self, path: &str, from: &str, to: &str) {
        let text = self.read(path);
        assert!(text.contains(from), "{path} has no {from}");
        let text = text.replacen(from, to, 1);
        fs::write(self.path(path), text).expect("file is writable");
    }

    /// Returns the files with unsaved texts.
    pub fn recovery(&self) -> Vec<PathBuf> {
        let entries = fs::read_dir(self.state.path().join("recovery"));
        let entries = entries.into_iter().flatten();
        entries
            .map(|entry| entry.expect("entry is readable").path())
            .filter(|path| path.extension().is_some_and(|suffix| suffix == "json"))
            .collect()
    }

    /// Opens the editor with the project.
    pub fn open(&self) -> Editor {
        self.start(Some(&self.path(PROJECT)))
    }

    pub fn start(&self, project: Option<&Path>) -> Editor {
        Self::start_in(self.state.path(), project)
    }

    /// Opens the editor with another state directory.
    pub fn start_in(state: &Path, project: Option<&Path>) -> Editor {
        Self::start_at(state, project.map(|path| Start::of(path.to_owned())))
    }

    /// Opens the editor as the arguments of the program do.
    pub fn start_at(state: &Path, start: Option<Start>) -> Editor {
        Self::start_with(state, start, Arc::new(NoPorts))
    }

    /// Opens the editor on a computer with other ports.
    pub fn start_with(
        state: &Path,
        start: Option<Start>,
        devices: Arc<dyn DeviceAccess>,
    ) -> Editor {
        let watcher = ManualWatcher::default();
        let choice = Rc::new(RefCell::new(None));
        let is_choosing = Rc::new(Cell::new(false));
        let directory_use = Rc::new(Cell::new(None));
        let copy_name = Rc::new(RefCell::new(None));
        let host = TestHost {
            devices,
            state: state.to_owned(),
            watcher: watcher.clone(),
            choice: choice.clone(),
            is_choosing: is_choosing.clone(),
            directory_use: directory_use.clone(),
            copy_name: copy_name.clone(),
        };
        let theme = Cell::new(ThemePreference::default());
        let harness = Harness::builder()
            .with_size(vec2(1200.0, 760.0))
            // Fast enough for a double click.
            .with_step_dt(1.0 / 60.0)
            .build_eframe(|cc| {
                // The state that eframe keeps can have any theme.
                cc.egui_ctx.set_theme(ThemePreference::Light);
                let app = App::new(&cc.egui_ctx, Box::new(host), start);
                theme.set(cc.egui_ctx.options(|options| options.theme_preference));
                app
            });
        // The harness puts its own theme in place of the one of the editor.
        harness.ctx.set_theme(theme.get());
        let mut editor = Editor {
            harness,
            watcher,
            choice,
            is_choosing,
            directory_use,
            copy_name,
        };
        editor.settle();
        editor
    }
}

/// Text as the window shows it.
pub struct Painted {
    pub place: Rect,
    pub is_cut: bool,
    pub color: Color32,
}

pub struct Editor {
    pub harness: Harness<'static, App>,
    pub watcher: ManualWatcher,
    pub choice: Rc<RefCell<Option<PathBuf>>>,
    /// A dialog of the system stays open while this is on.
    pub is_choosing: Rc<Cell<bool>>,
    /// What the last dialog of the system for a directory was for.
    pub directory_use: Rc<Cell<Option<DirectoryUse>>>,
    /// Name that the last dialog of the system for a copy has proposed.
    pub copy_name: Rc<RefCell<Option<String>>>,
}

impl Editor {
    /// Runs until the window rests and the compiler has a result.
    pub fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.steps(3);
            if !self.has_part("Checking") && !self.is_checking() {
                break;
            }
            assert!(Instant::now() < end, "the compiler has no result");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Runs frames until the window shows the text `name`, which a thread beside it gives.
    #[track_caller]
    pub fn wait_for(&mut self, name: &str) {
        let end = Instant::now() + Duration::from_secs(20);
        while !self.has(name) {
            assert!(Instant::now() < end, "the window does not show {name}");
            std::thread::sleep(Duration::from_millis(2));
            self.steps(1);
        }
    }

    /// Returns whether the numbers of errors in the status bar are those of an earlier state.
    pub fn is_checking(&self) -> bool {
        let is_busy = By::new().predicate(|node| node.is_busy());
        self.harness.query_all(is_busy).next().is_some()
    }

    pub fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.harness.step();
        }
    }

    /// Lets the time of the window pass.
    pub fn wait(&mut self, seconds: f64) {
        self.steps((seconds * 60.0).ceil() as usize);
    }

    pub fn has(&self, name: &str) -> bool {
        self.harness.query_all_by_label(name).next().is_some()
    }

    /// Returns whether the window shows a text with `part`.
    pub fn has_part(&self, part: &str) -> bool {
        self.harness
            .query_all_by_label_contains(part)
            .next()
            .is_some()
    }

    /// Returns the first text of the last frame that starts with `start`.
    #[track_caller]
    pub fn painted(&self, start: &str) -> Painted {
        let shapes = &self.harness.output().shapes;
        let mut texts = shapes.iter().filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text().starts_with(start) => Some(Painted {
                place: text.visual_bounding_rect(),
                is_cut: text.galley.elided,
                color: text.galley.job.sections[0].format.color,
            }),
            _ => None,
        });
        texts.next().expect("text is on the window")
    }

    /// Clicks the widget with a name.
    pub fn click(&mut self, name: &str) {
        self.harness.get_by_label(name).click();
        self.steps(3);
    }

    /// Clicks a button, where another widget has the same name.
    pub fn press(&mut self, name: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, name)
            .click();
        self.steps(3);
    }

    /// Opens the submenu of the menu of the window with the panels.
    pub fn open_panel_menu(&mut self) {
        self.click("Menu");
        self.harness.get_by_label_contains("  Panels").click();
        self.steps(3);
    }

    /// Opens the submenu with the actions for a device.
    pub fn open_device_menu(&mut self) {
        self.press("Menu");
        self.harness.get_by_label_contains("  Device").click();
        self.steps(3);
    }

    /// Clicks a button in the next frame, whatever happens before.
    pub fn press_later(&mut self, name: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, name)
            .click_accesskit();
    }

    /// Chooses one of several options in the next frame.
    pub fn press_radio(&mut self, name: &str) {
        self.harness
            .get_by_role_and_label(Role::RadioButton, name)
            .click_accesskit();
    }

    pub fn is_enabled(&self, button: &str) -> bool {
        let node = self.harness.get_by_role_and_label(Role::Button, button);
        !node.accesskit_node().is_disabled()
    }

    /// Returns whether the user can type in a field. One that waits for something, such as the
    /// end of a write, is a text that is read only, and is not disabled.
    pub fn is_enabled_field(&self, name: &str) -> bool {
        let node = self.harness.get_by_label(name);
        let node = node.accesskit_node();
        !node.is_disabled() && !node.is_read_only()
    }

    pub fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.steps(3);
    }

    pub fn save(&mut self) {
        self.key(Modifiers::COMMAND, Key::S);
    }

    pub fn undo(&mut self) {
        self.key(Modifiers::COMMAND, Key::Z);
    }

    pub fn redo(&mut self) {
        self.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    }

    /// Applies commands as another part of the program does, while the user is in
    /// the middle of an action.
    pub fn apply(&mut self, json: &str) {
        let commands = nf_app::command::from_json(json).expect("commands are valid");
        let app = self.harness.state_mut();
        app.apply("Other", &commands, 0.0).expect("commands apply");
        self.steps(2);
    }

    /// Opens the context menu at a place.
    pub fn menu(&mut self, position: Pos2) {
        self.pointer(position);
        for pressed in [true, false] {
            self.harness.event(Event::PointerButton {
                pos: position,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.harness.step();
        }
        self.steps(3);
    }

    /// Chooses an entry of the context menu at a place.
    pub fn choose(&mut self, position: Pos2, entry: &str) {
        self.menu(position);
        self.press(entry);
        self.settle();
    }

    /// Replaces the text of the field that has the focus.
    pub fn write(&mut self, text: &str) {
        self.key(Modifiers::COMMAND, Key::A);
        self.harness.event(Event::Text(text.to_owned()));
        self.steps(3);
    }

    /// Brings a widget of a panel into view.
    pub fn reveal(&mut self, name: &str) {
        self.harness.get_by_label(name).scroll_to_me();
        // egui scrolls in several frames, and starts in the second one.
        self.steps(3);
        let mut last = None;
        for _ in 0..20 {
            let place = Some(self.harness.get_by_label(name).rect());
            if place == last {
                break;
            }
            last = place;
            self.steps(1);
        }
    }

    /// Puts a text into a field, whose entry goes on.
    pub fn type_into(&mut self, field: &str, text: &str) {
        self.reveal(field);
        self.click(field);
        if text.is_empty() {
            self.key(Modifiers::COMMAND, Key::A);
            self.key(Modifiers::NONE, Key::Backspace);
        } else {
            self.write(text);
        }
    }

    /// Puts a text into a field and ends the entry.
    pub fn enter(&mut self, field: &str, text: &str) {
        self.type_into(field, text);
        // Enter starts a line in some fields.
        self.key(Modifiers::NONE, Key::Tab);
        self.settle();
    }

    /// Chooses a line of a list.
    pub fn pick(&mut self, list: &str, line: &str) {
        self.reveal(list);
        self.click(list);
        self.press(line);
        self.settle();
    }

    /// Clicks a button of a panel. One that has just moved is dimmed for a moment.
    pub fn push(&mut self, button: &str) {
        self.reveal(button);
        let node = self.harness.get_by_label(button);
        if node.accesskit_node().is_disabled() {
            self.wait(0.6);
        }
        self.click(button);
        self.settle();
    }

    /// Returns the value of a field or a list.
    pub fn value(&self, name: &str) -> String {
        let node = self.harness.get_by_label(name);
        node.accesskit_node().value().unwrap_or_default()
    }

    /// Selects an item of the graph.
    pub fn select(&mut self, name: &str) {
        self.click_at(self.center(name));
    }

    /// Adds items to the selection.
    pub fn select_more(&mut self, names: &[&str]) {
        for name in names {
            let position = self.center(name);
            self.pointer(position);
            self.button(position, true, Modifiers::SHIFT);
            self.button(position, false, Modifiers::SHIFT);
        }
        self.settle();
    }

    /// Selects several items.
    pub fn select_all(&mut self, names: &[&str]) {
        self.select(names[0]);
        self.select_more(&names[1..]);
    }

    /// Runs an action and returns the text that it puts on the clipboard.
    pub fn clipboard(&mut self, action: impl FnOnce(&mut Harness<'static, App>)) -> Option<String> {
        action(&mut self.harness);
        let mut copied = None;
        for _ in 0..5 {
            self.harness.step();
            let commands = &self.harness.output().platform_output.commands;
            for command in commands {
                if let eframe::egui::OutputCommand::CopyText(text) = command {
                    copied = Some(text.clone());
                }
            }
        }
        self.settle();
        copied
    }

    /// Presses the key for a copy.
    pub fn copy(&mut self) -> Option<String> {
        self.clipboard(|harness| harness.event(Event::Copy))
    }

    /// Presses the key for a paste while the clipboard has `text`.
    pub fn paste(&mut self, text: &str) {
        self.harness.event(Event::Paste(text.to_owned()));
        self.settle();
    }

    pub fn click_at(&mut self, position: Pos2) {
        self.pointer(position);
        self.button(position, true, Modifiers::NONE);
        self.button(position, false, Modifiers::NONE);
        self.settle();
    }

    /// Presses the button at a place and moves the pointer in steps.
    pub fn grab_at(&mut self, start: Pos2, end: Pos2) {
        self.pointer(start);
        self.button(start, true, Modifiers::NONE);
        for part in [0.3, 0.6, 1.0] {
            self.pointer(start + (end - start) * part);
        }
    }

    pub fn drag_at(&mut self, start: Pos2, end: Pos2) {
        self.grab_at(start, end);
        self.release(end);
    }

    /// Returns the centre of a block, a note or a port.
    pub fn center(&self, name: &str) -> Pos2 {
        self.harness.get_by_label(name).rect().center()
    }

    pub fn pointer(&mut self, position: Pos2) {
        self.harness.event(Event::PointerMoved(position));
        self.harness.step();
    }

    pub fn button(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        let event = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.harness.event_modifiers(event, modifiers);
        self.harness.step();
    }

    /// Presses the button on a block and moves the pointer in steps.
    pub fn grab(&mut self, name: &str, offset: Vec2) -> Pos2 {
        let start = self.center(name);
        self.pointer(start);
        self.button(start, true, Modifiers::NONE);
        for part in [0.3, 0.6, 1.0] {
            self.pointer(start + offset * part);
        }
        start + offset
    }

    pub fn release(&mut self, position: Pos2) {
        self.button(position, false, Modifiers::NONE);
        self.settle();
    }

    pub fn drag(&mut self, name: &str, offset: Vec2) {
        let end = self.grab(name, offset);
        self.release(end);
    }

    pub fn double_click(&mut self, name: &str) {
        let position = self.center(name);
        self.double_click_at(position);
    }

    pub fn double_click_at(&mut self, position: Pos2) {
        self.pointer(position);
        // An earlier click would make three.
        self.steps(30);
        for pressed in [true, false, true, false] {
            self.button(position, pressed, Modifiers::NONE);
        }
        self.settle();
    }

    /// Tells the editor that files have changed.
    pub fn signal(&mut self) {
        self.watcher.signal(Change::All);
        self.steps(3);
    }

    /// Asks the window to close, as the button of its frame does.
    pub fn close(&mut self) {
        let input = self.harness.input_mut();
        let viewport = input.viewports.get_mut(&input.viewport_id);
        let viewport = viewport.expect("window has a state");
        viewport.events.push(eframe::egui::ViewportEvent::Close);
        self.harness.step();
        let input = self.harness.input_mut();
        for viewport in input.viewports.values_mut() {
            viewport.events.clear();
        }
        self.steps(2);
    }
}
