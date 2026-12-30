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

mod arguments;

use std::io::IsTerminal as _;
use std::process::ExitCode;

use nfgui::{Elsewhere, End};

use arguments::{Command, USAGE};

fn main() -> ExitCode {
    let start = match arguments::parse(std::env::args_os().skip(1)) {
        Ok(Command::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("nfgui {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Command::Open(start)) => start,
        #[cfg(target_os = "linux")]
        Ok(Command::Launch { parent, firmware }) => {
            eprintln!("{}", nf_sim::become_firmware(parent, &firmware));
            return ExitCode::FAILURE;
        }
        Err(headline) => {
            eprintln!("[usage error]: {headline}");
            return ExitCode::from(2);
        }
    };
    let is_jump = start
        .as_ref()
        .is_some_and(|start| start.destination.is_some());
    match nfgui::run(start) {
        Ok(End::Closed) => ExitCode::SUCCESS,
        Ok(End::Elsewhere(elsewhere)) => report(elsewhere, is_jump),
        Err(error) => {
            eprintln!("[gui error]: Cannot open window, {error}");
            ExitCode::FAILURE
        }
    }
}

/// Tells what has come of a project that another editor has open. `is_jump` is for a start
/// that names a graph.
fn report(elsewhere: Elsewhere, is_jump: bool) -> ExitCode {
    let code = match elsewhere {
        Elsewhere::InFront => return ExitCode::SUCCESS,
        Elsewhere::Behind { .. } | Elsewhere::Unasked { .. } => ExitCode::SUCCESS,
        Elsewhere::Silent { .. } => ExitCode::FAILURE,
    };
    eprintln!("{elsewhere}");
    // A text editor can jump often, and the running editor shows the graph and asks for
    // attention.
    let is_shown = is_jump && matches!(elsewhere, Elsewhere::Behind { .. });
    // A start from a file manager has nobody who reads the line.
    if !is_shown
        && !std::io::stderr().is_terminal()
        && let Err(error) = nfgui::show_message(&elsewhere.to_string())
    {
        eprintln!("[gui error]: Cannot open window, {error}");
    }
    code
}
