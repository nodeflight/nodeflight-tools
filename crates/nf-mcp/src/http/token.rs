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

//! Secret that a client has to know.

use std::fmt;
use std::hint::black_box;
use std::io;

/// Number of random bytes.
const SIZE: usize = 32;

/// Secret of 256 random bits. Its text is 64 lowercase hexadecimal digits.
///
/// Neither `Debug` nor an error has the text.
#[derive(Clone)]
pub struct Token([u8; SIZE]);

impl Token {
    /// Takes the bits from the random source of the system. Fails on a system without
    /// `/dev/urandom`, since the standard library gives no other one.
    pub fn random() -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::io::Read as _;

            let mut bytes = [0; SIZE];
            std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
            Ok(Self(bytes))
        }
        #[cfg(not(unix))]
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads the text of a token; `None` for any other text.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.as_bytes();
        if digits.len() != 2 * SIZE {
            return None;
        }
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        let mut bytes = [0; SIZE];
        for (byte, [high, low]) in bytes.iter_mut().zip(digits.as_chunks().0) {
            *byte = digit(*high)? << 4 | digit(*low)?;
        }
        Some(Self(bytes))
    }

    /// Returns the text, for the file of the token and the configuration of a client. It
    /// goes nowhere else.
    pub fn reveal(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Compares two tokens in a time that does not depend on where they differ.
    pub fn matches(&self, other: &Self) -> bool {
        let pairs = self.0.iter().zip(&other.0);
        // Without the barrier, the compiler can end the loop at the first difference.
        let difference = pairs.fold(0, |found, (a, b)| black_box(found | (a ^ b)));
        difference == 0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_token_has_a_text_and_keeps_it_to_itself() {
        let [a, b] = [(); 2].map(|()| Token::random().expect("system has random bits"));
        assert!(!a.matches(&b));
        let text = a.reveal();
        assert_eq!(text.len(), 64);
        assert!(Token::parse(&text).is_some_and(|token| token.matches(&a)));
        assert_eq!(format!("{a:?}"), "Token");
    }

    #[test]
    fn every_byte_counts() {
        let token = Token([0; SIZE]);
        for index in 0..SIZE {
            let mut other = token.clone();
            other.0[index] = 1;
            assert!(!token.matches(&other), "{index}");
        }
        assert!(token.matches(&token.clone()));
    }

    #[test]
    fn other_texts_are_no_tokens() {
        let text = "0".repeat(64);
        assert!(Token::parse(&text).is_some());
        for other in [
            "",
            &text[1..],
            &format!("{text}0"),
            &"G".repeat(64),
            &"A".repeat(64),
        ] {
            assert!(Token::parse(other).is_none(), "{other}");
        }
    }
}
