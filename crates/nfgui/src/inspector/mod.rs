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

//! Panel for the selection of the active graph.
//!
//! A field, a list and a button belong to the picture in which the user began to use
//! them: with the first change of a text, with the opening of a list, with the press of
//! the button. The edit names the files of this picture, so it is refused when they
//! have changed. A [`Key`] names the item, so a text that is not finished when the
//! selection changes goes to the item that it was typed for, or nowhere.
//!
//! The panel Variables has the same fields for the values of the params, so an entry there
//! and one here follow each other as two entries in one panel do.

mod block;
mod describe;
mod device;
pub(crate) mod dropdown;
mod entry;
mod form;
mod graph;
mod label;
mod peripheral;
mod shown;
mod stage;
mod values;
mod variables;
mod wire;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use eframe::egui::{Id, Rect, ScrollArea, Ui};
use nf_app::command::Command;
use nf_app::{Site, Version};
use nf_core::compile::Computed;
use nf_diagram::{Edit, ItemId, Picture, WireId};

use crate::device::{Seen, Write};
use crate::document::{Access, Document};
use crate::focus::revealing;
use crate::reason::Reason;
use crate::tabs::TabId;
use device::DeviceValue;
pub(crate) use device::{Labels, TEXTS, actions, declared, text};
pub use device::{Side, keep};
use entry::Target;
use form::Form;
pub(crate) use peripheral::user;
pub use variables::VariablePanel;

/// Instances whose values a graph shows that the tab has not entered from the top
/// graph. A graph can have thousands.
const MAX_SCOPES: usize = 8;

/// Width that the scroll bar has beside the fields.
const SCROLL_BAR: f32 = 10.0;

/// What the inspector shows of the window.
pub struct View<'a> {
    pub tab: TabId,
    /// Project path of the graph that the tab began with.
    pub root: &'a str,
    /// Names of the blocks that lead from there to the shown graph.
    pub instances: Vec<String>,
    pub picture: &'a Arc<Picture>,
    pub access: Access,
    pub items: Vec<ItemId>,
    pub wires: Vec<WireId>,
    pub computed: Option<&'a Computed>,
    /// `None` without a device that has the configuration of the project.
    pub device: Option<Side<'a>>,
}

/// What the panel is about.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Subject {
    Graph,
    Item(ItemId),
    Wire(WireId),
    Several,
}

/// Part of the window with fields.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Area {
    Inspector {
        tab: TabId,
        /// Project path of the graph.
        graph: String,
        subject: Subject,
    },
    /// Table with the values of all params.
    Variables,
}

/// Place of a widget, for as long as its item has its name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub(crate) area: Area,
    /// Accessible name, unique for the area.
    name: String,
}

/// List of items in the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Schedule,
    Param,
    Inport,
    Outport,
}

/// State of the fields between frames.
#[derive(Debug, Default)]
pub struct Inspector {
    field: Field,
    held: Option<Held>,
    /// Items of the lists that show their fields, by project path of the graph.
    expanded: BTreeSet<(String, Section, String)>,
    /// Place that the next frame brings into view.
    sought: Option<Sought>,
    outgoing: Vec<Outgoing>,
    /// Refusals whose field is gone, for a message.
    lost: Vec<Refusal>,
    /// Item with a refused name that the user goes to.
    wanted: Option<Site>,
}

/// Place in the fields of the selection.
#[derive(Debug, PartialEq, Eq)]
enum Sought {
    /// Item in a list of the graph.
    Entry(Section, String),
    /// Param of the instance.
    Binding(String),
}

/// Field that differs from the project.
#[derive(Debug, Default)]
enum Field {
    #[default]
    None,
    /// The user types.
    Typing {
        key: Key,
        goal: Goal,
        /// Picture in which the first change was made.
        picture: Arc<Picture>,
        text: String,
        is_drawn: bool,
    },
    /// The last change was refused.
    Refused {
        refusal: Refusal,
        sight: Sight,
        focus: Focus,
    },
}

/// Keyboard focus of a field whose text was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The user has left the field.
    Left,
    /// `Enter` has taken the focus from the field, which gets it back.
    Due(Id),
    /// The field has the focus again, and the reason stays below it.
    Kept,
}

/// How the entry of a text ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// With `Enter` in the field. The user goes on there when the text is refused.
    Enter(Id),
    /// With an action elsewhere, while the field is on the window.
    Elsewhere,
    /// The field is gone.
    Gone,
}

/// Whether the user can have read a refusal.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sight {
    Unseen,
    /// Drawn in an earlier frame, but not yet in this one.
    Earlier,
    /// Drawn in this frame, with the place of the widget, or the nearest one in view.
    Now(Rect),
}

/// Refusal whose field is on the window.
pub struct Notice<'a> {
    pub reason: &'a Reason,
    /// Place of the field.
    pub field: Rect,
    /// The reason can have values of the device, which AI clients do not see.
    pub is_private: bool,
}

/// Value that a text field shows and changes.
#[derive(Debug, Clone, PartialEq)]
enum Goal {
    Project(Target),
    Device(Box<DeviceValue>),
}

impl Goal {
    fn present(&self, picture: &Picture) -> String {
        match self {
            Self::Project(target) => target.present(picture),
            Self::Device(value) => value.present(),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Project(target) => target.label(),
            Self::Device(value) => value.label(),
        }
    }

    fn owner(&self) -> Owner {
        match self {
            Self::Project(_) => Owner::Project,
            Self::Device(_) => Owner::Device,
        }
    }

    /// Returns what stays of a text when its change is refused. A text for the device goes
    /// with its field.
    fn typed(&self, text: String, end: End) -> Option<Typed> {
        match self {
            Self::Project(_) => Some(Typed::Project(text)),
            Self::Device(_) if end == End::Gone => None,
            Self::Device(value) => Some(Typed::Device {
                text,
                seen: Box::new(value.seen.clone()),
            }),
        }
    }

    /// Returns the change for a text whose entry has ended; `None` when it has no effect.
    /// `shown` is the goal of the field on the window, `None` without the field.
    fn change(
        &self,
        picture: &Picture,
        text: &str,
        shown: Option<&Self>,
    ) -> Result<Option<Change>, String> {
        let value = match self {
            Self::Project(target) => {
                let edit = target.edit(picture, text)?;
                return Ok(edit.map(|edit| Change::Edit(Box::new(edit))));
            }
            Self::Device(value) => value,
        };
        let Some(write) = value.change(text)? else {
            return Ok(None);
        };
        // A text acts on the device only from a field that the user sees, and in the unit
        // that stands behind it.
        match shown {
            Some(Self::Device(shown)) if shown.kind == value.kind => {
                match shown.seen.run.change_since(&value.seen.run) {
                    Some(reason) => Err(reason.to_owned()),
                    None => Ok(Some(Change::Device(write))),
                }
            }
            Some(_) => Err("[conflict error]: Declaration of param changed since entry".to_owned()),
            None => Err("[device error]: Field left window, value not sent".to_owned()),
        }
    }
}

/// What a change is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Project,
    Device,
}

/// Text whose entry has ended.
#[derive(Debug, Clone, PartialEq)]
enum Typed {
    Project(String),
    /// Belongs to the value that the field showed at the first change, and to no other one.
    Device {
        text: String,
        seen: Box<Seen>,
    },
}

/// Change that the project or the device has not taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    key: Key,
    owner: Owner,
    /// Description of the change.
    label: String,
    /// Text of the field; `None` for a list and a button, and after the text is dropped.
    text: Option<Typed>,
    end: End,
    reason: Reason,
}

impl Refusal {
    /// Drops a text for the device that the user has not typed for the value `goal`, which the
    /// field shows now.
    fn follow(&mut self, goal: &Goal) {
        if let Some(Typed::Device { seen, .. }) = &self.text
            && !matches!(goal, Goal::Device(shown) if shown.seen.is_same(seen))
        {
            self.text = None;
        }
    }

    fn text(&self) -> Option<&str> {
        self.text.as_ref().map(|typed| match typed {
            Typed::Project(text) | Typed::Device { text, .. } => text.as_str(),
        })
    }
}

impl fmt::Display for Refusal {
    /// Writes the reason and names the change, for a message without its field. AI clients see
    /// the message, so it leaves out the reason of a device, which can have its values.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.owner {
            Owner::Project => self.reason.fmt(f)?,
            Owner::Device => f.write_str("[device error]: Change of value not confirmed")?,
        }
        write!(f, "\nNot applied: {}", self.label)
    }
}

/// List or button in use.
#[derive(Debug)]
struct Held {
    key: Key,
    /// Picture in which the use began.
    picture: Arc<Picture>,
}

/// Change that waits for the end of the frame.
#[derive(Debug)]
pub struct Outgoing {
    pub entry: Entry,
    pub change: Result<Change, String>,
}

/// What a widget changes.
#[derive(Debug)]
pub enum Change {
    Edit(Box<Edit>),
    /// Changes the running device, and no file.
    Device(Write),
}

/// What the user did in a widget to change something.
#[derive(Debug)]
pub struct Entry {
    pub key: Key,
    owner: Owner,
    label: String,
    text: Option<Typed>,
    end: End,
}

impl Entry {
    /// Returns whether the change is one of the project, not of the device.
    pub fn is_of_project(&self) -> bool {
        self.owner == Owner::Project
    }

    /// Returns the entry with the reason why its change was not taken.
    pub fn refused(self, reason: Reason) -> Refusal {
        Refusal {
            key: self.key,
            owner: self.owner,
            label: self.label,
            text: self.text,
            end: self.end,
            reason,
        }
    }
}

impl Section {
    fn word(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Param => "param",
            Self::Inport => "inport",
            Self::Outport => "outport",
        }
    }
}

impl Inspector {
    /// Shows the selection of a graph.
    pub fn show(&mut self, ui: &mut Ui, view: View<'_>) {
        let picture = view.picture;
        let exists = |item: &ItemId| picture.has(item);
        let items: Vec<ItemId> = view.items.into_iter().filter(exists).collect();
        let wires = view.wires.into_iter();
        let wires: Vec<WireId> = wires
            .filter(|wire| picture.source(wire).is_some())
            .collect();
        let subject = match (items.as_slice(), wires.as_slice()) {
            ([], []) => Subject::Graph,
            ([item], []) => Subject::Item(item.clone()),
            ([], [wire]) => Subject::Wire(wire.clone()),
            _ => Subject::Several,
        };
        let is_top = view.root == picture.project().project().top().path();
        let (scopes, omitted) = scopes(is_top, view.root, &view.instances, view.computed);
        let salt = (view.tab, picture.path().to_owned(), subject.clone());
        let mut form = Form {
            inspector: self,
            picture,
            area: Area::Inspector {
                tab: view.tab,
                graph: picture.path().to_owned(),
                subject: subject.clone(),
            },
            is_editable: view.access == Access::Edit,
            computed: view.computed,
            scopes,
            omitted,
            device: view.device,
        };
        ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink(false)
            .show(ui, |ui| {
                // The scroll bar covers no field.
                ui.set_max_width(ui.available_width() - SCROLL_BAR);
                revealing(ui, |ui| match &subject {
                    Subject::Graph => graph::show(&mut form, ui),
                    Subject::Item(ItemId::Block(name)) => block::show(&mut form, ui, name),
                    Subject::Item(ItemId::Inport(name)) => {
                        graph::port(&mut form, ui, Section::Inport, name)
                    }
                    Subject::Item(ItemId::Outport(name)) => {
                        graph::port(&mut form, ui, Section::Outport, name)
                    }
                    Subject::Item(ItemId::Label(name)) => label::show(&mut form, ui, name),
                    Subject::Item(ItemId::Tag { label, tag }) => {
                        label::tag(&mut form, ui, label, tag)
                    }
                    Subject::Item(note @ ItemId::Note(_)) => graph::note(&mut form, ui, note),
                    Subject::Wire(wire) => wire::show(&mut form, ui, wire),
                    Subject::Several => {
                        wire::several(ui, picture, &items, &wires);
                        stage::show(&mut form, ui, &items);
                        shown::several(&mut form, ui, &items);
                    }
                });
            });
    }

    /// Ends a frame. A field that was not drawn has lost its item or its panel, and
    /// its text is committed. Returns the refusals whose field is gone, when the user
    /// has not seen them or loses a text.
    pub fn finish(&mut self) -> Vec<Refusal> {
        self.sought = None;
        match &mut self.field {
            Field::Typing { is_drawn, .. } => {
                if !std::mem::take(is_drawn) {
                    self.commit(End::Gone, None);
                }
            }
            Field::Refused {
                sight: sight @ Sight::Now(_),
                ..
            } => {
                *sight = Sight::Earlier;
            }
            Field::Refused { .. } => self.set_field(Field::None),
            Field::None => {}
        }
        std::mem::take(&mut self.lost)
    }

    /// Puts another state in the place of the present one. A typed text does not vanish
    /// without a message.
    fn set_field(&mut self, field: Field) {
        if let Field::Refused { refusal, sight, .. } = std::mem::replace(&mut self.field, field)
            && (refusal.text.is_some() || sight == Sight::Unseen)
        {
            self.lost.push(refusal);
        }
    }

    /// Follows the value that a field shows. Returns whether it ends the entry of a text for
    /// an earlier run of the device.
    fn follow(&mut self, own: &Key, shown: &Goal) -> bool {
        match &mut self.field {
            Field::Typing {
                key,
                goal: Goal::Device(goal),
                ..
            } if key == own => {
                let is_other =
                    !matches!(shown, Goal::Device(shown) if shown.seen.run == goal.seen.run);
                if is_other {
                    self.commit(End::Elsewhere, Some(shown));
                }
                is_other
            }
            Field::Refused { refusal, .. } if refusal.key == *own => {
                refusal.follow(shown);
                false
            }
            _ => false,
        }
    }

    /// Drops a refusal at the field with a key, which the user answers there.
    fn answer(&mut self, own: &Key) {
        if matches!(&self.field, Field::Refused { refusal, .. } if refusal.key == *own) {
            self.field = Field::None;
        }
    }

    /// Brings an item in a list of the graph at a project path into view, with its fields.
    pub fn seek_entry(&mut self, graph: &str, section: Section, name: &str) {
        let place = (graph.to_owned(), section, name.to_owned());
        self.expanded.insert(place);
        self.sought = Some(Sought::Entry(section, name.to_owned()));
    }

    /// Brings a param of the selected instance into view.
    pub fn seek_binding(&mut self, param: &str) {
        self.sought = Some(Sought::Binding(param.to_owned()));
    }

    /// Returns why the last change was not taken, when its field was drawn in this frame. The
    /// window shows it over the graph.
    pub fn notice(&self) -> Option<Notice<'_>> {
        match &self.field {
            Field::Refused {
                refusal,
                sight: Sight::Now(field),
                ..
            } => Some(Notice {
                reason: &refusal.reason,
                field: *field,
                is_private: refusal.owner == Owner::Device,
            }),
            _ => None,
        }
    }

    /// Goes to the item that has the refused name. The user has read the reason, so no message
    /// repeats it.
    pub fn go_to_holder(&mut self, site: Site) {
        self.wanted = Some(site);
        self.field = Field::None;
    }

    /// Commits the text that the user is typing, before an action on the project. A text for
    /// the device stays in its field: the action is no wish to send it.
    pub fn flush(&mut self) {
        if self.is_typing() {
            self.commit(End::Elsewhere, None);
        }
    }

    /// Takes the changes since the last call, in their order.
    pub fn take(&mut self) -> Vec<Outgoing> {
        std::mem::take(&mut self.outgoing)
    }

    /// Takes the item with a refused name that the user goes to.
    pub fn take_wanted(&mut self) -> Option<Site> {
        self.wanted.take()
    }

    /// Returns whether the user is typing a text that the project does not have.
    pub fn is_typing(&self) -> bool {
        matches!(
            &self.field,
            Field::Typing {
                goal: Goal::Project(_),
                ..
            }
        )
    }

    /// Returns whether a field has a text that the project or the device does not have, also
    /// one that was refused.
    pub fn has_text(&self) -> bool {
        match &self.field {
            Field::Typing { .. } => true,
            Field::Refused { refusal, .. } => refusal.text.is_some(),
            Field::None => false,
        }
    }

    /// Returns whether changes wait.
    pub fn has_outgoing(&self) -> bool {
        !self.outgoing.is_empty()
    }

    /// Shows why a change was not taken, at its field. Returns the refusal when the
    /// user types in another field already, whose text has to stay.
    pub fn refuse(&mut self, refusal: Refusal) -> Option<Refusal> {
        if matches!(self.field, Field::Typing { .. }) {
            return Some(refusal);
        }
        self.answer(&refusal.key);
        let focus = match refusal.end {
            End::Enter(field) => Focus::Due(field),
            End::Elsewhere | End::Gone => Focus::Left,
        };
        self.set_field(Field::Refused {
            refusal,
            sight: Sight::Unseen,
            focus,
        });
        None
    }

    /// Returns the field that gets the keyboard focus back after a refusal. Without
    /// the focus, the next key would change the selection of the graph.
    pub fn take_focus(&mut self) -> Option<Id> {
        let Field::Refused { focus, .. } = &mut self.field else {
            return None;
        };
        let Focus::Due(field) = *focus else {
            return None;
        };
        *focus = Focus::Kept;
        Some(field)
    }

    /// Follows a change of its own. A button that is pressed since the state `before`
    /// belongs to the new picture: the user pressed it to end the entry of a text.
    pub(crate) fn applied(
        &mut self,
        area: &Area,
        edit: &Edit,
        before: Version,
        document: &mut Document,
    ) {
        // The button can be in the other panel, whose picture is one of another graph.
        if let Some(held) = &mut self.held
            && held.picture.project().version() == before
            && let Some(shown) = document.graph(held.picture.path())
        {
            held.picture = shown.picture;
        }
        let Area::Inspector { graph, .. } = area else {
            return;
        };
        // A new item shows its fields, and one with a new name still does.
        let open = match edit.commands.as_slice() {
            [Command::AddParam(param)] => Some((Section::Param, &param.name)),
            [Command::RenameParam { to, .. }] => Some((Section::Param, to)),
            [Command::AddSchedule { name, .. } | Command::RenameSchedule { to: name, .. }] => {
                Some((Section::Schedule, name))
            }
            [Command::RenameInport { to, .. }] => Some((Section::Inport, to)),
            [Command::RenameOutport { to, .. }] => Some((Section::Outport, to)),
            _ => None,
        };
        if let Some((section, name)) = open {
            self.expanded
                .insert((graph.clone(), section, name.to_string()));
        }
    }

    /// Sends the text that the user is typing. `shown` is the present goal of its field, which
    /// a text for the device needs.
    fn commit(&mut self, end: End, shown: Option<&Goal>) {
        if !matches!(self.field, Field::Typing { .. }) {
            return;
        }
        if let Field::Typing {
            key,
            goal,
            picture,
            text,
            ..
        } = std::mem::take(&mut self.field)
        {
            let mut change = goal.change(&picture, &text, shown);
            if let Ok(Some(Change::Edit(edit))) = &mut change {
                // The name of an item that is not selected any more, or that is one of
                // a list, selects nothing.
                let is_item = matches!(
                    key.area,
                    Area::Inspector {
                        subject: Subject::Item(_),
                        ..
                    }
                );
                let is_selected = end != End::Gone && is_item;
                if !is_selected {
                    edit.select.clear();
                }
            }
            let typed = goal.typed(text, end);
            self.send(key, goal.owner(), goal.label(), typed, end, change);
        }
    }

    fn send(
        &mut self,
        key: Key,
        owner: Owner,
        label: String,
        text: Option<Typed>,
        end: End,
        change: Result<Option<Change>, String>,
    ) {
        let change = match change {
            Ok(Some(change)) => Ok(change),
            // Nothing differs any more.
            Ok(None) => return,
            Err(reason) => Err(reason),
        };
        // The reason of an earlier change says nothing about this one.
        self.answer(&key);
        if matches!(self.field, Field::Refused { .. }) {
            self.set_field(Field::None);
        }
        let entry = Entry {
            key,
            owner,
            label,
            text,
            end,
        };
        self.outgoing.push(Outgoing { entry, change });
    }
}

/// Returns the names of the instances of the shown graph whose values the panel shows,
/// the top graph being the empty name, and the number of further ones.
fn scopes(
    is_top: bool,
    root: &str,
    instances: &[String],
    computed: Option<&Computed>,
) -> (Vec<String>, usize) {
    let inner = instances.join("/");
    if is_top {
        return (vec![inner], 0);
    }
    let roots = computed.and_then(|computed| computed.instances.get(root));
    let roots = roots.map_or(&[][..], Vec::as_slice);
    let names = roots.iter().take(MAX_SCOPES).map(|root| {
        if inner.is_empty() {
            root.name.to_string()
        } else {
            format!("{}/{inner}", root.name)
        }
    });
    (names.collect(), roots.len().saturating_sub(MAX_SCOPES))
}
