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

//! Samples of the device for the plot of the project.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::time::Instant;

use nf_core::compile::Computed;
use nf_core::model::HierarchicalName;
use nf_device::signals::{Event, Selection, Started};
use nf_record::{BuildId, Channel, Channels, Digest, Header, Name, Period, Type, Value};
use nf_trace::{Cause, Gap, Sample};
use nfcp::client::{self, StreamSample};
use nfcp::identity::{Configuration, Identity};
use nfcp::monitor::Source;
use nfcp::param;

use super::NO_DEVICE;
use super::live::Barrier;
use super::worker::{News, Plotted, Run, Ticket};
use crate::document::Document;

/// What the panel wants to plot.
pub struct Wanted {
    /// Names of the sources, at least one.
    pub signals: Vec<String>,
    /// Largest rate in samples per second.
    pub rate: NonZeroU32,
}

/// Samples as they arrive.
pub enum Arrival {
    /// A run begins, whose first sample is of this time.
    Run {
        header: Header,
        start: Instant,
    },
    Samples(Vec<Sample>),
}

/// Stream of the device for the plot.
#[derive(Default)]
pub struct Plotting {
    state: State,
    /// Since the last [`take_arrivals`](Self::take_arrivals).
    arrivals: Vec<Arrival>,
}

#[derive(Default)]
enum State {
    /// The panel is closed, was not on the screen yet, or has no signals.
    #[default]
    Off,
    /// There are no samples, for this reason.
    Waiting(&'static str),
    Asked(Flow),
}

/// Signals that the thread has to stream.
struct Flow {
    /// Number of the request. News of another one can belong to other channels.
    ticket: Ticket,
    run: Run,
    selection: Selection,
    /// Signals without a value, with the reason of the device.
    refused: BTreeMap<String, String>,
    last: Last,
}

/// What the device has told last.
enum Last {
    Nothing,
    /// No run has begun, for this reason. Samples have no place.
    Obstacle(String),
    /// The stream has no first sample.
    Silent,
    /// A run has begun, which the samples belong to.
    Run {
        is_silent: bool,
    },
}

impl Plotting {
    /// Adapts the stream to the panel, the project and the device. Returns what the thread has to
    /// know: other signals, or `None` for the end of the stream. `next` gives the number of a
    /// request.
    pub(super) fn follow(
        &mut self,
        document: Option<&Document>,
        wanted: Option<Wanted>,
        run: Result<&Run, Barrier>,
        next: impl FnOnce() -> Ticket,
    ) -> Option<Option<Plotted>> {
        let Some(wanted) = wanted else {
            // The panel can have another project by now.
            self.arrivals.clear();
            return self.end(State::Off);
        };
        let found = run.and_then(|run| {
            let computed = document.and_then(Document::computed);
            Ok((run, computed.ok_or(Barrier::Checking)?))
        });
        let (run, computed) = match found {
            Ok(found) => found,
            // Most changes keep the signals, so the device goes on.
            Err(Barrier::Checking) => {
                if !matches!(self.state, State::Asked(_)) {
                    self.state = State::Waiting("Checking the project, samples follow");
                }
                return None;
            }
            Err(Barrier::Other(reason)) => return self.end(State::Waiting(reason)),
        };
        let selection = selection(computed, &wanted);
        if let State::Asked(flow) = &self.state
            && flow.run == *run
            && flow.selection == selection
        {
            return None;
        }
        let ticket = next();
        let plotted = Plotted {
            ticket,
            run: run.clone(),
            selection: selection.clone(),
        };
        self.state = State::Asked(Flow {
            ticket,
            run: run.clone(),
            selection,
            refused: BTreeMap::new(),
            last: Last::Nothing,
        });
        Some(Some(plotted))
    }

    fn end(&mut self, next: State) -> Option<Option<Plotted>> {
        let last = std::mem::replace(&mut self.state, next);
        matches!(last, State::Asked(_)).then_some(None)
    }

    /// Ends the samples of a run that is over, before the window follows the next one.
    pub(super) fn interrupt(&mut self) {
        if let State::Asked(_) = self.state {
            self.state = State::Waiting(NO_DEVICE);
        }
    }

    /// Takes news of the thread, unless they are about an earlier request. `identity` is the one
    /// of the device.
    pub(super) fn take(&mut self, ticket: Ticket, news: Result<News, String>, identity: &Identity) {
        let State::Asked(flow) = &mut self.state else {
            return;
        };
        if flow.ticket != ticket {
            return;
        }
        let News { events, at, clock } = match news {
            Ok(news) => news,
            Err(reason) => {
                flow.last = Last::Obstacle(reason);
                return;
            }
        };
        for event in events {
            match event {
                Event::Refused { source, failure } => {
                    let (source, reason) = (source.to_string(), failure.to_string());
                    flow.refused.insert(source, reason);
                }
                Event::Blocked(obstacle) => flow.last = Last::Obstacle(obstacle.to_string()),
                Event::Silent => {
                    flow.last = match flow.last {
                        Last::Run { .. } => Last::Run { is_silent: true },
                        _ => Last::Silent,
                    }
                }
                Event::Started(started) => {
                    let age = clock.saturating_sub(started.start);
                    let start = at.checked_sub(age).unwrap_or(at);
                    match header(started, identity) {
                        Some(header) => {
                            flow.last = Last::Run { is_silent: false };
                            self.arrivals.push(Arrival::Run { header, start });
                        }
                        None => {
                            let error = "[stream error]: Name of signal too long for record";
                            flow.last = Last::Obstacle(error.to_owned());
                        }
                    }
                }
                Event::Samples(samples) => {
                    let Last::Run { is_silent } = &mut flow.last else {
                        continue;
                    };
                    *is_silent = false;
                    let samples = samples.into_iter().map(sample).collect();
                    self.arrivals.push(Arrival::Samples(samples));
                }
            }
        }
    }

    pub(super) fn take_arrivals(&mut self) -> Vec<Arrival> {
        std::mem::take(&mut self.arrivals)
    }

    /// Returns why no samples arrive; `None` while they do, and when the panel wants none.
    pub fn reason(&self) -> Option<&str> {
        match &self.state {
            State::Off => None,
            State::Waiting(reason) => Some(reason),
            State::Asked(flow) => match &flow.last {
                Last::Nothing => Some("Waiting for the first samples"),
                Last::Run { is_silent: false } => None,
                Last::Silent | Last::Run { is_silent: true } => {
                    Some("No samples: the schedule of the signals does not run")
                }
                Last::Obstacle(reason) => Some(reason),
            },
        }
    }

    /// Returns the signals that the device has no value for, each with the reason.
    pub fn refused(&self) -> impl Iterator<Item = (&str, &str)> {
        let refused = match &self.state {
            State::Off | State::Waiting(_) => None,
            State::Asked(flow) => Some(flow.refused.iter()),
        };
        let refused = refused.into_iter().flatten();
        refused.map(|(source, reason)| (source.as_str(), reason.as_str()))
    }
}

/// Returns the sources of the signals with the schedules that compute them. A param has none.
pub(super) fn selection(computed: &Computed, wanted: &Wanted) -> Selection {
    let schedule = |name: &String| {
        let (block, _) = name.rsplit_once('.')?;
        let place = computed.places.get(&HierarchicalName::new(block)?)?;
        Some(place.schedule.to_string())
    };
    let own = wanted.signals.iter();
    let schedules: BTreeSet<String> = own.clone().filter_map(schedule).collect();
    Selection {
        schedules: schedules.into_iter().collect(),
        sources: own.filter_map(|name| Source::new(name).ok()).collect(),
        rate: wanted.rate,
    }
}

/// Returns the header of a record of the stream; `None` for a name that a record cannot have.
fn header(started: Started, identity: &Identity) -> Option<Header> {
    let channels = started.channels.iter().map(|own| {
        Some(Channel {
            name: Name::new(own.source.as_str())?,
            value_type: match own.value_type {
                param::ValueType::Float => Type::Float,
                param::ValueType::Bool => Type::Bool,
                param::ValueType::Int => Type::Int,
            },
        })
    });
    let channels = Channels::new(channels.collect::<Option<_>>()?).ok()?;
    let (config, parameters) = match &identity.configuration {
        Configuration::Loading => (None, None),
        Configuration::Loaded {
            config_digest,
            param_digest,
            ..
        } => (Some(config_digest), param_digest.as_ref()),
    };
    let period = started.period.map(|period| period.as_secs_f32());
    Some(Header {
        build_id: BuildId::new(identity.build_id.as_bytes()),
        config_digest: config.and_then(|digest| Digest::new(digest.0)),
        parameter_digest: parameters.and_then(|digest| Digest::new(digest.0)),
        period: period.and_then(Period::from_seconds),
        decimation: started.decimation.into(),
        schedule: Some(Name::new(started.schedule)?),
        channels,
    })
}

fn sample(own: StreamSample) -> Sample {
    let value = |value: param::Value| match value {
        param::Value::Float(value) => Value::Float(value),
        param::Value::Bool(value) => Value::Bool(value),
        param::Value::Int(value) => Value::Int(value),
    };
    let gap = own.gap.and_then(|gap| {
        let (missing, cause) = match gap {
            client::Gap::Device { missing } => (missing, Cause::Device),
            client::Gap::Link { missing, estimated } => (missing, Cause::Link { estimated }),
        };
        let missing = NonZeroU32::new(missing)?;
        Some(Gap { missing, cause })
    });
    Sample {
        time: own.at,
        values: own.values.into_iter().map(value).collect(),
        gap,
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;
    use std::time::Duration;

    use nf_device::signals::DEFAULT_RATE;
    use nfcp::client::Channel;
    use nfcp::identity::{BuildId, FirmwareVersion};

    use super::*;

    const NOW: Ticket = Ticket(2);

    fn plotting() -> Plotting {
        let run = Run {
            chip: None,
            restarts: 0,
            losses: 0,
        };
        let selection = Selection {
            schedules: Vec::new(),
            sources: Vec::new(),
            rate: DEFAULT_RATE,
        };
        Plotting {
            state: State::Asked(Flow {
                ticket: NOW,
                run,
                selection,
                refused: BTreeMap::new(),
                last: Last::Nothing,
            }),
            arrivals: Vec::new(),
        }
    }

    fn started(source: &str) -> Event {
        Event::Started(Started {
            schedule: "fast".to_owned(),
            channels: vec![Channel {
                source: Source::new(source).unwrap(),
                value_type: param::ValueType::Float,
            }],
            period: None,
            decimation: NonZeroU16::MIN,
            start: Duration::ZERO,
        })
    }

    fn samples() -> Event {
        Event::Samples(vec![StreamSample {
            number: 0,
            at: Duration::ZERO,
            values: vec![param::Value::Float(1.0)],
            gap: None,
        }])
    }

    /// Returns the kinds of what arrives of some events.
    fn arrived(plotting: &mut Plotting, ticket: Ticket, events: Vec<Event>) -> String {
        let identity = Identity {
            version: FirmwareVersion { major: 0, minor: 1 },
            build_id: BuildId::new(&[1]).unwrap(),
            commit: None,
            configuration: Configuration::Loading,
        };
        let news = News {
            events,
            at: Instant::now(),
            clock: Duration::ZERO,
        };
        plotting.take(ticket, Ok(news), &identity);
        let arrivals = plotting.take_arrivals().into_iter();
        let kinds = arrivals.map(|own| match own {
            Arrival::Run { .. } => 'R',
            Arrival::Samples(_) => 's',
        });
        kinds.collect()
    }

    #[test]
    fn samples_arrive_only_in_a_run_of_the_present_request() {
        let mut plotting = plotting();
        let old = vec![started("a.out"), samples()];
        assert_eq!(arrived(&mut plotting, Ticket(1), old), "");
        assert_eq!(arrived(&mut plotting, NOW, vec![samples()]), "");
        assert_eq!(plotting.reason(), Some("Waiting for the first samples"));
        let new = vec![started("a.out"), samples(), samples()];
        assert_eq!(arrived(&mut plotting, NOW, new), "Rss");
        assert_eq!(plotting.reason(), None);
        // The schedule goes on, in the same run.
        assert_eq!(arrived(&mut plotting, NOW, vec![Event::Silent]), "");
        assert!(plotting.reason().is_some());
        assert_eq!(arrived(&mut plotting, NOW, vec![samples()]), "s");
        assert_eq!(plotting.reason(), None);
    }

    #[test]
    fn a_run_without_a_header_takes_no_samples() {
        let mut plotting = plotting();
        let long = format!("{}.out", "a".repeat(nf_record::MAX_NAME_BYTES));
        assert_eq!(
            arrived(&mut plotting, NOW, vec![started(&long), samples()]),
            ""
        );
        assert!(plotting.reason().unwrap().starts_with("[stream error]"));
        let next = vec![started("a.out"), samples()];
        assert_eq!(arrived(&mut plotting, NOW, next), "Rs");
    }
}
