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

//! Tree with the files of the device. Each directory is read when the user opens it.

use std::collections::BTreeMap;
use std::fmt;

use eframe::egui::{
    Align, Button, Label, Layout, Rect, Response, RichText, ScrollArea, TextStyle, TextWrapMode,
    Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::regular as icon;
use nf_core::Shown;
use nfcp::file::{DevicePath, Directory, Entry, EntryName, Kind};

use super::Act;
use super::content::{FileState, OpenFile};
use super::worker::Ticket;
use crate::bars;
use crate::command::Request;

/// Space before the entries of a directory, against that of its own name.
const INDENT: f32 = 14.0;
/// Space between two columns.
const GAP: f32 = 12.0;

/// Characters of a name that its row has in any case. A longer name has the rest of the panel,
/// and does not push the sizes out of it.
const NAME: usize = 20;

/// Directory of the device.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Folder {
    /// The volumes.
    Root,
    Path(DevicePath),
}

impl Folder {
    pub fn directory(&self) -> Directory<'_> {
        match self {
            Self::Root => Directory::Root,
            Self::Path(path) => Directory::Path(path),
        }
    }

    /// Returns the path of an entry; `None` for a name that the protocol cannot give.
    fn entry(&self, entry: &Entry) -> Option<DevicePath> {
        let EntryName::Whole(name) = &entry.name else {
            return None;
        };
        // The name of one entry has no separator.
        let name = Some(name).filter(|name| !name.contains('/'))?;
        match self {
            Self::Root => DevicePath::new(format!("/{name}")).ok(),
            Self::Path(path) => path.join(name).ok(),
        }
    }

    /// Returns whether the directory is `other` or in it.
    fn is_in(&self, other: &Self) -> bool {
        match (self, other) {
            (_, Self::Root) => true,
            (Self::Root, Self::Path(_)) => false,
            (Self::Path(own), Self::Path(other)) => {
                let rest = own.as_str().strip_prefix(other.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            }
        }
    }
}

impl fmt::Display for Folder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root => f.write_str("/"),
            Self::Path(path) => Shown(path.as_str()).fmt(f),
        }
    }
}

/// Open directories of the device.
#[derive(Default)]
pub struct Folders(BTreeMap<Folder, Listing>);

enum Listing {
    Asked(Ticket),
    Read(Vec<Entry>),
    Failed(String),
}

impl Folders {
    /// Opens a directory, or reads an open one again. The entries come with this ticket.
    pub fn ask(&mut self, folder: Folder, ticket: Ticket) {
        self.0.insert(folder, Listing::Asked(ticket));
    }

    /// Closes a directory with those in it.
    pub fn close(&mut self, folder: &Folder) {
        self.0.retain(|own, _| !own.is_in(folder));
    }

    /// Takes the entries of a directory, unless the user has closed it or asked again.
    pub fn take(&mut self, folder: &Folder, ticket: Ticket, entries: Result<Vec<Entry>, String>) {
        if let Some(listing) = self.0.get_mut(folder)
            && matches!(listing, Listing::Asked(own) if *own == ticket)
        {
            *listing = entries.map_or_else(Listing::Failed, Listing::Read);
        }
    }

    /// Returns the rows below a directory.
    fn rows<'a>(&'a self, folder: &Folder, file: Option<&'a OpenFile>) -> Vec<Row<'a>> {
        let mut rows = Vec::new();
        self.add_rows(folder, 0, file, &mut rows);
        rows
    }

    fn add_rows<'a>(
        &'a self,
        folder: &Folder,
        depth: usize,
        file: Option<&'a OpenFile>,
        rows: &mut Vec<Row<'a>>,
    ) {
        let mut add = |content| rows.push(Row { depth, content });
        let entries = match self.0.get(folder) {
            None => return,
            Some(Listing::Asked(_)) => return add(RowContent::Note("Reading")),
            Some(Listing::Failed(error)) => return add(RowContent::Error(error)),
            Some(Listing::Read(entries)) if entries.is_empty() => {
                return add(RowContent::Note("Empty"));
            }
            Some(Listing::Read(entries)) => entries,
        };
        for entry in entries {
            let path = folder.entry(entry);
            let target = match (path, entry.attributes.kind) {
                (None, _) => Target::None,
                (Some(path), Kind::File { .. }) => Target::File(path),
                (Some(path), Kind::Directory) => {
                    let folder = Folder::Path(path);
                    let is_open = self.0.contains_key(&folder);
                    Target::Folder { folder, is_open }
                }
            };
            let inside = match &target {
                Target::Folder { folder, .. } => Some(folder.clone()),
                Target::File(_) | Target::None => None,
            };
            let error = match (&target, file) {
                (Target::File(path), Some(file)) if *path == file.path => match &file.state {
                    FileState::Failed(error) => Some(error),
                    FileState::Reading { .. } | FileState::Read { .. } => None,
                },
                _ => None,
            };
            let content = RowContent::Entry { entry, target };
            rows.push(Row { depth, content });
            if let Some(folder) = inside {
                self.add_rows(&folder, depth + 1, file, rows);
            }
            if let Some(error) = error {
                let content = RowContent::Error(error);
                let depth = depth + 1;
                rows.push(Row { depth, content });
            }
        }
    }
}

struct Row<'a> {
    depth: usize,
    content: RowContent<'a>,
}

enum RowContent<'a> {
    Entry { entry: &'a Entry, target: Target },
    Note(&'static str),
    Error(&'a str),
}

/// What a click on an entry is about.
enum Target {
    Folder {
        folder: Folder,
        is_open: bool,
    },
    File(DevicePath),
    /// The protocol cannot name the entry.
    None,
}

/// Shows the heading, and the tree while it is open.
pub fn show(ui: &mut Ui, folders: &Folders, file: Option<&OpenFile>, requests: &mut Vec<Request>) {
    let is_open = folders.0.contains_key(&Folder::Root);
    ui.horizontal(|ui| {
        let text = RichText::new("Files");
        toggle(ui, text, "files", &Folder::Root, is_open, requests);
    });
    if !is_open {
        return;
    }
    let rows = folders.rows(&Folder::Root, file);
    // The names can be wider than the panel.
    ui.scope(|ui| {
        // The bar would take the clicks on the last row.
        let scroll = &mut ui.spacing_mut().scroll;
        scroll.floating_allocated_width = scroll.bar_width;
        let area = ScrollArea::horizontal().id_salt("files");
        area.show(ui, |ui| show_rows(ui, &rows, requests));
    });
}

/// Shows the button that opens or closes a directory, which it returns, and the one that reads
/// an open one again.
fn toggle(
    ui: &mut Ui,
    text: RichText,
    name: &str,
    folder: &Folder,
    is_open: bool,
    requests: &mut Vec<Request>,
) -> Response {
    let (mark, verb) = match is_open {
        true => (icon::CARET_DOWN, "Close"),
        false => (icon::CARET_RIGHT, "Open"),
    };
    let button = Button::new((mark, text));
    let button = ui.add(
        button
            .frame_when_inactive(false)
            .wrap_mode(TextWrapMode::Extend),
    );
    bars::name(&button, &format!("{verb} {name}"));
    if button.clicked() {
        let folder = folder.clone();
        requests.push(Request::Device(match is_open {
            true => Act::CloseFolder(folder),
            false => Act::OpenFolder(folder),
        }));
    }
    if is_open {
        let again = Button::new(icon::ARROW_CLOCKWISE).frame_when_inactive(false);
        let again = ui.add(again);
        bars::name(&again, &format!("Read {name} again"));
        if again.on_hover_text("Read again").clicked() {
            let act = Act::OpenFolder(folder.clone());
            requests.push(Request::Device(act));
        }
    }
    button
}

/// Returns the name for the row of an entry.
fn shown(entry: &Entry) -> String {
    match &entry.name {
        EntryName::Whole(name) => Shown(name).to_string(),
        EntryName::Cut(start) => format!("{}...", Shown(start)),
    }
}

/// Returns the first `count` characters of the name.
fn short(entry: &Entry, count: usize) -> String {
    let name = shown(entry);
    // The end of a name that the device has cut stays.
    let end = match &entry.name {
        EntryName::Whole(_) => "…",
        EntryName::Cut(_) => "...",
    };
    match name.char_indices().nth(count) {
        None => name,
        Some(_) => {
            let start = name.chars().take(count - end.chars().count());
            start.chain(end.chars()).collect()
        }
    }
}

/// Shows the whole name of a row that has a part of it.
fn tell(button: Response, entry: &Entry, text: &str) -> Response {
    let name = shown(entry);
    match name == text {
        true => button,
        false => button.on_hover_text(name),
    }
}

fn size(entry: &Entry) -> String {
    match entry.attributes.kind {
        Kind::File { size } => size.to_string(),
        Kind::Directory => String::new(),
    }
}

/// Shows the rows in view.
fn show_rows(ui: &mut Ui, rows: &[Row<'_>], requests: &mut Vec<Request>) {
    let font = TextStyle::Monospace.resolve(ui.style());
    let glyph = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
    let button = 2.0 * ui.spacing().button_padding.x;
    let height = ui.spacing().interact_size.y;
    // The mark of a directory, and the button that reads it again.
    let beside = 3.0 * glyph + 2.0 * (height + ui.spacing().item_spacing.x);
    let mut sizes = 5.0 * glyph;
    for row in rows {
        if let RowContent::Entry { entry, .. } = &row.content {
            sizes = sizes.max(size(entry).len() as f32 * glyph);
        }
    }
    let rest = sizes + 2.0 * GAP + 10.0 * glyph;
    let room = ui.clip_rect().width() - rest;
    // Space of a row beside the characters of its name.
    let around = |row: &Row<'_>, target: &Target| {
        let own = match target {
            Target::Folder { .. } => beside,
            Target::File(_) | Target::None => 0.0,
        };
        row.depth as f32 * INDENT + button + own
    };
    let name = |row: &Row<'_>, entry: &Entry, target: &Target| {
        let count = (room - around(row, target)) / glyph;
        short(entry, (count as usize).max(NAME))
    };
    let mut names = 0.0_f32;
    for row in rows {
        if let RowContent::Entry { entry, target } = &row.content {
            let width = name(row, entry, target).chars().count() as f32 * glyph;
            names = names.max(around(row, target) + width);
        }
    }
    let width = names + rest;
    // One row more for the titles.
    let count = rows.len() + 1;
    let (_, all) = ui.allocate_space(vec2(width, count as f32 * height));
    let clip = ui.clip_rect();
    let row = |y: f32| ((y - all.top()) / height).max(0.0) as usize;
    // One more at each side, which the key Tab reaches.
    let range = row(clip.top()).saturating_sub(1)..(row(clip.bottom()) + 2).min(count);
    for index in range {
        let top = all.top() + index as f32 * height;
        let line = Rect::from_min_size(pos2(all.left(), top), vec2(width, height));
        let cells = Cells {
            line,
            names: all.left() + names,
            sizes: all.left() + names + GAP + sizes,
        };
        let builder = UiBuilder::new().max_rect(line);
        let Some(row) = index.checked_sub(1).map(|index| &rows[index]) else {
            let mut ui = ui.new_child(builder.id_salt("titles"));
            cells.show(&mut ui, "bytes", "", |ui| {
                ui.weak("name");
            });
            continue;
        };
        let indent = row.depth as f32 * INDENT;
        let line = line.with_min_x(line.left() + indent);
        let builder = builder.max_rect(line);
        let layout = Layout::left_to_right(Align::Center);
        match &row.content {
            RowContent::Note(text) => {
                let builder = builder.id_salt(("note", index)).layout(layout);
                ui.new_child(builder).weak(*text);
            }
            RowContent::Error(error) => {
                let builder = builder.id_salt(("error", index)).layout(layout);
                let error = RichText::new(*error).color(ui.visuals().error_fg_color);
                ui.new_child(builder).add(Label::new(error).extend());
            }
            RowContent::Entry { entry, target } => {
                let salt = match target {
                    Target::Folder { folder, .. } => folder.to_string(),
                    Target::File(path) => path.to_string(),
                    Target::None => index.to_string(),
                };
                let mut ui = ui.new_child(builder.id_salt(salt));
                let access = match entry.attributes.read_only {
                    true => "read-only",
                    false => "",
                };
                let name = name(row, entry, target);
                cells.show(&mut ui, &size(entry), access, |ui| {
                    show_entry(ui, entry, &name, target, requests);
                });
            }
        }
    }
}

/// Places of the columns in a row.
struct Cells {
    line: Rect,
    /// Right end of the names.
    names: f32,
    /// Right end of the sizes.
    sizes: f32,
}

impl Cells {
    fn show(&self, ui: &mut Ui, size: &str, access: &str, name: impl FnOnce(&mut Ui)) {
        let place = ui.max_rect().with_max_x(self.names);
        let layout = Layout::left_to_right(Align::Center);
        let mut own = ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
        name(&mut own);
        let place = self.line.with_min_x(self.names).with_max_x(self.sizes);
        let right = Layout::right_to_left(Align::Center);
        let mut own = ui.new_child(UiBuilder::new().max_rect(place).layout(right));
        if !size.is_empty() {
            own.label(RichText::new(size).monospace().weak());
        }
        let place = self.line.with_min_x(self.sizes + GAP);
        let mut own = ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
        if !access.is_empty() {
            own.weak(access);
        }
    }
}

fn show_entry(
    ui: &mut Ui,
    entry: &Entry,
    name: &str,
    target: &Target,
    requests: &mut Vec<Request>,
) {
    let text = RichText::new(name).monospace();
    match target {
        Target::Folder { folder, is_open } => {
            let button = toggle(ui, text, &folder.to_string(), folder, *is_open, requests);
            tell(button, entry, name);
        }
        Target::File(path) => {
            let button = ui.add(
                Button::new(text)
                    .frame_when_inactive(false)
                    .wrap_mode(TextWrapMode::Extend),
            );
            bars::name(&button, &format!("Show {}", Shown(path.as_str())));
            if tell(button, entry, name).clicked() {
                requests.push(Request::Device(Act::ReadFile(path.clone())));
            }
        }
        Target::None => {
            let button = Button::new(text)
                .frame_when_inactive(false)
                .wrap_mode(TextWrapMode::Extend);
            let button = ui.add_enabled(false, button);
            let name = shown(entry);
            bars::name(&button, &name);
            button.on_disabled_hover_text(format!("{name}\nName too long for the protocol"));
        }
    }
}
