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

//! Reduction of samples to the lines of a drawing.

use std::cmp::Ordering;
use std::num::NonZeroU32;
use std::ops::RangeInclusive;
use std::time::Duration;

use crate::run::Run;

/// Points to join by a line.
pub type Piece = Vec<Point>;

/// Value of a channel at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Time on the time axis.
    pub time: Duration,
    /// A `bool` is 0 or 1.
    pub value: f64,
}

/// Returns the lines of the runs, each with the position of its channel, as
/// [`History::outline`](crate::History::outline) describes them.
pub fn outline(
    runs: &[(&Run, usize)],
    range: &RangeInclusive<Duration>,
    columns: NonZeroU32,
) -> Vec<Piece> {
    let grid = Grid {
        start: *range.start(),
        width: range.end().saturating_sub(*range.start()).as_nanos(),
        columns: columns.get().into(),
    };
    let count: usize = runs.iter().map(|(run, _)| run.indices(range).len()).sum();
    let most = usize::try_from(columns.get()).map_or(usize::MAX, |count| count.saturating_mul(2));
    let is_reduced = count > most;
    let mut pieces = Vec::new();
    for (run, channel) in runs {
        add_run(
            &mut pieces,
            run,
            *channel,
            range,
            is_reduced.then_some(&grid),
        );
    }
    pieces
}

/// Adds the lines of a run, reduced to the columns of a grid if there is one.
fn add_run(
    pieces: &mut Vec<Piece>,
    run: &Run,
    channel: usize,
    range: &RangeInclusive<Duration>,
    grid: Option<&Grid>,
) {
    let inside = run.indices(range);
    let first = inside.start.saturating_sub(1);
    let end = run.len().min(inside.end + 1);
    // A sample outside of the range is a group of its own.
    let group_end = |index: usize| match grid {
        Some(grid) if inside.contains(&index) => match grid.end_of_column(run.time(index)) {
            Some(time) => run.first_from(index, time).clamp(index + 1, inside.end),
            None => inside.end,
        },
        _ => index + 1,
    };
    let mut line = Line {
        pieces,
        run,
        range,
        piece: Vec::new(),
        part: None,
        group: Group::Joined,
    };
    let mut gaps = run.gaps_from(first + 1).map(|(index, _)| index).peekable();
    let mut index = first;
    while index < end {
        let group_end = group_end(index);
        while index < group_end {
            if gaps.next_if_eq(&index).is_some() {
                line.cut();
            }
            let part_end = gaps.peek().map_or(group_end, |gap| group_end.min(*gap));
            run.visit(channel, index..part_end, &mut |index, value| {
                line.add(index, value);
            });
            index = part_end;
        }
        line.end_group();
    }
    line.end_piece();
}

/// Columns of a drawing.
struct Grid {
    start: Duration,
    /// Width of all columns in nanoseconds.
    width: u128,
    columns: u128,
}

impl Grid {
    /// Returns the first time after the column with `time`; `None` for the last
    /// column. `time` is not before the start.
    fn end_of_column(&self, time: Duration) -> Option<Duration> {
        // A duration has less than 2^94 ns, so that the products fit.
        let since = time.saturating_sub(self.start).as_nanos();
        let column = (since * self.columns).checked_div(self.width)?;
        let next = Some(column + 1).filter(|next| *next < self.columns)?;
        let end = (next * self.width).div_ceil(self.columns);
        Some(self.start + Duration::from_nanos_u128(end))
    }
}

/// Lowest and highest value of adjacent samples, with their indices.
#[derive(Clone, Copy)]
struct Part {
    lowest: (usize, f64),
    highest: (usize, f64),
}

/// Parts of a group, which are the samples of a column.
enum Group {
    /// No cut yet: the open part goes on with the line of the group before.
    Joined,
    /// Cut once or more.
    Cut(Option<Between>),
}

/// Parts between two cuts of one group. Only the ones with the lowest and the
/// highest value are visible.
#[derive(Clone, Copy)]
struct Between {
    lowest: Part,
    highest: Part,
}

/// Lines of a run while they grow by groups of samples.
struct Line<'a> {
    pieces: &'a mut Vec<Piece>,
    run: &'a Run,
    range: &'a RangeInclusive<Duration>,
    /// Points of the open piece from the groups before.
    piece: Piece,
    /// Samples of the group since the last cut.
    part: Option<Part>,
    group: Group,
}

impl Line<'_> {
    fn add(&mut self, index: usize, value: f64) {
        if !value.is_finite() {
            self.cut();
            return;
        }
        let point = (index, value);
        let part = self.part.get_or_insert(Part {
            lowest: point,
            highest: point,
        });
        if value < part.lowest.1 {
            part.lowest = point;
        }
        if value > part.highest.1 {
            part.highest = point;
        }
    }

    /// Ends the line before the next sample.
    fn cut(&mut self) {
        let part = self.part.take();
        match &mut self.group {
            Group::Joined => {
                self.extend(part);
                self.end_piece();
                self.group = Group::Cut(None);
            }
            Group::Cut(between) => {
                let Some(part) = part else { return };
                let between = between.get_or_insert(Between {
                    lowest: part,
                    highest: part,
                });
                if part.lowest.1 < between.lowest.lowest.1 {
                    between.lowest = part;
                }
                if part.highest.1 > between.highest.highest.1 {
                    between.highest = part;
                }
            }
        }
    }

    fn end_group(&mut self) {
        if let Group::Cut(Some(between)) = self.group {
            let (one, other) = (between.lowest, between.highest);
            let (first, second) = match one.lowest.0.cmp(&other.lowest.0) {
                Ordering::Less => (one, Some(other)),
                Ordering::Equal => (one, None),
                Ordering::Greater => (other, Some(one)),
            };
            for part in [Some(first), second].into_iter().flatten() {
                self.extend(Some(part));
                self.end_piece();
            }
        }
        self.group = Group::Joined;
        let part = self.part.take();
        self.extend(part);
    }

    /// Adds the points of a part to the open piece.
    fn extend(&mut self, part: Option<Part>) {
        let Some(Part { lowest, highest }) = part else {
            return;
        };
        let (first, second) = if lowest.0 < highest.0 {
            (lowest, highest)
        } else {
            (highest, lowest)
        };
        self.piece.push(self.point(first));
        if second.0 != first.0 {
            self.piece.push(self.point(second));
        }
    }

    fn end_piece(&mut self) {
        let piece = std::mem::take(&mut self.piece);
        let is_visible = match &piece[..] {
            [] => false,
            // The sample before or after the range has no line into it.
            [point] => self.range.contains(&point.time),
            _ => true,
        };
        if is_visible {
            self.pieces.push(piece);
        }
    }

    fn point(&self, (index, value): (usize, f64)) -> Point {
        Point {
            time: self.run.time(index),
            value,
        }
    }
}
