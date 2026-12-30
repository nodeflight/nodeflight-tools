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

//! Commands of `nfdevice`: command line, texts and exit codes over
//! [`nf_device`].
//!
//! [`run`] executes a command line. A [`Connector`] opens the port, so tests
//! pass a simulated device.

mod cli;
mod connect;
mod console;
mod deploy;
mod failure;
mod files;
mod info;
mod local;
mod log;
mod monitor;
mod pull;
mod record;
mod reset;
mod show;
mod stream;
mod update;
mod vars;

use std::ffi::OsString;
use std::io::Write;

use clap::Parser;

pub use nf_device::{ConnectError, Connector};

use cli::{Cli, Command};
use console::Console;
use failure::Failure;

/// Result of a command that did its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Success,
    /// The device or a comparison has a problem, which the output names.
    Findings,
}

/// Runs a command line, whose first item is the name of the program. Returns
/// the exit code: 0 for success, 1 for a problem that the device or a
/// comparison reports, 2 for usage and I/O.
pub fn run<C: Connector>(
    arguments: impl IntoIterator<Item = OsString>,
    connector: &C,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let mut console = Console::new(out, err);
    let cli = match Cli::try_parse_from(arguments) {
        Ok(cli) => cli,
        Err(error) => return cli::report(&error, &mut console),
    };
    match execute(&cli, connector, &mut console) {
        Ok(Status::Success) => 0,
        Ok(Status::Findings) => 1,
        Err(failure) => {
            console.failure(&failure);
            failure.exit_code()
        }
    }
}

fn execute<C: Connector>(
    cli: &Cli,
    connector: &C,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    connect::wait(cli, connector)?;
    if let Command::Update(arguments) = &cli.command {
        return update::run(arguments, cli.port.as_deref(), connector, console);
    }
    let port = connect::port(cli.port.as_deref(), connector)?;
    match &cli.command {
        Command::Deploy(arguments) => deploy::run(arguments, &port, console),
        Command::Get(arguments) => files::get(arguments, &port, console),
        Command::Info(arguments) => info::run(arguments, &port, console),
        Command::Log(arguments) => log::run(arguments, &port, console),
        Command::Ls(arguments) => files::ls(arguments, &port, console),
        Command::Monitor(arguments) => monitor::run(arguments, &port, console),
        Command::Pull(arguments) => pull::run(arguments, &port, console),
        Command::Put(arguments) => files::put(arguments, &port, console),
        Command::Record(arguments) => record::run(arguments, &port, console),
        Command::Reset => reset::run(&port, console),
        Command::Rm(arguments) => files::rm(arguments, &port, console),
        Command::Update(_) => unreachable!("update opens its port itself"),
        Command::Vars(arguments) => vars::run(arguments, &port, console),
    }
}
