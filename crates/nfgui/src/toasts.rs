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

//! Messages about results, which go away.

use std::borrow::Cow;
use std::time::Duration;

use eframe::egui::{Align2, Area, Context, Frame, Id, LayerId, Order, Rect, RichText, Ui, vec2};
use egui_phosphor::regular as icon;
use nf_app::{LeftWire, LostStage, ScenarioState, SlotChange, StepId, UnsetValue};
use nf_core::digest::Digest;
use nf_core::model::HierarchicalName;
use nf_diagram::{Copied, Edit, Pasted};

use crate::bars::counted;
use crate::renames::Renamed;
use crate::space::{Covers, Space};

/// Seconds for which a result stays.
const LIFETIME: f64 = 4.0;
/// Messages on the window at the same time. Older ones go first.
const MAX: usize = 4;
const WIDTH: f32 = 420.0;

/// Accessible name of the button that takes a message away.
pub const DISMISS: &str = "Dismiss";
/// Button that puts the digest of a message on the clipboard.
const COPY: &str = "Copy digest";

#[derive(Debug, Clone, PartialEq)]
enum Toast {
    Text {
        text: String,
        end: End,
    },
    /// Uses of another stage against the order that changes of the stages have caused, at least one. The
    /// message stays until the user has read it, or until none of them is left.
    LateReads(Vec<String>),
}

impl Toast {
    fn text(&self) -> Cow<'_, str> {
        match self {
            Self::Text { text, .. } => text.into(),
            Self::LateReads(reads) => {
                let count = counted(reads.len(), "use");
                format!(
                    "[stage error]: Invalid order of stages, {count} of another stage, see Problems"
                )
                .into()
            }
        }
    }
}

/// Moment at which a text goes away.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// Time of the window.
    At(f64),
    /// An error, or a loss without a step, stays until the user has read it.
    Dismissed,
    /// A loss by a step stays until the user has read it, or until the step is undone.
    Step(StepId),
    /// A result that the window shows nowhere else stays until the user has read it.
    Read,
    /// A result with a digest stays, so that the user can copy it.
    Digest(Digest),
}

impl End {
    /// Returns the end of a message about a loss by an edit, which adds no step when it
    /// changes no file.
    fn of_loss(step: Option<StepId>) -> Self {
        step.map_or(Self::Dismissed, Self::Step)
    }
}

/// Messages of the window, the oldest first.
#[derive(Debug, Default)]
pub struct Toasts(Vec<Toast>);

/// Returns the layer of the messages, which is among those of the tooltips.
pub fn layer() -> LayerId {
    LayerId::new(Order::Tooltip, Id::unique("toasts"))
}

impl Toasts {
    /// Shows a result for a few seconds.
    pub fn result(&mut self, text: impl Into<String>, now: f64) {
        self.push(text.into(), End::At(now + LIFETIME));
    }

    /// Shows a result that the window shows nowhere else.
    pub fn lasting(&mut self, text: String) {
        self.push(text, End::Read);
    }

    /// Shows a result with a digest, which has a line of its own, in place of an earlier
    /// one.
    pub fn digest(&mut self, text: &str, digest: Digest) {
        self.0.retain(|toast| {
            !matches!(
                toast,
                Toast::Text {
                    end: End::Digest(_),
                    ..
                }
            )
        });
        self.push(
            format!("{text}\nConfig digest {digest}"),
            End::Digest(digest),
        );
    }

    /// Shows an error, with its code.
    pub fn error(&mut self, error: impl ToString) {
        self.push(error.to_string(), End::Dismissed);
    }

    /// Tells about something that is gone with an edit, which the user has not asked for.
    pub fn loss(&mut self, text: String, step: Option<StepId>) {
        self.push(text, End::of_loss(step));
    }

    /// Names the scenarios that have an old name since a step.
    pub fn renamed(&mut self, renamed: &Renamed) {
        let line = |title: &str, state: ScenarioState| {
            let scenarios = renamed.scenarios.iter();
            let scenarios = scenarios.filter(|scenario| scenario.state == state);
            let paths: Vec<&str> = scenarios.map(|scenario| scenario.path.as_str()).collect();
            (!paths.is_empty()).then(|| format!("{title}: {}", paths.join(", ")))
        };
        let lines = [
            line(
                "Scenarios with old name, not changed",
                ScenarioState::Outdated,
            ),
            line(
                "Scenarios not checked, errors in file",
                ScenarioState::Unchecked,
            ),
        ];
        let lines: Vec<String> = lines.into_iter().flatten().collect();
        let text = format!("{}\n{}", renamed.label, lines.join("\n"));
        self.loss(text, Some(renamed.step));
    }

    /// Tells about uses of another stage against the order. The message takes over what is left of an
    /// earlier one.
    pub fn late_reads(&mut self, mut reads: Vec<String>) {
        self.0.retain_mut(|toast| match toast {
            Toast::LateReads(earlier) => {
                earlier.retain(|read| !reads.contains(read));
                reads.append(earlier);
                false
            }
            Toast::Text { .. } => true,
        });
        self.add(Toast::LateReads(reads));
    }

    /// Takes the messages away whose cause is gone. `is_undoable` tells whether a step is
    /// among those that can be undone. `late_reads` returns the present reads of a later
    /// stage; `None` while they are not known.
    pub fn update(
        &mut self,
        is_undoable: impl Fn(StepId) -> bool,
        late_reads: impl Fn() -> Option<Vec<String>>,
    ) {
        self.0.retain_mut(|toast| match toast {
            Toast::Text {
                end: End::Step(step),
                ..
            } => is_undoable(*step),
            Toast::Text { .. } => true,
            Toast::LateReads(reads) => {
                if let Some(mut present) = late_reads() {
                    present.retain(|read| reads.contains(read));
                    *reads = present;
                }
                !reads.is_empty()
            }
        });
    }

    /// Takes the messages away that are about the state of the project, which closes.
    pub fn end_project(&mut self) {
        self.update(|_| false, || Some(Vec::new()));
    }

    /// Tells what is on the clipboard. The message stays when it names values that are
    /// not.
    pub fn copied(&mut self, verb: &str, copied: &Copied, now: f64) {
        let items = counted(copied.count, "item");
        let first = match copied.ports {
            0 => format!("{verb} {items}"),
            ports => format!("{verb} {items} without {}", counted(ports, "port")),
        };
        let omitted = omitted(&copied.omitted);
        let end = if omitted.is_some() {
            End::Dismissed
        } else {
            End::At(now + LIFETIME)
        };
        let lines: Vec<String> = [first].into_iter().chain(omitted).collect();
        self.push(lines.join("\n"), end);
    }

    /// Tells what the edit of a paste changes beside adding the items, if anything. The
    /// message stays when it names values that the project does not have.
    pub fn pasted(
        &mut self,
        pasted: &Pasted,
        edit: &Edit,
        step: Option<StepId>,
        left: &[LeftWire],
        lost: &[LostStage],
        now: f64,
    ) {
        let changes = changes(pasted, left, lost);
        let values = values(pasted, &edit.unset);
        let end = match (changes.is_empty(), values.is_empty()) {
            (true, true) => return,
            (false, true) => End::At(now + LIFETIME),
            (_, false) => End::of_loss(step),
        };
        let first = format!("Added {}", counted(pasted.count, "item"));
        let lines = [first].into_iter().chain(changes).chain(values);
        self.push(lines.collect::<Vec<_>>().join("\n"), end);
    }

    /// Names what params and slots lose with an edit, if anything. The message goes away
    /// when each slot has another resource.
    pub fn edited(&mut self, edit: &Edit, step: Option<StepId>, now: f64) {
        let lines = unset(&edit.unset).into_iter();
        let lines: Vec<String> = lines.chain(edit.slots.iter().map(slot)).collect();
        if lines.is_empty() {
            return;
        }
        let is_lost = !edit.unset.is_empty() || edit.slots.iter().any(|slot| slot.to.is_none());
        let end = if is_lost {
            End::of_loss(step)
        } else {
            End::At(now + LIFETIME)
        };
        self.push(format!("{}\n{}", edit.label, lines.join("\n")), end);
    }

    fn push(&mut self, text: String, end: End) {
        self.0.retain(|toast| toast.text() != text);
        self.add(Toast::Text { text, end });
    }

    fn add(&mut self, toast: Toast) {
        self.0.push(toast);
        let excess = self.0.len().saturating_sub(MAX);
        self.0.drain(..excess);
    }

    /// Returns the place of the messages in the last frame, if there are any.
    pub fn place(&self, ctx: &Context) -> Option<Rect> {
        let is_shown = !self.0.is_empty();
        is_shown.then(|| ctx.memory(|memory| memory.area_rect(layer().id)))?
    }

    /// Takes the expired messages away. Returns the seconds until the next one
    /// expires.
    fn expire(&mut self, now: f64) -> Option<f64> {
        let left = |toast: &Toast| match toast {
            Toast::Text {
                end: End::At(time), ..
            } => Some(time - now),
            Toast::Text { .. } | Toast::LateReads(_) => None,
        };
        self.0
            .retain(|toast| left(toast).is_none_or(|left| left > 0.0));
        self.0.iter().filter_map(left).reduce(f64::min)
    }

    /// Shows the messages above everything else, at the place of [`Space::bottom`]. Called after
    /// all that they keep clear of. They wait while a dialog leaves no place.
    pub fn show(&mut self, ctx: &Context, now: f64, space: &Space) {
        if let Some(next) = self.expire(now) {
            ctx.request_repaint_after(Duration::from_secs_f64(next));
        }
        if self.0.is_empty() {
            return;
        }
        let mut dismissed = None;
        let area = Area::new(layer().id).order(layer().order);
        let size = ctx.memory(|memory| memory.area_rect(layer().id));
        let size = size.map_or(vec2(WIDTH, 0.0), |last| last.size());
        let Some(place) = space.bottom(size, ctx.content_rect(), &Covers::of(ctx)) else {
            return;
        };
        let area = area
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(place.center_bottom());
        area.show(ctx, |ui| {
            for (index, toast) in self.0.iter().enumerate() {
                if show(ui, toast) {
                    dismissed = Some(index);
                }
            }
        });
        if let Some(index) = dismissed {
            self.0.remove(index);
        }
    }
}

/// Names that a message lists. The inspector and the panel Problems show all.
const NAMES: usize = 6;

/// Returns the line about values that a copy leaves out. It names all of them: such a
/// param falls back to its default.
fn omitted(names: &[HierarchicalName]) -> Option<String> {
    let names: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
    let is_there = !names.is_empty();
    is_there.then(|| {
        let names = names.join(", ");
        format!("Values not copied, different between instances: {names}")
    })
}

/// Returns the line about values that an edit does not set, with every name.
fn unset(values: &[UnsetValue]) -> Option<String> {
    let texts = values.iter();
    let texts = texts.map(|v| format!("{} {} ({})", v.name, v.value, v.reason));
    let texts: Vec<String> = texts.collect();
    (!texts.is_empty()).then(|| format!("Values not set: {}", texts.join(", ")))
}

/// Returns the line about a slot whose resource the new instance does not accept.
fn slot(change: &SlotChange) -> String {
    let SlotChange {
        peripheral,
        slot,
        from,
        to,
    } = change;
    match to {
        Some(to) => format!("Slot {slot} of {peripheral}: {to} in place of {from}"),
        None => format!("Slot {slot} of {peripheral}: empty, {from} not accepted"),
    }
}

/// Returns the lines about values that a paste does not set, with every name.
fn values(pasted: &Pasted, unset: &[UnsetValue]) -> Vec<String> {
    let kept = pasted.kept.iter();
    let kept = kept.map(|v| format!("{} {}, not {}", v.name, v.present, v.copied));
    let kept: Vec<String> = kept.collect();
    let lines = omitted(&pasted.omitted).into_iter();
    let mut lines: Vec<String> = lines.chain(self::unset(unset)).collect();
    if !kept.is_empty() {
        lines.push(format!(
            "Params keep the value of the graph: {}",
            kept.join(", ")
        ));
    }
    lines
}

/// Returns the lines about params, inputs, wires and stages that a paste changes.
fn changes(pasted: &Pasted, left: &[LeftWire], lost: &[LostStage]) -> Vec<String> {
    let list = |names: &[String]| {
        let shown = names.iter().take(NAMES).cloned().collect::<Vec<_>>();
        let omitted = names.len().saturating_sub(NAMES);
        let more = if omitted > 0 {
            format!(" and {omitted} more")
        } else {
            String::new()
        };
        format!("{}{more}", shown.join(", "))
    };
    let (new, numbered): (Vec<_>, Vec<_>) = pasted
        .params
        .iter()
        .partition(|param| param.name == param.original);
    let new: Vec<String> = new.iter().map(|param| param.name.to_string()).collect();
    let numbered: Vec<String> = numbered
        .iter()
        .map(|param| format!("{} as {}", param.original, param.name))
        .collect();
    // A label is named alone, an input with its block.
    let (inputs, labels): (Vec<_>, Vec<_>) = pasted
        .open
        .iter()
        .cloned()
        .partition(|open| open.contains('.'));
    let left: Vec<String> = left.iter().map(ToString::to_string).collect();
    let merged: Vec<String> = pasted.merged.iter().map(ToString::to_string).collect();
    let lost: Vec<String> = lost.iter().map(ToString::to_string).collect();
    let mut lines = Vec::new();
    for (title, names) in [
        ("New params", &new),
        ("New params, names in use", &numbered),
        ("Inputs without source", &inputs),
        ("Labels without source", &labels),
        ("Labels merged, signal has label", &merged),
        ("Taps left out, no such label", &pasted.left_tags),
        ("Wires not restored", &left),
        ("Stages not restored, blocks in first stage", &lost),
    ] {
        if !names.is_empty() {
            lines.push(format!("{title}: {}", list(names)));
        }
    }
    lines
}

/// Shows a message. Returns whether the user takes it away.
fn show(ui: &mut Ui, toast: &Toast) -> bool {
    let colour = ui.visuals().error_fg_color;
    let frame = Frame::popup(ui.style()).show(ui, |ui| {
        ui.set_max_width(WIDTH);
        ui.horizontal(|ui| {
            match toast {
                Toast::Text {
                    end: End::At(_) | End::Read | End::Digest(_),
                    ..
                } => ui.label(icon::CHECK),
                Toast::Text {
                    end: End::Dismissed | End::Step(_),
                    ..
                }
                | Toast::LateReads(_) => {
                    ui.label(RichText::new(icon::WARNING_CIRCLE).color(colour))
                }
            };
            let button = ui.small_button(icon::X).on_hover_text(DISMISS);
            crate::bars::name(&button, DISMISS);
            ui.vertical(|ui| {
                ui.add(eframe::egui::Label::new(toast.text()).wrap());
                if let Toast::Text {
                    end: End::Digest(digest),
                    ..
                } = toast
                    && ui.button(COPY).clicked()
                {
                    ui.ctx().copy_text(digest.to_string());
                }
            });
            button.clicked()
        })
    });
    frame.inner.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(toasts: &Toasts) -> Vec<Cow<'_, str>> {
        toasts.0.iter().map(Toast::text).collect()
    }

    #[test]
    fn results_expire_and_errors_stay() {
        let mut toasts = Toasts::default();
        toasts.result("Saved", 10.0);
        toasts.error("[io error]: Cannot write a");
        assert_eq!(toasts.expire(11.0), Some(3.0));
        assert_eq!(toasts.expire(14.0), None);
        assert_eq!(texts(&toasts), ["[io error]: Cannot write a"]);
    }

    #[test]
    fn a_repeated_message_shows_once() {
        let mut toasts = Toasts::default();
        toasts.error("a");
        toasts.error("b");
        toasts.error("a");
        assert_eq!(texts(&toasts), ["b", "a"]);
        for text in ["c", "d", "e"] {
            toasts.error(text);
        }
        assert_eq!(texts(&toasts), ["a", "c", "d", "e"]);
    }

    fn step(id: &str) -> StepId {
        StepId::parse(id).expect("identifier is valid")
    }

    fn reads(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_loss_goes_with_its_step() {
        let (first, second) = (step("000000000001"), step("000000000002"));
        let mut toasts = Toasts::default();
        toasts.loss("a".to_owned(), Some(first));
        toasts.loss("b".to_owned(), Some(second));
        toasts.loss("c".to_owned(), None);
        toasts.error("d");
        let unused = || panic!("no message is about reads");
        toasts.update(|step| [first, second].contains(&step), unused);
        assert_eq!(texts(&toasts), ["a", "b", "c", "d"]);
        toasts.update(|step| step == first, unused);
        assert_eq!(texts(&toasts), ["a", "c", "d"]);
        // A redo gives the step back, not the message.
        toasts.update(|_| true, unused);
        assert_eq!(texts(&toasts), ["a", "c", "d"]);
        toasts.end_project();
        assert_eq!(texts(&toasts), ["c", "d"]);
    }

    #[test]
    fn late_reads_leave_their_message() {
        let text = |count| {
            format!(
                "[stage error]: Invalid order of stages, {count} of another stage, see Problems"
            )
        };
        let mut toasts = Toasts::default();
        toasts.late_reads(reads(&["a", "b"]));
        toasts.update(|_| true, || None);
        assert_eq!(texts(&toasts), [text("2 uses")]);
        // A read of another cause does not join.
        toasts.update(|_| true, || Some(reads(&["b", "c"])));
        assert_eq!(texts(&toasts), [text("1 use")]);
        toasts.late_reads(reads(&["d", "e"]));
        assert_eq!(texts(&toasts), [text("3 uses")]);
        toasts.update(|_| true, || Some(Vec::new()));
        assert!(toasts.0.is_empty());

        toasts.late_reads(reads(&["a"]));
        toasts.end_project();
        assert!(toasts.0.is_empty());
    }
}
