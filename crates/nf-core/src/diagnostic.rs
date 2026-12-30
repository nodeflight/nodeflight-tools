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

//! Diagnostics of files: errors, warnings and infos at a position.

use std::cmp::Ordering;
use std::fmt;

use nf_kdl::{Position, Shown};

use crate::reader::SYMBOL_WARNING;

/// Weight of a [`Diagnostic`]. The order starts with the greatest one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    /// Returns the word of the text form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a program can tell about a [`Diagnostic`] beside its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detail {
    /// Nothing more.
    None,
    /// A block reads a value or uses a schedule of another stage, which the order of the stages
    /// does not allow.
    StageOrder,
    /// The warning that the description of a module gives for each of its blocks.
    ModuleWarning,
}

/// Finding in a file. `Display` writes
/// `<path>:<line>:<column>: <severity>: [<code>]: <headline>`, on one line.
///
/// The order is by path, line and column, then by the rest of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Path of the file, as the user knows it.
    pub path: String,
    pub position: Position,
    pub severity: Severity,
    /// Error code without brackets, such as `config error`.
    pub code: &'static str,
    pub headline: String,
    /// Not in the text form.
    pub detail: Detail,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            path,
            position: Position { line, column },
            severity,
            code,
            headline,
            detail: _,
        } = self;
        let path = Shown(path);
        write!(
            f,
            "{path}:{line}:{column}: {severity}: [{code}]: {headline}"
        )
    }
}

impl Ord for Diagnostic {
    fn cmp(&self, other: &Self) -> Ordering {
        // `[` follows the severity in the text, so comparing the parts in
        // turn equals comparing the text.
        let key = |d: &Self| (d.position, d.severity.as_str(), d.code);
        self.path
            .cmp(&other.path)
            .then_with(|| key(self).cmp(&key(other)))
            .then_with(|| self.headline.cmp(&other.headline))
            .then_with(|| self.detail.cmp(&other.detail))
    }
}

impl PartialOrd for Diagnostic {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Diagnostic {
    /// Returns whether a check with the finding fails. An info does not count, and
    /// neither does a warning about a symbol, on which no output depends.
    pub fn fails_check(&self) -> bool {
        self.severity != Severity::Info && self.code != SYMBOL_WARNING
    }
}

/// Builds an error at the start of a file.
pub fn at_start(path: String, code: &'static str, headline: String) -> Diagnostic {
    Diagnostic {
        path,
        position: Position { line: 1, column: 1 },
        severity: Severity::Error,
        code,
        headline,
        detail: Detail::None,
    }
}

/// Sorts `diagnostics` for output and removes repeated ones.
pub fn sort(diagnostics: &mut Vec<Diagnostic>) {
    diagnostics.sort();
    diagnostics.dedup();
}

#[cfg(test)]
mod tests {
    use super::{Detail, Diagnostic, Position, Severity, sort};

    fn at(path: &str, line: usize, column: usize, headline: &str) -> Diagnostic {
        Diagnostic {
            path: path.to_owned(),
            position: Position { line, column },
            severity: Severity::Error,
            code: "config error",
            headline: headline.to_owned(),
            detail: Detail::None,
        }
    }

    #[test]
    fn text_has_position_severity_code_and_headline() {
        assert_eq!(
            at("nf/a.nfnet", 3, 5, "Bad int x").to_string(),
            "nf/a.nfnet:3:5: error: [config error]: Bad int x"
        );
        let warning = Diagnostic {
            severity: Severity::Warning,
            ..at("a\nb", 1, 1, "x")
        };
        assert_eq!(warning.to_string(), "a\\nb:1:1: warning: [config error]: x");
    }

    #[test]
    fn sort_orders_numerically_and_drops_repeats() {
        let info = Diagnostic {
            severity: Severity::Info,
            ..at("a", 2, 1, "a")
        };
        let mut list = vec![
            at("b", 1, 1, "x"),
            at("a", 10, 1, "x"),
            info.clone(),
            at("a", 2, 10, "x"),
            at("a", 2, 1, "y"),
            at("a", 2, 1, "x"),
            at("a", 2, 1, "y"),
        ];
        sort(&mut list);
        let expected = [
            at("a", 2, 1, "x"),
            at("a", 2, 1, "y"),
            info,
            at("a", 2, 10, "x"),
            at("a", 10, 1, "x"),
            at("b", 1, 1, "x"),
        ];
        assert_eq!(list, expected);
    }
}
