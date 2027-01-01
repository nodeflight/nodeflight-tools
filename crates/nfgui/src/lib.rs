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

//! Window of the graphical editor.
//!
//! [`App`] is the window. It takes files, watch, dialogs and the state directory from
//! a [`Host`]. Every change of a project is a batch of commands of `nf-app` that
//! `nf-diagram` or a panel makes; the window writes no text of a file by itself.
//!
//! Widgets do not change anything while a frame is drawn. They make a [`Request`] that
//! names the state of the project that the user saw, and the window carries it out at
//! the end of the frame. A [`ViewCommand`] changes only what the window shows.
//!
//! AI clients work beside the window on the same project, through a server of `nf-mcp` in
//! threads of its own. The window takes their edits between two frames.
//!
//! The port of a device belongs to a thread of its own, which the window never waits for. It
//! sends the state of the device as messages.

// The helpers of the tests name the library as the other test binaries do.
#[cfg(test)]
extern crate self as nfgui;

mod analyst;
mod app;
mod arrangement;
mod bars;
mod build;
mod builds;
mod catalog;
mod changes;
mod channel;
mod claim;
mod client;
mod command;
mod consent;
mod device;
mod dialogs;
mod dock;
mod document;
mod focus;
mod guard;
mod host;
mod inspector;
mod jump;
mod kept;
mod new_project;
mod panels;
mod picture;
mod pins;
pub mod plot;
mod plotter;
mod press;
mod problems;
mod raise;
mod reason;
mod renames;
mod settings;
mod shortcuts;
mod sight;
mod simulation;
mod space;
mod stages;
mod start;
mod steady;
mod tabs;
mod theme;
mod toasts;
mod windows;
mod words;

use eframe::egui::{CentralPanel, Key, Label, Ui, ViewportBuilder, ViewportCommand};

use app::Opening;
use claim::Attempt;
use kept::Kept;

pub use app::App;
pub use catalog::CatalogView;
pub use claim::Elsewhere;
pub use command::{Action, Request, ViewCommand};
pub use device::{Assignment, DeviceAccess, Line};
pub use dock::PanelKind;
pub use host::{DirectoryUse, FileChoice, FirmwareStart, Host, System, Wake};
pub use start::{Destination, Invalid, Start};
pub use tabs::TabId;

/// Name in the title bar.
const TITLE: &str = "NodeFlight";
/// Name of the window class and of the directory with the state of the program.
const APP_ID: &str = "nfgui";

/// First argument of the program when it becomes the native firmware for a simulation. The
/// process ID of the editor and the path of the firmware follow.
pub const LAUNCH: &str = "launch-firmware";

/// OpenGL on Linux, where virtual machines and X servers without graphics card
/// have it in software. Windows and macOS have it in old versions only.
const RENDERER: eframe::Renderer = if cfg!(any(windows, target_os = "macos")) {
    eframe::Renderer::Wgpu
} else {
    eframe::Renderer::Glow
};

/// How a run of the editor ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The user has closed the window.
    Closed,
    /// Another editor has the project open, and no window has opened.
    Elsewhere(Elsewhere),
}

/// Opens the window with a project, and returns when the user closes it. When another
/// editor has the project open, that one gets the request to show it.
pub fn run(start: Option<Start>) -> eframe::Result<End> {
    let state = System.state_directory();
    let opening = match start {
        None => None,
        Some(start) => {
            let lease = match claim::attempt(&Kept::new(state.clone()), &start.project) {
                Attempt::Leased(lease) => Ok(lease),
                Attempt::Elsewhere(holder) => holder.ask(start.destination.as_ref()),
            };
            match lease {
                Ok(lease) => Some(Opening { start, lease }),
                Err(elsewhere) => return Ok(End::Elsewhere(elsewhere)),
            }
        }
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id(APP_ID)
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([720.0, 440.0]),
        renderer: RENDERER,
        persist_window: state.is_some(),
        persistence_path: state.map(|directory| directory.join("window.ron")),
        ..Default::default()
    };
    let app = move |cc: &eframe::CreationContext<'_>| -> Result<Box<dyn eframe::App>, _> {
        let app = App::start(&cc.egui_ctx, Box::new(System), opening);
        Ok(Box::new(app))
    };
    eframe::run_native(APP_ID, options, Box::new(app))?;
    Ok(End::Closed)
}

/// Shows a text in a small window until the user closes it.
pub fn show_message(text: &str) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id(APP_ID)
            .with_inner_size([540.0, 100.0])
            .with_resizable(false),
        renderer: RENDERER,
        persist_window: false,
        // Never written. Without a path, the window library creates a directory of its
        // own, and the file of the editor has the size of the other window.
        persistence_path: System
            .state_directory()
            .map(|state| state.join("message.ron")),
        centered: true,
        ..Default::default()
    };
    let app = Message(text.to_owned());
    eframe::run_native(APP_ID, options, Box::new(|_| Ok(Box::new(app))))
}

/// Window with a text and a button to close it.
struct Message(String);

impl eframe::App for Message {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        CentralPanel::default().show(ui, |ui| {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                ui.add(Label::new(&self.0).wrap());
                ui.add_space(12.0);
                let is_closed = ui.button("Close").clicked();
                let keys = [Key::Escape, Key::Enter];
                if is_closed || ui.input(|input| keys.iter().any(|key| input.key_pressed(*key))) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
            });
        });
    }

    /// Nothing of this window is kept.
    fn persist_egui_memory(&self) -> bool {
        false
    }
}
