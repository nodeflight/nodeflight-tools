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

//! Text between nodes: spaces, newlines, semicolons and comments.

/// Source text around a node that belongs to no item of the tree.
///
/// The text consists of spaces, tabs, newlines, semicolons and comments, so
/// the first `//` of a line starts its comment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Trivia(String);

/// Line of a [`Trivia`], as far as the printed form depends on it.
pub(crate) enum TriviaLine<'a> {
    Blank,
    /// Comment from `//` on, without trailing spaces.
    Comment(&'a str),
}

impl Trivia {
    pub(crate) fn push_str(&mut self, text: &str) {
        self.0.push_str(text);
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the comments and the blank lines. The text after the last
    /// newline is the indentation of what follows, unless it is a comment.
    pub(crate) fn lines(&self) -> impl Iterator<Item = TriviaLine<'_>> {
        self.0
            .split_inclusive('\n')
            .filter_map(|line| match line.find("//") {
                // A carriage return at the end would become part of the
                // newline when the printed text is read again.
                Some(start) => Some(TriviaLine::Comment(
                    line[start..].trim_end_matches([' ', '\t', '\r', '\n']),
                )),
                None => line.ends_with('\n').then_some(TriviaLine::Blank),
            })
    }

    /// Returns the first comment.
    pub(crate) fn comment(&self) -> Option<&str> {
        self.comments().next()
    }

    /// Returns whether the text ends inside a comment, so that a newline has
    /// to come before any other text.
    pub(crate) fn has_open_comment(&self) -> bool {
        self.last_line().contains("//")
    }

    /// Returns whether a node may follow directly.
    pub(crate) fn ends_node(&self) -> bool {
        !self.has_open_comment() && self.0.contains(['\n', ';'])
    }

    /// Returns whether the text has a comment before its first newline.
    pub(crate) fn starts_with_comment(&self) -> bool {
        self.0.lines().next().is_some_and(|l| l.contains("//"))
    }

    /// Returns the comments, each from `//` on.
    pub(crate) fn comments(&self) -> impl Iterator<Item = &str> {
        self.lines().filter_map(|line| match line {
            TriviaLine::Comment(comment) => Some(comment),
            TriviaLine::Blank => None,
        })
    }

    /// Inserts comment lines before the indentation that ends the text.
    pub(crate) fn insert_comment(&mut self, text: &str) {
        let lines = text.split('\n').map(|line| format!("// {line}"));
        self.insert_lines(lines);
    }

    /// Inserts comments, each from `//` on, on lines of their own before the
    /// indentation that ends the text.
    pub(crate) fn insert_lines(&mut self, comments: impl IntoIterator<Item = impl AsRef<str>>) {
        let at = self.0.len() - self.last_line().len();
        let indent = self.0[at..].to_owned();
        let mut lines = String::new();
        for comment in comments {
            lines.push_str(&indent);
            lines.push_str(comment.as_ref().trim_end());
            lines.push('\n');
        }
        self.0.insert_str(at, &lines);
    }

    /// Returns the text after the last newline.
    fn last_line(&self) -> &str {
        self.0.rsplit('\n').next().unwrap_or("")
    }
}
