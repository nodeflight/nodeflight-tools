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

//! Catalog index, `.nfcat`.

use nf_kdl::Node;

use crate::netlist::Version;
use crate::schema::types::{BuildId, Commit, CommitTime, Word};
use crate::schema::{Build, Model, Schema, View, tables};

/// Firmware build that a catalog comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub deployment: Word,
    /// Name of the chip.
    pub target: Word,
    /// Newest version of a `begin` line that the firmware accepts.
    pub format: Version,
    /// As the firmware reports it.
    pub commit: Commit,
    /// `None` for firmware that does not record it, or that was built without git.
    pub time: Option<CommitTime>,
    pub build_id: BuildId,
}

impl Model for Index {
    const SCHEMA: &'static Schema = &tables::CATALOG;

    fn read(file: &View<'_>) -> Option<Self> {
        let firmware = file.child("firmware")?;
        Some(Self {
            deployment: file.child_argument("deployment")?.value,
            target: file.child_argument("target")?.value,
            format: file.child_argument("format")?.value,
            commit: firmware.property("commit")?.value,
            time: firmware.property("date").map(|time| time.value),
            build_id: firmware.property("build-id")?.value,
        })
    }

    fn write(&self) -> Vec<Node> {
        vec![
            Node::build("deployment").argument(&self.deployment),
            Node::build("target").argument(&self.target),
            Node::build("format").argument(&self.format),
            Node::build("firmware")
                .with("commit", &self.commit)
                .with_optional("date", self.time.as_ref())
                .with("build-id", &self.build_id),
        ]
    }
}
