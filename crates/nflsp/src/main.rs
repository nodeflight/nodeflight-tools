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

//! Language server of NodeFlight on stdin and stdout.

use std::process::ExitCode;
use std::sync::Arc;

use nflsp::language::storage::Disk;
use nflsp::server::{Outcome, serve};

const USAGE: &str = "\
Language server for the files of NodeFlight, on stdin and stdout

Usage: nflsp [--stdio]

Options:
  --stdio        Use stdin and stdout, as without the option
  -h, --help     Print the arguments
  -V, --version  Print the version
";

/// Threads that compute answers. Each request takes one, so further ones wait.
const MAX_THREADS: usize = 8;

fn main() -> ExitCode {
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            // Clients pass it to every server that has several transports.
            "--stdio" => {}
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("nflsp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("[usage error]: Unknown argument `{argument}`");
                return ExitCode::from(2);
            }
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .max_blocking_threads(MAX_THREADS)
        .build();
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("[io error]: Cannot start threads, {error}");
            return ExitCode::from(2);
        }
    };
    let session = serve(tokio::io::stdin(), tokio::io::stdout(), Arc::new(Disk));
    let outcome = runtime.block_on(session);
    // A read of stdin that is in progress never ends.
    runtime.shutdown_background();
    match outcome {
        Outcome::Shutdown => ExitCode::SUCCESS,
        Outcome::Aborted => ExitCode::from(1),
    }
}
