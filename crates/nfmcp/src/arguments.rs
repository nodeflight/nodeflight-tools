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

use nf_app::Access;

pub const USAGE: &str = "Usage: nfmcp --access <read|edit> <project.nfproj>";

pub const HELP: &str = "\
MCP server for one NodeFlight project, on stdin and stdout.

Arguments:
  <project.nfproj>   Project file

Options:
  --access <level>   What AI clients can do at most: `read` files, or `edit`
                     them. The `ai` node of the project file limits it per file
  -h, --help         Prints this help
  -V, --version      Prints the version";

const PROJECT: &str = "<project.nfproj>";
const ACCESS: &str = "--access <read|edit>";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Serve { project: PathBuf, consent: Consent },
}

/// Consent of the user. There is no server without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    Read,
    Edit,
}

impl From<Consent> for Access {
    fn from(consent: Consent) -> Self {
        match consent {
            Consent::Read => Self::Read,
            Consent::Edit => Self::Edit,
        }
    }
}

/// Parses the arguments after the name of the program. The error is the
/// headline of a usage error.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut arguments = arguments.into_iter();
    let mut project = None;
    let mut consent = None;
    let mut has_options = true;
    while let Some(argument) = arguments.next() {
        let text = argument.to_str().unwrap_or_default();
        let is_repeated = match text {
            "--help" | "-h" if has_options => return Ok(Command::Help),
            "--version" | "-V" if has_options => return Ok(Command::Version),
            "--" if has_options => {
                has_options = false;
                continue;
            }
            "--access" if has_options => {
                let level = arguments.next().unwrap_or_default();
                consent.replace(parse_consent(&level)?).is_some()
            }
            _ if has_options && text.starts_with("--access=") => {
                let level = OsString::from(&text["--access=".len()..]);
                consent.replace(parse_consent(&level)?).is_some()
            }
            _ if has_options && argument.as_encoded_bytes().starts_with(b"-") => {
                return Err(unknown(&argument));
            }
            _ if project.is_some() => return Err(unknown(&argument)),
            "" if argument.is_empty() => return Err(format!("Missing value of `{PROJECT}`")),
            _ => project.replace(PathBuf::from(argument)).is_some(),
        };
        if is_repeated {
            return Err(format!("Duplicate argument `{ACCESS}`"));
        }
    }
    match (project, consent) {
        (Some(project), Some(consent)) => Ok(Command::Serve { project, consent }),
        (None, _) => Err(format!("Missing argument `{PROJECT}`")),
        (_, None) => Err(format!("Missing argument `{ACCESS}`")),
    }
}

fn parse_consent(level: &OsString) -> Result<Consent, String> {
    match level.to_str() {
        Some("read") => Ok(Consent::Read),
        Some("edit") => Ok(Consent::Edit),
        Some("") => Err(format!("Missing value of `{ACCESS}`")),
        _ => Err(format!(
            "Invalid access `{}`, expected read or edit",
            shown(level)
        )),
    }
}

fn unknown(argument: &OsString) -> String {
    format!("Unknown argument `{}`", shown(argument))
}

fn shown(argument: &OsString) -> String {
    nf_core::Shown(&argument.display().to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::{Command, Consent, parse};

    fn parsed(arguments: &[&str]) -> Result<Command, String> {
        parse(arguments.iter().map(Into::into))
    }

    #[test]
    fn arguments_come_in_any_order() {
        let serve = |project: &str, consent| {
            Ok(Command::Serve {
                project: project.into(),
                consent,
            })
        };
        let edit = serve("a.nfproj", Consent::Edit);
        assert_eq!(parsed(&["--access", "edit", "a.nfproj"]), edit);
        assert_eq!(parsed(&["a.nfproj", "--access=edit"]), edit);
        let read = serve("-a", Consent::Read);
        assert_eq!(parsed(&["--access", "read", "--", "-a"]), read);
        assert_eq!(parsed(&["a", "-h"]), Ok(Command::Help));
        assert_eq!(parsed(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn other_arguments_are_usage_errors() {
        for (arguments, expected) in [
            (&[][..], "Missing argument `<project.nfproj>`"),
            (&["--access=edit"], "Missing argument `<project.nfproj>`"),
            // Nothing is implied.
            (&["a"], "Missing argument `--access <read|edit>`"),
            (
                &["a", "--access"],
                "Missing value of `--access <read|edit>`",
            ),
            (
                &["a", "--access="],
                "Missing value of `--access <read|edit>`",
            ),
            (
                &["a", "--access=off"],
                "Invalid access `off`, expected read or edit",
            ),
            (
                &["--access", "a.nfproj"],
                "Invalid access `a.nfproj`, expected read or edit",
            ),
            (
                &["a", "--access=read", "--access", "edit"],
                "Duplicate argument `--access <read|edit>`",
            ),
            (
                &["", "--access=read"],
                "Missing value of `<project.nfproj>`",
            ),
            (&["a", "b", "--access=read"], "Unknown argument `b`"),
            (&["a", "--edit"], "Unknown argument `--edit`"),
        ] {
            assert_eq!(parsed(arguments), Err(expected.to_owned()), "{arguments:?}");
        }
    }
}
