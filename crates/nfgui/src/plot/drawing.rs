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

//! Lines and gaps of the visible samples, reduced to the columns of a drawing.

use std::num::NonZeroU32;
use std::time::Duration;

use nf_trace::{Blank, Cause, History, Piece, Reason};

use super::pace::{Clock, Pace};
use super::samples::{Behind, Histories};
use super::signals::{Row, Signal, Signals};
use super::view::{Range, Source, View, width};

/// First window of the search for the last sample before a time.
const WINDOW: Duration = Duration::from_millis(1);

/// What a drawing is computed from. A drawing stays while its key does.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    asked: Asked,
    /// State of the samples as [`Source::received`] returns it.
    received: Option<u64>,
}

/// Part of the key that the user changes.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    view: View,
    signals: Signals,
    columns: NonZeroU32,
}

/// Drawing of the visible samples. Every part belongs to the same samples.
#[derive(Debug)]
pub struct Drawing {
    key: Key,
    pace: Pace,
    /// Times of the edges.
    pub range: Range,
    /// Time of the last sample in the range.
    pub latest: Option<Duration>,
    /// Rows in the order of the signals.
    pub rows: Vec<RowDrawing>,
    pub bands: Vec<Band>,
}

#[derive(Debug, PartialEq)]
pub struct RowDrawing {
    /// Lowest and highest number of the axis.
    pub heights: [f64; 2],
    pub lines: Vec<Line>,
    /// Lines of the same places from the run before.
    pub behind: Vec<Line>,
}

/// Lines of a signal.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub place: usize,
    /// Points to join, each with its time in seconds and its number in the unit of the row.
    pub pieces: Vec<Vec<[f64; 2]>>,
    /// Largest number in view, without regard to the sign.
    pub largest: f64,
}

impl Drawing {
    /// Computes the drawing anew when it is out of date. A change by the user counts at once.
    /// New samples wait until the last computation has rested: the drawing keeps its range
    /// until then, and the returned time tells when it is due.
    pub fn update(
        drawing: &mut Option<Self>,
        source: &Source,
        signals: &Signals,
        columns: NonZeroU32,
        clock: &Clock,
    ) -> Option<Duration> {
        let key = Key {
            asked: Asked {
                view: source.view(),
                signals: signals.clone(),
                columns,
            },
            received: source.received(),
        };
        let current = drawing.as_ref();
        if current.is_some_and(|drawing| drawing.key == key) {
            return None;
        }
        let start = clock.now();
        let same = current.filter(|drawing| drawing.key.asked == key.asked);
        if let Some(wait) = same.and_then(|drawing| drawing.pace.wait(start)) {
            return Some(wait);
        }
        let history = source.history();
        let range = key.asked.view.range(history);
        let rows = signals.rows().iter();
        let rows = rows.map(|row| RowDrawing::new(row, history, source.behind(), &range, columns));
        let shown = history.shown(signals);
        let gaps = shown.iter().flat_map(|own| own.gaps(range.clone()));
        let mut gaps: Vec<_> = gaps.collect();
        gaps.sort_by_key(|gap| *gap.range.start());
        *drawing = Some(Self {
            latest: shown.iter().filter_map(|own| latest(own, &range)).max(),
            rows: rows.collect(),
            bands: bands(gaps.into_iter(), &range, columns),
            range,
            key,
            pace: Pace {
                start,
                end: clock.now(),
            },
        });
        None
    }

    /// Returns the number of columns of the drawing.
    pub fn columns(&self) -> NonZeroU32 {
        self.key.asked.columns
    }
}

impl RowDrawing {
    fn new(
        row: &Row,
        history: Histories<'_>,
        behind: Option<&Behind>,
        range: &Range,
        columns: NonZeroU32,
    ) -> Self {
        let line = |place, signal: &Signal, source: &History| {
            let name = signal.name.as_str();
            let pieces = source.outline(name, range.clone(), columns);
            Line::new(place, signal, pieces, row.is_bool())
        };
        let lines = row.signals().map(|(place, signal)| {
            let source = history.of(&signal.name);
            source.map_or_else(
                || Line::new(place, signal, Vec::new(), row.is_bool()),
                |source| line(place, signal, source),
            )
        });
        let lines: Vec<_> = lines.collect();
        let behind = row.signals().filter_map(|(place, signal)| {
            let source = behind?.of(&signal.name)?;
            Some(line(place, signal, source))
        });
        let behind: Vec<_> = behind.collect();
        let heights = if row.is_bool() {
            [-0.15, 1.15]
        } else {
            fit(lines.iter().chain(&behind))
        };
        Self {
            heights,
            lines,
            behind,
        }
    }
}

impl Line {
    fn new(place: usize, signal: &Signal, pieces: Vec<Piece>, is_stepped: bool) -> Self {
        let pieces = pieces.into_iter().map(|piece| {
            let mut points: Vec<[f64; 2]> = Vec::with_capacity(piece.len());
            for point in piece {
                let number = signal.values.number(point.value);
                let time = point.time.as_secs_f64();
                if let Some([_, before]) = points.last().copied()
                    && is_stepped
                    && before != number
                {
                    points.push([time, before]);
                }
                points.push([time, number]);
            }
            points
        });
        let pieces: Vec<_> = pieces.collect();
        let numbers = pieces.iter().flatten().map(|[_, number]| number.abs());
        Self {
            place,
            largest: numbers.fold(0.0, f64::max),
            pieces,
        }
    }
}

/// Returns the ends of an axis for lines, with a margin.
fn fit<'a>(lines: impl IntoIterator<Item = &'a Line>) -> [f64; 2] {
    let points = lines
        .into_iter()
        .flat_map(|line| line.pieces.iter().flatten());
    let [low, high] = points.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], point| {
        [low.min(point[1]), high.max(point[1])]
    });
    if low > high {
        return [-1.0, 1.0];
    }
    let largest = low.abs().max(high.abs());
    let height = high - low;
    // The rounding of binary32 values is no signal.
    let margin = if height > 1e-6 * largest {
        height * 0.08
    } else if largest > 0.0 {
        largest * 0.1
    } else {
        1.0
    };
    [low - margin, high + margin]
}

/// Returns the time of the last sample in a range.
pub fn latest(history: &History, range: &Range) -> Option<Duration> {
    let end = *range.end();
    let runs = history.runs().rev().filter_map(|run| {
        let (first, last) = run.range()?.into_inner();
        if first > end {
            return None;
        }
        if last <= end {
            return Some(last);
        }
        // A window before the edge that grows until it has a sample has few of them.
        let whole = end - first;
        let mut window = WINDOW;
        loop {
            let start = end.saturating_sub(window.min(whole));
            if let Some(sample) = run.samples(start..=end).last() {
                return Some(sample.time());
            }
            window *= 2;
        }
    });
    let mut runs = runs;
    runs.next().filter(|time| time >= range.start())
}

/// What a shaded part of a drawing stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Device,
    Link,
    Unknown,
    BetweenRuns,
    /// Several of the others.
    Several,
}

impl Kind {
    fn new(reason: Reason) -> Self {
        match reason {
            Reason::Gap(gap) => match gap.cause {
                Cause::Device => Self::Device,
                Cause::Link { .. } => Self::Link,
                Cause::Unknown => Self::Unknown,
            },
            Reason::BetweenRuns => Self::BetweenRuns,
        }
    }

    /// Returns the word on the drawing.
    pub fn word(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Link => "link",
            Self::Unknown => "gap",
            Self::BetweenRuns => "new run",
            Self::Several => "gaps",
        }
    }
}

/// Times without samples in adjacent columns. All that begin in the last column of the one
/// before belong to one band, so that a drawing has no more bands than columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Band {
    /// First and last column.
    pub columns: [u32; 2],
    pub kind: Kind,
    count: usize,
    missing: u64,
}

impl Band {
    /// Returns the cause with the number of missing samples.
    pub fn text(&self) -> String {
        let samples = match self.missing {
            1 => "1 sample missing".to_owned(),
            missing => format!("{missing} samples missing"),
        };
        match self.kind {
            Kind::BetweenRuns if self.count == 1 => "Between two runs".to_owned(),
            Kind::BetweenRuns => format!("{} starts of runs", self.count),
            Kind::Several if self.missing > 0 => format!("{} gaps, {samples}", self.count),
            Kind::Several => format!("{} gaps", self.count),
            Kind::Device => format!("{samples}, buffer of device full"),
            Kind::Link => format!("{samples}, lost on link"),
            Kind::Unknown => format!("{samples}, unknown cause"),
        }
    }
}

fn bands(blanks: impl Iterator<Item = Blank>, range: &Range, columns: NonZeroU32) -> Vec<Band> {
    let scale = f64::from(columns.get()) / width(range);
    let column = |time: Duration| {
        let since = time.saturating_sub(*range.start()).as_secs_f64();
        ((since * scale) as u32).min(columns.get() - 1)
    };
    let mut bands: Vec<Band> = Vec::new();
    for blank in blanks {
        let first = column(*blank.range.start());
        // A gap below the width of a column takes one, also across a border: the bands of
        // many short gaps would join otherwise.
        let last = if width(&blank.range) * scale < 1.0 {
            first
        } else {
            column(*blank.range.end())
        };
        let missing = match blank.reason {
            Reason::Gap(gap) => u64::from(gap.missing.get()),
            Reason::BetweenRuns => 0,
        };
        let kind = Kind::new(blank.reason);
        match bands.last_mut() {
            Some(band) if first <= band.columns[1] => {
                band.columns[1] = band.columns[1].max(last);
                band.count += 1;
                band.missing += missing;
                if band.kind != kind {
                    band.kind = Kind::Several;
                }
            }
            _ => bands.push(Band {
                columns: [first, last],
                kind,
                count: 1,
                missing,
            }),
        }
    }
    bands
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nf_trace::{Gap, Trace};

    use super::*;
    use crate::plot::samples::Files;
    use crate::plot::signals::{Unit, Values};
    use crate::plot::tests::{file, live, name, sample, seconds, signals};

    fn columns(count: u32) -> NonZeroU32 {
        NonZeroU32::new(count).expect("count is above 0")
    }

    fn gap(start: f64, end: f64, missing: u32, cause: Cause) -> Blank {
        let missing = NonZeroU32::new(missing).expect("count is above 0");
        Blank {
            range: seconds(start)..=seconds(end),
            reason: Reason::Gap(Gap { missing, cause }),
        }
    }

    #[test]
    fn gaps_of_a_column_are_one_band() {
        let range = seconds(0.0)..=seconds(10.0);
        let blanks = [
            gap(1.0, 1.01, 2, Cause::Device),
            gap(1.05, 1.06, 3, Cause::Device),
            gap(1.19, 1.21, 1, Cause::Device),
            gap(1.25, 1.26, 1, Cause::Unknown),
            gap(5.0, 7.0, 200, Cause::Device),
            gap(7.05, 7.06, 4, Cause::Unknown),
            Blank {
                range: seconds(9.0)..=seconds(9.0),
                reason: Reason::BetweenRuns,
            },
        ];
        let bands = bands(blanks.into_iter(), &range, columns(100));
        let shown: Vec<_> = bands
            .iter()
            .map(|band| (band.columns, band.text()))
            .collect();
        let expected = [
            ([10, 10], "5 samples missing, buffer of device full"),
            ([11, 11], "1 sample missing, buffer of device full"),
            ([12, 12], "1 sample missing, unknown cause"),
            ([50, 70], "2 gaps, 204 samples missing"),
            ([90, 90], "Between two runs"),
        ];
        assert_eq!(shown, expected.map(|(at, text)| (at, text.to_owned())));
        assert_eq!(bands[3].kind.word(), "gaps");
    }

    #[test]
    fn short_gaps_make_no_more_bands_than_columns() {
        let blanks = (0..10_000).map(|number| {
            let start = f64::from(number) / 1000.0;
            gap(start, start + 0.0005, 1, Cause::Device)
        });
        let range = seconds(0.0)..=seconds(10.0);
        let bands = bands(blanks, &range, columns(100));
        assert_eq!(bands.len(), 100);
        assert!(bands.iter().all(|band| band.columns[0] == band.columns[1]));
        assert_eq!(bands.iter().map(|band| band.missing).sum::<u64>(), 10_000);
    }

    fn line(numbers: &[f64]) -> Line {
        let points = numbers.iter().map(|number| [0.0, *number]);
        Line {
            place: 0,
            pieces: vec![points.collect()],
            largest: 0.0,
        }
    }

    #[test]
    fn an_axis_fits_its_lines() {
        assert_eq!(fit(&[line(&[0.0]), line(&[100.0])]), [-8.0, 108.0]);
        assert_eq!(fit(&[line(&[0.0, 0.0])]), [-1.0, 1.0]);
        assert_eq!(fit(&[line(&[-50.0])]), [-55.0, -45.0]);
        assert_eq!(fit(&[]), [-1.0, 1.0]);
    }

    #[test]
    fn a_bool_has_steps() {
        let points = [(0.0, 0.0), (1.0, 0.0), (2.0, 1.0)];
        let piece = points.map(|(time, value)| nf_trace::Point {
            time: seconds(time),
            value,
        });
        let signal = Signal {
            name: name("on"),
            values: Values::Bool,
        };
        let line = Line::new(0, &signal, vec![piece.to_vec()], true);
        let expected = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [2.0, 1.0]];
        assert_eq!(line.pieces, [expected]);
    }

    #[test]
    fn the_latest_sample_is_within_the_range() {
        let mut live = live(1.0);
        let missing = NonZeroU32::new(100).expect("count is above 0");
        let cause = Cause::Device;
        live.push(&nf_trace::Sample {
            gap: Some(Gap { missing, cause }),
            ..sample(2.01)
        })
        .expect("sample fits");
        let of = |start, end| latest(live.history(), &(seconds(start)..=seconds(end)));
        assert_eq!(of(0.0, 5.0), Some(seconds(2.01)));
        assert_eq!(of(0.0, 0.504), Some(seconds(0.5)));
        assert_eq!(of(0.0, 0.506), Some(seconds(0.5)));
        assert_eq!(of(0.0, 1.5), Some(seconds(1.0)));
        assert_eq!(of(1.2, 1.5), None);
    }

    fn drawing(source: &Source, names: &[&str]) -> Drawing {
        let mut drawing = None;
        let clock = Clock::default();
        Drawing::update(&mut drawing, source, &signals(names), columns(100), &clock);
        drawing.expect("drawing is made")
    }

    #[test]
    fn gaps_are_those_of_the_shown_schedules() {
        let whole: Vec<_> = (0..100).collect();
        let cut: Vec<_> = (0..100).filter(|n| !(50..60).contains(n)).collect();
        let files = vec![
            file("whole", [0, 1000], &whole, |time| time),
            file("cut", [0, 1000], &cut, |time| time),
        ];
        let source = Source::of_files(Files::new(files).expect("there are files"));
        assert!(drawing(&source, &["whole"]).bands.is_empty());
        let both = drawing(&source, &["whole", "cut"]);
        assert_eq!(both.bands.len(), 1);
        assert_eq!(both.bands[0].text(), "10 samples missing, unknown cause");
        let pieces = both.rows[0].lines.iter().map(|line| line.pieces.len());
        assert_eq!(pieces.collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn an_axis_fits_the_run_before_and_the_times_do_not() {
        let numbers: Vec<_> = (0..100).collect();
        let of = |step, height| file("a", [0, step], &numbers, move |_| height);
        let mut source = Source::of_files(of(1000, 0.0).into());
        let range = drawing(&source, &["a"]).range;
        let Source::Files { behind, .. } = &mut source else {
            unreachable!()
        };
        *behind = Behind::new(of(2000, 100.0).into(), vec![name("a")], true);
        let shown = drawing(&source, &["a"]);
        assert_eq!(shown.range, range);
        assert_eq!(shown.rows[0].behind.len(), 1);
        assert_eq!(shown.rows[0].heights, [-8.0, 108.0]);
        let Source::Files { behind, .. } = &mut source else {
            unreachable!()
        };
        behind.as_mut().expect("run before is there").show(false);
        let shown = drawing(&source, &["a"]);
        assert!(shown.rows[0].behind.is_empty());
        assert_eq!(shown.rows[0].heights, [-1.0, 1.0]);
    }

    /// The clock goes on by 10 ms at each look, so that a computation takes 10 ms.
    #[test]
    fn new_samples_wait_and_the_user_does_not() {
        let time = Rc::new(Cell::new(0));
        let clock = Clock::new({
            let time = time.clone();
            move || {
                time.set(time.get() + 10);
                Duration::from_millis(time.get())
            }
        });
        let mut source = Source::new(Trace::Live(live(30.0)));
        let mut signals = Signals::default();
        let signal = Signal {
            name: name("a"),
            values: Values::Float(Unit::Stored(String::new())),
        };
        signals.add(signal).expect("there is room");
        let mut drawing = None;
        let mut update = |source: &Source, count| {
            let wait = Drawing::update(&mut drawing, source, &signals, columns(count), &clock);
            let drawing = drawing.as_ref().expect("drawing is made");
            (wait, *drawing.range.end(), drawing.latest)
        };
        let at = |end| (None, seconds(end), Some(seconds(end)));
        // From 10 to 20 ms, due at 60 ms.
        assert_eq!(update(&source, 100), at(30.0));
        // Without a change, the clock is not read.
        assert_eq!(update(&source, 100), at(30.0));
        assert_eq!(time.get(), 20);
        let push = |source: &mut Source, time| {
            let Source::Live(stream) = source else {
                unreachable!()
            };
            stream.push(&sample(time)).expect("sample fits");
        };
        push(&mut source, 30.01);
        let waiting = |wait| (Some(Duration::from_millis(wait)), seconds(30.0), at(30.0).2);
        assert_eq!(update(&source, 100), waiting(30));
        // The view of the user changes at once, and the next rest begins at 50 ms.
        assert_eq!(update(&source, 200), at(30.01));
        push(&mut source, 30.02);
        time.set(75);
        assert_eq!(
            update(&source, 200).0,
            Some(Duration::from_millis(5)),
            "due at 90 ms"
        );
        assert_eq!(update(&source, 200), at(30.02));
    }
}
