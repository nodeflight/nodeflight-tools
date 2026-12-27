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

//! The editor without a display.

use std::process::Command;

use eframe::egui::accesskit::Role;
use eframe::egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nfgui::App;

#[test]
fn the_window_shows_an_empty_graph() {
    let size = vec2(1200.0, 760.0);
    let mut harness = Harness::builder()
        .with_size(size)
        .build_eframe(|_| App::default());
    harness.run();
    let tab = harness.get_by_label("Graph").rect();
    let canvas = harness.get_by_role(Role::Canvas).rect();
    assert!(tab.max.y <= canvas.min.y + 1.0, "{tab} {canvas}");
    assert!(canvas.width() > size.x - 5.0 && canvas.height() > size.y - 50.0);
}

#[test]
fn arguments_open_no_window() {
    let run = |argument: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_nfgui"))
            .arg(argument)
            .output();
        let output = output.expect("nfgui runs");
        let text = |bytes| String::from_utf8(bytes).expect("output is UTF-8");
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let (code, out, err) = run("--version");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(out, format!("nfgui {}\n", env!("CARGO_PKG_VERSION")));
    assert!(run("--help").1.contains("Usage: nfgui"));
    let error = "[usage error]: Unknown argument `--none`\n";
    assert_eq!(run("--none"), (Some(2), String::new(), error.to_owned()));
}
