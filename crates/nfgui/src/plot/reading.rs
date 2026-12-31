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

//! Values that the lists show beside the rows.

use std::time::Duration;

use nf_record::{Name, Value};
use nf_trace::{History, SampleRef};

use super::drawing::latest;
use super::samples::{Behind, Histories, beside};
use super::view::Range;

/// Time of the values.
#[derive(Debug, Clone)]
pub enum Moment {
    /// Sample of one of the sources, nearest to the pointer.
    Sample(Duration),
    /// Place of the pointer where no source has a sample.
    Empty(Duration),
    /// Times in view, up to the last sample. Each source gives its own last one.
    Last(Range),
}

/// Values of the signals at a moment.
pub struct Reading<'a> {
    pub samples: Histories<'a>,
    pub behind: Option<&'a Behind>,
    pub moment: Moment,
}

impl Reading<'_> {
    pub fn value(&self, name: &Name) -> Option<Value> {
        self.sample(self.samples.of(name)?)?.value(name.as_str())
    }

    /// Returns the value of the run before at the time of the present sample.
    pub fn before(&self, name: &Name) -> Option<Value> {
        let present = self.samples.of(name).and_then(|own| self.sample(own));
        let time = present.map_or_else(|| self.moment.time(), |sample| sample.time());
        let sample = beside(self.behind?.of(name)?, time)?;
        sample.value(name.as_str())
    }

    fn sample<'b>(&self, history: &'b History) -> Option<SampleRef<'b>> {
        match &self.moment {
            Moment::Sample(time) => beside(history, *time),
            Moment::Empty(_) => None,
            Moment::Last(range) => history.at(latest(history, range)?),
        }
    }
}

impl Moment {
    fn time(&self) -> Duration {
        match self {
            Self::Sample(time) | Self::Empty(time) => *time,
            Self::Last(range) => *range.end(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::Files;
    use crate::plot::samples::nearest;
    use crate::plot::tests::{file, name, seconds, signals, three_rates};

    const NAMES: [&str; 3] = ["slow", "middle", "fast"];

    fn values(reading: &Reading<'_>) -> [Option<f64>; 3] {
        NAMES.map(|own| match reading.value(&name(own)) {
            Some(Value::Float(value)) => Some((f64::from(value) * 1e6).round() / 1e6),
            _ => None,
        })
    }

    /// Returns the values with the pointer at a time.
    fn at(files: &Files, time: f64) -> [Option<f64>; 3] {
        let samples = files.histories();
        let sources = samples.shown(&signals(&NAMES));
        let sample = nearest(&sources, seconds(time)).expect("time has a sample");
        let moment = Moment::Sample(sample);
        values(&Reading {
            samples,
            behind: None,
            moment,
        })
    }

    #[test]
    fn each_value_is_of_the_nearest_run_of_its_schedule() {
        let files = three_rates();
        assert_eq!(at(&files, 0.5), [0.499875, 0.499875, 0.5].map(Some));
        assert_eq!(at(&files, 0.502), [0.503875, 0.501875, 0.502].map(Some));
        // The slow schedule begins later and ends before the fast one.
        assert_eq!(at(&files, 0.0), [0.003875, 0.000375, 0.0].map(Some));
        assert_eq!(at(&files, 0.999_875), [0.999875; 3].map(Some));
    }

    #[test]
    fn a_schedule_that_has_ended_has_no_value() {
        let files = vec![
            file("slow", [0, 4000], &[0, 1, 2], |time| time),
            file("fast", [0, 125], &(0..200).collect::<Vec<_>>(), |time| time),
        ];
        let files = Files::new(files).expect("there are files");
        assert_eq!(at(&files, 0.012), [Some(0.008), None, Some(0.012)]);
        assert_eq!(at(&files, 0.02), [None, None, Some(0.02)]);
        // Without the pointer, each has its last one in view.
        let last = Reading {
            samples: files.histories(),
            behind: None,
            moment: Moment::Last(seconds(0.0)..=seconds(0.02)),
        };
        assert_eq!(values(&last), [Some(0.008), None, Some(0.02)]);
    }

    #[test]
    fn the_run_before_has_the_time_of_the_present_sample() {
        let count = |count: u32| (0..count).collect::<Vec<_>>();
        let present = Files::from(file("slow", [0, 4000], &count(5), |time| time));
        let before = file("slow", [0, 4000], &count(9), |time| -time);
        let behind = Behind::new(before.into(), vec![name("slow")], true);
        let mut behind = behind.expect("a channel is comparable");
        let before = |behind: &Behind, moment| {
            let reading = Reading {
                samples: present.histories(),
                behind: Some(behind),
                moment,
            };
            match reading.before(&name("slow")) {
                Some(Value::Float(value)) => Some((f64::from(value) * 1e6).round() / 1e6),
                _ => None,
            }
        };
        let at = |time| Moment::Sample(seconds(time));
        assert_eq!(before(&behind, at(0.008)), Some(-0.008));
        // The present run has ended there.
        let empty = Moment::Empty(seconds(0.028));
        assert_eq!(before(&behind, empty), Some(-0.028));
        behind.show(false);
        assert_eq!(before(&behind, at(0.008)), None);
    }
}
