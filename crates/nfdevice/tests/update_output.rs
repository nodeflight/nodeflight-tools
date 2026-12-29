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

//! `nfdevice update` with an output that fails at every single line.

mod common;

use std::ffi::OsString;
use std::io::{self, Write};

use common::board::{Board, Build, directories};
use nf_dfu::simulator::Presence;

/// Output that takes a number of lines, such as a pipe that is closed.
struct Limited {
    text: Vec<u8>,
    lines: usize,
}

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.text.iter().filter(|&&byte| byte == b'\n').count();
        if written >= self.lines {
            return Err(io::Error::other("closed"));
        }
        self.text.extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs an update whose output takes `lines` lines, and returns the board, the
/// exit code and both outputs.
fn update(old: &Build, new: &Build, lines: usize) -> (Board, u8, String, String) {
    let [deployment, backups] = directories("update_output", ["deployment", "backups"]);
    let deployment = new.write(&deployment);
    let board = Board::new(old);
    board.know(new);
    let backup = backups.join("old.nfbackup").to_str().unwrap().to_owned();
    let words = ["nfdevice", "--port", "usb0", "update", "--int"];
    let words = [&words[..], &[&deployment, "--backup", &backup]].concat();
    let text = Vec::new();
    let (mut out, mut err) = (Limited { text, lines }, Vec::new());
    let words = words.into_iter().map(OsString::from);
    let code = nfdevice::run(words, &board, &mut out, &mut err);
    let [out, err] = [out.text, err].map(|text| String::from_utf8(text).unwrap());
    (board, code, out, err)
}

#[test]
fn a_failing_output_stops_the_update_outside_of_the_write() {
    let (mut old, mut new) = (Build::new(b'a'), Build::new(b'b'));
    old.shrink();
    new.shrink();
    let (_, code, whole, _) = update(&old, &new, usize::MAX);
    assert_eq!(code, 0);
    for (index, line) in whole.lines().enumerate() {
        let (board, code, out, err) = update(&old, &new, index);
        assert_eq!(code, 2, "{line}");
        assert_eq!(out.lines().count(), index);
        let state = match line.split(": ").next().unwrap() {
            "target" | "board" | "build" => "device: not changed, firmware runs\n",
            "boot loader" => "device: flash not changed, boot loader runs\n",
            _ if line == "flash: verified" => "device: flash complete, boot loader runs\n",
            "flash" | "backup" => "device: flash not changed, old firmware started\n",
            "load" | "updated" => "device: flash complete, firmware started\n",
            _ => panic!("unknown line {line}"),
        };
        let expected = format!("[io error]: Cannot write output: closed\n{state}");
        assert!(err.contains(&expected), "{line}: {err}");
        let is_new = state.contains("complete");
        let flash = if is_new { new.flash() } else { old.flash() };
        assert!(board.flash() == flash, "{line}");
        if board.boot_loader_requests() > 0 {
            let is_loader = state.contains("boot loader runs");
            let presence = board.dfu().presence();
            assert_eq!(presence == Presence::Attached, is_loader, "{line}");
        }
    }
}
