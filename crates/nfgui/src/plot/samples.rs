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

//! Samples of several sources side by side on one time axis.

use std::time::Duration;

use nf_record::Name;
use nf_trace::{File, History, Run, SampleRef};

use super::signals::Signals;
use super::view::{Range, interval};

/// Records side by side, at least one. Of two channels with one name, the first counts.
#[derive(Debug)]
pub struct Files(Vec<File>);

impl Files {
    /// Returns `None` without a file.
    pub fn new(files: Vec<File>) -> Option<Self> {
        (!files.is_empty()).then_some(Self(files))
    }

    pub fn as_slice(&self) -> &[File] {
        &self.0
    }

    pub fn histories(&self) -> Histories<'_> {
        Histories::Files(&self.0)
    }
}

impl From<File> for Files {
    fn from(file: File) -> Self {
        Self(vec![file])
    }
}

/// Records of an earlier run, whose lines are faint and behind those of the present one.
#[derive(Debug)]
pub struct Behind {
    files: Files,
    /// Channels that the present run has in the same unit.
    channels: Vec<Name>,
    is_shown: bool,
}

impl Behind {
    /// Returns `None` when no channel can be compared.
    pub fn new(files: Files, channels: Vec<Name>, is_shown: bool) -> Option<Self> {
        (!channels.is_empty()).then_some(Self {
            files,
            channels,
            is_shown,
        })
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    pub fn show(&mut self, is_shown: bool) {
        self.is_shown = is_shown;
    }

    /// Returns the samples to draw for a signal.
    pub fn of(&self, name: &Name) -> Option<&History> {
        let is_drawn = self.is_shown && self.channels.contains(name);
        self.files.histories().of(name).filter(|_| is_drawn)
    }
}

/// Samples of a plot. Every source has its own times on the common axis.
#[derive(Debug, Clone, Copy)]
pub enum Histories<'a> {
    /// Samples of a device, whose runs can differ in their channels.
    One(&'a History),
    Files(&'a [File]),
}

impl<'a> From<&'a History> for Histories<'a> {
    fn from(history: &'a History) -> Self {
        Self::One(history)
    }
}

impl<'a> Histories<'a> {
    pub fn iter(self) -> impl Iterator<Item = &'a History> {
        let (one, files) = match self {
            Self::One(history) => (Some(history), &[][..]),
            Self::Files(files) => (None, files),
        };
        one.into_iter().chain(files.iter().map(File::history))
    }

    pub fn runs(self) -> impl Iterator<Item = &'a Run> {
        self.iter().flat_map(History::runs)
    }

    pub fn is_empty(self) -> bool {
        self.iter().all(History::is_empty)
    }

    /// Returns the times of the first and the last sample; `None` without samples.
    pub fn range(self) -> Option<Range> {
        let ranges = self.iter().filter_map(History::range);
        ranges.reduce(|one, other| {
            let start = *one.start().min(other.start());
            start..=*one.end().max(other.end())
        })
    }

    /// Returns the source of a signal. One device is the source of every signal, also of one
    /// that its present run does not have.
    pub fn of(self, name: &Name) -> Option<&'a History> {
        match self {
            Self::One(history) => Some(history),
            Self::Files(_) => self.iter().find(|history| {
                let channels = history.runs().flat_map(|run| run.header().channels.iter());
                channels.into_iter().any(|channel| channel.name == *name)
            }),
        }
    }

    /// Returns the sources of the signals, each once.
    pub fn shown(self, signals: &Signals) -> Vec<&'a History> {
        let mut shown: Vec<&History> = Vec::new();
        for history in signals.iter().filter_map(|signal| self.of(&signal.name)) {
            if !shown.iter().any(|own| std::ptr::eq(*own, history)) {
                shown.push(history);
            }
        }
        shown
    }
}

/// Returns the time of the sample nearest to `time` in any of the sources.
pub fn nearest(histories: &[&History], time: Duration) -> Option<Duration> {
    let samples = histories.iter().filter_map(|history| history.at(time));
    let times = samples.map(|sample| sample.time());
    times.min_by_key(|own| own.abs_diff(time))
}

/// Returns the sample of a source for a time that is a sample of another one. The sources do not
/// begin and end together, so the first and the last sample count for one interval more.
pub fn beside(history: &History, time: Duration) -> Option<SampleRef<'_>> {
    history.at(time).or_else(|| {
        let (first, last) = history.range()?.into_inner();
        let mut runs = history.runs().filter(|run| !run.is_empty());
        let (run, edge) = if time < first {
            (runs.next()?, first)
        } else if time > last {
            (runs.next_back()?, last)
        } else {
            return None;
        };
        let distance = edge.abs_diff(time).as_secs_f64();
        let is_near = interval(run).is_some_and(|interval| distance <= interval);
        history.at(edge).filter(|_| is_near)
    })
}

/// Returns the runs of all sources with samples in `range`.
pub fn runs_in<'a>(
    histories: impl Iterator<Item = &'a History>,
    range: &Range,
) -> impl Iterator<Item = &'a Run> {
    let runs = histories.flat_map(History::runs);
    runs.filter(|run| run.samples(range.clone()).next().is_some())
}
