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

//! Log of the device in the window: its entries, and the panel that shows them.

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    Button, Color32, Label, ScrollArea, TextEdit, TextStyle, TextWrapMode, Ui, WidgetInfo,
};
use nf_core::Shown;
use nf_device::show;
use nf_mcp::{DeviceLog, LogContent, LogLine, LogRange};
use nfcp::mgmt::LogMessage;

use super::job::Kind as Job;
use super::{Act, Device};
use crate::bars::{self, counted, keyed};
use crate::command::Request;

/// Largest number of entries. The oldest ones go first.
pub const CAPACITY: usize = 10_000;
/// Accessible name of the field.
const SEARCH: &str = "Search log";
/// Widths of the field.
const FIELD: Range<f32> = 80.0..220.0;

/// Line of the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Time of its arrival, since the start of the connection.
    at: Duration,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// Line of the device.
    Line(String),
    Gap(Gap),
}

/// Place in the log at which lines can be missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// A connection begins.
    Connected,
    Lost,
    /// A job takes the port.
    Job(Job),
    Reconnected,
    Restarted,
}

impl Gap {
    fn text(self) -> &'static str {
        match self {
            Self::Connected => "-- Connected --",
            Self::Lost => "-- Link lost --",
            Self::Job(Job::Update) => "-- Firmware update --",
            Self::Job(Job::Deployment) => "-- Deployment --",
            Self::Reconnected => "-- Connected again, log lines missed --",
            Self::Restarted => "-- Device restarted, first log lines missed --",
        }
    }
}

impl Entry {
    pub fn line(at: Duration, message: &LogMessage) -> Self {
        let text = Shown(&show::log(message)).to_string();
        let kind = Kind::Line(text);
        Self { at, kind }
    }

    pub fn gap(at: Duration, gap: Gap) -> Self {
        let kind = Kind::Gap(gap);
        Self { at, kind }
    }

    fn text(&self) -> &str {
        match &self.kind {
            Kind::Line(text) => text,
            Kind::Gap(gap) => gap.text(),
        }
    }

    /// Returns the entry for an AI client.
    fn read(&self, number: u64) -> LogLine {
        LogLine {
            number,
            at: (self.at.as_secs_f64() * 1000.0).round() / 1000.0,
            content: match &self.kind {
                Kind::Line(text) => LogContent::Text(text.clone()),
                Kind::Gap(gap) => LogContent::Mark(gap.text().trim_matches(['-', ' ']).to_owned()),
            },
        }
    }

    fn time(&self) -> String {
        format!("{:>9.3}", self.at.as_secs_f64())
    }
}

/// Last entries of all connections of the window.
#[derive(Debug, Default)]
pub struct Buffer {
    entries: VecDeque<Entry>,
    /// Number of the first entry, counted from the start of the window.
    first: u64,
    /// Number of entries that have gone for later ones, since the last [`Buffer::clear`].
    gone: usize,
    /// Number of the first entry of the present connection.
    connection: u64,
}

impl Buffer {
    pub fn extend(&mut self, entries: Vec<Entry>) {
        self.entries.extend(entries);
        let surplus = self.entries.len().saturating_sub(CAPACITY);
        self.entries.drain(..surplus);
        self.first += surplus as u64;
        self.gone += surplus;
    }

    /// Returns the texts without their times.
    #[cfg(test)]
    pub fn texts(&self) -> impl Iterator<Item = String> {
        self.entries.iter().map(|entry| entry.text().to_owned())
    }

    #[cfg(test)]
    pub fn times(&self) -> impl Iterator<Item = Duration> {
        self.entries.iter().map(|entry| entry.at)
    }

    /// Returns the number that the next entry gets.
    fn end(&self) -> u64 {
        self.first + self.entries.len() as u64
    }

    /// Begins a connection, whose entries follow.
    pub fn begin_connection(&mut self) {
        self.connection = self.end();
    }

    /// Returns lines of the present connection for an AI client. `run` is the one of the device.
    pub fn read(&self, range: LogRange, run: u64) -> DeviceLog {
        let (begin, end) = (self.first.max(self.connection), self.end());
        let (wanted, count) = match range {
            LogRange::Last(count) => (end.saturating_sub(count as u64).max(begin), count),
            LogRange::After { number, count } => (number.saturating_add(1), count),
        };
        let start = wanted.clamp(begin, end);
        let entries = self.entries.iter().skip((start - self.first) as usize);
        let line = (start..).zip(entries.take(count));
        DeviceLog {
            run,
            last: (begin < end).then(|| end - 1),
            missed: start.saturating_sub(wanted),
            line: line.map(|(number, entry)| entry.read(number)).collect(),
        }
    }

    pub fn clear(&mut self) {
        self.first += self.entries.len() as u64;
        self.entries.clear();
        self.gone = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Text to look for, without regard to case.
struct Needle(Vec<char>);

impl Needle {
    /// Returns `None` for a text that every line has.
    fn new(text: &str) -> Option<Self> {
        let chars: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
        (!chars.is_empty()).then_some(Self(chars))
    }

    /// Returns the end of the match that starts at a place.
    fn end_at(&self, text: &str, start: usize) -> Option<usize> {
        let mut wanted = self.0.iter().copied().peekable();
        for (index, own) in text[start..].char_indices() {
            if wanted.peek().is_none() {
                return Some(start + index);
            }
            if !own.to_lowercase().all(|own| wanted.next() == Some(own)) {
                return None;
            }
        }
        wanted.peek().is_none().then_some(text.len())
    }

    fn find(&self, text: &str, from: usize) -> Option<Range<usize>> {
        let mut starts = text[from..].char_indices();
        starts.find_map(|(index, _)| {
            let start = from + index;
            Some(start..self.end_at(text, start)?)
        })
    }

    /// Returns the places of the matches, which do not overlap.
    fn matches(&self, text: &str) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(place) = self.find(text, from) {
            from = place.end;
            found.push(place);
        }
        found
    }
}

/// What the panel shows of the log.
#[derive(Debug, Default)]
pub struct LogPanel {
    search: String,
    scroll: Scroll,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Scroll {
    /// The last line stays in view.
    #[default]
    Follow,
    /// The lines in view stay there when the oldest ones go, and when the search changes.
    Stay {
        /// Number of the first entry in view, and its row.
        entry: u64,
        row: usize,
        /// Distance of the view from the first row.
        offset: f32,
    },
}

/// Rows of the panel.
enum Rows {
    /// Every entry.
    All(usize),
    /// Places of the entries with the text of the search.
    Found(Vec<usize>),
}

impl Rows {
    fn new(buffer: &Buffer, needle: Option<&Needle>) -> Self {
        let Some(needle) = needle else {
            return Self::All(buffer.entries.len());
        };
        let entries = buffer.entries.iter().enumerate();
        let found = entries.filter(|(_, entry)| needle.find(entry.text(), 0).is_some());
        Self::Found(found.map(|(index, _)| index).collect())
    }

    fn len(&self) -> usize {
        match self {
            Self::All(count) => *count,
            Self::Found(found) => found.len(),
        }
    }

    /// Returns the place of the entry in a row.
    fn entry(&self, row: usize) -> usize {
        match self {
            Self::All(_) => row,
            Self::Found(found) => found[row],
        }
    }

    /// Returns the row of an entry, or of the first one behind it.
    fn row(&self, entry: usize) -> usize {
        match self {
            Self::All(count) => entry.min(*count),
            Self::Found(found) => found.partition_point(|own| *own < entry),
        }
    }
}

impl LogPanel {
    /// Shows the log.
    pub fn show(&mut self, ui: &mut Ui, device: &Device, requests: &mut Vec<Request>) {
        let buffer = &device.log;
        if buffer.is_empty() && !device.is_on() {
            ui.weak("Not connected. The log of a device begins with Connect device in the menu");
            return;
        }
        let needle = Needle::new(&self.search);
        let rows = Rows::new(buffer, needle.as_ref());
        let is_new = ui.horizontal_wrapped(|ui| self.show_bar(ui, buffer, &rows, requests));
        // The field has changed the text for the next frame.
        if buffer.is_empty() {
            ui.weak("No log lines");
        } else if rows.len() == 0 {
            ui.weak("No match");
        } else {
            self.show_rows(ui, buffer, &rows, needle.as_ref(), is_new.inner);
        }
    }

    /// Returns whether the user has just asked to follow the log.
    fn show_bar(
        &mut self,
        ui: &mut Ui,
        buffer: &Buffer,
        rows: &Rows,
        requests: &mut Vec<Request>,
    ) -> bool {
        let field = TextEdit::singleline(&mut self.search).hint_text("Search");
        let width = (ui.available_width() / 3.0).clamp(FIELD.start, FIELD.end);
        let field = ui.add(field.desired_width(width));
        if field.changed() {
            // The rows are those of the text before.
            ui.ctx().request_repaint();
        }
        ui.ctx()
            .accesskit_node_builder(field.id, |node| node.set_label(SEARCH));

        let is_following = self.scroll == Scroll::Follow;
        let button = ui.add(Button::selectable(is_following, "Follow"));
        button.widget_info(|| {
            let role = eframe::egui::Role::Button;
            WidgetInfo::selected(role, true, is_following, "Follow log")
        });
        let button = button.on_hover_text("Scroll with the new lines");
        let is_new = button.clicked() && !is_following;
        if is_new {
            self.scroll = Scroll::Follow;
        } else if button.clicked() {
            // The view gives the values.
            self.scroll = Scroll::Stay {
                entry: 0,
                row: 0,
                offset: f32::INFINITY,
            };
        }
        let button = ui.button("Clear");
        bars::name(&button, "Clear log");
        if button.on_hover_text("Remove every line").clicked() {
            requests.push(Request::Device(Act::ClearLog));
        }
        let button = ui.button("Copy");
        bars::name(&button, "Copy log");
        if button.on_hover_text("Copy the lines of the list").clicked() {
            let lines = (0..rows.len()).map(|row| {
                let entry = &buffer.entries[rows.entry(row)];
                format!("{}  {}\n", entry.time(), entry.text())
            });
            requests.push(Request::Device(Act::CopyLog(lines.collect())));
        }
        // Texts whose width changes are behind the buttons, which keep their places.
        if let Rows::Found(found) = rows {
            keyed(ui, "count", |ui| {
                ui.label(format!("{} of {}", found.len(), buffer.entries.len()));
            });
        }
        if buffer.gone > 0 {
            keyed(ui, "gone", |ui| {
                ui.weak(format!("{} gone", counted(buffer.gone, "older line")));
            });
        }
        is_new
    }

    fn show_rows(
        &mut self,
        ui: &mut Ui,
        buffer: &Buffer,
        rows: &Rows,
        needle: Option<&Needle>,
        is_new: bool,
    ) {
        ui.spacing_mut().item_spacing.y = 0.0;
        // The bar would take the pointer from the last line.
        let scroll = &mut ui.spacing_mut().scroll;
        scroll.floating_allocated_width = scroll.bar_width;
        let height = ui.text_style_height(&TextStyle::Monospace);
        let place = |entry: u64| entry.saturating_sub(buffer.first) as usize;
        let mut area = ScrollArea::both()
            .auto_shrink(false)
            .stick_to_bottom(self.scroll == Scroll::Follow);
        // Offset before the user scrolls in this frame.
        let mut before = None;
        match self.scroll {
            Scroll::Follow if is_new => {
                let end = rows.len() as f32 * height - ui.available_height();
                // More than the end counts as the end, also with a scroll bar in the way.
                area = area.vertical_scroll_offset(end.max(0.0) + height);
            }
            Scroll::Follow => {}
            Scroll::Stay { entry, row, offset } => {
                if offset.is_finite() {
                    let moved = rows.row(place(entry)) as f32 - row as f32;
                    let offset = (offset + moved * height).max(0.0);
                    if moved != 0.0 {
                        area = area.vertical_scroll_offset(offset);
                    }
                    before = Some(offset);
                }
            }
        }
        let shown = area.show_rows(ui, height, rows.len(), |ui, range| {
            let top = ui.max_rect().top() - range.start as f32 * height;
            for row in range {
                let entry = &buffer.entries[rows.entry(row)];
                // The identity follows the entry, for a selection of the text.
                keyed(ui, buffer.first + rows.entry(row) as u64, |ui| {
                    let label = Label::new(job(ui, entry, needle));
                    ui.add(label.wrap_mode(TextWrapMode::Extend));
                });
            }
            top
        });
        let offset = shown.state.clamped_offset().y;
        let end = shown.content_size.y - shown.inner_rect.height();
        let is_at_end = offset >= end - 1.0;
        let is_following = match self.scroll {
            Scroll::Follow => is_at_end,
            Scroll::Stay { .. } => {
                is_at_end && end > 0.0 && before.is_some_and(|before| offset > before + 0.5)
            }
        };
        if is_following {
            self.scroll = Scroll::Follow;
            let drawn = shown.inner_rect.top() - shown.inner;
            if (drawn - offset).abs() > 0.5 {
                // egui goes to the end after it has drawn the rows.
                ui.ctx().request_repaint();
            }
            return;
        }
        let row = ((offset / height) as usize).min(rows.len() - 1);
        self.scroll = Scroll::Stay {
            entry: buffer.first + rows.entry(row) as u64,
            row,
            offset,
        };
    }
}

/// Returns the text of a row, with the matches marked.
fn job(ui: &Ui, entry: &Entry, needle: Option<&Needle>) -> LayoutJob {
    let visuals = ui.visuals();
    let format = |color: Color32| TextFormat {
        font_id: TextStyle::Monospace.resolve(ui.style()),
        color,
        ..TextFormat::default()
    };
    let color = match &entry.kind {
        Kind::Line(_) => visuals.text_color(),
        Kind::Gap(Gap::Connected) => visuals.weak_text_color(),
        Kind::Gap(Gap::Lost | Gap::Job(_) | Gap::Reconnected | Gap::Restarted) => {
            visuals.warn_fg_color
        }
    };
    let mut job = LayoutJob::default();
    let time = format!("{}  ", entry.time());
    job.append(&time, 0.0, format(visuals.weak_text_color()));
    let text = entry.text();
    let mut end = 0;
    for place in needle.map_or(Vec::new(), |needle| needle.matches(text)) {
        job.append(&text[end..place.start], 0.0, format(color));
        let marked = TextFormat {
            background: visuals.selection.bg_fill,
            ..format(visuals.selection.stroke.color)
        };
        job.append(&text[place.clone()], 0.0, marked);
        end = place.end;
    }
    job.append(&text[end..], 0.0, format(color));
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(number: usize) -> Entry {
        let text = format!("line {number}");
        Entry::line(Duration::ZERO, &LogMessage::Text(text))
    }

    fn texts(buffer: &Buffer) -> Vec<&str> {
        buffer.entries.iter().map(Entry::text).collect()
    }

    #[test]
    fn the_oldest_entries_go_first() {
        let mut buffer = Buffer::default();
        buffer.extend((0..CAPACITY - 1).map(line).collect());
        assert_eq!((buffer.entries.len(), buffer.gone), (CAPACITY - 1, 0));
        buffer.extend((CAPACITY - 1..CAPACITY + 2).map(line).collect());
        assert_eq!((buffer.entries.len(), buffer.gone), (CAPACITY, 2));
        assert_eq!((buffer.first, texts(&buffer)[0]), (2, "line 2"));
        let last = format!("line {}", CAPACITY + 1);
        assert_eq!(texts(&buffer)[CAPACITY - 1], last);
        // More than the buffer holds at once.
        buffer.extend((0..3 * CAPACITY).map(line).collect());
        assert_eq!(
            (buffer.entries.len(), buffer.gone),
            (CAPACITY, 3 * CAPACITY + 2)
        );
        assert_eq!(texts(&buffer)[0], format!("line {}", 2 * CAPACITY));
    }

    #[test]
    fn a_client_reads_the_lines_of_the_connection_by_their_numbers() {
        let mut buffer = Buffer::default();
        let read = |buffer: &Buffer, range| {
            let log = buffer.read(range, 1);
            let numbers: Vec<u64> = log.line.iter().map(|line| line.number).collect();
            (numbers, log.last, log.missed)
        };
        let after = |number| LogRange::After { number, count: 2 };
        assert_eq!(read(&buffer, LogRange::Last(2)), (vec![], None, 0));
        buffer.extend((0..3).map(line).collect());
        buffer.begin_connection();
        // The lines of another board stay in the panel only.
        assert_eq!(read(&buffer, LogRange::Last(9)), (vec![], None, 0));
        buffer.extend((3..7).map(line).collect());
        assert_eq!(read(&buffer, LogRange::Last(2)), (vec![5, 6], Some(6), 0));
        assert_eq!(
            read(&buffer, LogRange::Last(9)),
            (vec![3, 4, 5, 6], Some(6), 0)
        );
        assert_eq!(read(&buffer, after(0)), (vec![3, 4], Some(6), 2));
        assert_eq!(read(&buffer, after(4)), (vec![5, 6], Some(6), 0));
        assert_eq!(read(&buffer, after(6)), (vec![], Some(6), 0));
        assert_eq!(read(&buffer, after(u64::MAX)), (vec![], Some(6), 0));
        buffer.clear();
        assert_eq!(read(&buffer, after(4)), (vec![], None, 2));
        buffer.extend((0..CAPACITY + 1).map(line).collect());
        assert_eq!(read(&buffer, after(6)), (vec![8, 9], Some(10_007), 1));
    }

    #[test]
    fn a_clear_keeps_the_numbers() {
        let mut buffer = Buffer::default();
        buffer.extend((0..CAPACITY + 5).map(line).collect());
        buffer.clear();
        assert!(buffer.is_empty() && buffer.gone == 0);
        assert_eq!(buffer.first, CAPACITY as u64 + 5);
    }

    #[test]
    fn a_line_has_no_control_characters() {
        let entry = |message| Entry::line(Duration::from_millis(1_234_567), &message);
        let task = entry(LogMessage::Task {
            task: "main".to_owned(),
            text: "a\tb\n\u{1b}[31mc".to_owned(),
        });
        assert_eq!(task.text(), "main: a b\\n\\u{1b}[31mc");
        assert_eq!(task.time(), " 1234.567");
    }

    #[test]
    fn a_search_ignores_the_case() {
        let places = |needle: &str, text: &str| {
            let needle = Needle::new(needle).expect("needle has a text");
            let found = needle.matches(text).into_iter();
            found
                .map(|place| text[place].to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(places("Err", "err: ERR, error"), ["err", "ERR", "err"]);
        assert_eq!(places("aa", "aaaaa"), ["aa", "aa"]);
        assert_eq!(places("å", "Å på"), ["Å", "å"]);
        // Two characters in lower case.
        assert_eq!(places("i\u{307}x", "\u{130}X"), ["\u{130}X"]);
        assert_eq!(places("end", "the en"), Vec::<String>::new());
        assert!(Needle::new("").is_none());
    }

    #[test]
    fn a_row_follows_its_entry() {
        let rows = Rows::Found(vec![2, 5, 9]);
        assert_eq!(
            [0, 2, 3, 9, 10].map(|entry| rows.row(entry)),
            [0, 0, 1, 2, 3]
        );
        assert_eq!(rows.entry(1), 5);
    }
}
