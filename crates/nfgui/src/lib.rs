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

mod app;
mod dock;

use eframe::egui::ViewportBuilder;

pub use app::App;

/// Name in the title bar.
const TITLE: &str = "NodeFlight";
/// Name of the window class and of the directory with the stored window.
const APP_ID: &str = "nfgui";

/// OpenGL on Linux, where virtual machines and X servers without graphics card
/// have it in software. Windows and macOS have it in old versions only.
const RENDERER: eframe::Renderer = if cfg!(any(windows, target_os = "macos")) {
    eframe::Renderer::Wgpu
} else {
    eframe::Renderer::Glow
};

/// Opens the window and returns when the user closes it.
pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id(APP_ID)
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([720.0, 440.0]),
        renderer: RENDERER,
        ..Default::default()
    };
    eframe::run_native(APP_ID, options, Box::new(|_| Ok(Box::new(App::default()))))
}
