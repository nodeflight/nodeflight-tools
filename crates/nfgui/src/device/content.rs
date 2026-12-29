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

//! Content of a file of the device, and the window that shows it.

use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{Label, RichText, ScrollArea, TextStyle, TextWrapMode, Ui};
use nf_core::Shown;
use nfcp::file::DevicePath;

use super::Act;
use super::worker::Ticket;
use crate::bars::keyed;
use crate::command::Request;

/// Bytes of a binary file in the window.
const DUMPED: usize = 64 * 1024;
/// Bytes in a row of the dump.
const ROW: usize = 16;
/// Characters of a line of text in the window. egui lays out a row as a whole.
const LONGEST: usize = 2000;

/// Bytes of a file, as the window shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// UTF-8 without control characters, apart from tabs and the ends of lines.
    Text {
        text: String,
        /// Offsets of the lines. A search for them takes too long for every frame.
        starts: Vec<u32>,
    },
    Binary(Vec<u8>),
}

impl Content {
    /// Sorts the bytes of a file into the form for the window.
    pub fn new(bytes: Vec<u8>) -> Self {
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => return Self::Binary(error.into_bytes()),
        };
        if text
            .chars()
            .any(|c| c.is_control() && !"\t\n\r".contains(c))
        {
            return Self::Binary(text.into_bytes());
        }
        let mut starts = Vec::new();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            // The thread reads no file with a size beyond the type.
            starts.push(start);
            start += line.len() as u32;
        }
        Self::Text { text, starts }
    }

    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Text { text, .. } => text.as_bytes(),
            Self::Binary(bytes) => bytes,
        }
    }
}

/// File in the window.
pub struct OpenFile {
    pub path: DevicePath,
    pub state: FileState,
}

pub enum FileState {
    Reading {
        ticket: Ticket,
        progress: Progress,
    },
    Read {
        content: Arc<Content>,
        /// The device can have another content by now.
        is_old: bool,
    },
    Failed(String),
}

pub enum Progress {
    /// The device has not opened the file yet.
    Waiting,
    /// Bytes so far, and the size of the file.
    Partial { read: u32, size: u32 },
}

impl OpenFile {
    /// Returns whether the thread works for the file with this ticket.
    pub fn is_awaited(&self, wanted: Ticket) -> bool {
        matches!(self.state, FileState::Reading { ticket, .. } if ticket == wanted)
    }

    pub fn content(&self) -> Option<&Arc<Content>> {
        match &self.state {
            FileState::Read { content, .. } => Some(content),
            FileState::Reading { .. } | FileState::Failed(_) => None,
        }
    }

    /// Takes note that the device has another state than at the read.
    pub fn expire(&mut self) {
        if let FileState::Read { is_old, .. } = &mut self.state {
            *is_old = true;
        }
    }
}

/// Shows the file, or how far its read is.
pub fn show(ui: &mut Ui, file: Option<&OpenFile>, requests: &mut Vec<Request>) {
    let Some(OpenFile { path, state }) = file else {
        ui.weak("No open file");
        return;
    };
    let mut act = |act| requests.push(Request::Device(act));
    let path = RichText::new(Shown(path.as_str()).to_string()).monospace();
    ui.add(Label::new(path).wrap());
    let content = match state {
        FileState::Reading { progress, .. } => {
            ui.label(match progress {
                Progress::Waiting => "Waiting for the device".to_owned(),
                Progress::Partial { read, size } => format!("Read {read} of {size} bytes"),
            });
            if ui.button("Cancel").clicked() {
                act(Act::CancelRead);
            }
            return;
        }
        FileState::Failed(error) => {
            let error = RichText::new(error).color(ui.visuals().error_fg_color);
            ui.add(Label::new(error).wrap());
            return;
        }
        FileState::Read { content, is_old } => {
            ui.label(format!("{} bytes", content.bytes().len()));
            if *is_old {
                let text = "Read before the last restart, load or loss of the link";
                let text = RichText::new(text).color(ui.visuals().warn_fg_color);
                ui.add(Label::new(text).wrap());
            }
            if ui.button("Save copy...").clicked() {
                act(Act::SaveCopy);
            }
            content
        }
    };
    ui.separator();
    match &**content {
        Content::Text { starts, .. } if starts.is_empty() => {
            ui.weak("File is empty");
        }
        Content::Text { text, starts } => show_text(ui, text, starts),
        Content::Binary(bytes) => show_dump(ui, bytes),
    }
}

/// Returns a line as the window shows it, and whether it is cut.
fn line<'a>(text: &'a str, starts: &[u32], index: usize) -> (&'a str, bool) {
    let end = starts
        .get(index + 1)
        .map_or(text.len(), |end| *end as usize);
    let line = text[starts[index] as usize..end].trim_end_matches(['\r', '\n']);
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => (&line[..end], true),
        None => (line, false),
    }
}

fn show_text(ui: &mut Ui, text: &str, starts: &[u32]) {
    let digits = starts.len().to_string().len();
    rows(ui, starts.len(), |ui, index| {
        let number = format!("{:>digits$} ", index + 1);
        let number = RichText::new(number).monospace().weak();
        ui.add(Label::new(number).selectable(false));
        let (line, is_cut) = line(text, starts, index);
        let line = RichText::new(line).monospace();
        ui.add(Label::new(line).wrap_mode(TextWrapMode::Extend));
        if is_cut {
            ui.weak("... line cut in this view");
        }
    });
}

fn show_dump(ui: &mut Ui, bytes: &[u8]) {
    let dumped = &bytes[..bytes.len().min(DUMPED)];
    if dumped.len() < bytes.len() {
        ui.weak(format!("Not a text, first {} KiB:", DUMPED / 1024));
    } else {
        ui.weak("Not a text:");
    }
    rows(ui, dumped.len().div_ceil(ROW), |ui, index| {
        let text = RichText::new(dump(dumped, index)).monospace();
        ui.add(Label::new(text).wrap_mode(TextWrapMode::Extend));
    });
}

/// Returns a row of the dump: the offset, the bytes and their ASCII characters.
fn dump(bytes: &[u8], row: usize) -> String {
    let offset = row * ROW;
    let bytes = &bytes[offset..bytes.len().min(offset + ROW)];
    let mut text = format!("{offset:08x} ");
    for index in 0..ROW {
        if index % 8 == 0 {
            text.push(' ');
        }
        // A write to a text does not fail.
        let _ = match bytes.get(index) {
            Some(byte) => write!(text, "{byte:02x} "),
            None => write!(text, "   "),
        };
    }
    text.push(' ');
    let shown = |byte: &u8| match byte {
        b' '..=b'~' => char::from(*byte),
        _ => '.',
    };
    text.extend(bytes.iter().map(shown));
    text
}

/// Shows the rows in view.
fn rows(ui: &mut Ui, count: usize, add: impl Fn(&mut Ui, usize)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let height = ui.text_style_height(&TextStyle::Monospace);
    let area = ScrollArea::both().auto_shrink(false);
    area.show_rows(ui, height, count, |ui, range: Range<usize>| {
        for index in range {
            keyed(ui, index, |ui| {
                ui.set_height(height);
                ui.horizontal_centered(|ui| add(ui, index));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(bytes: &[u8]) -> Option<Vec<String>> {
        let Content::Text { text, starts } = Content::new(bytes.to_vec()) else {
            return None;
        };
        let lines = (0..starts.len()).map(|index| line(&text, &starts, index).0.to_owned());
        Some(lines.collect())
    }

    #[test]
    fn a_text_has_lines_and_no_control_characters() {
        let expected = |lines: &[&str]| Some(lines.iter().map(|&line| line.to_owned()).collect());
        assert_eq!(lines(b""), expected(&[]));
        assert_eq!(lines(b"a\r\n\n\tb"), expected(&["a", "", "\tb"]));
        assert_eq!(lines("å\n".as_bytes()), expected(&["å"]));
        assert_eq!(lines(b"a\0b"), None);
        assert_eq!(lines(b"\x1b[31m"), None);
        assert_eq!(lines(b"a\xff"), None);
    }

    #[test]
    fn the_bytes_stay_as_they_are() {
        for bytes in [&b"a\r\nb"[..], b"", b"\x00\xff", b"a\x07"] {
            assert_eq!(Content::new(bytes.to_vec()).bytes(), bytes);
        }
    }

    #[test]
    fn a_long_line_is_cut() {
        let text = "å".repeat(LONGEST + 1);
        let (shown, is_cut) = line(&text, &[0], 0);
        assert_eq!((shown.chars().count(), is_cut), (LONGEST, true));
        assert!(!line(shown, &[0], 0).1);
    }

    #[test]
    fn a_dump_has_offsets_and_characters() {
        let bytes: Vec<u8> = (0x3a..0x4c).chain([0, 0xff]).collect();
        assert_eq!(
            dump(&bytes, 0),
            "00000000  3a 3b 3c 3d 3e 3f 40 41  42 43 44 45 46 47 48 49  :;<=>?@ABCDEFGHI"
        );
        let rest = "00000010  4a 4b 00 ff";
        let row = dump(&bytes, 1);
        assert!(row.starts_with(rest) && row.ends_with("  JK.."), "{row}");
        assert_eq!(row.find("JK"), dump(&bytes, 0).find(":;"));
    }
}
