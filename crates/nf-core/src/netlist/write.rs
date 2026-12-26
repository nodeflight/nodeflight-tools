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

//! Writer for new netlists.

use std::fmt;

use nf_kdl::Shown;

use super::fault::{Fault, FaultKind};
use super::instruction::Keyword;
use super::parser::Line;

/// Text of a new netlist. Every line that the writer accepts is one that the
/// loader splits into the same words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Writer {
    text: String,
}

/// Reason why a line cannot be written. `Display` writes
/// `[<code>]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// A netlist has no spelling for the character at this place: `"`, a
    /// newline, NUL, and every character outside ASCII.
    Character(char),
    /// The line exceeds a limit of the loader.
    Line(FaultKind),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Character(c) => {
                let mut buffer = [0; 4];
                let c = Shown(c.encode_utf8(&mut buffer));
                write!(f, "[config error]: Invalid character {c} in netlist")
            }
            Self::Line(kind) => write!(f, "[{}]: {kind}", kind.code()),
        }
    }
}

impl std::error::Error for WriteError {}

impl Writer {
    /// Adds the line of an instruction. A word that is empty or contains a
    /// space is quoted. The values of the arguments are not checked.
    pub fn instruction<S: AsRef<str>>(
        &mut self,
        keyword: Keyword,
        arguments: &[S],
    ) -> Result<(), WriteError> {
        self.words(keyword.as_str(), arguments)
    }

    /// Adds an annotation, `#@` and `words`.
    pub fn annotation<S: AsRef<str>>(&mut self, words: &[S]) -> Result<(), WriteError> {
        self.words("#@", words)
    }

    /// Adds a comment, `#` and `text`. The limits of a line apply.
    pub fn comment(&mut self, text: &str) -> Result<(), WriteError> {
        check_characters(text, |c| c != '\n')?;
        self.line(if text.is_empty() {
            "#".to_owned()
        } else {
            format!("# {text}")
        })
    }

    /// Adds a blank line.
    pub fn blank(&mut self) {
        self.text.push('\n');
    }

    /// Returns the text of the netlist.
    pub fn finish(self) -> String {
        self.text
    }

    fn words<S: AsRef<str>>(&mut self, first: &str, words: &[S]) -> Result<(), WriteError> {
        let mut line = first.to_owned();
        for word in words {
            let word = word.as_ref();
            check_characters(word, |c| !matches!(c, '"' | '\n'))?;
            let quote = if word.is_empty() || word.contains(' ') {
                "\""
            } else {
                ""
            };
            line.extend([" ", quote, word, quote]);
        }
        self.line(line)
    }

    fn line(&mut self, mut line: String) -> Result<(), WriteError> {
        line.push('\n');
        if let Some(Fault { kind, .. }) = Line::parse(line.as_bytes(), 0).fault {
            return Err(WriteError::Line(kind));
        }
        self.text.push_str(&line);
        Ok(())
    }
}

fn check_characters(text: &str, allowed: impl Fn(char) -> bool) -> Result<(), WriteError> {
    let is_valid = |c: char| c.is_ascii() && c != '\0' && allowed(c);
    match text.chars().find(|c| !is_valid(*c)) {
        Some(c) => Err(WriteError::Character(c)),
        None => Ok(()),
    }
}

/// Spells `value` as the shortest decimal that rounds to it, without exponent,
/// and without fraction when it is an integer; `None` for infinities and NaN.
pub fn format_float(value: f32) -> Option<String> {
    value.is_finite().then(|| value.to_string())
}
