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

//! Graphical editor of NodeFlight.

// Release builds for Windows open no console window beside the editor.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

const USAGE: &str = "\
Graphical editor for the projects of NodeFlight

Usage: nfgui

Options:
  -h, --help     Print the arguments
  -V, --version  Print the version
";

fn main() -> ExitCode {
    if let Some(argument) = std::env::args_os().nth(1) {
        match argument.to_str() {
            Some("-h" | "--help") => print!("{USAGE}"),
            Some("-V" | "--version") => println!("nfgui {}", env!("CARGO_PKG_VERSION")),
            _ => {
                let argument = argument.display();
                eprintln!("[usage error]: Unknown argument `{argument}`");
                return ExitCode::from(2);
            }
        }
        return ExitCode::SUCCESS;
    }
    match nfgui::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[gui error]: Cannot open window, {error}");
            ExitCode::FAILURE
        }
    }
}
