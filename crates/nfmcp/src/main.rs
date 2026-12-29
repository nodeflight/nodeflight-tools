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
//! `nfmcp`: MCP server for one NodeFlight project, on stdin and stdout.
//!
//! The tools are those of [`nf_mcp`]. Stdout has the messages of the protocol
//! only; errors for the user go to stderr.

mod arguments;
mod host;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use nf_app::Access;
use nf_core::format::{self, FileKind, Format};
use nf_core::netlist::Directory;
use nf_mcp::Server;
use rmcp::{ServiceExt, transport};

use arguments::{Command, USAGE};
use host::Headless;

/// Reason why the server does not start or ends early.
enum Failure {
    /// Text of the error of the project file.
    Project(String),
    /// Text of an error of the connection or the system.
    Run(String),
}

fn main() -> ExitCode {
    let command = match arguments::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(headline) => {
            eprintln!("[usage error]: {headline}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Help => print(&format!("{USAGE}\n\n{}\n", arguments::HELP)),
        Command::Version => print(&format!("nfmcp {}\n", env!("CARGO_PKG_VERSION"))),
        Command::Serve { project, consent } => serve(&project, consent),
    };
    let (error, code) = match result {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Failure::Project(error)) => (error, 1),
        Err(Failure::Run(error)) => (error, 2),
    };
    eprintln!("{error}");
    ExitCode::from(code)
}

fn print(text: &str) -> Result<(), Failure> {
    let result = io::stdout().write_all(text.as_bytes());
    result.map_err(|error| Failure::Run(format!("[io error]: Cannot write stdout, {error}")))
}

/// Serves the project until the end of stdin.
fn serve(path: &Path, consent: Access) -> Result<(), Failure> {
    let host = open(path, consent).map_err(Failure::Project)?;
    // One thread: the calls take turns at the project anyway.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build();
    let runtime = runtime
        .map_err(|error| Failure::Run(format!("[io error]: Cannot start threads, {error}")))?;
    let session = async {
        let server = Server::headless(host).serve(transport::stdio()).await;
        let server = server.map_err(|error| error.to_string())?;
        server.waiting().await.map_err(|error| error.to_string())
    };
    let result = runtime.block_on(session);
    // A read of stdin that is in progress never ends.
    runtime.shutdown_background();
    match result {
        Ok(_) => Ok(()),
        Err(error) => Err(Failure::Run(format!(
            "[protocol error]: Cannot continue session, {error}"
        ))),
    }
}

/// Opens the project, or returns the text of the error.
fn open(path: &Path, consent: Access) -> Result<Headless<Directory>, String> {
    let shown = path.display().to_string();
    match FileKind::of_path(&shown) {
        Some(FileKind::Kdl(Format::Project)) => {}
        Some(_) => return Err(format::unsupported_suffix(&shown).to_string()),
        None => return Err(format::unknown_suffix(&shown).to_string()),
    }
    let directory = Directory(path.parent().unwrap_or(Path::new("")).to_owned());
    // A path with a suffix has a name.
    let name = path.file_name().unwrap_or_default().display().to_string();
    let host = Headless::open(directory, &name, consent);
    host.map_err(|error| error.to_string())
}
