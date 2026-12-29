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

//! Arrangement of the panels as the state directory keeps it.

use std::num::NonZeroU16;

use serde::{Deserialize, Serialize};

use crate::dock::PanelKind;

/// Places of the graphs and of the open panels, for every size of the window.
///
/// The graphs are there once, no panel is there twice, and a row or a column has two parts at
/// least. These rules bound the depth and the size as well.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Part")]
pub struct Arrangement(Part);

/// Rectangle of the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Graphs,
    Tabs(PanelTabs),
    /// Parts from the left to the right.
    Row(Vec<Cell>),
    /// Parts from the top to the bottom.
    Column(Vec<Cell>),
}

/// Panels at the same place, of which one is visible.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelTabs {
    pub before: Vec<PanelKind>,
    pub active: PanelKind,
    pub after: Vec<PanelKind>,
}

/// Part of a row or a column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// Space in relation to the shares of the other cells.
    pub share: NonZeroU16,
    pub part: Part,
}

impl Arrangement {
    pub fn part(&self) -> &Part {
        &self.0
    }
}

impl From<Arrangement> for Part {
    fn from(arrangement: Arrangement) -> Self {
        arrangement.0
    }
}

impl TryFrom<Part> for Arrangement {
    type Error = &'static str;

    fn try_from(part: Part) -> Result<Self, Self::Error> {
        let mut found = Found::default();
        found.add(&part)?;
        if !found.has_graphs {
            return Err("[state error]: Missing graph area");
        }
        Ok(Self(part))
    }
}

/// What the parts of an arrangement have so far.
#[derive(Default)]
struct Found {
    has_graphs: bool,
    panels: Vec<PanelKind>,
}

impl Found {
    fn add(&mut self, part: &Part) -> Result<(), &'static str> {
        match part {
            Part::Graphs if self.has_graphs => return Err("[state error]: Duplicate graph area"),
            Part::Graphs => self.has_graphs = true,
            Part::Tabs(tabs) => {
                for kind in tabs.panels() {
                    if self.panels.contains(&kind) {
                        return Err("[state error]: Duplicate panel");
                    }
                    self.panels.push(kind);
                }
            }
            Part::Row(cells) | Part::Column(cells) => {
                if cells.len() < 2 {
                    return Err("[state error]: Missing parts of row or column");
                }
                for cell in cells {
                    self.add(&cell.part)?;
                }
            }
        }
        Ok(())
    }
}

impl PanelTabs {
    /// Returns the panels in the order of their tabs.
    pub fn panels(&self) -> impl Iterator<Item = PanelKind> {
        let before = self.before.iter().chain([&self.active]);
        before.chain(&self.after).copied()
    }
}
