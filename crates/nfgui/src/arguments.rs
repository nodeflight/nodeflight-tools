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

//! Arguments of the command line.

use std::ffi::OsString;
use std::path::PathBuf;

use nf_core::Shown;
use nfgui::{Destination, Invalid, Start};

pub const USAGE: &str = "\
Graphical editor for the projects of NodeFlight

Usage: nfgui [OPTIONS] [project.nfproj]

Arguments:
  [project.nfproj]  Project to open

Options:
  --graph <FILE>         Graph to show: its project path, or the file in an
                         annotation `#@ origin` of a netlist
  --instance <INSTANCE>  Instance of the graph, from the top graph on. Needs --graph
  --block <BLOCK>        Block to select in the graph. Needs --graph
  -h, --help             Print the arguments
  -V, --version          Print the version
";

const PROJECT: &str = "[project.nfproj]";
const GRAPH: &str = "--graph <FILE>";
const INSTANCE: &str = "--instance <INSTANCE>";
const BLOCK: &str = "--block <BLOCK>";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Open(Option<Start>),
    /// Becomes the native firmware. The editor starts itself this way for a simulation, and
    /// the usage does not have it.
    #[cfg(target_os = "linux")]
    Launch {
        /// Process ID of the editor.
        parent: u32,
        firmware: PathBuf,
    },
}

/// Parses the arguments after the name of the program. The error is the headline of a usage
/// error.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    #[cfg(target_os = "linux")]
    if let Some(launch) = launch(&arguments) {
        return Ok(launch);
    }
    let mut arguments = arguments.into_iter();
    let mut project = None;
    let [mut graph, mut instance, mut block] = [const { None }; 3];
    let mut has_options = true;
    while let Some(argument) = arguments.next() {
        if !has_options || !argument.as_encoded_bytes().starts_with(b"-") {
            if project.is_some() {
                return Err(unknown(&argument));
            }
            if argument.is_empty() {
                return Err(format!("Missing value of `{PROJECT}`"));
            }
            project = Some(PathBuf::from(argument));
            continue;
        }
        // Every option and every valid value is Unicode text.
        let text = argument.to_str().ok_or_else(|| unknown(&argument))?;
        let (name, attached) = match text.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (text, None),
        };
        let (option, value) = match (name, &attached) {
            ("-h" | "--help", None) => return Ok(Command::Help),
            ("-V" | "--version", None) => return Ok(Command::Version),
            ("--", None) => {
                has_options = false;
                continue;
            }
            ("--graph", _) => (GRAPH, &mut graph),
            ("--instance", _) => (INSTANCE, &mut instance),
            ("--block", _) => (BLOCK, &mut block),
            _ => return Err(unknown(&argument)),
        };
        let given = match attached {
            Some(value) => value,
            // A path can begin with `-`, and then needs the form with `=`.
            None => match arguments.next() {
                Some(next) if !next.as_encoded_bytes().starts_with(b"-") => {
                    let next = next.into_string();
                    next.map_err(|value| invalid(&value.display().to_string(), option))?
                }
                _ => String::new(),
            },
        };
        if given.is_empty() {
            return Err(format!("Missing value of `{option}`"));
        }
        if value.replace(given).is_some() {
            return Err(format!("Duplicate argument `{option}`"));
        }
    }
    let destination = match (graph, &instance, &block) {
        (None, None, None) => None,
        (None, _, _) => return Err(format!("Missing argument `{GRAPH}`")),
        (Some(graph), _, _) => {
            let (instance, block) = (instance.as_deref(), block.as_deref());
            let destination = Destination::new(&graph, instance, block);
            Some(destination.map_err(|part| match part {
                Invalid::Graph => format!("{}, expected project path", invalid(&graph, GRAPH)),
                Invalid::Instance => invalid(instance.unwrap_or_default(), INSTANCE),
                Invalid::Block => invalid(block.unwrap_or_default(), BLOCK),
            })?)
        }
    };
    match (project, destination) {
        (None, None) => Ok(Command::Open(None)),
        (None, Some(_)) => Err(format!("Missing argument `{PROJECT}`")),
        (Some(project), destination) => Ok(Command::Open(Some(Start {
            project,
            destination,
        }))),
    }
}

/// Returns the command that the editor gives itself. No other valid one has three arguments
/// without an option.
#[cfg(target_os = "linux")]
fn launch(arguments: &[OsString]) -> Option<Command> {
    let [command, parent, firmware] = arguments else {
        return None;
    };
    let parent = parent.to_str()?.parse().ok()?;
    let firmware = PathBuf::from(firmware);
    (command == nfgui::LAUNCH).then_some(Command::Launch { parent, firmware })
}

fn invalid(value: &str, option: &str) -> String {
    format!("Invalid value `{}` of `{option}`", Shown(value))
}

fn unknown(argument: &OsString) -> String {
    let argument = argument.display().to_string();
    format!("Unknown argument `{}`", Shown(&argument))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Result<Command, String> {
        parse(arguments.iter().map(Into::into))
    }

    fn open(project: &str, destination: Option<Destination>) -> Result<Command, String> {
        Ok(Command::Open(Some(Start {
            project: project.into(),
            destination,
        })))
    }

    #[test]
    fn arguments_come_in_any_order() {
        let place = |graph, instance, block| {
            let destination = Destination::new(graph, instance, block);
            Some(destination.expect("names are valid"))
        };
        assert_eq!(parsed(&[]), Ok(Command::Open(None)));
        assert_eq!(parsed(&["a.nfproj"]), open("a.nfproj", None));
        assert_eq!(parsed(&["--", "-a"]), open("-a", None));
        let graph = open("a", place("b.nfgraph", None, None));
        assert_eq!(parsed(&["a", "--graph", "b.nfgraph"]), graph);
        let block = open("a", place("b.nfgraph", None, Some("lp")));
        assert_eq!(parsed(&["--block=lp", "a", "--graph", "b.nfgraph"]), block);
        let instance = open("a", place("-w/b.nfgraph", Some("m/n"), Some("lp")));
        let words = ["--graph=-w/b.nfgraph", "--instance", "m/n", "--block", "lp"];
        assert_eq!(parsed(&[&words[..], &["a"]].concat()), instance);
        for (option, command) in [
            ("-h", Command::Help),
            ("--help", Command::Help),
            ("-V", Command::Version),
            ("--version", Command::Version),
        ] {
            assert_eq!(parsed(&["a", option]), Ok(command));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_editor_starts_the_firmware_by_arguments_of_its_own() {
        let launch = |firmware: &str| {
            let firmware = firmware.into();
            let parent = 12;
            Ok(Command::Launch { parent, firmware })
        };
        assert_eq!(parsed(&[nfgui::LAUNCH, "12", "/a/b"]), launch("/a/b"));
        assert_eq!(parsed(&[nfgui::LAUNCH, "12", "-a"]), launch("-a"));
        // The name of a project can be the same.
        assert_eq!(parsed(&[nfgui::LAUNCH]), open(nfgui::LAUNCH, None));
        let error = Err("Unknown argument `x`".to_owned());
        assert_eq!(parsed(&[nfgui::LAUNCH, "x", "/a/b"]), error);
        assert!(!USAGE.contains(nfgui::LAUNCH));
    }

    #[test]
    fn other_arguments_are_usage_errors() {
        let long = "a".repeat(2000);
        for (arguments, expected) in [
            (&["a", "b"][..], "Unknown argument `b`"),
            (&["a", "--edit"], "Unknown argument `--edit`"),
            (&["a", "--help=x"], "Unknown argument `--help=x`"),
            (&[""], "Missing value of `[project.nfproj]`"),
            (
                &["--graph", "a.nfgraph"],
                "Missing argument `[project.nfproj]`",
            ),
            (&["a", "--block", "x"], "Missing argument `--graph <FILE>`"),
            (&["a", "--instance=x"], "Missing argument `--graph <FILE>`"),
            (&["a", "--graph"], "Missing value of `--graph <FILE>`"),
            (
                &["a", "--graph", "--block", "x"],
                "Missing value of `--graph <FILE>`",
            ),
            (
                &["a", "--graph=b", "--block="],
                "Missing value of `--block <BLOCK>`",
            ),
            (
                &["a", "--graph=b", "--graph", "c"],
                "Duplicate argument `--graph <FILE>`",
            ),
            (
                &["a", "--graph=/b.nfgraph"],
                "Invalid value `/b.nfgraph` of `--graph <FILE>`, expected project path",
            ),
            (
                &["a", "--graph=b", "--block", "x y"],
                "Invalid value `x y` of `--block <BLOCK>`",
            ),
            (
                &["a", "--graph=b", "--instance", "x//y"],
                "Invalid value `x//y` of `--instance <INSTANCE>`",
            ),
        ] {
            assert_eq!(parsed(arguments), Err(expected.to_owned()), "{arguments:?}");
        }
        assert!(parsed(&["a", "--graph", &long]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_value_without_text_is_a_usage_error() {
        use std::os::unix::ffi::OsStringExt as _;
        let broken = || OsString::from_vec(b"\xff".to_vec());
        let words = ["a".into(), "--graph".into(), broken()];
        let error = parse(words).expect_err("value is no text");
        assert!(error.starts_with("Invalid value `"), "{error}");
        // The path of a project can be anything.
        assert!(matches!(parse([broken()]), Ok(Command::Open(Some(_)))));
    }
}
