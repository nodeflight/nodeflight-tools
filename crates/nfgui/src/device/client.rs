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

//! What AI clients read of the device, from what the window has of it. Nothing here names the
//! chip or the port.

use std::collections::BTreeMap;

use nf_device::show;
use nf_mcp::{
    DeviceAnswer, DeviceError, DeviceParam, DeviceParams, DeviceQuestion, DeviceReport,
    DeviceState, DeviceValue, Heap, Micros, ScheduleReport,
};
use nfcp::param::{Value, ValueType};
use nfcp::state::{Schedule, Spans, Timing};

use super::worker::DeviceParameters;
use super::{Device, JobKind, Link};
use crate::document::Document;

impl Device {
    /// Answers a question of a client that the user lets read the device. The comparison
    /// follows `document`, as for the window.
    pub fn read(
        &mut self,
        question: DeviceQuestion,
        document: Option<&Document>,
    ) -> Result<DeviceAnswer, DeviceError> {
        match question {
            DeviceQuestion::State => Ok(DeviceAnswer::State(self.read_state(document))),
            DeviceQuestion::Params => {
                self.follow(document);
                self.read_params().map(DeviceAnswer::Params)
            }
            DeviceQuestion::Log(range) => match self.link {
                Link::Connected { .. } => Ok(DeviceAnswer::Log(self.log.read(range, self.runs))),
                _ => Err(DeviceError::Missing),
            },
        }
    }

    fn read_state(&mut self, document: Option<&Document>) -> DeviceState {
        match self.job() {
            Some(JobKind::Update) => return DeviceState::Update,
            Some(JobKind::Deployment) => return DeviceState::Deployment,
            None => {}
        }
        let verdict = self.verdict(document);
        let project = verdict.as_ref().map(|verdict| {
            // The reasons after the first line are about the project.
            let text = verdict.relation.text();
            let text = text.lines().next().unwrap_or_default();
            text.trim_end_matches(':').to_owned()
        });
        let board = match &self.link {
            Link::Disconnected(_) => return DeviceState::None,
            Link::Opening { .. } => return DeviceState::Connecting,
            Link::Working { kind, .. } => {
                return match kind {
                    JobKind::Update => DeviceState::Update,
                    JobKind::Deployment => DeviceState::Deployment,
                };
            }
            Link::Connected { board, .. } | Link::Lost { board, .. } => board,
        };
        let state = board.state();
        let report = DeviceReport {
            run: self.runs,
            age: (board.reading.at.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            target: state.target.clone(),
            build: state.identity.build_id.to_string(),
            load: show::load(&state.load),
            uptime: state.health.uptime.as_secs_f64(),
            reset: state.health.reset_cause.to_string(),
            restarts: board.run.restarts,
            heap: Heap {
                used: state.health.heap_used,
                size: state.health.heap_size,
            },
            project,
            other_firmware: verdict.is_some_and(|own| own.firmware.is_some()),
            schedule: state.schedules.iter().map(schedule).collect(),
        };
        match &self.link {
            Link::Lost { .. } => DeviceState::Lost(report),
            _ => DeviceState::Connected(report),
        }
    }

    fn read_params(&self) -> Result<DeviceParams, DeviceError> {
        let Link::Connected { contents, .. } = &self.link else {
            return Err(DeviceError::Missing);
        };
        let parameters = match &contents.values.parameters {
            DeviceParameters::Unknown => return Err(DeviceError::Unread),
            DeviceParameters::Refused(_) => return Err(DeviceError::Refused),
            DeviceParameters::Known(parameters) => parameters,
        };
        let matched = self.matched();
        let rows = matched.iter().flat_map(|matched| matched.rows());
        let project: BTreeMap<_, _> = rows.map(|row| (row.seen.name, row.project)).collect();
        let params = parameters.iter().map(|own| DeviceParam {
            name: own.name.to_string(),
            value_type: type_name(own.setting.value().value_type()),
            value: value(own.setting.value()),
            project: project.get(&own.name).copied().map(value),
        });
        Ok(DeviceParams {
            run: self.runs,
            compared: matched.is_some(),
            param: params.collect(),
        })
    }
}

pub(super) fn type_name(own: ValueType) -> &'static str {
    match own {
        ValueType::Float => "float",
        ValueType::Bool => "bool",
        ValueType::Int => "int",
    }
}

pub(super) fn value(own: Value) -> DeviceValue {
    match own {
        Value::Float(own) => DeviceValue::Float(own),
        Value::Bool(own) => DeviceValue::Bool(own),
        Value::Int(own) => DeviceValue::Int(own),
    }
}

fn schedule(own: &Schedule) -> ScheduleReport {
    let (runs, period, execution) = match own.timing {
        Timing::NotRun => (0, None, None),
        Timing::RunOnce { execution } => (1, None, Some(execution)),
        Timing::Running {
            runs,
            period,
            execution,
        } => (runs, Some(period), Some(execution)),
    };
    let micros = |spans: Spans| Micros {
        last: spans.last.as_micros() as u64,
        max: spans.max.as_micros() as u64,
    };
    ScheduleReport {
        name: own.name.clone(),
        runs,
        period_us: period.map(micros),
        execution_us: execution.map(micros),
    }
}
