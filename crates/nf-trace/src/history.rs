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

//! Runs on one time axis, with a limit.

use std::collections::VecDeque;
use std::num::{NonZeroU32, NonZeroUsize};
use std::ops::RangeInclusive;
use std::time::Duration;

use nf_record::Header;

use crate::error::PushError;
use crate::outline::{self, Piece};
use crate::run::{Run, SampleRef};
use crate::sample::{Blank, Reason, Sample};

/// Runs in order of time. A copy shares the samples.
///
/// Above the limit, the oldest samples go in blocks of at most 1024. The history
/// keeps at least as many samples as the limit, and at most one block more.
#[derive(Debug, Clone)]
pub struct History {
    /// Only the last run can be without samples.
    runs: VecDeque<Run>,
    limit: NonZeroUsize,
}

impl History {
    pub(crate) fn new(limit: NonZeroUsize) -> Self {
        Self {
            runs: VecDeque::new(),
            limit,
        }
    }

    /// Returns the runs. The last one has no samples yet when it has just begun.
    pub fn runs(&self) -> impl DoubleEndedIterator<Item = &Run> {
        self.runs.iter()
    }

    /// Returns the number of samples.
    pub fn len(&self) -> usize {
        self.runs.iter().map(Run::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(Run::is_empty)
    }

    /// Returns the times of the first and the last sample; `None` without
    /// samples.
    pub fn range(&self) -> Option<RangeInclusive<Duration>> {
        let mut ranges = self.runs.iter().filter_map(Run::range);
        let first = ranges.next()?;
        let last = ranges.next_back();
        let end = *last.as_ref().unwrap_or(&first).end();
        Some(*first.start()..=end)
    }

    /// Returns the sample nearest to `time`, the earlier one of two; `None`
    /// within a gap, between runs and outside of the history.
    pub fn at(&self, time: Duration) -> Option<SampleRef<'_>> {
        let has_begun = |run: &Run| run.range().is_some_and(|range| *range.start() <= time);
        let run = self.runs.partition_point(has_begun).checked_sub(1)?;
        self.runs[run].at(time)
    }

    /// Returns the times without samples that touch `range`, in their order.
    pub fn gaps(&self, range: RangeInclusive<Duration>) -> impl Iterator<Item = Blank> {
        let runs = self.runs.iter().filter_map(|run| Some((run, run.range()?)));
        let mut last_end = None;
        runs.flat_map(move |(run, run_range)| {
            let (first, last) = run_range.into_inner();
            let between = last_end.replace(last).map(|end| Blank {
                range: end..=first,
                reason: Reason::BetweenRuns,
            });
            let between = between.filter(|blank| touches(&blank.range, &range));
            between.into_iter().chain(run.gaps(range.clone()))
        })
    }

    /// Returns the lines of a channel in `range` for a drawing with a number of
    /// columns.
    ///
    /// A piece crosses no gap, no border between runs and no value that is not
    /// finite. A piece of one point is a sample without neighbors. The line
    /// includes the samples before and after the range, so that it reaches the
    /// edges.
    ///
    /// Up to two samples per column, on average, stay as they are. Of more, each
    /// column keeps the lowest and the highest one in their order, so that a
    /// single spike stays visible. A column with ends of pieces keeps those of up
    /// to four pieces: the ones that go on to its left and right, and the ones
    /// with the lowest and the highest value between them.
    ///
    /// Runs without the channel have no lines.
    pub fn outline(
        &self,
        channel: &str,
        range: RangeInclusive<Duration>,
        columns: NonZeroU32,
    ) -> Vec<Piece> {
        let runs = self.runs.iter().filter(|run| {
            let run = run.range();
            run.is_some_and(|run| touches(&run, &range))
        });
        let runs = runs.filter_map(|run| Some((run, run.channel(channel)?)));
        outline::outline(&runs.collect::<Vec<_>>(), &range, columns)
    }

    /// Begins a run with `number` as the number of its first sample if none are
    /// missing before it. The run starts at the end of the previous one if
    /// `start` is before it: starts are estimates.
    pub(crate) fn begin(&mut self, header: Header, start: Duration, number: u32) {
        self.runs.pop_back_if(|run| run.is_empty());
        let end = self.range().map_or(Duration::ZERO, |range| *range.end());
        self.runs
            .push_back(Run::new(header, start.max(end), number));
    }

    /// Moves the only run of a file to another place on the time axis.
    pub(crate) fn begin_at(&mut self, start: Duration) {
        debug_assert_eq!(self.runs.len(), 1, "several runs have an order");
        if let Some(run) = self.runs.front_mut() {
            run.begin_at(start);
        }
    }

    /// Adds a sample to the last run. An error leaves the history as it is.
    pub(crate) fn push(&mut self, sample: &Sample) -> Result<(), PushError> {
        self.runs.back_mut().ok_or(PushError::Run)?.push(sample)?;
        while let Some(oldest) = self.runs.front()
            && self.len() - oldest.oldest_len() >= self.limit.get()
        {
            self.runs.pop_front_if(|run| !run.drop_oldest());
        }
        Ok(())
    }
}

fn touches(one: &RangeInclusive<Duration>, other: &RangeInclusive<Duration>) -> bool {
    !other.is_empty() && one.start() <= other.end() && other.start() <= one.end()
}
