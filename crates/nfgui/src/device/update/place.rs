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

//! Names of the backup files.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Characters of a board name in the name of a file. File systems take 255 bytes for a name.
const LONGEST: usize = 60;
/// Characters of a build ID in the name of a file.
const BUILD: usize = 12;

pub fn directory_error(path: &Path, error: &io::Error) -> String {
    format!("[io error]: Cannot create {}: {error}", path.display())
}

/// Returns a path in a directory that no file has.
pub fn free_path(directory: &Path, board: &str, build: &str, now: SystemTime) -> PathBuf {
    let name = file_name(board, build, now);
    let mut path = directory.join(format!("{name}.nfbackup"));
    let mut number = 2;
    // A symbolic link without a target counts as a file.
    while path.symlink_metadata().is_ok() {
        path = directory.join(format!("{name}-{number}.nfbackup"));
        number += 1;
    }
    path
}

/// Returns the name without its suffix. The start keeps it apart from the device names of
/// Windows, such as `CON`.
fn file_name(board: &str, build: &str, now: SystemTime) -> String {
    let safe = |text: &str, length| -> String {
        let chars = text.chars().take(length);
        chars
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    format!(
        "nodeflight-{}-{}-{}",
        safe(board, LONGEST),
        safe(build, BUILD),
        utc(now)
    )
}

/// Returns the time in UTC as `20261230T101500Z`. A colon is not allowed on Windows.
fn utc(time: SystemTime) -> String {
    // A clock before 1970 is not set.
    let seconds = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = seconds.as_secs();
    let (mut days, rest) = (seconds / 86_400, seconds % 86_400);
    let is_leap =
        |year: u64| year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
    let mut year = 1970;
    loop {
        let length = if is_leap(year) { 366 } else { 365 };
        if days < length {
            break;
        }
        days -= length;
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!(
        "{year:04}{month:02}{:02}T{hour:02}{minute:02}{second:02}Z",
        days + 1
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn times_are_in_utc() {
        for (seconds, expected) in [
            (0, "19700101T000000Z"),
            (951_782_399, "20000228T235959Z"),
            (951_782_400, "20000229T000000Z"),
            (1_709_251_200, "20240301T000000Z"),
            (1_798_675_199, "20261230T235959Z"),
            (1_798_761_599, "20261231T235959Z"),
            (1_798_761_600, "20270101T000000Z"),
        ] {
            assert_eq!(utc(at(seconds)), expected);
        }
        assert_eq!(utc(UNIX_EPOCH - Duration::from_secs(1)), "19700101T000000Z");
    }

    #[test]
    fn a_name_is_safe_for_every_board() {
        let build = "1b477265ed75637bcef5";
        assert_eq!(
            file_name("NUCLEO-F746ZG test bed", build, at(0)),
            "nodeflight-NUCLEO_F746ZG_test_bed-1b477265ed75-19700101T000000Z"
        );
        for board in ["../../etc", "a\\b:c*?\"<>|", "CON", "", "é\n\0", "x. "] {
            let name = file_name(board, build, at(0));
            let is_safe = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
            assert!(name.chars().all(is_safe), "{name}");
        }
        assert!(file_name(&"é".repeat(999), build, at(0)).len() < 120);
    }

    #[test]
    fn an_existing_name_is_not_taken() {
        let directory = tempfile::tempdir().expect("directory is new");
        let path = || free_path(directory.path(), "a", "b", at(0));
        let first = path();
        std::fs::write(&first, "").expect("file is written");
        let second = path();
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("nodeflight-a-b-19700101T000000Z-2.nfbackup")
        );
        std::fs::write(&second, "").expect("file is written");
        assert!(![first, second].contains(&path()));
    }
}
