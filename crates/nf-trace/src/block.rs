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

//! Samples of a run in blocks, which copies of a history share.

use std::ops::Range;
use std::time::Duration;

use nf_record::{Type, Value};

use crate::sample::Gap;

/// Samples of a full block.
pub const BLOCK_SAMPLES: usize = 1024;

/// Values with one summary. A plot of 500000 samples has about 500 of them per
/// column, so that a summary of a whole block would never fit in a column.
const CHUNK_SAMPLES: usize = 64;

/// Consecutive samples of a run, stored by column.
#[derive(Debug, Clone)]
pub struct Block {
    /// Number of the first sample if none were missing before it.
    expected: u32,
    /// Times since the start of the run.
    times: Vec<Duration>,
    columns: Vec<Column>,
    /// Gaps, each with the index of the sample after it, in their order.
    gaps: Vec<(usize, Gap)>,
}

impl Block {
    /// Returns an empty block; `expected` is the number of its first sample if
    /// none are missing before it.
    pub fn new(expected: u32, types: impl Iterator<Item = Type>) -> Self {
        Self {
            expected,
            times: Vec::new(),
            columns: types.map(Column::new).collect(),
            gaps: Vec::new(),
        }
    }

    /// Adds a sample whose values have the types of the columns.
    pub fn push(&mut self, time: Duration, values: &[Value], gap: Option<Gap>) {
        if let Some(gap) = gap {
            self.gaps.push((self.times.len(), gap));
        }
        self.times.push(time);
        for (column, value) in self.columns.iter_mut().zip(values) {
            column.push(*value);
        }
    }

    pub fn times(&self) -> &[Duration] {
        &self.times
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn gaps(&self) -> &[(usize, Gap)] {
        &self.gaps
    }

    /// Returns the gap before a sample.
    pub fn gap(&self, index: usize) -> Option<Gap> {
        let found = self.gaps.binary_search_by_key(&index, |(index, _)| *index);
        found.ok().map(|position| self.gaps[position].1)
    }

    /// Returns the number of a sample.
    pub fn number(&self, index: usize) -> u32 {
        let gaps = self.gaps.iter().take_while(|(at, _)| *at <= index);
        let missing = gaps.fold(0_u32, |sum, (_, gap)| sum.wrapping_add(gap.missing.get()));
        // An index is below the size of a block.
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        self.expected.wrapping_add(index).wrapping_add(missing)
    }
}

/// Values of one channel.
#[derive(Debug, Clone)]
pub enum Column {
    Float(Series<f32>),
    Bool(Series<bool>),
    Int(Series<i32>),
}

impl Column {
    fn new(value_type: Type) -> Self {
        match value_type {
            Type::Float => Self::Float(Series::default()),
            Type::Bool => Self::Bool(Series::default()),
            Type::Int => Self::Int(Series::default()),
        }
    }

    pub fn value_type(&self) -> Type {
        match self {
            Self::Float(_) => Type::Float,
            Self::Bool(_) => Type::Bool,
            Self::Int(_) => Type::Int,
        }
    }

    fn push(&mut self, value: Value) {
        match (self, value) {
            (Self::Float(series), Value::Float(value)) => series.push(value),
            (Self::Bool(series), Value::Bool(value)) => series.push(value),
            (Self::Int(series), Value::Int(value)) => series.push(value),
            _ => debug_assert!(false, "a run checks the types"),
        }
    }

    pub fn value(&self, index: usize) -> Value {
        match self {
            Self::Float(series) => Value::Float(series.values[index]),
            Self::Bool(series) => Value::Bool(series.values[index]),
            Self::Int(series) => Value::Int(series.values[index]),
        }
    }

    /// Gives `visitor` the values that decide about the lowest and the highest
    /// one of `range`, in their order, and every value that is not finite.
    pub fn visit(&self, range: Range<usize>, visitor: &mut impl FnMut(usize, f64)) {
        match self {
            Self::Float(series) => series.visit(range, visitor),
            Self::Bool(series) => series.visit(range, visitor),
            Self::Int(series) => series.visit(range, visitor),
        }
    }
}

/// Values of one type.
#[derive(Debug, Clone)]
pub struct Series<T> {
    values: Vec<T>,
    /// Summaries of the full chunks.
    chunks: Vec<Chunk<T>>,
}

/// Summary of the values of a chunk.
#[derive(Debug, Clone, Copy)]
enum Chunk<T> {
    /// First lowest and first highest value, each with its index in the chunk.
    /// The copies of the values save the access to the values, which are far
    /// apart in memory.
    Finite { lowest: (u8, T), highest: (u8, T) },
    /// A value is not finite.
    Broken,
}

impl<T> Default for Series<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            chunks: Vec::new(),
        }
    }
}

impl<T: Copy + Into<Number>> Series<T> {
    fn push(&mut self, value: T) {
        self.values.push(value);
        let (chunks, rest) = self.values.as_chunks::<CHUNK_SAMPLES>();
        if let (Some(chunk), []) = (chunks.last(), rest) {
            self.chunks.push(Chunk::new(chunk));
        }
    }

    fn visit(&self, range: Range<usize>, visitor: &mut impl FnMut(usize, f64)) {
        let mut index = range.start;
        while index < range.end {
            let end = (index / CHUNK_SAMPLES + 1) * CHUNK_SAMPLES;
            let is_whole = index.is_multiple_of(CHUNK_SAMPLES) && end <= range.end;
            let chunk = self.chunks.get(index / CHUNK_SAMPLES);
            if let (true, Some(Chunk::Finite { lowest, highest })) = (is_whole, chunk) {
                let mut visit = |(offset, value): (u8, T)| {
                    visitor(index + usize::from(offset), number(value));
                };
                if lowest.0 <= highest.0 {
                    visit(*lowest);
                    visit(*highest);
                } else {
                    visit(*highest);
                    visit(*lowest);
                }
            } else {
                let range = index..end.min(range.end);
                for (index, value) in range.clone().zip(&self.values[range]) {
                    visitor(index, number(*value));
                }
            }
            index = end;
        }
    }
}

impl<T: Copy + Into<Number>> Chunk<T> {
    fn new(values: &[T; CHUNK_SAMPLES]) -> Self {
        let mut lowest = (0, values[0]);
        let mut highest = lowest;
        for (index, value) in (0..).zip(values) {
            let axis_value = number(*value);
            if !axis_value.is_finite() {
                return Self::Broken;
            }
            if axis_value < number(lowest.1) {
                lowest = (index, *value);
            }
            if axis_value > number(highest.1) {
                highest = (index, *value);
            }
        }
        Self::Finite { lowest, highest }
    }
}

/// Value on the axis of a plot; a `bool` is 0 or 1.
pub struct Number(f64);

impl From<f32> for Number {
    fn from(value: f32) -> Self {
        Self(value.into())
    }
}

impl From<bool> for Number {
    fn from(value: bool) -> Self {
        Self(value.into())
    }
}

impl From<i32> for Number {
    fn from(value: i32) -> Self {
        Self(value.into())
    }
}

fn number(value: impl Into<Number>) -> f64 {
    value.into().0
}
