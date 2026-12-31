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

//! Types of the values in the project formats.
//!
//! Each type holds only values of its row in the table of types: `new` and
//! `parse` check the text.

use std::borrow::Borrow;
use std::cmp::Reverse;
use std::fmt;
use std::ops::Deref;

use nf_kdl::{Float, Integer, Span, Text, Value};

use super::field::{Field, Keyword};
use crate::catalog::Quantity;
use crate::reader::is_identifier;

/// Bytes of a name and of a hierarchical name.
pub const MAX_NAME_BYTES: usize = 64;

/// Item of a model with its place in the source.
///
/// Items are equal when their values are: formatting a file moves its items
/// and leaves the model equal.
#[derive(Debug, Clone, Copy, Default)]
pub struct At<T> {
    pub value: T,
    /// Text that diagnostics of the item point at; `None` for an item that
    /// code has built.
    pub span: Option<Span>,
}

/// Place of a node: the span is the one of its name.
pub type Place = At<()>;

impl<T> From<T> for At<T> {
    fn from(value: T) -> Self {
        Self { value, span: None }
    }
}

impl<T: PartialEq> PartialEq for At<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<T: Eq> Eq for At<T> {}

/// Defines a string that satisfies `$is_valid`.
macro_rules! text_type {
    ($(#[$doc:meta])* $name:ident, $is_valid:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// Checks `text`; `None` when it is not of the type.
            pub fn new(text: &str) -> Option<Self> {
                let is_valid: fn(&str) -> bool = $is_valid;
                is_valid(text).then(|| Self(text.to_owned()))
            }

            /// Returns the text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl Deref for $name {
            type Target = str;

            fn deref(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl Field for $name {
            fn from_value(value: &Value) -> Option<Self> {
                Self::new(&value.as_text()?)
            }

            fn to_value(&self) -> Value {
                Value::Text(Text::quoted(&self.0))
            }
        }
    };
}

text_type!(
    /// C identifier of at most [`MAX_NAME_BYTES`] bytes.
    Name,
    is_name
);
text_type!(
    /// Names joined by `/`: a name with the instances that contain it.
    HierarchicalName,
    is_hierarchical
);
text_type!(
    /// Name that may contain `-`, such as the one of a deployment.
    Word,
    is_word
);
text_type!(
    /// Path of a file or directory below the one of the file that names it.
    InnerPath,
    |text| text.split('/').all(is_component)
);
text_type!(
    /// Path that may start with `..` components.
    ProjectPath,
    is_project_path
);
text_type!(
    /// Reference to a signal of a graph or of the graphs that it instantiates:
    /// `port` or `block.output`, with the hierarchical name of the block.
    SignalReference,
    |text| match text.split_once('.') {
        None => is_name(text),
        Some((block, output)) => is_hierarchical(block) && is_name(output),
    }
);
text_type!(
    /// Name of a channel of a record: 1 to 64 bytes without NUL.
    ChannelName,
    |text| (1..=MAX_NAME_BYTES).contains(&text.len()) && !text.contains('\0')
);
text_type!(
    /// Path of a file or directory on the device.
    DevicePath,
    |text| text
        .strip_prefix('/')
        .is_some_and(|rest| rest.split('/').all(is_component))
);
text_type!(
    /// Commit of the firmware: 40 hexadecimal digits, which `-dirty` may
    /// follow, or `unknown`.
    Commit,
    |text| text == "unknown" || is_hash(text.strip_suffix("-dirty").unwrap_or(text))
);
text_type!(
    /// Time of a commit in UTC, `YYYY-MM-DDThh:mm:ssZ`. The order is the one of the times.
    CommitTime,
    is_time
);
text_type!(
    /// Build ID of a firmware image: 40 hexadecimal digits.
    BuildId,
    is_hash
);
text_type!(
    /// Quantity expression as it is written.
    QuantityText,
    |text| Quantity::parse(text).is_some()
);

impl From<Name> for HierarchicalName {
    fn from(name: Name) -> Self {
        Self(name.0)
    }
}

impl From<InnerPath> for ProjectPath {
    fn from(path: InnerPath) -> Self {
        Self(path.0)
    }
}

impl ProjectPath {
    /// Returns the path of `inner` below the directory `self`.
    pub fn join(&self, inner: &InnerPath) -> Self {
        Self(format!("{self}/{inner}"))
    }

    /// Returns whether the path is `directory` or lies below it.
    ///
    /// `..` contains the directory of the project file, and `../..` contains
    /// `..`. A path that enters the directory of the project file by its name
    /// lies outside of it here, since the name is not known.
    pub fn is_within(&self, directory: &Self) -> bool {
        let (parents, inner) = self.split();
        let (directory_parents, directory) = directory.split();
        if directory.is_empty() {
            return parents <= directory_parents;
        }
        let rest = inner.strip_prefix(directory);
        parents == directory_parents
            && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// Returns the rank among the directories that contain one file: the
    /// innermost has the greatest.
    pub(crate) fn depth(&self) -> impl Ord + use<> {
        let (parents, inner) = self.split();
        (Reverse(parents), inner.len())
    }

    /// Returns the number of leading `..` components and the path after them.
    fn split(&self) -> (usize, &str) {
        let components = self.0.split('/');
        let parents = components.take_while(|c| *c == "..").count();
        let inner = self.0.get(3 * parents..).unwrap_or_default();
        (parents, inner)
    }
}

impl QuantityText {
    /// Returns the quantity that the expression means.
    pub fn quantity(&self) -> Quantity {
        // The syntax is valid, so the default is not used.
        Quantity::parse(&self.0).unwrap_or_default()
    }
}

/// Returns whether `text` is a name.
pub(crate) fn is_name(text: &str) -> bool {
    text.len() <= MAX_NAME_BYTES && is_identifier(text) && !is_reserved(text)
}

fn is_hierarchical(text: &str) -> bool {
    text.len() <= MAX_NAME_BYTES && text.split('/').all(is_name)
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        && !is_reserved(text)
}

/// Returns whether KDL reserves the word.
fn is_reserved(text: &str) -> bool {
    matches!(text, "true" | "false" | "null" | "inf" | "nan")
}

fn is_component(text: &str) -> bool {
    !matches!(text, "" | "." | "..")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
}

fn is_project_path(text: &str) -> bool {
    let mut components = text.split('/').skip_while(|c| *c == "..").peekable();
    components.peek().is_none() || components.all(is_component)
}

fn is_hash(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Returns whether the text is a time of the form `YYYY-MM-DDThh:mm:ssZ`. A day after the end
/// of a short month passes, since only the order counts.
fn is_time(text: &str) -> bool {
    const FORM: &[u8] = b"dddd-dd-ddTdd:dd:ddZ";
    let fits = |(byte, form): (u8, &u8)| match form {
        b'd' => byte.is_ascii_digit(),
        form => byte == *form,
    };
    let part = |start: usize| text[start..start + 2].parse().unwrap_or(u8::MAX);
    text.len() == FORM.len()
        && text.bytes().zip(FORM).all(fits)
        && (1..=12).contains(&part(5))
        && (1..=31).contains(&part(8))
        && part(11) < 24
        && part(14) < 60
        && part(17) <= 60
}

impl CommitTime {
    /// Returns the date, `YYYY-MM-DD`.
    pub fn day(&self) -> &str {
        &self.0[..10]
    }

    /// Returns the time of the day to the second, `hh:mm:ss`.
    pub fn time_of_day(&self) -> &str {
        &self.0[11..19]
    }
}

/// Reference to a graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum GraphReference {
    /// Graph of the same project or library.
    Own(Name),
    /// Graph of another library.
    Library { library: Name, graph: Name },
}

impl GraphReference {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text.split_once('/') {
            None => Self::Own(Name::new(text)?),
            Some((library, graph)) => Self::Library {
                library: Name::new(library)?,
                graph: Name::new(graph)?,
            },
        })
    }
}

impl fmt::Display for GraphReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Own(graph) => graph.fmt(f),
            Self::Library { library, graph } => write!(f, "{library}/{graph}"),
        }
    }
}

/// Reference to the start of a wire.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum WireReference {
    /// Inport of the same graph.
    Inport(Name),
    /// Output of a module, or outport of an instance.
    Output { block: Name, output: Name },
}

impl WireReference {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text.split_once('.') {
            None => Self::Inport(Name::new(text)?),
            Some((block, output)) => Self::Output {
                block: Name::new(block)?,
                output: Name::new(output)?,
            },
        })
    }
}

impl fmt::Display for WireReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inport(inport) => inport.fmt(f),
            Self::Output { block, output } => write!(f, "{block}.{output}"),
        }
    }
}

/// Parts of a [`SignalReference`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalParts<'a> {
    /// Port of the graph, or input that a module of the simulation names.
    Port(&'a str),
    /// Output of a module, or outport of an instance.
    Output {
        /// Hierarchical name.
        block: &'a str,
        output: &'a str,
    },
}

impl SignalReference {
    /// Returns the names that the reference consists of.
    pub fn parts(&self) -> SignalParts<'_> {
        match self.0.split_once('.') {
            None => SignalParts::Port(&self.0),
            Some((block, output)) => SignalParts::Output { block, output },
        }
    }
}

/// Version of a library or a tool, `<major>.<minor>.<patch>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Release {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

/// Lowest accepted version of a library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirement {
    pub major: u32,
    pub minor: u32,
    /// Third number as it is written; left out, it means 0.
    pub patch: Option<u32>,
}

impl Release {
    /// Parses three numbers; `None` for any other text.
    pub fn parse(text: &str) -> Option<Self> {
        match numbers(text)?[..] {
            [major, minor, patch] => Some(Self {
                major,
                minor,
                patch,
            }),
            _ => None,
        }
    }
}

impl Requirement {
    pub(super) fn parse(text: &str) -> Option<Self> {
        match numbers(text)?[..] {
            [major, minor, ref patch @ ..] if patch.len() < 2 => Some(Self {
                major,
                minor,
                patch: patch.first().copied(),
            }),
            _ => None,
        }
    }

    /// Returns whether a library of the version `release` satisfies the
    /// requirement.
    pub fn accepts(&self, release: Release) -> bool {
        let lowest = Release {
            major: self.major,
            minor: self.minor,
            patch: self.patch.unwrap_or(0),
        };
        let is_compatible =
            release.major == lowest.major && (lowest.major > 0 || release.minor == lowest.minor);
        is_compatible && release >= lowest
    }
}

impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)?;
        self.patch.map_or(Ok(()), |patch| write!(f, ".{patch}"))
    }
}

/// Splits decimal integers without leading zeros.
fn numbers(text: &str) -> Option<Vec<u32>> {
    let number = |text: &str| {
        let value: u32 = text.parse().ok()?;
        // `parse` also accepts a sign and leading zeros.
        (value.to_string() == text).then_some(value)
    };
    text.split('.').map(number).collect()
}

/// Number as it is written, in its canonical spelling: an integer and a
/// number with a fraction differ, and so do digits that binary32 rounds away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal(pub(super) Digits);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Digits {
    Integer(Integer),
    Float(Float),
}

impl Literal {
    /// Reads a number as a file spells it; `None` for any other text.
    pub fn parse(text: &str) -> Option<Self> {
        let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | '_');
        if !text.chars().all(is_part) {
            return None;
        }
        let document = nf_kdl::parse(&format!("number {text}"))
            .into_result()
            .ok()?;
        let [node] = document.nodes() else {
            return None;
        };
        let mut arguments = node.args();
        let number = Self::from_value(&arguments.next()?.value)?;
        arguments.next().is_none().then_some(number)
    }

    /// Returns the integer; `None` for a number with a fraction or an
    /// exponent, and outside the range of `int32_t`.
    pub fn to_i32(&self) -> Option<i32> {
        match &self.0 {
            Digits::Integer(integer) => integer.to_i64()?.try_into().ok(),
            Digits::Float(_) => None,
        }
    }

    /// Returns the nearest binary32 value; `None` when it is not finite.
    pub fn to_f32(&self) -> Option<f32> {
        self.to_value().to_f32().filter(|value| value.is_finite())
    }
}

impl From<i32> for Literal {
    fn from(value: i32) -> Self {
        Self(Digits::Integer(i64::from(value).into()))
    }
}

impl fmt::Display for Literal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_value().fmt(f)
    }
}

/// Number that rounds to a finite binary32 value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Real(pub(super) Literal);

impl From<i32> for Real {
    fn from(value: i32) -> Self {
        Self(value.into())
    }
}

impl Real {
    /// Returns the number with the shortest spelling that rounds to `value`;
    /// `None` when it is not finite.
    pub fn new(value: f32) -> Option<Self> {
        Float::from_f32(value).map(|float| Self(Literal(Digits::Float(float))))
    }

    /// Returns the number with its spelling; `None` when no finite binary32 value is near.
    pub fn from_literal(literal: Literal) -> Option<Self> {
        literal.to_f32().is_some().then_some(Self(literal))
    }

    /// Returns the nearest binary32 value.
    pub fn get(&self) -> f32 {
        // The value is finite, so the default is not used.
        self.0.to_f32().unwrap_or_default()
    }

    /// Returns the binary64 value nearest to the number as it is written.
    pub fn exact(&self) -> f64 {
        // The standard library reads every canonical spelling; a longer number
        // can keep one that it does not, such as hexadecimal digits.
        let text = self.0.to_string();
        text.parse().unwrap_or_else(|_| self.get().into())
    }

    /// Returns whether the number is 0 without a sign.
    pub(crate) fn is_zero(&self) -> bool {
        let value = self.exact();
        value == 0.0 && value.is_sign_positive()
    }

    /// Returns the number as it is written.
    pub fn literal(&self) -> &Literal {
        &self.0
    }
}

impl fmt::Display for Real {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Value of a param in a variables file, whose type the declaration gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamValue {
    Number(Real),
    Bool(bool),
}

impl fmt::Display for ParamValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => number.fmt(f),
            Self::Bool(value) => value.fmt(f),
        }
    }
}

/// Value of an argument, whose type the module description gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentValue {
    /// Name of a schedule, tag of a peripheral, or string.
    Text(String),
    Number(Literal),
    Bool(bool),
}

impl fmt::Display for ArgumentValue {
    /// Writes a text without quotes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Number(number) => number.fmt(f),
            Self::Bool(value) => value.fmt(f),
        }
    }
}

/// Access of AI clients to a file. A greater value allows more, so the lower of
/// two is their minimum.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    #[default]
    Read,
    Edit,
}

impl Keyword for Access {
    const TABLE: &'static [(&'static str, Self)] = &[("read", Self::Read), ("edit", Self::Edit)];
}

/// Direction of the signal flow through a block.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Orientation {
    #[default]
    Right,
    Left,
    Up,
    Down,
}

impl Keyword for Orientation {
    const TABLE: &'static [(&'static str, Self)] = &[
        ("right", Self::Right),
        ("left", Self::Left),
        ("up", Self::Up),
        ("down", Self::Down),
    ];
}

/// Side of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Keyword for Side {
    const TABLE: &'static [(&'static str, Self)] = &[
        ("left", Self::Left),
        ("right", Self::Right),
        ("top", Self::Top),
        ("bottom", Self::Bottom),
    ];
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];
    /// Side of an input that the file does not place.
    pub const INPUT: Self = Self::Left;
    /// Side of an output that the file does not place.
    pub const OUTPUT: Self = Self::Right;

    /// Returns the side in the diagram for a side of the block while it faces
    /// right: `left` mirrors, `down` swaps the axes, `up` mirrors `down`.
    pub fn turned(self, orientation: Orientation) -> Self {
        match (orientation, self) {
            (Orientation::Right, side) => side,
            (Orientation::Left, Self::Left) => Self::Right,
            (Orientation::Left, Self::Right) => Self::Left,
            (Orientation::Left, side) => side,
            (Orientation::Down, Self::Left) | (Orientation::Up, Self::Right) => Self::Top,
            (Orientation::Down, Self::Right) | (Orientation::Up, Self::Left) => Self::Bottom,
            (Orientation::Down | Orientation::Up, Self::Top) => Self::Left,
            (Orientation::Down | Orientation::Up, Self::Bottom) => Self::Right,
        }
    }
}

/// Adds the conversion from and to the word of a file.
macro_rules! word {
    ($($type:ty),+) => {
        $(impl $type {
            /// Returns the value of a word of a file.
            pub fn parse(word: &str) -> Option<Self> {
                let mut entries = Self::TABLE.iter();
                entries.find(|(other, _)| *other == word).map(|(_, value)| *value)
            }
        }

        impl fmt::Display for $type {
            /// Writes the word of a file.
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.word())
            }
        })+
    };
}
word!(Orientation, Side);

/// Type of a param, without the values that depend on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParamType {
    Float,
    Int,
    Bool,
}

impl Keyword for ParamType {
    const TABLE: &'static [(&'static str, Self)] = &[
        ("float", Self::Float),
        ("int", Self::Int),
        ("bool", Self::Bool),
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_parsed_as_a_file_spells_it() {
        for (text, canonical) in [
            ("10", "10"),
            ("-3", "-3"),
            ("2.50", "2.5"),
            ("1e3", "1000.0"),
            ("0x10", "16"),
        ] {
            let number = Literal::parse(text).map(|number| number.to_string());
            assert_eq!(number.as_deref(), Some(canonical), "{text}");
        }
        for text in [
            "", "-", "1 2", "1;2", "1 // a", "a=1", "a", "true", "1\n", "\"1\"", "1,5",
        ] {
            assert_eq!(Literal::parse(text), None, "{text}");
        }
    }

    #[test]
    fn paths_follow_the_component_rule() {
        for (path, inner, project) in [
            ("a/b-c_d+e.nfgraph", true, true),
            ("...", true, true),
            ("../../a", false, true),
            ("..", false, true),
            ("a/../b", false, false),
            ("../a/..", false, false),
            ("", false, false),
            ("../", false, false),
            ("./a", false, false),
            ("a//b", false, false),
            ("/a", false, false),
            ("a/", false, false),
            ("a b", false, false),
            ("ä", false, false),
        ] {
            assert_eq!(InnerPath::new(path).is_some(), inner, "{path}");
            assert_eq!(ProjectPath::new(path).is_some(), project, "{path}");
            assert_eq!(DevicePath::new(&format!("/{path}")).is_some(), inner);
        }
        assert!(DevicePath::new("ext/nf").is_none());
    }

    #[test]
    fn names_have_at_most_64_bytes() {
        let long = "n".repeat(MAX_NAME_BYTES);
        assert!(Name::new(&long).is_some() && HierarchicalName::new(&long).is_some());
        assert!(Name::new(&format!("{long}n")).is_none());
        assert!(HierarchicalName::new(&format!("a/{}", &long[2..])).is_some());
        assert!(HierarchicalName::new(&format!("a/{}", &long[1..])).is_none());
        for name in ["true", "nan", "1a", "a-b", "", "a/", "a//b"] {
            assert!(Name::new(name).is_none(), "{name}");
            assert!(HierarchicalName::new(name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_requirement_accepts_compatible_releases() {
        for (requirement, release, expected) in [
            ("0.1", "0.1.0", true),
            ("0.1", "0.1.7", true),
            ("0.1.3", "0.1.2", false),
            ("0.1", "0.2.0", false),
            ("0.0", "1.0.0", false),
            ("1.2", "1.10.0", true),
            ("1.2", "1.1.9", false),
            ("1.2.3", "1.3.0", true),
            ("1.2", "2.2.0", false),
        ] {
            let requirement = Requirement::parse(requirement).expect("requirement is valid");
            let release = Release::parse(release).expect("release is valid");
            assert_eq!(
                requirement.accepts(release),
                expected,
                "{requirement} {release}"
            );
        }
        for text in ["1", "1.2.3.4", "01.2", "+1.2", "1.", "4294967296.0", ""] {
            assert!(Requirement::parse(text).is_none(), "{text}");
            assert!(Release::parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn numbers_keep_their_kind_and_digits() {
        let read = |text: &str| {
            let document = nf_kdl::parse(&format!("a {text}"))
                .into_result()
                .expect("text is valid");
            let value = document.nodes()[0].args().next().expect("node has a value");
            Real::from_value(&value.value).map(|real| (real.to_string(), real.get()))
        };
        assert_eq!(read("0x10"), Some(("16".to_owned(), 16.0)));
        assert_eq!(read("1e1"), Some(("10.0".to_owned(), 10.0)));
        assert_eq!(
            read("0.10000000001"),
            Some(("0.10000000001".to_owned(), 0.1))
        );
        assert_eq!(read("1e39"), None);
        assert_eq!(
            Real::new(0.1).map(|r| r.to_string()).as_deref(),
            Some("0.1")
        );
        assert_eq!(Real::new(f32::NAN), None);
    }
}
