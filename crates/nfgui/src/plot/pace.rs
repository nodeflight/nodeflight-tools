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

//! Time between two computations of a drawing.

use std::fmt;
use std::time::{Duration, Instant};

/// Rest after a computation, in durations of it. New samples then take at most a fifth of the
/// time of the window.
const REST: u32 = 4;

/// Clock of the computations of a plot.
pub struct Clock(Box<dyn Fn() -> Duration>);

impl Clock {
    /// Returns a clock that reads its time, since any fixed start, from `now`.
    pub fn new(now: impl Fn() -> Duration + 'static) -> Self {
        Self(Box::new(now))
    }

    pub fn now(&self) -> Duration {
        (self.0)()
    }
}

impl Default for Clock {
    fn default() -> Self {
        let start = Instant::now();
        Self::new(move || start.elapsed())
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Clock")
    }
}

/// Time of the last computation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    pub start: Duration,
    pub end: Duration,
}

impl Pace {
    /// Returns the time until new samples are due; `None` when they are.
    pub fn wait(self, now: Duration) -> Option<Duration> {
        let due = self.end + REST * self.end.saturating_sub(self.start);
        due.checked_sub(now).filter(|wait| !wait.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_computation_rests_longer() {
        let at = Duration::from_millis;
        let pace = Pace {
            start: at(100),
            end: at(130),
        };
        assert_eq!(pace.wait(at(130)), Some(at(120)));
        assert_eq!(pace.wait(at(249)), Some(at(1)));
        assert_eq!(pace.wait(at(250)), None);
        assert_eq!(pace.wait(at(900)), None);
        let short = Pace {
            start: at(100),
            end: at(100),
        };
        assert_eq!(short.wait(at(100)), None);
    }
}
