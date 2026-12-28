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

//! Values and their spelling.
//!
//! A value stores the text that spells it, and computes what the text means.
//! Two values are equal when their spelling is.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;

use crate::number;

/// Argument, or value of a property. `Display` writes its spelling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(Text),
    Integer(Integer),
    Float(Float),
    Bool(bool),
}

/// String, bare or quoted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    Bare(Word),
    Quoted(Quoted),
}

/// Valid bare identifier: a node name, a property key or a bare string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Word(String);

/// Quoted string. Holds the source text between the quotes, with its escapes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted(String);

/// Integer of any size, decimal or hexadecimal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Integer(String);

/// Decimal number with a fraction or an exponent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Float(String);

/// Place of a number among others, whatever its spelling is. `Ord` compares the
/// nearest binary64 values.
#[derive(Debug, Clone, Copy)]
pub struct Magnitude(f64);

impl Value {
    /// Returns the content of a string; `None` for another value.
    pub fn as_text(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Text(text) => Some(text.content()),
            Self::Integer(_) | Self::Float(_) | Self::Bool(_) => None,
        }
    }

    /// Returns the binary32 value nearest to a number, infinite above the
    /// range of binary32; `None` for another value.
    pub fn to_f32(&self) -> Option<f32> {
        match self {
            Self::Integer(integer) => Some(number::to_f32(&integer.0)),
            Self::Float(float) => Some(number::to_f32(&float.0)),
            Self::Text(_) | Self::Bool(_) => None,
        }
    }

    /// Returns the place of a number among others; `None` for another value.
    pub fn magnitude(&self) -> Option<Magnitude> {
        let text = match self {
            Self::Integer(integer) => integer.canonical().0,
            Self::Float(float) => float.canonical().0,
            Self::Text(_) | Self::Bool(_) => return None,
        };
        // The standard library does not read every spelling that a long number
        // keeps, such as hexadecimal digits.
        let value = text.parse().ok();
        let value = value.or_else(|| self.to_f32().map(f64::from))?;
        // The sum has no negative zero.
        Some(Magnitude(value + 0.0))
    }
}

impl PartialEq for Magnitude {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Magnitude {}

impl PartialOrd for Magnitude {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Magnitude {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl Text {
    /// Spells `content` bare; quoted when it is no valid bare identifier.
    pub fn bare(content: &str) -> Self {
        Word::new(content).map_or_else(|| Self::quoted(content), Self::Bare)
    }

    /// Spells `content` quoted, with the escapes of the canonical form.
    pub fn quoted(content: &str) -> Self {
        let mut raw = String::with_capacity(content.len());
        for c in content.chars() {
            match c {
                '"' => raw.push_str("\\\""),
                '\\' => raw.push_str("\\\\"),
                '\n' => raw.push_str("\\n"),
                '\t' => raw.push_str("\\t"),
                _ => raw.push(c),
            }
        }
        Self::Quoted(Quoted(raw))
    }

    /// Returns the string that the text spells, with its escapes resolved.
    pub fn content(&self) -> Cow<'_, str> {
        match self {
            Self::Bare(word) => Cow::Borrowed(&word.0),
            Self::Quoted(quoted) => quoted.content(),
        }
    }
}

impl Word {
    /// Checks `text`; `None` when it is no valid bare identifier.
    pub fn new(text: &str) -> Option<Self> {
        let valid = !text.is_empty()
            && !text.starts_with(BYTE_ORDER_MARK)
            && text.bytes().all(is_word_byte)
            && classify(text) == WordClass::Identifier;
        valid.then(|| Self(text.to_owned()))
    }

    /// Returns the identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Wraps the text of an identifier token.
    pub(crate) fn from_token(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl Quoted {
    /// Wraps the text of a string token, which includes the quotes.
    pub(crate) fn from_token(text: &str) -> Self {
        Self(text[1..text.len() - 1].to_owned())
    }

    fn content(&self) -> Cow<'_, str> {
        if !self.0.contains('\\') {
            return Cow::Borrowed(&self.0);
        }
        let mut content = String::with_capacity(self.0.len());
        let mut chars = self.0.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                content.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => content.push('\n'),
                Some('t') => content.push('\t'),
                // The lexer admits only `"` and `\` beside them.
                other => content.extend(other),
            }
        }
        Cow::Owned(content)
    }
}

impl Integer {
    /// Returns the value; `None` outside the range of `i64`.
    pub fn to_i64(&self) -> Option<i64> {
        number::to_i64(&self.0)
    }

    /// Returns the canonical spelling: decimal, without `+` and leading
    /// zeros. An integer that needs more than 64 characters is unchanged.
    pub fn canonical(&self) -> Self {
        Self(number::canonical_integer(&self.0).unwrap_or_else(|| self.0.clone()))
    }

    /// Wraps the text of an integer token.
    pub(crate) fn from_token(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl From<i64> for Integer {
    fn from(value: i64) -> Self {
        Self(value.to_string())
    }
}

impl Float {
    /// Spells `value` as the shortest decimal that rounds to it, with a
    /// fraction and without exponent; `None` for infinities and NaN.
    pub fn from_f32(value: f32) -> Option<Self> {
        number::shortest_f32(value).map(Self)
    }

    /// Returns the canonical spelling: without `+`, exponent and superfluous
    /// zeros. A number that needs more than 64 characters is unchanged.
    pub fn canonical(&self) -> Self {
        Self(number::canonical_float(&self.0).unwrap_or_else(|| self.0.clone()))
    }

    /// Wraps the text of a float token.
    pub(crate) fn from_token(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(Text::Bare(word)) => word.fmt(f),
            Self::Text(Text::Quoted(quoted)) => write!(f, "\"{}\"", quoted.0),
            Self::Integer(Integer(text)) | Self::Float(Float(text)) => f.write_str(text),
            Self::Bool(value) => f.write_str(if *value { "#true" } else { "#false" }),
        }
    }
}

/// Byte order mark. It starts no word: printing moves the first node to the
/// start of the file, where the mark is an error.
pub(crate) const BYTE_ORDER_MARK: char = '\u{feff}';

/// Meaning of a word, a maximal run of word bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordClass {
    Identifier,
    Integer,
    Float,
    /// Reserved by KDL v2, never an identifier.
    Reserved,
    /// Starts as a number, and is none of the subset.
    UnsupportedNumber,
}

/// Returns whether `byte` is part of a word. Every byte of a character
/// outside ASCII is, so words end at character boundaries.
pub(crate) fn is_word_byte(byte: u8) -> bool {
    !matches!(
        byte,
        b'\\'
            | b'/'
            | b'('
            | b')'
            | b'{'
            | b'}'
            | b';'
            | b'['
            | b']'
            | b'='
            | b'"'
            | b'#'
            | b' '
            | b'\t'
            | b'\r'
            | b'\n'
    )
}

pub(crate) fn classify(word: &str) -> WordClass {
    if let Some(class) = number::classify(word) {
        return class;
    }
    match word {
        "true" | "false" | "null" | "inf" | "-inf" | "nan" => WordClass::Reserved,
        _ => WordClass::Identifier,
    }
}
