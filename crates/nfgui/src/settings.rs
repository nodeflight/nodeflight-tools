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

//! Content of the window with the settings.

use std::path::Path;

use eframe::egui::{Label, Rect, RichText, Role, ThemePreference, Ui, WidgetInfo};

use crate::catalog::CatalogView;
use crate::command::{Request, ViewCommand};

const THEMES: [(ThemePreference, &str); 3] = [
    (ThemePreference::System, "System"),
    (ThemePreference::Light, "Light"),
    (ThemePreference::Dark, "Dark"),
];

/// Paths on this computer that the user has chosen.
pub struct Paths<'a> {
    /// Program for simulations.
    pub firmware: Option<&'a Path>,
    /// Output directory of the firmware.
    pub firmware_builds: Option<&'a Path>,
}

/// Shows the settings. Each one applies with the click. Returns the places that AI clients do
/// not see.
pub fn content(
    ui: &mut Ui,
    view: CatalogView,
    paths: Paths<'_>,
    requests: &mut Vec<Request>,
) -> [Rect; 2] {
    let theme = ui.options(|options| options.theme_preference);
    if let Some(theme) = choice(ui, "Theme", THEMES, theme) {
        requests.push(Request::ChooseTheme(theme));
    }
    if ui.ctx().system_theme().is_none() {
        ui.weak("The system reports no theme, System is dark");
    }
    let views = CatalogView::ALL.map(|view| (view, view.title()));
    if let Some(view) = choice(ui, "Catalog view", views, view) {
        requests.push(Request::View(ViewCommand::ShowCatalog(view)));
    }
    heading(ui, "Native firmware for simulations");
    let firmware = path(ui, paths.firmware);
    if ui.button("Choose native firmware...").clicked() {
        requests.push(Request::ChooseFirmware);
    }
    heading(ui, "Firmware builds");
    let firmware_builds = path(ui, paths.firmware_builds);
    if ui.button("Choose firmware builds...").clicked() {
        requests.push(Request::ChooseFirmwareBuilds);
    }
    heading(ui, "Panels");
    if ui.button("Restore default places").clicked() {
        requests.push(Request::RestorePanels);
    }
    [firmware, firmware_builds]
}

/// Shows a path, and returns its place.
fn path(ui: &mut Ui, path: Option<&Path>) -> Rect {
    let label = match path {
        Some(path) => Label::new(path.display().to_string()).truncate(),
        None => Label::new(RichText::new("None").weak()),
    };
    ui.add(label).rect
}

fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong());
}

/// Shows the options of a setting. Returns another one than `present` that the user clicks.
fn choice<T: Copy + PartialEq, const N: usize>(
    ui: &mut Ui,
    title: &str,
    options: [(T, &str); N],
    present: T,
) -> Option<T> {
    heading(ui, title);
    let mut chosen = None;
    ui.horizontal(|ui| {
        for (option, name) in options {
            let is_present = option == present;
            let button = ui.radio(is_present, name);
            // The panel Catalog has buttons for its view as well.
            button.widget_info(|| {
                let name = format!("{title} {name}");
                WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), is_present, name)
            });
            if button.clicked() && !is_present {
                chosen = Some(option);
            }
        }
    });
    chosen
}
