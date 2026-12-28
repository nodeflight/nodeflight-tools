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

//! The KDL subset of the NodeFlight description and project files.
//!
//! [`parse`] returns a lossless tree and every error of a text. A
//! [`Document`] prints as its source, in the layout-only form, or in the
//! canonical form of a format whose rules a [`Form`] gives. The subset is a
//! part of KDL v2: nodes with arguments, properties and child blocks;
//! strings, integers, floats and booleans; `//` comments.
//!
//! ```
//! let parsed = nf_kdl::parse("block  gen { at 1 2; }  // sine\n");
//! let document = parsed.into_result().expect("text is valid");
//! assert_eq!(document.nodes()[0].children()[0].name().value.as_str(), "at");
//! assert_eq!(document.to_layout(), "block gen {\n    at 1 2\n} // sine\n");
//! ```

mod error;
mod form;
mod lexer;
mod number;
mod parser;
mod source;
mod span;
mod tree;
mod trivia;
mod value;

pub use error::{Construct, Error, ErrorKind, Shown};
pub use form::{Form, NodeForm, Order, PropertyForm, Slot, TextForm};
pub use lexer::{Token, TokenKind, lex};
pub use parser::{MAX_DEPTH, Parsed, decode, parse};
pub use span::{LineIndex, Position, Span, Spanned, Utf16Position};
pub use tree::{Document, Node};
pub use value::{Float, Integer, Magnitude, Quoted, Text, Value, Word};
