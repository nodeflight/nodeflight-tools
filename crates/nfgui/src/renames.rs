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

//! Searches for the scenarios with an old name, each in a thread beside the window.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use nf_app::{ScenarioSearch, ScenarioUse, StepId};
use nf_core::netlist::Directory;

use crate::host::Wake;

/// Searches after the renames of a document, the oldest first.
pub struct Searches {
    running: Vec<Search>,
    wake: Wake,
}

struct Search {
    step: StepId,
    label: String,
    result: Receiver<Vec<ScenarioUse>>,
}

/// Step with a rename that leaves scenarios with an old name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub step: StepId,
    pub label: String,
    /// At least one.
    pub scenarios: Vec<ScenarioUse>,
}

impl Searches {
    /// `wake` runs after each result.
    pub fn new(wake: Wake) -> Self {
        let running = Vec::new();
        Self { running, wake }
    }

    /// Begins the search of `step`. `storage` is the directory of the project.
    pub fn start(&mut self, step: StepId, label: &str, search: ScenarioSearch, storage: Directory) {
        let wake = self.wake.clone();
        let (sender, result) = channel();
        thread::spawn(move || {
            // The document can be closed in the meantime.
            let _ = sender.send(search.run(&storage));
            wake();
        });
        let label = label.to_owned();
        self.running.push(Search {
            step,
            label,
            result,
        });
    }

    /// Takes the results with scenarios. Drops the searches of the steps that are no
    /// longer among those that `is_undoable` tells.
    pub fn finished(&mut self, is_undoable: impl Fn(StepId) -> bool) -> Vec<Renamed> {
        let mut finished = Vec::new();
        self.running.retain_mut(|search| {
            if !is_undoable(search.step) {
                return false;
            }
            match search.result.try_recv() {
                Ok(scenarios) => {
                    if !scenarios.is_empty() {
                        finished.push(Renamed {
                            step: search.step,
                            label: std::mem::take(&mut search.label),
                            scenarios,
                        });
                    }
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
            }
        });
        finished
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::{Sender, channel};

    use nf_app::{ScenarioState, ScenarioUse, StepId};

    use super::{Search, Searches};

    fn searches(steps: &[StepId]) -> (Searches, Vec<Sender<Vec<ScenarioUse>>>) {
        let mut searches = Searches::new(Arc::new(|| {}));
        let senders = steps.iter().map(|step| {
            let (sender, result) = channel();
            searches.running.push(Search {
                step: *step,
                label: "Rename a to b".to_owned(),
                result,
            });
            sender
        });
        let senders = senders.collect();
        (searches, senders)
    }

    fn found() -> Vec<ScenarioUse> {
        vec![ScenarioUse {
            path: "a.nfscen".to_owned(),
            state: ScenarioState::Outdated,
        }]
    }

    #[test]
    fn a_result_arrives_once_and_only_with_scenarios() {
        let steps = ["000000000001", "000000000002"]
            .map(|id| StepId::parse(id).expect("identifier is valid"));
        let (mut searches, senders) = searches(&steps);
        assert_eq!(searches.finished(|_| true), []);
        senders[1].send(found()).expect("search waits");
        let finished = searches.finished(|_| true);
        assert_eq!(finished.len(), 1);
        assert_eq!(
            (finished[0].step, &finished[0].scenarios),
            (steps[1], &found())
        );
        senders[0].send(Vec::new()).expect("search waits");
        assert_eq!(searches.finished(|_| true), []);
        assert_eq!(searches.running.len(), 0);
    }

    #[test]
    fn an_undone_step_has_no_result() {
        let steps = ["000000000001", "000000000002"]
            .map(|id| StepId::parse(id).expect("identifier is valid"));
        let (mut searches, senders) = searches(&steps);
        senders[0].send(found()).expect("search waits");
        assert_eq!(searches.finished(|step| step == steps[1]), []);
        // Also after a redo.
        assert_eq!(searches.finished(|_| true), []);
        // A search that ends without a result leaves nothing behind.
        drop(senders);
        assert_eq!(searches.finished(|_| true), []);
        assert_eq!(searches.running.len(), 0);
    }
}
