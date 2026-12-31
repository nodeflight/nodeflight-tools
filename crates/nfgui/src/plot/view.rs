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

//! Samples of a plot with the part of them that is visible.

use std::ops::RangeInclusive;
use std::time::Duration;

use nf_record::Header;
use nf_trace::{History, Live, PushError, Run, Sample, Trace};

use super::samples::{Behind, Files, Histories};

/// Times on the axis of the samples, both included.
pub type Range = RangeInclusive<Duration>;

/// Widest view of a live plot whose samples are fewer.
const WIDEST: Duration = Duration::from_secs(60);
/// View of a new live plot, and of any plot without samples.
const FIRST: Duration = Duration::from_secs(10);
/// Samples in the narrowest view.
const LEAST_SAMPLES: f64 = 8.0;
/// Narrowest view of samples without a known distance.
const LEAST: Duration = Duration::from_millis(1);
/// Part of the view beyond the first and the last sample.
const MARGIN: f64 = 0.1;

/// What a plot that follows its samples shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// Time up to the last sample.
    Last(Duration),
    Whole,
}

/// What a plot whose samples stay shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Range(Range),
    Whole,
}

/// Time that a plot shows, by the behaviour of its samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    Following(Span),
    Held(Part),
}

impl View {
    /// Returns the visible times.
    pub fn range(&self, history: Histories<'_>) -> Range {
        let Some(whole) = history.range() else {
            return Duration::ZERO..=FIRST;
        };
        match self {
            Self::Following(Span::Last(span)) => {
                let start = whole.end().saturating_sub(*span);
                start..=start + *span
            }
            Self::Held(Part::Range(range)) => range.clone(),
            Self::Following(Span::Whole) | Self::Held(Part::Whole) => {
                // A single sample has no width.
                let end = (*whole.end()).max(*whole.start() + LEAST);
                *whole.start()..=end
            }
        }
    }

    pub fn is_whole(&self) -> bool {
        matches!(self, Self::Following(Span::Whole) | Self::Held(Part::Whole))
    }
}

/// Samples with their view.
#[derive(Debug)]
pub enum Source {
    Live(Stream),
    /// The view fits `files` alone.
    Files {
        files: Files,
        part: Part,
        behind: Option<Behind>,
    },
}

/// Samples of a device with their view.
#[derive(Debug)]
pub struct Stream {
    live: Live,
    state: State,
    /// Counts the changes of the received samples.
    received: u64,
}

/// View of a stream. `live` is paused in the state `Paused` only.
#[derive(Debug)]
enum State {
    Following(Span),
    Paused {
        part: Part,
        /// View after the pause.
        resume: Span,
    },
}

impl Stream {
    pub fn begin(&mut self, header: Header, start: Duration) {
        self.live.begin(header, start);
        self.received += 1;
    }

    pub fn push(&mut self, sample: &Sample) -> Result<(), PushError> {
        self.live.push(sample)?;
        self.received += 1;
        Ok(())
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.state, State::Paused { .. })
    }

    /// Holds the samples, and the view at `shown`.
    pub fn pause(&mut self, shown: Range) {
        if let State::Following(resume) = self.state {
            self.live.pause();
            let part = match resume {
                Span::Last(_) => Part::Range(shown),
                Span::Whole => Part::Whole,
            };
            self.state = State::Paused { part, resume };
        }
    }

    pub fn resume(&mut self) {
        if let State::Paused { resume, .. } = self.state {
            self.live.resume();
            self.state = State::Following(resume);
        }
    }
}

impl Source {
    pub fn new(trace: Trace) -> Self {
        match trace {
            Trace::Live(live) => {
                let first = Span::Last(FIRST);
                let state = if live.is_paused() {
                    State::Paused {
                        part: Part::Whole,
                        resume: first,
                    }
                } else {
                    State::Following(first)
                };
                Self::Live(Stream {
                    live,
                    state,
                    received: 0,
                })
            }
            Trace::File(file) => Self::of_files(file.into()),
        }
    }

    pub fn of_files(files: Files) -> Self {
        Self::Files {
            files,
            part: Part::Whole,
            behind: None,
        }
    }

    pub fn history(&self) -> Histories<'_> {
        match self {
            Self::Live(stream) => stream.live.history().into(),
            Self::Files { files, .. } => files.histories(),
        }
    }

    /// Returns the earlier run behind the samples; `None` for samples of a device.
    pub fn behind(&self) -> Option<&Behind> {
        match self {
            Self::Live(_) => None,
            Self::Files { behind, .. } => behind.as_ref(),
        }
    }

    pub fn view(&self) -> View {
        match self {
            Self::Live(Stream {
                state: State::Following(span),
                ..
            }) => View::Following(*span),
            Self::Live(Stream {
                state: State::Paused { part, .. },
                ..
            })
            | Self::Files { part, .. } => View::Held(part.clone()),
        }
    }

    /// Returns a number that changes with the samples of the view; `None` for samples that
    /// stay.
    pub fn received(&self) -> Option<u64> {
        match self {
            Self::Live(stream) if !stream.is_paused() => Some(stream.received),
            Self::Live(_) | Self::Files { .. } => None,
        }
    }

    /// Shows the time `span` up to the right edge of `shown`, and up to the last sample while
    /// the plot follows. A paused plot keeps the span after the pause too.
    pub fn choose(&mut self, span: Duration, shown: &Range) {
        let start = shown.end().saturating_sub(span);
        let range = start..=start + span;
        match self {
            Self::Live(stream) => match &mut stream.state {
                State::Following(own) => *own = Span::Last(span),
                State::Paused { part, resume } => {
                    *part = Part::Range(range);
                    *resume = Span::Last(span);
                }
            },
            Self::Files { part, .. } => *part = Part::Range(range),
        }
    }

    /// Shows every sample. A paused plot keeps its span after the pause.
    pub fn fit(&mut self) {
        match self {
            Self::Live(Stream {
                state: State::Following(span),
                ..
            }) => *span = Span::Whole,
            Self::Live(Stream {
                state: State::Paused { part, .. },
                ..
            })
            | Self::Files { part, .. } => *part = Part::Whole,
        }
    }

    /// Moves the view by a time in seconds, from `shown` on. A plot that follows pauses.
    pub fn pan(&mut self, seconds: f64, shown: &Range) {
        if let Self::Live(stream) = self {
            stream.pause(shown.clone());
        }
        let start = shown.start().as_secs_f64() + seconds;
        let range = within(self.history(), start, width(shown));
        self.hold(Part::Range(range));
    }

    /// Changes the width of the view by a factor, from `shown` on. The time at `anchor`, from 0
    /// at the left edge to 1 at the right one, keeps its place, and the right edge when the
    /// plot follows.
    pub fn zoom(&mut self, factor: f64, anchor: f64, shown: &Range) {
        let (old, least) = (width(shown), least(self.history()));
        let whole = self.history().range();
        let whole_width = whole.as_ref().map_or(0.0, width);
        if let Self::Live(Stream {
            state: State::Following(span),
            ..
        }) = self
        {
            if *span == Span::Whole && factor >= 1.0 {
                return;
            }
            let widest = old.max(whole_width).max(WIDEST.as_secs_f64());
            let new = (old * factor).min(widest).max(least);
            *span = Span::Last(Duration::from_secs_f64(new));
            return;
        }
        let new = (old * factor).max(least);
        let start = shown.start().as_secs_f64() + (old - new) * anchor;
        let range = within(self.history(), start, new);
        let is_whole =
            whole.is_some_and(|whole| range.start() <= whole.start() && range.end() >= whole.end());
        self.hold(match is_whole {
            true => Part::Whole,
            false => Part::Range(range),
        });
    }

    /// Changes the view of samples that stay.
    fn hold(&mut self, new: Part) {
        if let Self::Live(Stream {
            state: State::Paused { part, .. },
            ..
        })
        | Self::Files { part, .. } = self
        {
            *part = new;
        }
    }
}

/// Returns the width of a range in seconds.
pub fn width(range: &Range) -> f64 {
    range.end().saturating_sub(*range.start()).as_secs_f64()
}

/// Returns a range of `width` seconds near `start` that has samples, with a margin.
fn within(history: Histories<'_>, start: f64, width: f64) -> Range {
    let (first, last) = history.range().map_or((0.0, 0.0), |whole| {
        (whole.start().as_secs_f64(), whole.end().as_secs_f64())
    });
    let margin = width * MARGIN;
    let (left, right) = (first - margin, last + margin - width);
    let start = start.clamp(left.min(right), left.max(right)).max(0.0);
    let start = Duration::from_secs_f64(start);
    start..=start + Duration::from_secs_f64(width)
}

/// Returns the width of the narrowest view in seconds.
fn least(history: Histories<'_>) -> f64 {
    let last = |own: &History| interval(own.runs().rev().find(|run| !run.is_empty())?);
    let interval = history.iter().filter_map(last).min_by(f64::total_cmp);
    interval.map_or(LEAST.as_secs_f64(), |interval| interval * LEAST_SAMPLES)
}

/// Returns the time between two samples in seconds; `None` for less than two samples without
/// a period.
pub fn interval(run: &Run) -> Option<f64> {
    let header = run.header();
    let nominal = header
        .period
        .map(|period| f64::from(period.seconds()) * f64::from(header.decimation.get()));
    nominal.or_else(|| {
        let steps = run.len().checked_sub(2)? as f64 + 1.0;
        Some(width(&run.range()?) / steps).filter(|interval| *interval > 0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::tests::{live, seconds};

    const SECOND: Duration = Duration::from_secs(1);

    fn shown(source: &Source) -> [f64; 2] {
        let range = source.view().range(source.history());
        [range.start(), range.end()].map(Duration::as_secs_f64)
    }

    fn range(source: &Source) -> Range {
        source.view().range(source.history())
    }

    /// Returns a stream with a sample every 10 ms from 0 to `end` seconds.
    fn stream(end: f64) -> Source {
        Source::new(Trace::Live(live(end)))
    }

    #[test]
    fn a_stream_shows_its_last_seconds() {
        assert_eq!(shown(&stream(3.0)), [0.0, 10.0]);
        let mut source = stream(30.0);
        assert_eq!(shown(&source), [20.0, 30.0]);
        source.choose(5 * SECOND, &range(&source));
        assert_eq!(shown(&source), [25.0, 30.0]);
        source.fit();
        assert_eq!(shown(&source), [0.0, 30.0]);
        assert!(source.view().is_whole());
    }

    #[test]
    fn a_pause_keeps_the_range_and_a_resume_the_span() {
        let mut source = stream(30.0);
        let before = range(&source);
        let Source::Live(own) = &mut source else {
            unreachable!()
        };
        own.pause(before.clone());
        let header = own.live.history().runs().next().expect("run").header();
        own.begin(header.clone(), 40 * SECOND);
        own.push(&crate::plot::tests::sample(0.0))
            .expect("sample fits");
        assert_eq!(range(&source), before);
        assert_eq!(source.received(), None);
        source.zoom(0.1, 0.0, &before);
        assert_eq!(shown(&source), [20.0, 21.0]);
        let Source::Live(own) = &mut source else {
            unreachable!()
        };
        own.resume();
        assert_eq!(shown(&source), [30.0, 40.0]);
        assert_eq!(source.received(), Some(2));
    }

    #[test]
    fn a_pan_pauses_and_stays_near_the_samples() {
        let mut source = stream(30.0);
        source.pan(-5.0, &range(&source));
        assert_eq!(shown(&source), [15.0, 25.0]);
        assert!(source.received().is_none());
        source.pan(100.0, &range(&source));
        assert_eq!(shown(&source), [21.0, 31.0]);
        source.pan(-100.0, &range(&source));
        assert_eq!(shown(&source), [0.0, 10.0]);
        // Fewer samples than the view is wide: all of them stay in view.
        let mut source = stream(2.0);
        source.pan(5.0, &range(&source));
        assert_eq!(shown(&source), [0.0, 10.0]);
    }

    #[test]
    fn a_zoom_keeps_the_right_edge_or_the_pointer() {
        let mut source = stream(30.0);
        source.zoom(0.5, 0.0, &range(&source));
        assert_eq!(shown(&source), [25.0, 30.0]);
        source.zoom(1000.0, 0.0, &range(&source));
        assert_eq!(shown(&source), [0.0, 60.0]);
        source.fit();
        source.zoom(2.0, 0.0, &range(&source));
        assert!(source.view().is_whole());
        source.zoom(0.5, 0.0, &range(&source));
        assert_eq!(shown(&source), [15.0, 30.0]);

        source.pan(-5.0, &range(&source));
        source.zoom(0.2, 0.5, &range(&source));
        let [start, end] = shown(&source);
        assert!((start - 16.0).abs() < 1e-6 && (end - 19.0).abs() < 1e-6);
        // Eight samples of 10 ms.
        source.zoom(1e-6, 0.5, &range(&source));
        assert!((width(&range(&source)) - 0.08).abs() < 1e-6);
        source.zoom(1e6, 0.5, &range(&source));
        assert!(source.view().is_whole());
    }

    #[test]
    fn a_choice_during_a_pause_keeps_the_right_edge() {
        let mut source = stream(30.0);
        source.pan(-5.0, &range(&source));
        source.choose(SECOND, &range(&source));
        assert_eq!(shown(&source), [24.0, 25.0]);
        source.fit();
        assert_eq!(shown(&source), [0.0, 30.0]);
        let Source::Live(own) = &mut source else {
            unreachable!()
        };
        own.resume();
        assert_eq!(shown(&source), [29.0, 30.0]);
        assert_eq!(seconds(1.0), SECOND);
    }

    #[test]
    fn a_plot_without_samples_has_a_view() {
        let source = Source::new(Trace::Live(Live::new(std::num::NonZeroUsize::MIN)));
        assert_eq!(shown(&source), [0.0, 10.0]);
        let mut source = stream(0.0);
        source.fit();
        assert_eq!(shown(&source), [0.0, 0.001]);
    }
}
