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

//! Watch without the operating system.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{Change, Status, Target, Watch, add};

/// [`Watch`] whose changes are given by hand, for tests.
///
/// Clones share their state: a test hands one to the program and keeps the
/// other. New targets give no change of their own, unlike with
/// [`DiskWatcher`](crate::DiskWatcher).
///
/// ```
/// use nf_watch::{Change, ManualWatcher, Watch};
///
/// let test = ManualWatcher::default();
/// let mut program: Box<dyn Watch> = Box::new(test.clone());
/// test.signal(Change::All);
/// assert_eq!(program.poll(), Some(Change::All));
/// assert_eq!(program.poll(), None);
/// ```
#[derive(Debug, Clone, Default)]
pub struct ManualWatcher(Arc<Mutex<State>>);

#[derive(Debug)]
struct State {
    targets: BTreeSet<Target>,
    change: Option<Change>,
    status: Status,
}

impl Default for State {
    fn default() -> Self {
        Self {
            targets: BTreeSet::new(),
            change: None,
            status: Status::Watching,
        }
    }
}

impl ManualWatcher {
    /// Gives a change, whatever the targets are. It is merged with one that is
    /// not polled yet.
    pub fn signal(&self, change: Change) {
        add(&mut self.state().change, change);
    }

    pub fn set_status(&self, status: Status) {
        self.state().status = status;
    }

    /// Returns the targets that the program has set.
    pub fn targets(&self) -> BTreeSet<Target> {
        self.state().targets.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Watch for ManualWatcher {
    fn set_targets(&mut self, targets: BTreeSet<Target>) {
        self.state().targets = targets;
    }

    fn poll(&mut self) -> Option<Change> {
        self.state().change.take()
    }

    fn status(&self) -> Status {
        self.state().status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::ManualWatcher;
    use crate::{Cause, Change, Problem, Status, Target, Watch};

    fn paths(paths: &[&str]) -> Change {
        Change::Paths(paths.iter().map(Into::into).collect())
    }

    #[test]
    fn changes_merge_until_they_are_polled() {
        let test = ManualWatcher::default();
        let mut program = test.clone();
        assert_eq!(program.poll(), None);
        test.signal(paths(&["/a"]));
        test.signal(paths(&["/b"]));
        assert_eq!(program.poll(), Some(paths(&["/a", "/b"])));
        test.signal(Change::All);
        test.signal(paths(&["/b"]));
        assert_eq!(program.poll(), Some(Change::All));
        assert_eq!(program.poll(), None);
    }

    #[test]
    fn targets_and_status_pass_between_test_and_program() {
        let test = ManualWatcher::default();
        let mut program = test.clone();
        assert_eq!(program.status(), Status::Watching);
        let targets = [Target::File("/a".into())];
        program.set_targets(targets.clone().into());
        assert_eq!(test.targets(), targets.into());
        let off = Status::Off(Problem::Start(Cause::System("no backend".to_owned())));
        test.set_status(off.clone());
        assert_eq!(program.status(), off);
    }
}
