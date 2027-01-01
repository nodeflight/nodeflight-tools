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

//! Buttons that act only after they have stood still.
//!
//! Lines come and go above a button without the user: a value of a device that changes, the end
//! of a check, a reason. The button of another row is then under the pointer, on its way to a
//! click. The rule does not ask what has moved the button.

use std::time::Duration;

use eframe::egui::{Id, Pos2, Ui};

use crate::app::is_hidden;
use crate::guard::Guard;

/// Reason why a button waits.
const MOVED: &str = "Just moved or changed";

/// Button in the last frame that had it.
#[derive(Clone)]
struct Shown<T> {
    frame: u64,
    place: Pos2,
    content: T,
    guard: Guard,
}

/// Returns why the next button of `ui` takes no click, if it has another place on the window
/// than in the last frame, or has had it for a moment only. A change of `content`, which is what
/// the button acts on, counts as well. `id` is the one of the button.
pub fn barrier<T>(
    ui: &Ui,
    id: Id,
    content: &T,
    is_same: impl FnOnce(&T, &T) -> bool,
) -> Option<&'static str>
where
    T: Clone + Send + Sync + 'static,
{
    let id = id.with("steady");
    let frame = ui.ctx().cumulative_frame_nr();
    // The size of a button follows from its text, so this point tells the whole place. It is
    // at the right edge in a layout from the right.
    let place = ui.next_widget_position();
    let last = ui.data(|data| data.get_temp::<Shown<T>>(id));
    let last = last.filter(|last| {
        last.frame + 1 >= frame && last.place == place && is_same(&last.content, content)
    });

    let (now, is_down) = ui.input(|input| (input.time, input.pointer.any_down()));
    let guard = match last {
        Some(last) if !is_hidden(ui.ctx()) => {
            let mut guard = last.guard;
            guard.begin(now);
            guard.end(is_down);
            guard
        }
        Some(_) | None => Guard::Unseen,
    };
    let shown = Shown {
        frame,
        place,
        content: content.clone(),
        guard,
    };
    ui.data_mut(|data| data.insert_temp(id, shown));
    match guard.rest(now) {
        Some(rest) => {
            let rest = Duration::from_secs_f64(rest);
            ui.ctx().request_repaint_after(rest);
        }
        // The time begins with the next frame.
        None if guard == Guard::Unseen => ui.ctx().request_repaint(),
        None => {}
    }
    guard.is_on().then_some(MOVED)
}
