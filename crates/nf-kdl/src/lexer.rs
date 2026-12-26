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

//! Splits a source text into tokens.

use crate::error::{Construct, Error, ErrorKind};
use crate::span::Span;
use crate::value::{BYTE_ORDER_MARK, WordClass, classify, is_word_byte};

/// Piece of the source. The tokens of a text cover it without gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Kind of a [`Token`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Spaces and tabs.
    Space,
    /// Line feed, or carriage return and line feed.
    Newline,
    Semicolon,
    /// From `//` to the end of the line, without the newline.
    Comment,
    Equals,
    OpenBrace,
    CloseBrace,
    Identifier,
    /// Quoted string with its quotes.
    String,
    Integer,
    Float,
    Bool,
    /// Text with an error in the place of a value.
    InvalidValue,
    /// Text with an error that the parser passes over like a space.
    Skipped,
}

/// Splits `text` into tokens and returns them with the errors of single
/// tokens, both in the order of the text. A token has at most one error.
pub fn lex(text: &str) -> (Vec<Token>, Vec<Error>) {
    let mut lexer = Lexer {
        text,
        pos: 0,
        errors: Vec::new(),
    };
    let mut tokens = Vec::new();
    while lexer.pos < text.len() {
        let start = lexer.pos;
        let kind = lexer.token();
        tokens.push(Token {
            kind,
            span: Span::new(start, lexer.pos),
        });
    }
    (tokens, lexer.errors)
}

struct Lexer<'a> {
    text: &'a str,
    pos: usize,
    errors: Vec<Error>,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    /// Returns the length of the rest of the line, without the newline.
    fn line_len(&self) -> usize {
        let rest = self.rest();
        match rest.find('\n') {
            Some(end) if rest[..end].ends_with('\r') => end - 1,
            Some(end) => end,
            None => rest.len(),
        }
    }

    /// Reads one token at `pos`, which is before the end of the text.
    fn token(&mut self) -> TokenKind {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let single = |lexer: &mut Self, kind| {
            lexer.pos += 1;
            kind
        };
        match bytes[0] {
            b' ' | b'\t' => {
                let end = rest.find(|c| c != ' ' && c != '\t');
                self.pos += end.unwrap_or(rest.len());
                TokenKind::Space
            }
            b'\n' => single(self, TokenKind::Newline),
            b'\r' if rest.starts_with("\r\n") => {
                self.pos += 2;
                TokenKind::Newline
            }
            b';' => single(self, TokenKind::Semicolon),
            b'=' => single(self, TokenKind::Equals),
            b'{' => single(self, TokenKind::OpenBrace),
            b'}' => single(self, TokenKind::CloseBrace),
            b'/' if rest.starts_with("//") => {
                self.pos += self.line_len();
                TokenKind::Comment
            }
            b'/' if rest.starts_with("/*") => {
                self.unsupported(Construct::BlockComment, block_comment_len(rest));
                TokenKind::Skipped
            }
            b'/' if rest.starts_with("/-") => {
                self.unsupported(Construct::SlashdashComment, 2);
                TokenKind::Skipped
            }
            b'(' => {
                self.unsupported(Construct::TypeAnnotation, annotation_len(rest));
                TokenKind::Skipped
            }
            b'\\' => {
                self.unsupported(Construct::LineContinuation, continuation_len(rest));
                TokenKind::Skipped
            }
            b'"' => self.string(),
            b'#' => self.keyword(),
            _ if rest.starts_with(BYTE_ORDER_MARK) => {
                let kind = ErrorKind::InvalidCharacter(BYTE_ORDER_MARK);
                self.fail(kind, BYTE_ORDER_MARK.len_utf8());
                TokenKind::Skipped
            }
            b if is_word_byte(b) => self.word(),
            // Every other byte outside words is ASCII.
            b => {
                self.fail(ErrorKind::InvalidCharacter(char::from(b)), 1);
                TokenKind::Skipped
            }
        }
    }

    /// Reports an error over the next `len` bytes and passes over them.
    fn fail(&mut self, kind: ErrorKind, len: usize) {
        let span = Span::new(self.pos, self.pos + len);
        self.errors.push(Error { kind, span });
        self.pos = span.end;
    }

    fn unsupported(&mut self, construct: Construct, len: usize) {
        self.fail(ErrorKind::Unsupported(construct), len);
    }

    fn string(&mut self) -> TokenKind {
        let rest = self.rest();
        if let Some(content) = rest.strip_prefix("\"\"\"") {
            let close = content.find("\"\"\"");
            let len = close.map_or_else(|| self.line_len(), |i| i + 6);
            self.unsupported(Construct::MultiLineString, len);
            return TokenKind::InvalidValue;
        }
        let mut invalid_escape = None;
        let mut chars = rest.char_indices().skip(1);
        loop {
            match chars.next() {
                Some((i, '"')) => {
                    self.pos += i + 1;
                    break;
                }
                Some((i, '\\')) => {
                    let escaped = rest[i + 1..].chars().next();
                    if matches!(escaped, Some('"' | '\\' | 'n' | 't')) {
                        chars.next();
                    } else {
                        // The character stays unread: it may end the line.
                        invalid_escape.get_or_insert((self.pos + i, escaped));
                    }
                }
                None | Some((_, '\n')) => {
                    let len = self.line_len();
                    if invalid_escape.is_none() {
                        self.fail(ErrorKind::UnterminatedString, len);
                        return TokenKind::InvalidValue;
                    }
                    self.pos += len;
                    break;
                }
                Some(_) => {}
            }
        }
        let Some((start, escaped)) = invalid_escape else {
            return TokenKind::String;
        };
        self.errors.push(Error {
            kind: ErrorKind::Unsupported(Construct::Escape(escaped)),
            span: Span::new(start, start + 1 + escaped.map_or(0, char::len_utf8)),
        });
        TokenKind::InvalidValue
    }

    fn keyword(&mut self) -> TokenKind {
        let rest = self.rest();
        let hashes = rest.bytes().take_while(|b| *b == b'#').count();
        let len = hashes + word_len(&rest[hashes..]);
        if rest[len..].starts_with('"') {
            let end = self.raw_string_len(len, hashes);
            self.unsupported(Construct::RawString, end);
            return TokenKind::InvalidValue;
        }
        let word = &rest[..len];
        if word == "#true" || word == "#false" {
            self.pos += len;
            return TokenKind::Bool;
        }
        self.unsupported(Construct::Keyword(word.to_owned()), len);
        TokenKind::InvalidValue
    }

    /// Returns the length of a raw string whose opening quote is at `quote`.
    /// Without closing quote, a raw string on one line ends with the line
    /// and a multi-line one with the text. The search reads only what the
    /// string consumes, so the time stays linear in the length of the text.
    fn raw_string_len(&self, quote: usize, hashes: usize) -> usize {
        let rest = self.rest();
        let multi_line = rest[quote..].starts_with("\"\"\"");
        let quotes = if multi_line { 3 } else { 1 };
        let close = "\"".repeat(quotes) + &"#".repeat(hashes);
        let start = quote + quotes;
        for (i, byte) in rest.bytes().enumerate().skip(start) {
            if byte == b'\n' && !multi_line {
                return self.line_len();
            }
            if byte == b'"' && rest[i..].starts_with(&close) {
                return i + close.len();
            }
        }
        rest.len()
    }

    fn word(&mut self) -> TokenKind {
        let word = &self.rest()[..word_len(self.rest())];
        match classify(word) {
            WordClass::Identifier => {
                self.pos += word.len();
                TokenKind::Identifier
            }
            WordClass::Integer => {
                self.pos += word.len();
                TokenKind::Integer
            }
            WordClass::Float => {
                self.pos += word.len();
                TokenKind::Float
            }
            WordClass::Reserved => {
                self.fail(ErrorKind::InvalidIdentifier(word.to_owned()), word.len());
                TokenKind::InvalidValue
            }
            WordClass::UnsupportedNumber => {
                self.unsupported(Construct::Number(word.to_owned()), word.len());
                TokenKind::InvalidValue
            }
        }
    }
}

fn word_len(text: &str) -> usize {
    text.bytes().take_while(|b| is_word_byte(*b)).count()
}

/// Returns the length of the block comment that starts `text`. Block comments
/// of KDL v2 nest; an unclosed one extends to the end of the text.
fn block_comment_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos..].starts_with(b"/*") {
            depth += 1;
            pos += 2;
        } else if bytes[pos..].starts_with(b"*/") {
            depth -= 1;
            pos += 2;
            if depth == 0 {
                return pos;
            }
        } else {
            pos += 1;
        }
    }
    text.len()
}

/// Returns the length of `(<word>)` at the start of `text`, or of the
/// parenthesis alone when another text follows.
fn annotation_len(text: &str) -> usize {
    let inner = text[1..]
        .bytes()
        .take_while(|b| is_word_byte(*b) || matches!(b, b' ' | b'\t'))
        .count();
    if text[1 + inner..].starts_with(')') {
        inner + 2
    } else {
        1
    }
}

/// Returns the length of the backslash at the start of `text` with the
/// newline that it escapes, or of the backslash alone without one.
fn continuation_len(text: &str) -> usize {
    let after = text[1..].trim_start_matches([' ', '\t']);
    let newline = match after.as_bytes() {
        [b'\n', ..] => 1,
        [b'\r', b'\n', ..] => 2,
        _ => return 1,
    };
    text.len() - after.len() + newline
}
