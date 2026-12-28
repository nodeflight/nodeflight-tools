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

//! Default place of the backup of `nfdevice update`. A program of its own with one
//! test, since the current directory belongs to the whole process.

mod common;

use std::fs;

use common::board::{Board, Build, directories};
use nf_dfu::simulator::Presence;

#[test]
fn the_default_place_is_the_current_directory() {
    let (old, new) = (Build::new(b'a'), Build::new(b'b'));
    let [deployment, current] = directories("update_backup", ["deployment", "current"]);
    let deployment = new.write(&deployment);
    std::env::set_current_dir(&current).unwrap();
    let files = || -> Vec<String> {
        let entries = fs::read_dir(&current).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    };

    Board::new(&old).know(&new).run(&[&deployment]).expect(0);
    let [name] = &files()[..] else {
        panic!("one backup, found {:?}", files());
    };
    let digest = name.strip_prefix("nodeflight-stm32f746xg-").unwrap();
    assert_eq!(digest.strip_suffix(".nfbackup").unwrap().len(), 12);
    let backup = fs::read(name).unwrap();
    assert!(backup.ends_with(&old.flash()));

    // The same content is there already.
    Board::new(&old).know(&new).run(&[&deployment]).expect(0);
    assert_eq!(files().len(), 1);

    // Another content under the name is never replaced.
    fs::write(name, "other").unwrap();
    let board = Board::new(&old);
    let output = board.run(&[&deployment]).expect(2);
    assert!(
        output.err.contains("[output error]: Existing file "),
        "{}",
        output.err
    );
    assert_eq!(fs::read(name).unwrap(), b"other");
    assert!(board.flash() == old.flash());
    assert!(matches!(board.dfu().presence(), Presence::Left(_)));
}
