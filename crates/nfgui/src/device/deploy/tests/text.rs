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

//! Texts about what a device has after a failure.

use nf_device::deploy::{Content, Known, KnownFile, LastFile, Running, Step, Unreachable};
use nfcp::file::DevicePath;
use nfcp::identity::{Digest, LoadEnd};

use super::*;
use crate::device::deploy::text::left;

fn path(name: &str) -> DevicePath {
    DevicePath::new(format!("/ext/nf/{name}")).expect("path is valid")
}

fn texts(left: &Left) -> Vec<String> {
    super::super::text::left(left)
        .into_iter()
        .map(|line| line.text)
        .collect()
}

#[test]
fn an_answering_device_tells_its_files_and_configuration() {
    let file = |name: &str, content, temporary| KnownFile {
        path: path(name),
        content,
        temporary,
    };
    let config_digest = Digest([0x5a; 32]);
    let known = Known {
        files: vec![
            file("main.nfman", Content::Kept, None),
            file("vars.nfnet", Content::New, None),
            file("bench.nfnet", Content::Old, Some(path("bench.tmp"))),
            file("main.nfnet", Content::Missing, None),
        ],
        restarted: false,
        configuration: Running::Other {
            config_digest,
            end: LoadEnd::Complete,
        },
    };
    let configuration = format!("Runs other configuration {config_digest}, load complete");
    let expected = [
        "The device has now:",
        "Mixture of old and new files, loaded at every restart",
        "Not restarted",
        configuration.as_str(),
        "/ext/nf/main.nfman: unchanged",
        "/ext/nf/vars.nfnet: new",
        "/ext/nf/bench.nfnet: old",
        "/ext/nf/main.nfnet: missing",
        "/ext/nf/bench.tmp: temporary file left",
    ];
    assert_eq!(texts(&Left::Known(known)), expected);
}

#[test]
fn a_device_out_of_reach_can_have_restarted() {
    let last = Unreachable {
        error: nfcp::Error::LinkLost,
        files: vec![
            LastFile {
                path: path("main.nfman"),
                temporary: path("main.new"),
                step: Step::Current,
            },
            LastFile {
                path: path("vars.nfnet"),
                temporary: path("vars.tmp"),
                step: Step::Renamed,
            },
            LastFile {
                path: path("bench.nfnet"),
                temporary: path("bench.tmp"),
                step: Step::Renaming,
            },
        ],
        restart_possibly_requested: true,
    };
    let texts = texts(&Left::Unreachable(last));
    let expected = [
        "Device out of reach. State before the failure:",
        "Mixture of old and new files possible",
        "Restart possibly requested, end unknown",
        "/ext/nf/main.nfman: unchanged",
        "/ext/nf/vars.nfnet: new",
        "/ext/nf/bench.nfnet: unknown",
        "/ext/nf/bench.tmp: temporary file possibly left",
    ];
    assert_eq!(texts[1..], expected);
    assert_eq!(left(&Left::Unchanged).len(), 1);
}
