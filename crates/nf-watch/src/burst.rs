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

//! Collection of the events of one save or checkout.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Time without a further event after which a change is given.
pub const QUIET: Duration = Duration::from_millis(100);

/// Longest time from an event to its change while more events arrive.
pub const LIMIT: Duration = Duration::from_secs(1);

/// What a burst covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Extent {
    Paths {
        /// Paths for the change, spelled as in the targets.
        affected: BTreeSet<PathBuf>,
        /// Directory entries with events. A watch at or below one of them can
        /// belong to a directory that is no longer there.
        touched: BTreeSet<PathBuf>,
    },
    /// Everything: events are lost.
    All,
}

/// Events that become one change.
#[derive(Debug)]
pub(crate) struct Burst {
    first: Instant,
    last: Instant,
    extent: Extent,
}

impl Burst {
    pub(crate) fn new(extent: Extent, now: Instant) -> Self {
        Self {
            first: now,
            last: now,
            extent,
        }
    }

    pub(crate) fn extend(&mut self, extent: Extent, now: Instant) {
        self.last = now;
        match (&mut self.extent, extent) {
            (
                Extent::Paths { affected, touched },
                Extent::Paths {
                    affected: more_affected,
                    touched: more_touched,
                },
            ) => {
                affected.extend(more_affected);
                touched.extend(more_touched);
            }
            (all, _) => *all = Extent::All,
        }
    }

    /// Returns the time when the burst ends if no event follows.
    pub(crate) fn due(&self) -> Instant {
        (self.last + QUIET).min(self.first + LIMIT)
    }

    pub(crate) fn into_extent(self) -> Extent {
        self.extent
    }
}

#[cfg(test)]
mod tests {
    use super::{Burst, Extent, LIMIT, QUIET};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn paths(affected: &[&str], touched: &[&str]) -> Extent {
        Extent::Paths {
            affected: affected.iter().map(PathBuf::from).collect(),
            touched: touched.iter().map(PathBuf::from).collect(),
        }
    }

    #[test]
    fn each_event_starts_the_quiet_time_again() {
        let start = Instant::now();
        let mut burst = Burst::new(paths(&["a"], &["x"]), start);
        assert_eq!(burst.due(), start + QUIET);
        let later = start + QUIET / 2;
        burst.extend(paths(&["b"], &["x", "y"]), later);
        assert_eq!(burst.due(), later + QUIET);
        assert_eq!(burst.into_extent(), paths(&["a", "b"], &["x", "y"]));
    }

    #[test]
    fn a_constant_stream_ends_at_the_limit() {
        let start = Instant::now();
        let mut burst = Burst::new(paths(&["a"], &[]), start);
        let mut now = start;
        while now < start + LIMIT {
            now += Duration::from_millis(7);
            burst.extend(paths(&["a"], &[]), now);
        }
        assert_eq!(burst.due(), start + LIMIT);
    }

    #[test]
    fn lost_events_cover_everything_before_and_after() {
        let now = Instant::now();
        let mut burst = Burst::new(paths(&["a"], &[]), now);
        burst.extend(Extent::All, now);
        burst.extend(paths(&["b"], &[]), now);
        assert_eq!(burst.into_extent(), Extent::All);
    }
}
