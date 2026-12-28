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

//! Report of a run, as text and as JSON.
//!
//! It depends on the files of the scenario and on the firmware alone: it has no
//! date, no duration of the process and no path of the machine.

use std::fmt::{Display, Formatter, Result as FmtResult, Write};

use nf_core::compile::bench::{Bench, BenchSchedule, Delay, FrequencyOrigin};
use nf_core::compile::scenario::SchedulePriority;
use nf_core::model::{BoolLimit, FloatLimit, SignalReference};
use nf_sim::{
    BoolOutcome, Bounds, Change, ChangesOutcome, HoldsOutcome, Identity, MissingChange, Outcome,
    Point, SimulatedTime, bounds,
};
use serde::{Serialize, Serializer};

/// Version of the JSON form.
const VERSION: u32 = 1;

/// Result of a scenario.
pub struct Report<'a, 's> {
    /// File name of the scenario.
    pub scenario: String,
    pub duration: SimulatedTime,
    pub identity: &'a Identity,
    pub bench: &'a Bench<'s>,
    /// In the order of the scenario.
    pub checks: Vec<CheckedLimit<'s>>,
}

/// Limit of a signal with its result.
pub struct CheckedLimit<'s> {
    pub signal: &'s SignalReference,
    pub result: LimitResult<'s>,
}

/// Limit with its result, by the type of the signal.
pub enum LimitResult<'s> {
    Float {
        limit: &'s FloatLimit,
        outcome: Outcome,
    },
    Bool {
        limit: &'s BoolLimit,
        outcome: BoolOutcome,
    },
}

impl LimitResult<'_> {
    fn is_passed(&self) -> bool {
        match self {
            Self::Float { outcome, .. } => outcome.is_passed(),
            Self::Bool { outcome, .. } => outcome.is_passed(),
        }
    }

    /// Returns the node of the limit.
    fn limit(&self) -> &dyn Display {
        match self {
            Self::Float { limit, .. } => limit,
            Self::Bool { limit, .. } => limit,
        }
    }

    /// Returns the values that decide the result; `None` for a passed `holds`.
    fn details(&self) -> Option<String> {
        match self {
            Self::Float { limit, outcome } => Some(float_text(limit, *outcome)),
            Self::Bool { outcome, .. } => bool_text(outcome),
        }
    }

    fn to_json(&self) -> ResultJson {
        match self {
            Self::Float { limit, outcome } => {
                let Bounds { min, max } = bounds(limit);
                ResultJson::Float {
                    min: min.is_finite().then_some(min),
                    max: max.is_finite().then_some(max),
                    outcome: (*outcome).into(),
                }
            }
            Self::Bool { outcome, .. } => match outcome {
                BoolOutcome::Holds(outcome) => ResultJson::Holds((*outcome).into()),
                BoolOutcome::Changes(outcome) => ResultJson::Changes(outcome.into()),
            },
        }
    }
}

impl Report<'_, '_> {
    pub fn verdict(&self) -> Verdict {
        Verdict::of(self.checks.iter().all(|check| check.result.is_passed()))
    }

    /// Returns the replaced values of the schedules.
    fn overrides(&self) -> Vec<Override<'_>> {
        let schedules = self.bench.schedules.iter();
        schedules.flat_map(overrides).collect()
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        self.write_text(&mut text)
            .expect("text takes every character");
        text
    }

    fn write_text(&self, f: &mut String) -> FmtResult {
        writeln!(f, "{}: {}", self.scenario, self.verdict().as_str())?;
        writeln!(f, "duration {} s", self.duration.seconds())?;
        writeln!(f, "\nfirmware and configuration")?;
        writeln!(f, "  build ID {}", self.identity.build_id)?;
        writeln!(f, "  config digest {}", self.identity.config_digest)?;
        writeln!(f, "  parameter digest {}", self.identity.parameter_digest)?;
        writeln!(f, "\nschedules")?;
        for schedule in &self.bench.schedules {
            let (name, hertz) = (&schedule.name, schedule.clock.hertz());
            let priority = priority(schedule);
            writeln!(f, "  {name}: {hertz} Hz, priority {priority}")?;
        }
        let overrides = self.overrides();
        if !overrides.is_empty() {
            writeln!(f, "\noverrides")?;
        }
        for Override { schedule, item } in overrides {
            writeln!(f, "  {schedule}: {item}")?;
        }
        if !self.bench.inputs.is_empty() {
            writeln!(f, "\ninputs")?;
        }
        for input in &self.bench.inputs {
            let signal = &input.signal.value;
            writeln!(f, "  {signal}: schedule {}", input.schedule)?;
        }
        let delays = self.bench.delays();
        if !delays.is_empty() {
            writeln!(f, "\ndelays")?;
        }
        for Delay { input, signal } in delays {
            writeln!(f, "  {input}: reads {signal} of the previous run")?;
        }
        writeln!(f, "\nrecords")?;
        for output in &self.bench.outputs {
            let (signal, channel) = (output.signal, &output.channel);
            write!(f, "  {signal}: {}", record_name(&output.schedule))?;
            if *channel == **signal {
                writeln!(f)?;
            } else {
                writeln!(f, ", channel {channel}")?;
            }
        }
        if !self.checks.is_empty() {
            writeln!(f, "\nchecks")?;
        }
        for check in &self.checks {
            let verdict = Verdict::of(check.result.is_passed()).as_str();
            writeln!(f, "  {}: {verdict}, {}", check.signal, check.result.limit())?;
            if let Some(details) = check.result.details() {
                writeln!(f, "    {details}")?;
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        let schedules = self.bench.schedules.iter().map(|schedule| ScheduleJson {
            name: &schedule.name,
            frequency: schedule.clock.hertz(),
            priority: priority(schedule),
        });
        let inputs = self.bench.inputs.iter().map(|input| InputJson {
            signal: &input.signal.value,
            schedule: &input.schedule,
            channel: &input.channel,
        });
        let delays = self.bench.delays().into_iter();
        let delays = delays.map(|Delay { input, signal }| DelayJson { input, signal });
        let records = self.bench.outputs.iter().map(|output| RecordJson {
            signal: output.signal,
            file: record_name(&output.schedule),
            channel: &output.channel,
        });
        let checks = self.checks.iter().map(|check| CheckJson {
            signal: check.signal,
            limit: check.result.limit().to_string(),
            result: check.result.to_json(),
        });
        let document = Document {
            version: VERSION,
            scenario: &self.scenario,
            result: self.verdict(),
            duration: self.duration.seconds(),
            build_id: self.identity.build_id.to_string(),
            config_digest: self.identity.config_digest.to_string(),
            parameter_digest: self.identity.parameter_digest.to_string(),
            schedules: schedules.collect(),
            overrides: self.overrides(),
            inputs: inputs.collect(),
            delays: delays.collect(),
            records: records.collect(),
            checks: checks.collect(),
        };
        let text = serde_json::to_string_pretty(&document);
        text.expect("document has text as keys") + "\n"
    }
}

/// Returns the name of the record that the firmware writes for a schedule.
fn record_name(schedule: &str) -> String {
    format!("{schedule}.nfrec")
}

fn priority(schedule: &BenchSchedule) -> u8 {
    match schedule.priority {
        SchedulePriority::Project(value) | SchedulePriority::Scenario(value) => value,
        SchedulePriority::Override { scenario, .. } => scenario,
    }
}

/// Value of a schedule in the project that the scenario replaces.
#[derive(Serialize)]
struct Override<'a> {
    schedule: &'a str,
    #[serde(flatten)]
    item: OverrideItem,
}

#[derive(Serialize)]
#[serde(tag = "item", rename_all = "lowercase")]
enum OverrideItem {
    /// In Hz.
    Frequency {
        scenario: f64,
        /// `None` when the source in the project does not tell its rate.
        project: Option<f64>,
    },
    Priority {
        scenario: u8,
        project: u8,
    },
}

impl Display for OverrideItem {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Frequency {
                scenario,
                project: Some(project),
            } => write!(f, "frequency {scenario} Hz in place of {project} Hz"),
            Self::Frequency {
                scenario,
                project: None,
            } => write!(f, "frequency {scenario} Hz in place of unknown rate"),
            Self::Priority { scenario, project } => {
                write!(f, "priority {scenario} in place of {project}")
            }
        }
    }
}

fn overrides(schedule: &BenchSchedule) -> impl Iterator<Item = Override<'_>> {
    let frequency = match schedule.frequency {
        FrequencyOrigin::Override { project } => Some(OverrideItem::Frequency {
            scenario: schedule.clock.hertz(),
            project,
        }),
        FrequencyOrigin::Project | FrequencyOrigin::Scenario => None,
    };
    let priority = match schedule.priority {
        SchedulePriority::Override { scenario, project } => {
            Some(OverrideItem::Priority { scenario, project })
        }
        SchedulePriority::Project(_) | SchedulePriority::Scenario(_) => None,
    };
    let items = frequency.into_iter().chain(priority);
    items.map(|item| Override {
        schedule: &schedule.name,
        item,
    })
}

/// Returns a time in seconds.
fn seconds(time_us: u64) -> f64 {
    time_us as f64 / 1e6
}

fn float_text(limit: &FloatLimit, outcome: Outcome) -> String {
    let bounds = bounds_text(bounds(limit));
    match outcome {
        Outcome::Passed { worst } => format!("worst {}, {bounds}", point_text(worst)),
        Outcome::Failed { first, worst } => {
            let (first, worst) = (point_text(first), point_text(worst));
            format!("first {first}, worst {worst}, {bounds}")
        }
        Outcome::NotFinite { first } => format!("not finite: {}", point_text(first)),
    }
}

fn bool_text(outcome: &BoolOutcome) -> Option<String> {
    Some(match outcome {
        BoolOutcome::Holds(HoldsOutcome::Passed) => return None,
        BoolOutcome::Holds(HoldsOutcome::Failed { first }) => {
            format!("first {}", change_text(*first))
        }
        BoolOutcome::Changes(ChangesOutcome::Passed { changes }) => {
            let changes: Vec<_> = changes.iter().copied().map(change_text).collect();
            format!("changes: {}", changes.join(", "))
        }
        BoolOutcome::Changes(ChangesOutcome::Unexpected(change)) => {
            format!("first difference: unexpected {}", change_text(*change))
        }
        BoolOutcome::Changes(ChangesOutcome::Missing(missing)) => {
            let MissingChange {
                value,
                start_us,
                end_us,
            } = *missing;
            let start = seconds(start_us);
            if start_us == end_us {
                format!("first difference: missing {value} at {start} s")
            } else {
                let end = seconds(end_us);
                format!("first difference: missing {value} from {start} s to {end} s")
            }
        }
    })
}

fn change_text(change: Change) -> String {
    format!("{} at {} s", change.value, seconds(change.time_us))
}

fn point_text(point: Point) -> String {
    format!("{:?} at {} s", point.value, seconds(point.time_us))
}

fn bounds_text(Bounds { min, max }: Bounds) -> String {
    match (min.is_finite(), max.is_finite()) {
        (true, true) => format!("bounds {min:?} to {max:?}"),
        (true, false) => format!("bound {min:?} below"),
        (false, true) => format!("bound {max:?} above"),
        (false, false) => "no bound".to_owned(),
    }
}

/// Result of a limit or a scenario; the last one counts most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Passed,
    Failed,
}

impl Verdict {
    fn of(is_passed: bool) -> Self {
        if is_passed {
            Self::Passed
        } else {
            Self::Failed
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Serialize)]
struct Document<'a> {
    version: u32,
    scenario: &'a str,
    result: Verdict,
    duration: f64,
    build_id: String,
    config_digest: String,
    parameter_digest: String,
    schedules: Vec<ScheduleJson<'a>>,
    overrides: Vec<Override<'a>>,
    inputs: Vec<InputJson<'a>>,
    delays: Vec<DelayJson>,
    records: Vec<RecordJson<'a>>,
    checks: Vec<CheckJson<'a>>,
}

#[derive(Serialize)]
struct ScheduleJson<'a> {
    name: &'a str,
    frequency: f64,
    priority: u8,
}

#[derive(Serialize)]
struct InputJson<'a> {
    signal: &'a str,
    schedule: &'a str,
    channel: &'a str,
}

#[derive(Serialize)]
struct DelayJson {
    input: String,
    signal: String,
}

#[derive(Serialize)]
struct RecordJson<'a> {
    signal: &'a str,
    file: String,
    channel: &'a str,
}

#[derive(Serialize)]
struct CheckJson<'a> {
    signal: &'a str,
    limit: String,
    #[serde(flatten)]
    result: ResultJson,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ResultJson {
    Float {
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<f32>,
        #[serde(flatten)]
        outcome: OutcomeJson,
    },
    Holds(HoldsJson),
    Changes(ChangesJson),
}

#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum OutcomeJson {
    Passed { worst: PointJson },
    Failed { first: PointJson, worst: PointJson },
    NotFinite { first: PointJson },
}

impl From<Outcome> for OutcomeJson {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Passed { worst } => Self::Passed {
                worst: worst.into(),
            },
            Outcome::Failed { first, worst } => Self::Failed {
                first: first.into(),
                worst: worst.into(),
            },
            Outcome::NotFinite { first } => Self::NotFinite {
                first: first.into(),
            },
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum HoldsJson {
    Passed,
    Failed { first: ChangeJson },
}

impl From<HoldsOutcome> for HoldsJson {
    fn from(outcome: HoldsOutcome) -> Self {
        match outcome {
            HoldsOutcome::Passed => Self::Passed,
            HoldsOutcome::Failed { first } => Self::Failed {
                first: first.into(),
            },
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum ChangesJson {
    Passed { changes: Vec<ChangeJson> },
    Failed { first: DifferenceJson },
}

impl From<&ChangesOutcome> for ChangesJson {
    fn from(outcome: &ChangesOutcome) -> Self {
        let first = match outcome {
            ChangesOutcome::Passed { changes } => {
                let changes = changes.iter().copied().map(ChangeJson::from);
                return Self::Passed {
                    changes: changes.collect(),
                };
            }
            ChangesOutcome::Unexpected(change) => DifferenceJson::Unexpected((*change).into()),
            ChangesOutcome::Missing(missing) => DifferenceJson::Missing {
                from: seconds(missing.start_us),
                until: seconds(missing.end_us),
                value: missing.value,
            },
        };
        Self::Failed { first }
    }
}

/// First difference between the changes of a signal and those of its limit.
#[derive(Serialize)]
#[serde(tag = "difference", rename_all = "snake_case")]
enum DifferenceJson {
    Unexpected(ChangeJson),
    Missing {
        /// First time of the change in seconds.
        from: f64,
        /// Last time of the change in seconds.
        until: f64,
        value: bool,
    },
}

#[derive(Serialize)]
struct ChangeJson {
    /// In seconds.
    time: f64,
    value: bool,
}

impl From<Change> for ChangeJson {
    fn from(change: Change) -> Self {
        Self {
            time: seconds(change.time_us),
            value: change.value,
        }
    }
}

#[derive(Serialize)]
struct PointJson {
    /// In seconds.
    time: f64,
    #[serde(serialize_with = "serialize_value")]
    value: f32,
}

impl From<Point> for PointJson {
    fn from(point: Point) -> Self {
        Self {
            time: seconds(point.time_us),
            value: point.value,
        }
    }
}

/// Writes a number, or text for a value that JSON has no number for.
fn serialize_value<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    if value.is_finite() {
        serializer.serialize_f32(*value)
    } else {
        serializer.serialize_str(&format!("{value:?}"))
    }
}
