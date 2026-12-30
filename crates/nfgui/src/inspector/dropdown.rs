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

//! Button that opens a list.

use eframe::egui::class::HasClasses as _;
use eframe::egui::{
    Align2, AsIdSalt, Atom, AtomExt as _, Button, ComboBox, Context, Frame, Id, Popup,
    PopupCloseBehavior, Rect, RectAlign, Response, Role, ScrollArea, Shape, TextWrapMode, Ui, Vec2,
    WidgetInfo, accesskit, vec2,
};

use crate::bars::keyed;
use crate::focus;

/// Greatest height of the lines, for some more than a `ComboBox` shows.
const HEIGHT: f32 = 320.0;

/// Lines of a list while it is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lines {
    /// The number stays.
    Fixed,
    /// A filter changes the number.
    Filtered,
}

/// Button in a frame.
pub(super) struct Shown<R> {
    pub(super) response: Response,
    /// Result of the contents of the list with its place; `None` while it is closed.
    pub(super) list: Option<(R, Rect)>,
}

/// Shows a button with the text `present` that opens a list, with the look of a `ComboBox`.
///
/// The scroll area of a `ComboBox` takes the height that the list had in the last frame, so
/// it does not grow with its lines. This list has the height of its lines at once, and stays
/// at one side of the button while it is filtered.
pub(super) fn show<R>(
    ui: &mut Ui,
    key: impl AsIdSalt + Copy,
    present: &str,
    lines: Lines,
    contents: impl FnOnce(&mut Ui) -> R,
) -> Shown<R> {
    let id = ui.scope_id().with((key, "list"));
    let was_open = Popup::is_id_open(ui.ctx(), id);
    let response = keyed(ui, key, |ui| button(ui, id, present));
    let popup = Popup::menu(&response).id(id);
    let last = popup.get_expected_size();
    let margin = Frame::popup(ui.style()).total_margin().sum().y;
    let needed = match lines {
        Lines::Fixed => last.map_or(0.0, |size| size.y),
        Lines::Filtered => HEIGHT + margin,
    };
    let (aligns, room) = side(response.rect, ui.ctx().content_rect(), needed);
    let height = HEIGHT.min(room - margin).max(0.0);
    let shown = popup
        .align(aligns[0])
        .align_alternatives(&aligns[1..])
        .width(response.rect.width())
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(ui.available_width());
            let area = ScrollArea::vertical().max_height(height);
            // Without it, the area is no higher than the list was in the last frame.
            let area = area.min_scrolled_height(height);
            let shown = area.show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                focus::revealing(ui, contents)
            });
            shown.inner
        });
    focus::leave_menu(&response, id, was_open);
    let list = shown.map(|shown| {
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_role(accesskit::Role::ListBox));
        if lines == Lines::Filtered {
            settle(ui.ctx(), last, shown.response.rect.size());
        }
        (shown.inner, shown.response.rect)
    });
    Shown { response, list }
}

/// Repeats the frame when the size of a list has changed. The place of a list above its
/// button follows from the size in the last pass, so the list would leave the button.
fn settle(ctx: &Context, last: Option<Vec2>, size: Vec2) {
    if last.is_some_and(|last| last != size) {
        ctx.request_discard("size of a list");
    }
}

/// Returns the alignments of a list at the side of the button that has the height `needed`,
/// or more room than the other one, and the room there.
fn side(button: Rect, window: Rect, needed: f32) -> ([RectAlign; 2], f32) {
    let below = window.bottom() - button.bottom();
    let above = button.top() - window.top();
    if below >= needed || below >= above {
        ([RectAlign::BOTTOM_START, RectAlign::BOTTOM_END], below)
    } else {
        ([RectAlign::TOP_START, RectAlign::TOP_END], above)
    }
}

fn button(ui: &mut Ui, list: Id, present: &str) -> Response {
    let is_open = Popup::is_id_open(ui.ctx(), list);
    let icon = Vec2::splat(ui.spacing().icon_width);
    let button = Button::new(present)
        .right_text(Atom::default().atom_size(icon))
        .min_size(vec2(ui.available_width(), 0.0))
        .truncate()
        .with_class_if(ComboBox::CLASS_OPEN, is_open);
    let response = ui.add(button);
    response.widget_info(|| {
        let mut info = WidgetInfo::new(Role::ComboBox);
        info.enabled = ui.is_enabled();
        info.current_text_value = Some(present.to_owned());
        info
    });
    let visuals = if is_open {
        &ui.visuals().widgets.open
    } else {
        ui.style().interact(&response)
    };
    let inner = response.rect.shrink2(ui.spacing().button_padding);
    let place = Align2::RIGHT_CENTER.align_size_within_rect(icon, inner);
    let size = icon * vec2(0.7, 0.45);
    let triangle = Rect::from_center_size(place.center(), size);
    let color = visuals.fg_stroke.color;
    ui.painter()
        .add(Shape::rotated_triangle(triangle, 0.0, color));
    response
}
