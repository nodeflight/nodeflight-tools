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

//! Summary of several scenarios, as text and as JSON.
//!
//! The reason of an error is not in it, since it can have a path of the machine.

use std::fmt::Write;

use serde::{Serialize, Serializer};

use crate::report::Verdict;

/// Version of the JSON form.
const VERSION: u32 = 1;

/// Result of a scenario or of all of them; the last one counts most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScenarioResult {
    Checked(Verdict),
    Error,
}

impl ScenarioResult {
    fn as_str(self) -> &'static str {
        match self {
            Self::Checked(verdict) => verdict.as_str(),
            Self::Error => "error",
        }
    }
}

impl Serialize for ScenarioResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// Scenario of a summary.
#[derive(Serialize)]
pub struct Entry<'a> {
    /// Name of its directory, which is there without an error.
    pub name: &'a str,
    /// File name.
    pub scenario: String,
    pub result: ScenarioResult,
}

/// Results of scenarios, in the order of the arguments: at least one.
pub struct Summary<'a>(pub Vec<Entry<'a>>);

#[derive(Serialize)]
struct Document<'a> {
    version: u32,
    result: ScenarioResult,
    scenarios: &'a [Entry<'a>],
}

impl Summary<'_> {
    pub fn result(&self) -> ScenarioResult {
        let results = self.0.iter().map(|entry| entry.result);
        results.max().expect("summary has a scenario")
    }

    pub fn to_text(&self) -> String {
        let counts = [
            ScenarioResult::Checked(Verdict::Passed),
            ScenarioResult::Checked(Verdict::Failed),
            ScenarioResult::Error,
        ]
        .map(|result| {
            let entries = self.0.iter().filter(|entry| entry.result == result);
            format!("{} {}", entries.count(), result.as_str())
        });
        let mut text = format!("summary: {}\n", counts.join(", "));
        for Entry { name, result, .. } in &self.0 {
            writeln!(text, "  {name}: {}", result.as_str()).expect("text takes every character");
        }
        text
    }

    pub fn to_json(&self) -> String {
        let document = Document {
            version: VERSION,
            result: self.result(),
            scenarios: &self.0,
        };
        let text = serde_json::to_string_pretty(&document);
        text.expect("document has text as keys") + "\n"
    }
}
