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

//! Samples of one start of a stream, or of one record.

use std::collections::VecDeque;
use std::io::Write;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;
use std::time::Duration;

use nf_record::{Header, Value, WriteError, Writer};

use crate::block::{BLOCK_SAMPLES, Block};
use crate::error::PushError;
use crate::sample::{Blank, Gap, Reason, Sample};

/// Samples with the same channels, in order of time.
#[derive(Debug, Clone)]
pub struct Run {
    header: Header,
    /// Place of time 0 of the run on the time axis.
    start: Duration,
    /// At least one block. Every block but the last one is full, and only the
    /// single block of a run without samples is empty.
    blocks: VecDeque<Arc<Block>>,
}

impl Run {
    /// Returns a run without samples; `number` is that of the first sample if
    /// none are missing before it.
    pub(crate) fn new(header: Header, start: Duration, number: u32) -> Self {
        let types = header.channels.iter().map(|channel| channel.value_type);
        let block = Block::new(number, types);
        Self {
            header,
            start,
            blocks: VecDeque::from([Arc::new(block)]),
        }
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Returns the place of time 0 of the run on the time axis.
    pub fn start(&self) -> Duration {
        self.start
    }

    /// Moves the run to another place on the time axis.
    pub(crate) fn begin_at(&mut self, start: Duration) {
        self.start = start;
    }

    /// Returns the number of samples.
    pub fn len(&self) -> usize {
        let last = self.blocks.back().map_or(0, |block| block.times().len());
        self.blocks.len().saturating_sub(1) * BLOCK_SAMPLES + last
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the times of the first and the last sample; `None` without
    /// samples.
    pub fn range(&self) -> Option<RangeInclusive<Duration>> {
        let last = self.len().checked_sub(1)?;
        Some(self.time(0)..=self.time(last))
    }

    /// Returns the samples in `range`.
    pub fn samples(&self, range: RangeInclusive<Duration>) -> impl Iterator<Item = SampleRef<'_>> {
        self.indices(&range).map(|index| self.sample(index))
    }

    /// Returns the sample nearest to `time`, the earlier one of two; `None`
    /// before the first sample, after the last one and within a gap.
    pub fn at(&self, time: Duration) -> Option<SampleRef<'_>> {
        let next = self.partition(|other| other <= time);
        let previous = next.checked_sub(1)?;
        let since = time.saturating_sub(self.time(previous));
        if since.is_zero() {
            return Some(self.sample(previous));
        }
        if next == self.len() || self.sample(next).gap().is_some() {
            return None;
        }
        let until = self.time(next).saturating_sub(time);
        Some(self.sample(if since <= until { previous } else { next }))
    }

    /// Returns the gaps that touch `range`.
    pub fn gaps(&self, range: RangeInclusive<Duration>) -> impl Iterator<Item = Blank> {
        let (start, end) = range.into_inner();
        // A gap that ends before the range does not touch it.
        let first = self.partition(|time| time < start);
        let gaps = self.gaps_from(first).map(|(index, gap)| Blank {
            range: self.time(index.saturating_sub(1))..=self.time(index),
            reason: Reason::Gap(gap),
        });
        gaps.take_while(move |blank| start <= end && *blank.range.start() <= end)
    }

    /// Writes the samples in `range` as a record. The first one has time 0; the
    /// numbers stay, with their steps over gaps. A range without samples gives a
    /// record without samples.
    ///
    /// A record has times in microseconds. The error of each time since the
    /// first sample is at most 0.5 µs. A step above `u32::MAX` µs, about 71
    /// minutes, has no form in a record and is shortened to it.
    pub fn write(
        &self,
        range: RangeInclusive<Duration>,
        output: impl Write,
    ) -> Result<(), WriteError> {
        let mut writer = Writer::new(output, &self.header).map_err(WriteError::Io)?;
        let mut samples = self.samples(range).peekable();
        let first = samples.peek().map_or(Duration::ZERO, SampleRef::time);
        let mut last_us = 0;
        for sample in samples {
            // The difference of rounded times keeps the error of the sum small.
            let at_us = (sample.time().saturating_sub(first).as_nanos() + 500) / 1000;
            writer.write(&nf_record::Sample {
                number: sample.number(),
                time_us: u32::try_from(at_us - last_us).unwrap_or(u32::MAX),
                values: sample.values().collect(),
            })?;
            last_us = at_us;
        }
        writer.finish().map_err(WriteError::Io)?;
        Ok(())
    }

    /// Adds a sample. An error leaves the run as it is.
    pub(crate) fn push(&mut self, sample: &Sample) -> Result<(), PushError> {
        let channels = self.header.channels.iter();
        let types = sample.values.iter().map(|value| value.value_type());
        if !types.eq(channels.map(|channel| channel.value_type)) {
            return Err(PushError::Values);
        }
        let time = sample.time;
        let last = self.blocks.back().and_then(|block| block.times().last());
        if let Some(previous) = last.copied().filter(|previous| time < *previous) {
            return Err(PushError::Time { previous, time });
        }
        if let Some(block) = self.blocks.back()
            && block.times().len() == BLOCK_SAMPLES
        {
            let next = block.number(BLOCK_SAMPLES - 1).wrapping_add(1);
            let types = block.columns().iter().map(|column| column.value_type());
            let block = Block::new(next, types);
            self.blocks.push_back(Arc::new(block));
        }
        if let Some(block) = self.blocks.back_mut() {
            Arc::make_mut(block).push(time, &sample.values, sample.gap);
        }
        Ok(())
    }

    /// Returns the number of samples of the oldest block.
    pub(crate) fn oldest_len(&self) -> usize {
        self.blocks.front().map_or(0, |block| block.times().len())
    }

    /// Drops the oldest block. Returns whether samples remain; without any, the
    /// run is not valid any more.
    pub(crate) fn drop_oldest(&mut self) -> bool {
        self.blocks.pop_front();
        !self.blocks.is_empty()
    }

    /// Returns the position of a channel.
    pub(crate) fn channel(&self, name: &str) -> Option<usize> {
        let mut channels = self.header.channels.iter();
        channels.position(|channel| channel.name.as_str() == name)
    }

    /// Returns the time of a sample on the time axis.
    pub(crate) fn time(&self, index: usize) -> Duration {
        let time = self.blocks[index / BLOCK_SAMPLES].times()[index % BLOCK_SAMPLES];
        self.start.saturating_add(time)
    }

    /// Returns the indices of the samples in `range`.
    pub(crate) fn indices(&self, range: &RangeInclusive<Duration>) -> Range<usize> {
        let first = self.partition(|time| time < *range.start());
        let end = self.partition(|time| time <= *range.end());
        first..end.max(first)
    }

    /// Returns the index of the first sample from `first` on whose time is not
    /// before `time`. Fast when it is near.
    pub(crate) fn first_from(&self, first: usize, time: Duration) -> usize {
        let is_before = |other: &Duration| self.start.saturating_add(*other) < time;
        let number = first / BLOCK_SAMPLES;
        let Some(block) = self.blocks.get(number) else {
            return first;
        };
        if block.times().last().is_some_and(is_before) {
            return self.partition(|other| other < time);
        }
        let rest = &block.times()[first % BLOCK_SAMPLES..];
        first + rest.partition_point(is_before)
    }

    /// Returns the gaps before the samples from `first` on, each with the index
    /// of the sample after it.
    pub(crate) fn gaps_from(&self, first: usize) -> impl Iterator<Item = (usize, Gap)> {
        let skipped = (first / BLOCK_SAMPLES).min(self.blocks.len());
        let blocks = self.blocks.range(skipped..).zip(skipped..);
        let gaps = blocks.flat_map(|(block, number)| {
            let gaps = block.gaps().iter();
            gaps.map(move |(index, gap)| (number * BLOCK_SAMPLES + index, *gap))
        });
        gaps.skip_while(move |(index, _)| *index < first)
    }

    /// Visits the values of a channel as [`Column::visit`] does.
    ///
    /// [`Column::visit`]: crate::block::Column::visit
    pub(crate) fn visit(
        &self,
        channel: usize,
        range: Range<usize>,
        visitor: &mut impl FnMut(usize, f64),
    ) {
        let mut index = range.start;
        while index < range.end {
            let number = index / BLOCK_SAMPLES;
            let base = number * BLOCK_SAMPLES;
            let end = range.end.min(base + BLOCK_SAMPLES);
            let column = &self.blocks[number].columns()[channel];
            column.visit(index - base..end - base, &mut |index, value| {
                visitor(base + index, value);
            });
            index = end;
        }
    }

    fn sample(&self, index: usize) -> SampleRef<'_> {
        SampleRef { run: self, index }
    }

    /// Returns the number of samples at the front whose time on the axis fits
    /// `is_before`, which fits no sample after another one that it does not fit.
    fn partition(&self, is_before: impl Fn(Duration) -> bool) -> usize {
        let is_before = |time: &Duration| is_before(self.start.saturating_add(*time));
        let blocks = &self.blocks;
        let full = blocks.partition_point(|block| block.times().last().is_some_and(is_before));
        let within = blocks.get(full);
        let within = within.map_or(0, |block| block.times().partition_point(is_before));
        (full * BLOCK_SAMPLES + within).min(self.len())
    }
}

/// Sample of a run.
#[derive(Debug, Clone, Copy)]
pub struct SampleRef<'a> {
    run: &'a Run,
    index: usize,
}

impl<'a> SampleRef<'a> {
    pub fn run(&self) -> &'a Run {
        self.run
    }

    /// Returns the time on the time axis.
    pub fn time(&self) -> Duration {
        self.run.time(self.index)
    }

    /// Returns the number, which counts missing samples too and wraps after
    /// `u32::MAX`.
    pub fn number(&self) -> u32 {
        self.block().number(self.index % BLOCK_SAMPLES)
    }

    /// Returns the gap before the sample.
    pub fn gap(&self) -> Option<Gap> {
        self.block().gap(self.index % BLOCK_SAMPLES)
    }

    /// Returns the value of a channel; `None` if the run has no such channel.
    pub fn value(&self, channel: &str) -> Option<Value> {
        let channel = self.run.channel(channel)?;
        Some(self.block().columns()[channel].value(self.index % BLOCK_SAMPLES))
    }

    /// Returns the values of all channels, in the order of the header.
    pub fn values(&self) -> impl Iterator<Item = Value> + use<'a> {
        let index = self.index % BLOCK_SAMPLES;
        let columns = self.block().columns().iter();
        columns.map(move |column| column.value(index))
    }

    fn block(&self) -> &'a Block {
        &self.run.blocks[self.index / BLOCK_SAMPLES]
    }
}
