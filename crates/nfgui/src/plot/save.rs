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

//! Visible samples as records.

use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use nf_device::local;
use nf_record::WriteError;
use nf_trace::{History, Run};

use super::samples::{Histories, runs_in};
use super::view::Range;

/// Suffix of the files.
const SUFFIX: &str = "nfrec";

/// Part of the samples of a plot to save. It shares the samples, so that a thread can write them while the
/// plot goes on.
#[derive(Debug, Clone)]
pub struct Excerpt {
    histories: Vec<History>,
    range: Range,
}

/// Reason why a record is not written. `Display` names no path, as the window shows messages
/// to AI clients too.
#[derive(Debug)]
pub enum SaveError {
    /// One of several files exists, by its number.
    Exists(usize),
    Io(io::Error),
    Record(WriteError),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exists(number) => {
                write!(
                    f,
                    "[file error]: Cannot write record, file -{number} exists"
                )
            }
            Self::Io(error) => write!(f, "[io error]: Cannot write record, {}", error.kind()),
            Self::Record(error) => error.fmt(f),
        }
    }
}

impl Error for SaveError {}

impl Excerpt {
    /// Returns the samples in `range`; `None` when there are none.
    pub fn new<'a>(samples: impl Into<Histories<'a>>, range: Range) -> Option<Self> {
        let samples = samples.into();
        (count(samples, &range) > 0).then(|| Self {
            histories: samples.iter().cloned().collect(),
            range,
        })
    }

    /// Writes one record per run. A single one goes to `path` and replaces a file there, since
    /// the dialog asks before. Several have the names `<stem>-1.nfrec` and up, for which no
    /// dialog has asked, so none of them may exist. An error leaves no new file. Returns the
    /// paths of the files.
    pub fn save(&self, path: &Path) -> Result<Vec<PathBuf>, SaveError> {
        let runs: Vec<&Run> = runs_in(self.histories.iter(), &self.range).collect();
        if let [run] = runs[..] {
            local::write(path, &self.record(run)?).map_err(SaveError::Io)?;
            return Ok(vec![path.to_owned()]);
        }
        let paths: Vec<_> = (1..=runs.len()).map(|n| numbered(path, n)).collect();
        for (number, path) in (1..).zip(&paths) {
            if path.symlink_metadata().is_ok() {
                return Err(SaveError::Exists(number));
            }
        }
        for (index, (run, path)) in runs.into_iter().zip(&paths).enumerate() {
            let written = self.record(run).and_then(|bytes| {
                local::create(path, &bytes).map_err(|error| match error.kind() {
                    io::ErrorKind::AlreadyExists => SaveError::Exists(index + 1),
                    _ => SaveError::Io(error),
                })
            });
            if let Err(error) = written {
                for path in &paths[..index] {
                    // The first error is the one to report.
                    let _ = fs::remove_file(path);
                }
                return Err(error);
            }
        }
        Ok(paths)
    }

    fn record(&self, run: &Run) -> Result<Vec<u8>, SaveError> {
        let mut bytes = Vec::new();
        run.write(self.range.clone(), &mut bytes)
            .map_err(SaveError::Record)?;
        Ok(bytes)
    }
}

/// Returns the number of files for the samples in `range`.
pub fn count(samples: Histories<'_>, range: &Range) -> usize {
    runs_in(samples.iter(), range).count()
}

fn numbered(path: &Path, number: usize) -> PathBuf {
    let stem = match path.extension() {
        Some(suffix) if suffix == SUFFIX => path.file_stem(),
        _ => path.file_name(),
    };
    let mut name = OsString::from(stem.unwrap_or_default());
    name.push(format!("-{number}.{SUFFIX}"));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::BufReader;

    use nf_record::Reader;

    use super::*;
    use crate::plot::tests::{header, live, sample, seconds, three_rates};

    /// Returns the numbers of the samples of a record.
    fn numbers(path: &Path) -> Vec<u32> {
        let file = File::open(path).expect("file is there");
        let reader = Reader::new(BufReader::new(file)).expect("file is a record");
        let samples = reader.map(|sample| sample.expect("sample is valid").number);
        samples.collect()
    }

    fn files(directory: &Path) -> usize {
        fs::read_dir(directory).expect("directory exists").count()
    }

    /// Returns a history with a run from 0 to 1 s and one from 2 s to 2.05 s.
    fn two_runs() -> History {
        let mut live = live(1.0);
        live.begin(header(), seconds(2.0));
        for number in 0..6 {
            let time = f64::from(number) / 100.0;
            live.push(&sample(time)).expect("sample fits");
        }
        live.history().clone()
    }

    #[test]
    fn one_run_goes_to_the_chosen_path() {
        let directory = tempfile::tempdir().expect("directory is new");
        let path = directory.path().join("log.nfrec");
        fs::write(&path, "old").expect("directory is writable");
        let history = two_runs();
        let excerpt = Excerpt::new(&history, seconds(0.5)..=seconds(0.55)).expect("has samples");
        assert_eq!(
            excerpt.save(&path).expect("path is writable"),
            std::slice::from_ref(&path)
        );
        assert_eq!(numbers(&path), (50..=55).collect::<Vec<_>>());
        assert_eq!(files(directory.path()), 1);
        assert!(Excerpt::new(&history, seconds(1.2)..=seconds(1.8)).is_none());
    }

    #[test]
    fn several_runs_get_numbered_files() {
        let directory = tempfile::tempdir().expect("directory is new");
        let path = directory.path().join("log.nfrec");
        let excerpt = Excerpt::new(&two_runs(), seconds(0.98)..=seconds(3.0)).expect("has samples");
        let paths = excerpt.save(&path).expect("directory is writable");
        let expected = ["log-1.nfrec", "log-2.nfrec"].map(|name| directory.path().join(name));
        assert_eq!(paths, expected);
        assert_eq!(numbers(&paths[0]), [98, 99, 100]);
        assert_eq!(numbers(&paths[1]), [0, 1, 2, 3, 4, 5]);

        // The second one exists: neither it nor the first one changes.
        fs::remove_file(&paths[0]).expect("file is removable");
        let error = excerpt.save(&path).unwrap_err();
        assert_eq!(
            error.to_string(),
            "[file error]: Cannot write record, file -2 exists"
        );
        assert_eq!(files(directory.path()), 1);
    }

    #[test]
    fn each_schedule_gets_a_file() {
        let directory = tempfile::tempdir().expect("directory is new");
        let path = directory.path().join("log.nfrec");
        let files = three_rates();
        let excerpt = Excerpt::new(files.histories(), seconds(0.5)..=seconds(0.501));
        let paths = excerpt.expect("has samples").save(&path);
        let paths = paths.expect("directory is writable");
        // The slow schedule has no run in view.
        assert_eq!(paths.len(), 2);
        assert_eq!(numbers(&paths[0]), [1000, 1001]);
        assert_eq!(numbers(&paths[1]), (4000..=4008).collect::<Vec<_>>());
    }

    #[test]
    fn an_error_leaves_no_file() {
        let directory = tempfile::tempdir().expect("directory is new");
        let excerpt = Excerpt::new(&two_runs(), seconds(0.0)..=seconds(3.0)).expect("has samples");
        let error = excerpt
            .save(&directory.path().join("none/log.nfrec"))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "[io error]: Cannot write record, entity not found"
        );
        assert_eq!(files(directory.path()), 0);
    }

    #[test]
    fn a_name_keeps_another_suffix() {
        let name = |path: &str| numbered(Path::new(path), 3);
        assert_eq!(name("a/log.nfrec"), Path::new("a/log-3.nfrec"));
        assert_eq!(name("a/log.old"), Path::new("a/log.old-3.nfrec"));
    }
}
