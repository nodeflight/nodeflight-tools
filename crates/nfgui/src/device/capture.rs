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

//! Read of live values for an AI client, which the thread with the port does.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::Context;
use nf_mcp::{
    DeviceError, DeviceValues, GapCause, RefusedSource, ValueGap, ValueSample, ValueSource,
    ValuesQuestion,
};
use nfcp::client::Gap;
use nfcp::monitor::Source;

use super::client::{type_name, value};
use super::live::Barrier;
use super::plot::{Wanted, selection};
use super::worker::{Abort, Captured, Request, Ticket, WantedCapture};
use super::{Device, NO_DEVICE};
use crate::bars::counted;
use crate::document::Document;

/// Result of a read, for the client that waits for it.
pub type Values = Result<DeviceValues, DeviceError>;

/// Read that runs.
pub(super) struct Capture {
    ticket: Ticket,
    /// Number of the run for clients.
    run: u64,
    sources: usize,
    /// Time of the end, when the first sample comes at once.
    end: Instant,
    client: Sender<Values>,
}

impl Device {
    /// Begins a read for a client that the user lets read the device. The result arrives once,
    /// or the sender goes with the window. The comparison follows `document`, as for the window.
    pub fn begin_capture(
        &mut self,
        question: ValuesQuestion,
        document: Option<&Document>,
    ) -> Result<Receiver<Values>, DeviceError> {
        let ValuesQuestion {
            sources,
            duration,
            rate,
            samples,
        } = question;
        if let Some(source) = sources.iter().find(|own| Source::new(*own).is_err()) {
            return Err(DeviceError::Source(source.clone()));
        }
        if self.capture.is_some() {
            return Err(DeviceError::Busy);
        }
        self.follow(document);
        let run = self
            .run_of_project(document)
            .map_err(|barrier| match barrier {
                Barrier::Checking => DeviceError::Barred("Check of project runs"),
                Barrier::Other(NO_DEVICE) => DeviceError::Missing,
                Barrier::Other(reason) => DeviceError::Barred(reason),
            })?;
        let computed = document.and_then(Document::computed);
        let computed = computed.ok_or(DeviceError::Barred("Check of project runs"))?;
        let count = sources.len();
        let signals = sources;
        let selection = selection(computed, &Wanted { signals, rate });
        let asked = self.ask(|ticket| {
            Request::Capture(WantedCapture {
                ticket,
                run,
                selection,
                duration,
                samples,
            })
        });
        let ticket = asked.ok_or(DeviceError::Missing)?;
        let (client, values) = channel();
        self.capture = Some(Capture {
            ticket,
            run: self.runs,
            sources: count,
            end: Instant::now() + duration,
            client,
        });
        Ok(values)
    }

    /// Ends the read unless the user lets clients read the device.
    pub fn restrict_capture(&mut self, is_allowed: bool) {
        if !is_allowed {
            self.end_capture(DeviceError::Denied);
        }
    }

    /// Ends the read, if there is one, for this reason.
    pub(super) fn end_capture(&mut self, error: DeviceError) {
        if let Some(capture) = self.capture.take() {
            if let Some(worker) = self.link.worker() {
                worker.ask(Request::EndCapture);
            }
            // The client can have given up.
            let _ = capture.client.send(Err(error));
        }
    }

    /// Takes the result of the thread, unless the read has ended before.
    pub(super) fn take_capture(&mut self, ticket: Ticket, result: Result<Captured, Abort>) {
        if let Some(capture) = self.capture.take_if(|own| own.ticket == ticket) {
            let values = result.map(|own| values(capture.run, own));
            let values = values.map_err(|abort| DeviceError::Failed(abort.to_string()));
            let _ = capture.client.send(values);
        }
    }

    /// Returns what the window tells of a read that runs, and lets it draw again when the text
    /// is another one.
    pub fn capture_text(&self, ctx: &Context) -> Option<String> {
        let capture = self.capture.as_ref()?;
        let text = format!("AI client reads {}", counted(capture.sources, "value"));
        let rest = capture.end.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return Some(text);
        }
        let seconds = rest.as_millis().div_ceil(1000).max(1) as u64;
        ctx.request_repaint_after(rest.saturating_sub(Duration::from_secs(seconds - 1)));
        Some(format!("{text}, {seconds} s"))
    }
}

fn values(run: u64, captured: Captured) -> DeviceValues {
    let Captured {
        started,
        refused,
        samples,
    } = captured;
    let gaps = samples.iter().filter_map(|own| {
        let (missing, cause) = match own.gap? {
            Gap::Device { missing } => (missing, GapCause::Device),
            Gap::Link { missing, .. } => (missing, GapCause::Link),
        };
        let at = own.at;
        (missing > 0).then_some(ValueGap { at, missing, cause })
    });
    let gaps: Vec<_> = gaps.collect();
    let channels = started.channels.iter();
    let refused = refused.into_iter().map(|(source, failure)| RefusedSource {
        name: source.to_string(),
        reason: failure.to_string(),
    });
    DeviceValues {
        run,
        schedule: started.schedule,
        period_us: started.period.map(|period| period.as_micros() as u64),
        decimation: started.decimation.get(),
        source: channels
            .map(|own| ValueSource {
                name: own.source.to_string(),
                value_type: type_name(own.value_type),
            })
            .collect(),
        refused: refused.collect(),
        missing: gaps.iter().map(|gap| u64::from(gap.missing)).sum(),
        gap: gaps.into_iter().take(DeviceValues::GAPS).collect(),
        sample: samples
            .into_iter()
            .map(|own| ValueSample {
                at: own.at,
                values: own.values.into_iter().map(value).collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use nf_device::signals::Started;
    use nfcp::client::{Channel, StreamSample};
    use nfcp::param::{Value, ValueType};

    use super::*;

    #[test]
    fn an_answer_counts_all_gaps_and_lists_the_first() {
        let sample = |number: u32| StreamSample {
            number,
            at: Duration::from_millis(number.into()),
            values: vec![Value::Int(7)],
            gap: (number > 0).then_some(if number == 1 {
                let estimated = Duration::from_millis(1);
                Gap::Link {
                    missing: 2,
                    estimated,
                }
            } else {
                Gap::Device { missing: 3 }
            }),
        };
        let captured = Captured {
            started: Started {
                schedule: "fast".to_owned(),
                channels: vec![Channel {
                    source: Source::new("gen.out").expect("source is valid"),
                    value_type: ValueType::Int,
                }],
                period: None,
                decimation: NonZeroU16::MIN,
                start: Duration::ZERO,
            },
            refused: Vec::new(),
            samples: (0..=100).map(sample).collect(),
        };
        let values = values(4, captured);
        assert_eq!((values.run, values.sample.len()), (4, 101));
        assert_eq!((values.missing, values.gap.len()), (2 + 99 * 3, 50));
        let first = (values.gap[0].missing, values.gap[0].cause);
        assert_eq!(first, (2, GapCause::Link));
        assert_eq!(values.gap[1].cause, GapCause::Device);
    }
}
