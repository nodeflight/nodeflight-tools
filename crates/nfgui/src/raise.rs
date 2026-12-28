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

//! Way of the window to the front, on request of another editor.

use std::time::{Duration, Instant};

use eframe::egui::{UserAttentionType, ViewportCommand};

use crate::channel::{Answer, Visit};

/// Time for the window to get the focus. The other editor waits for 2 s.
const PATIENCE: Duration = Duration::from_secs(1);
/// Time between two looks at the window while it is on its way.
pub const INTERVAL: Duration = Duration::from_millis(50);

/// What the system says about the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    pub has_focus: bool,
    pub is_minimized: bool,
}

/// State of the requests to come to the front.
#[derive(Debug, Default)]
pub enum Raise {
    #[default]
    Rest,
    /// The window is on its way.
    Rising {
        since: Instant,
        next: Step,
        visits: Vec<Visit>,
    },
    /// The system has not let the window to the front, and the user has not come to it.
    Marked,
}

/// Next command to the window. The window library does not focus a minimized window, so
/// the system has to restore it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Restore,
    Focus,
    Wait,
}

/// What a look at the window leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum Move {
    None,
    Command(ViewportCommand),
    /// The user has the window, and learns why it came up.
    Arrived,
}

impl Raise {
    pub fn is_rising(&self) -> bool {
        matches!(self, Self::Rising { .. })
    }

    /// Takes a request. One during the way of the window shares its result.
    pub fn ask(&mut self, visit: Visit, now: Instant) {
        match self {
            Self::Rising { visits, .. } => visits.push(visit),
            Self::Rest | Self::Marked => {
                *self = Self::Rising {
                    since: now,
                    next: Step::Restore,
                    visits: vec![visit],
                };
            }
        }
    }

    /// Ends the requests for projects that are not open any more. The window does not
    /// come up for them.
    pub fn retain(&mut self, is_open: impl Fn(&Visit) -> bool) {
        if let Self::Rising { visits, .. } = self {
            for visit in visits.extract_if(.., |visit| !is_open(visit)) {
                visit.answer(Answer::Gone);
            }
            if visits.is_empty() {
                *self = Self::Rest;
            }
        }
    }

    /// Goes on with the way of the window.
    pub fn advance(&mut self, window: WindowState, now: Instant) -> Move {
        let is_in_front = window.has_focus && !window.is_minimized;
        match self {
            Self::Rest => Move::None,
            Self::Marked if is_in_front => {
                *self = Self::Rest;
                Move::Arrived
            }
            Self::Marked => Move::None,
            // Also with the focus: other windows can cover the one with the focus.
            Self::Rising { next, .. } if *next == Step::Restore => {
                *next = Step::Focus;
                Move::Command(ViewportCommand::Minimized(false))
            }
            Self::Rising { visits, .. } if is_in_front => {
                for visit in visits.drain(..) {
                    visit.answer(Answer::Front);
                }
                *self = Self::Rest;
                Move::Arrived
            }
            Self::Rising { since, visits, .. } if now.duration_since(*since) >= PATIENCE => {
                for visit in visits.drain(..) {
                    visit.answer(Answer::Behind(std::process::id()));
                }
                *self = Self::Marked;
                let attention = UserAttentionType::Informational;
                Move::Command(ViewportCommand::RequestUserAttention(attention))
            }
            Self::Rising { next, .. } if *next == Step::Focus && !window.is_minimized => {
                *next = Step::Wait;
                Move::Command(ViewportCommand::Focus)
            }
            Self::Rising { .. } => Move::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIDDEN: WindowState = WindowState {
        has_focus: false,
        is_minimized: true,
    };
    const COVERED: WindowState = WindowState {
        has_focus: false,
        is_minimized: false,
    };
    const FRONT: WindowState = WindowState {
        has_focus: true,
        is_minimized: false,
    };

    fn rising(since: Instant) -> Raise {
        Raise::Rising {
            since,
            next: Step::Restore,
            visits: Vec::new(),
        }
    }

    #[test]
    fn a_minimized_window_gets_the_focus_after_the_restore() {
        let now = Instant::now();
        let mut raise = rising(now);
        let restore = Move::Command(ViewportCommand::Minimized(false));
        assert_eq!(raise.advance(HIDDEN, now), restore);
        assert_eq!(raise.advance(HIDDEN, now), Move::None);
        let focus = Move::Command(ViewportCommand::Focus);
        assert_eq!(raise.advance(COVERED, now), focus);
        assert_eq!(raise.advance(COVERED, now), Move::None);
        assert_eq!(raise.advance(FRONT, now), Move::Arrived);
        assert_eq!(raise.advance(FRONT, now), Move::None);
    }

    #[test]
    fn a_window_that_stays_behind_asks_for_attention_once() {
        let now = Instant::now();
        for window in [HIDDEN, COVERED] {
            let mut raise = rising(now);
            raise.advance(window, now);
            raise.advance(window, now);
            let late = now + PATIENCE;
            let attention = UserAttentionType::Informational;
            let mark = Move::Command(ViewportCommand::RequestUserAttention(attention));
            assert_eq!(raise.advance(window, late), mark);
            assert_eq!(raise.advance(window, late), Move::None);
            assert_eq!(raise.advance(FRONT, late), Move::Arrived);
            assert!(matches!(raise, Raise::Rest));
        }
    }

    #[test]
    fn a_window_with_the_focus_comes_above_others() {
        let now = Instant::now();
        let mut raise = rising(now);
        let restore = Move::Command(ViewportCommand::Minimized(false));
        assert_eq!(raise.advance(FRONT, now), restore);
        assert_eq!(raise.advance(FRONT, now), Move::Arrived);
    }

    #[test]
    fn nothing_comes_up_for_a_closed_project() {
        let mut raise = rising(Instant::now());
        raise.retain(|_| false);
        assert!(matches!(raise, Raise::Rest));
    }
}
