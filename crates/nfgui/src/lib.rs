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

mod analyst;
mod app;
mod bars;
mod catalog;
mod command;
mod dialogs;
mod dock;
mod document;
mod host;
mod inspector;
mod kept;
mod panels;
mod pins;
mod press;
mod stages;
mod tabs;
mod toasts;

use std::path::Path;

use eframe::egui::ViewportBuilder;

pub use app::App;
pub use catalog::CatalogView;
pub use command::{Action, Request, ViewCommand};
pub use dock::PanelKind;
pub use host::{FileChoice, Host, System, Wake};
pub use tabs::TabId;

/// Name in the title bar.
const TITLE: &str = "NodeFlight";
/// Name of the window class and of the directory with the state of the program.
const APP_ID: &str = "nfgui";

/// OpenGL on Linux, where virtual machines and X servers without graphics card
/// have it in software. Windows and macOS have it in old versions only.
const RENDERER: eframe::Renderer = if cfg!(any(windows, target_os = "macos")) {
    eframe::Renderer::Wgpu
} else {
    eframe::Renderer::Glow
};

/// Opens the window with `project`, and returns when the user closes it.
pub fn run(project: Option<&Path>) -> eframe::Result {
    let state = System.state_directory();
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
    let project = project.map(Path::to_owned);
    let app = move |cc: &eframe::CreationContext<'_>| -> Result<Box<dyn eframe::App>, _> {
        let app = App::new(&cc.egui_ctx, Box::new(System), project.as_deref());
        Ok(Box::new(app))
    };
    eframe::run_native(APP_ID, options, Box::new(app))
}
