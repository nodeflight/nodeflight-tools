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

use std::ffi::OsString;
use std::io::IsTerminal as _;
use std::path::Path;
use std::process::ExitCode;

use nfgui::{Elsewhere, End};

const USAGE: &str = "\
Graphical editor for the projects of NodeFlight

Usage: nfgui [OPTIONS] [project.nfproj]

Arguments:
  [project.nfproj]  Project to open

Options:
  -h, --help     Print the arguments
  -V, --version  Print the version
";

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let project = match &arguments[..] {
        [] => None,
        [argument] => match argument.to_str() {
            Some("-h" | "--help") => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                println!("nfgui {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            Some(option) if option.starts_with('-') => return unknown(argument),
            _ => Some(Path::new(argument)),
        },
        [_, argument, ..] => return unknown(argument),
    };
    match nfgui::run(project) {
        Ok(End::Closed) => ExitCode::SUCCESS,
        Ok(End::Elsewhere(elsewhere)) => report(elsewhere),
        Err(error) => {
            eprintln!("[gui error]: Cannot open window, {error}");
            ExitCode::FAILURE
        }
    }
}

/// Tells what has come of a project that another editor has open.
fn report(elsewhere: Elsewhere) -> ExitCode {
    let code = match elsewhere {
        Elsewhere::InFront => return ExitCode::SUCCESS,
        Elsewhere::Behind { .. } => ExitCode::SUCCESS,
        Elsewhere::Silent { .. } => ExitCode::FAILURE,
    };
    eprintln!("{elsewhere}");
    // A start from a file manager has nobody who reads the line.
    if !std::io::stderr().is_terminal()
        && let Err(error) = nfgui::show_message(&elsewhere.to_string())
    {
        eprintln!("[gui error]: Cannot open window, {error}");
    }
    code
}

fn unknown(argument: &OsString) -> ExitCode {
    let argument = argument.display();
    eprintln!("[usage error]: Unknown argument `{argument}`");
    ExitCode::from(2)
}
