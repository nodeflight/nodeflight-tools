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

//! Several scenarios, as processes in parallel.
//!
//! The output depends on the scenarios and their order alone: not on the number
//! at once, nor on the order in which the runs end.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use nf_core::compile::OutputFile;
use nf_core::output::OutputDirectory;
use nf_sim::Stop;

use crate::cli::RunArgs;
use crate::report::Verdict;
use crate::run::{Checked, file_name, simulate};
use crate::summary::{Entry, ScenarioResult, Summary};
use crate::{Failure, Status};

const TEXT_SUMMARY: &str = "summary.txt";
const JSON_SUMMARY: &str = "summary.json";

/// Run that ended, with its messages for stderr.
struct Ended {
    log: Vec<u8>,
    result: Result<Checked, Failure>,
}

/// Runs the scenarios of the command line, and writes the output of each one
/// into a directory of its own.
pub fn run(arguments: &RunArgs, stop: &Stop) -> Result<Status, Failure> {
    let output = OutputDirectory::check(&arguments.out).map_err(Failure::Run)?;
    let output = output.create().map_err(Failure::Run)?;
    let scenarios = &arguments.scenarios;
    let names = names(scenarios);

    let next = AtomicUsize::new(0);
    let (sender, ended) = mpsc::channel();
    let mut results = Vec::new();
    let mut printed = Ok(());
    thread::scope(|scope| {
        for _ in 0..arguments.jobs().min(scenarios.len()) {
            let sender = sender.clone();
            let (next, names, output) = (&next, &names, &output);
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(scenario) = scenarios.get(index) else {
                        break;
                    };
                    let output = output.subdirectory(&names[index]);
                    let mut log = Vec::new();
                    let result = simulate(arguments, scenario, &output, stop, &mut log);
                    if stop.is_requested() {
                        break;
                    }
                    // The receiver is there until every sender is gone.
                    let _ = sender.send((index, Ended { log, result }));
                }
            });
        }
        drop(sender);
        // Runs that ended before one of an earlier argument.
        let mut waiting = BTreeMap::new();
        for (index, ended) in ended {
            waiting.insert(index, ended);
            while let Some(ended) = waiting.remove(&results.len()) {
                // A closed output does not stop the other runs.
                let written = print(&names[results.len()], &ended);
                if printed.is_ok() {
                    printed = written;
                }
                results.push(match ended.result {
                    Ok(checked) => ScenarioResult::Checked(checked.verdict),
                    Err(_) => ScenarioResult::Error,
                });
            }
        }
    });

    if stop.is_requested() {
        return Err(Failure::Stopped);
    }
    let entries = names.iter().zip(scenarios).zip(results);
    let entries = entries.map(|((name, scenario), result)| Entry {
        name,
        scenario: file_name(scenario),
        result,
    });
    let summary = Summary(entries.collect());
    let text = summary.to_text();
    let file = |name: &str, text: String| OutputFile {
        name: name.to_owned(),
        bytes: text.into_bytes(),
    };
    let files = [
        file(TEXT_SUMMARY, text.clone()),
        file(JSON_SUMMARY, summary.to_json()),
    ];
    output.write(&files).map_err(Failure::Run)?;
    let written = printed.and_then(|()| io::stdout().write_all(text.as_bytes()));
    written.map_err(Failure::output)?;
    Ok(match summary.result() {
        ScenarioResult::Checked(Verdict::Passed) => Status::Success,
        ScenarioResult::Checked(Verdict::Failed) => Status::Failed,
        ScenarioResult::Error => Status::Error,
    })
}

/// Returns the names of the scenarios: the number of the argument, with as many
/// digits as the last one, and the file name without its suffix. The number
/// keeps equal file names apart.
fn names(scenarios: &[PathBuf]) -> Vec<String> {
    let digits = scenarios.len().to_string().len();
    let names = (1..).zip(scenarios).map(|(number, scenario)| {
        let stem = scenario.file_stem().unwrap_or_default();
        format!("{number:0digits$}-{}", stem.to_string_lossy())
    });
    names.collect()
}

/// Prints the messages and the report of a run, each below the name of the
/// scenario.
fn print(name: &str, ended: &Ended) -> io::Result<()> {
    let mut messages = ended.log.clone();
    if let Err(failure) = &ended.result {
        writeln!(messages, "{failure}")?;
    }
    if !messages.is_empty() {
        let head = format!("{name}:\n").into_bytes();
        io::stderr().write_all(&[head, messages].concat())?;
    }
    if let Ok(checked) = &ended.result {
        let text = format!("{name}:\n{}\n", checked.text);
        io::stdout().write_all(text.as_bytes())?;
    }
    Ok(())
}
