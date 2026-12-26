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

pub const USAGE: &str = "Usage: nfbuild <project.nfproj> --out <directory>";

pub const HELP: &str = "\
Compiles a NodeFlight project to netlists and a manifest.

Arguments:
  <project.nfproj>   Project file

Options:
  --out <directory>  Directory of the output, missing or empty
  -h, --help         Prints this help
  -V, --version      Prints the version";

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Build { project: PathBuf, out: PathBuf },
}

/// Parses the arguments after the name of the program. The error is the
/// headline of a usage error.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut arguments = arguments.into_iter();
    let mut project = None;
    let mut out = None;
    let mut has_options = true;
    while let Some(argument) = arguments.next() {
        let text = argument.to_str().unwrap_or_default();
        let (slot, name, value) = match text {
            "--help" | "-h" if has_options => return Ok(Command::Help),
            "--version" | "-V" if has_options => return Ok(Command::Version),
            "--" if has_options => {
                has_options = false;
                continue;
            }
            "--out" if has_options => {
                let value = arguments.next().unwrap_or_default();
                (&mut out, "--out <directory>", value)
            }
            _ if has_options && text.starts_with("--out=") => {
                let value = OsString::from(&text["--out=".len()..]);
                (&mut out, "--out <directory>", value)
            }
            _ if has_options && argument.as_encoded_bytes().starts_with(b"-") => {
                return Err(unknown(&argument));
            }
            _ if project.is_some() => return Err(unknown(&argument)),
            _ => (&mut project, "<project.nfproj>", argument),
        };
        if value.is_empty() {
            return Err(format!("Missing value of `{name}`"));
        }
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("Duplicate argument `{name}`"));
        }
    }
    match (project, out) {
        (Some(project), Some(out)) => Ok(Command::Build { project, out }),
        (None, _) => Err("Missing argument `<project.nfproj>`".to_owned()),
        (_, None) => Err("Missing argument `--out <directory>`".to_owned()),
    }
}

fn unknown(argument: &OsString) -> String {
    let text = argument.display().to_string();
    format!("Unknown argument `{}`", nf_core::Shown(&text))
}

#[cfg(test)]
mod tests {
    use super::{Command, parse};

    fn parsed(arguments: &[&str]) -> Result<Command, String> {
        parse(arguments.iter().map(Into::into))
    }

    #[test]
    fn arguments_come_in_any_order() {
        let build = |project: &str, out: &str| {
            Ok(Command::Build {
                project: project.into(),
                out: out.into(),
            })
        };
        assert_eq!(parsed(&["a.nfproj", "--out", "b"]), build("a.nfproj", "b"));
        assert_eq!(parsed(&["--out=b", "a.nfproj"]), build("a.nfproj", "b"));
        assert_eq!(parsed(&["--out", "-b", "--", "-a"]), build("-a", "-b"));
        assert_eq!(parsed(&["a", "--help"]), Ok(Command::Help));
        assert_eq!(parsed(&["-V"]), Ok(Command::Version));
    }

    #[test]
    fn other_arguments_are_usage_errors() {
        for (arguments, expected) in [
            (&[][..], "Missing argument `<project.nfproj>`"),
            (&["--out", "b"], "Missing argument `<project.nfproj>`"),
            (&["a"], "Missing argument `--out <directory>`"),
            (&["a", "--out"], "Missing value of `--out <directory>`"),
            (&["a", "--out="], "Missing value of `--out <directory>`"),
            (&["", "--out=b"], "Missing value of `<project.nfproj>`"),
            (
                &["a", "--out=b", "--out", "c"],
                "Duplicate argument `--out <directory>`",
            ),
            (&["a", "b", "--out=c"], "Unknown argument `b`"),
            (&["a", "--force"], "Unknown argument `--force`"),
            (&["-"], "Unknown argument `-`"),
        ] {
            assert_eq!(parsed(arguments), Err(expected.to_owned()), "{arguments:?}");
        }
    }
}
