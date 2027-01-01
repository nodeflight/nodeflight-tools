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

//! Blocking client: sessions, retries and whole operations over a
//! [`Transport`].

mod files;
mod monitor;
mod requests;
mod restart;

pub use files::{Comparison, FileRead, StagedFile};
pub use monitor::{Channel, Gap, Stream, StreamSample, StreamSetup};
pub use restart::{BootLoaderStart, UptimeSample};

use std::collections::VecDeque;
use std::time::Duration;

use crate::clock::Clock;
use crate::error::{Error, Failure};
use crate::frame::{self, Decoder, Dropped, Received};
use crate::mgmt::{
    Information, LogMessage, Rejection, SessionId, SessionInformation, SessionReply,
};
use crate::monitor::Frame;
use crate::operation::{Operation, ReplyError};
use crate::packet::{Call, Class, Packet};
use crate::transport::Transport;
use monitor::Streams;

/// Time to wait for a reply (section 5.6 of the specification).
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(1);

/// Number of times that a request is sent before it is given up.
pub const ATTEMPTS: u32 = 3;

/// Age of the session refresh from which the next request is preceded by
/// another. The specification asks for one at least every 1 s; the rest is for
/// the request between two refreshes.
const REFRESH_AGE: Duration = Duration::from_millis(500);

/// Number of session IDs that [`Client::open`] tries.
const OPEN_ATTEMPTS: u32 = 3;

/// Connection to a device, without a session.
///
/// Log messages arrive during any call and stay in the client until
/// [`take_logs`](Self::take_logs), also after the end of a session.
#[derive(Debug)]
pub struct Client<T, C> {
    transport: T,
    clock: C,
    decoder: Decoder,
    /// Replies that arrived and are not yet matched with a request.
    replies: VecDeque<Reply>,
    logs: VecDeque<Logged>,
    /// Number of the first ones in `logs` from before the last abort sequence.
    ended_logs: usize,
    log_source: LogSource,
    streams: Streams,
    /// Sequence number of the last request.
    sequence: u8,
    session_ids: fastrand::Rng,
}

/// Log message with the time of its arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    /// Time of the clock of the client.
    pub at: Duration,
    pub message: LogMessage,
}

/// Session that the received log messages belong to.
#[derive(Debug, Clone, Copy)]
enum LogSource {
    /// Session of this client.
    Own,
    /// Possibly an earlier session, whose messages the link still held. The
    /// abort sequence before the first reply of the new session ends them.
    /// `kept` is the number of messages that were there before.
    Earlier { kept: usize },
}

#[derive(Debug)]
enum Reply {
    Response { call: Call, payload: Vec<u8> },
    Rejection(Rejection),
}

impl<T: Transport, C: Clock> Client<T, C> {
    /// Creates a client on an open transport. Sends nothing.
    pub fn new(transport: T, clock: C) -> Self {
        let mut session_ids = fastrand::Rng::new();
        Self {
            transport,
            clock,
            decoder: Decoder::new(),
            replies: VecDeque::new(),
            logs: VecDeque::new(),
            ended_logs: 0,
            log_source: LogSource::Own,
            streams: Streams::default(),
            sequence: session_ids.u8(..),
            session_ids,
        }
    }

    /// Returns the received log messages, the oldest first, and removes them.
    pub fn take_logs(&mut self) -> Vec<LogMessage> {
        let logs = self.drain_logs(self.logs.len());
        logs.into_iter().map(|logged| logged.message).collect()
    }

    /// Removes the first `count` log messages.
    fn drain_logs(&mut self, count: usize) -> Vec<Logged> {
        self.ended_logs = self.ended_logs.saturating_sub(count);
        self.logs.drain(..count).collect()
    }

    /// Returns the transport.
    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Opens a session. The device ends the session of any other host.
    pub fn open(&mut self) -> Result<Session<'_, T, C>, Error> {
        self.streams.end_all();
        self.log_source = LogSource::Earlier {
            kept: self.logs.len(),
        };
        for _ in 0..OPEN_ATTEMPTS {
            let id = self.session_ids.u32(1..);
            let refreshed = self.clock.now();
            self.transport.write(&frame::ABORT)?;
            let reply = self.request(&SessionId(id)).map_err(|error| match error {
                Error::NoReply { .. } => Error::NotOpened,
                error => error,
            })?;
            self.log_source = LogSource::Own;
            match reply {
                SessionReply::Opened(information) => {
                    return Ok(Session {
                        client: self,
                        id,
                        information,
                        refreshed,
                    });
                }
                SessionReply::OtherVersion(version) => return Err(Error::Version(version)),
                // The first reply was lost, and the device took the repeated
                // request as a refresh. Another ID gets the information.
                SessionReply::Confirmed => {}
            }
        }
        Err(Error::NoSessionInformation)
    }

    /// Sends a request until its reply arrives.
    fn request<O: Operation>(&mut self, operation: &O) -> Result<O::Reply, Error> {
        self.request_times(operation, ATTEMPTS)
    }

    /// Sends a request at most `attempts` times, until its reply arrives.
    fn request_times<O: Operation>(
        &mut self,
        operation: &O,
        attempts: u32,
    ) -> Result<O::Reply, Error> {
        self.sequence = self.sequence.wrapping_add(1);
        let call = operation.call(self.sequence);
        let request = frame::encode(&operation.encode(self.sequence));
        for _ in 0..attempts {
            self.transport.write(&request)?;
            let deadline = self.clock.now() + REPLY_TIMEOUT;
            while let Some(reply) = self.next_reply(deadline)? {
                match reply {
                    Reply::Response {
                        call: answered,
                        payload,
                    } if answered == call => {
                        return operation
                            .decode_reply(&payload)
                            .map_err(|error| match error {
                                ReplyError::Failure(failure) => Error::Failure {
                                    operation: O::NAME,
                                    failure,
                                },
                                ReplyError::Decode(error) => Error::Decode {
                                    operation: O::NAME,
                                    error,
                                },
                            });
                    }
                    Reply::Rejection(rejection) if rejection.names(call) => {
                        return Err(Error::Rejected {
                            operation: O::NAME,
                            kind: rejection.kind,
                        });
                    }
                    // Reply to a request that was given up, or a second reply
                    // to a repeated one.
                    _ => {}
                }
            }
        }
        Err(Error::NoReply { operation: O::NAME })
    }

    /// Returns the next reply, or `None` at the time `deadline`.
    fn next_reply(&mut self, deadline: Duration) -> Result<Option<Reply>, Error> {
        loop {
            if let Some(reply) = self.replies.pop_front() {
                return Ok(Some(reply));
            }
            let timeout = deadline.saturating_sub(self.clock.now());
            if timeout.is_zero() {
                return Ok(None);
            }
            self.receive(timeout)?;
        }
    }

    /// Reads once and sorts the packets that are complete. Returns the number
    /// of bytes.
    fn receive(&mut self, timeout: Duration) -> Result<usize, Error> {
        let mut buffer = [0; 4096];
        let count = self.transport.read(&mut buffer, timeout)?;
        for &byte in &buffer[..count] {
            match self.decoder.push(byte) {
                Some(Received::Packet(packet)) => self.sort(&packet),
                Some(Received::Dropped(Dropped::Aborted)) => {
                    if let LogSource::Earlier { kept } = self.log_source {
                        self.logs.truncate(kept);
                    }
                    self.ended_logs = self.logs.len();
                }
                Some(Received::Dropped(_)) | None => {}
            }
        }
        Ok(count)
    }

    /// Queues a log message or a reply, hands a frame to its stream, and drops
    /// any other packet.
    fn sort(&mut self, packet: &[u8]) {
        match Packet::decode(packet) {
            Ok(Packet::Response { call, payload }) => self.replies.push_back(Reply::Response {
                call,
                payload: payload.to_vec(),
            }),
            Ok(Packet::Information {
                class: Class::MGMT,
                op,
                payload,
            }) => match Information::decode(op, payload) {
                Ok(Information::Log(message)) => {
                    let at = self.clock.now();
                    self.logs.push_back(Logged { at, message });
                }
                Ok(Information::Rejection(rejection)) => {
                    self.replies.push_back(Reply::Rejection(rejection));
                }
                Err(_) => {}
            },
            Ok(Packet::Information {
                class: Class::MONITOR,
                op: Frame::OP,
                payload,
            }) => self.streams.receive(payload, self.clock.now()),
            Ok(Packet::Information { .. } | Packet::Request { .. }) | Err(_) => {}
        }
    }
}

/// Open session of a [`Client`].
///
/// Every call refreshes the session when it is due. A caller that pauses for
/// more than 4 s loses the session; [`wait_log`](Self::wait_log) waits and
/// keeps it. Dropping the value leaves the session to the timeout of the
/// device; [`close`](Self::close) ends it at once.
#[derive(Debug)]
pub struct Session<'a, T, C> {
    client: &'a mut Client<T, C>,
    id: u32,
    information: SessionInformation,
    /// Time before the last request that kept the session alive.
    refreshed: Duration,
}

impl<T: Transport, C: Clock> Session<'_, T, C> {
    /// Returns what the device reported when it opened the session. The load
    /// state in it is the one of that time.
    pub fn information(&self) -> &SessionInformation {
        &self.information
    }

    /// Returns the received log messages, the oldest first, and removes them.
    pub fn take_logs(&mut self) -> Vec<LogMessage> {
        self.client.take_logs()
    }

    /// Returns the received log messages with the times of their arrival, the oldest
    /// first, and removes them.
    pub fn take_timed_logs(&mut self) -> Vec<Logged> {
        self.client.drain_logs(self.client.logs.len())
    }

    /// Returns the log messages from before the last abort sequence of the device, and
    /// removes them. After [`Error::SessionRestarted`], these are the ones of the old
    /// session, and the others belong to the new one.
    pub fn take_ended_logs(&mut self) -> Vec<Logged> {
        self.client.drain_logs(self.client.ended_logs)
    }

    /// Returns the oldest log message, or waits for one until `timeout`. A
    /// `timeout` of zero returns only messages that earlier calls received.
    pub fn wait_log(&mut self, timeout: Duration) -> Result<Option<LogMessage>, Error> {
        let deadline = self.client.clock.now().saturating_add(timeout);
        loop {
            if !self.client.logs.is_empty() {
                let first = self.client.drain_logs(1).pop();
                return Ok(first.map(|logged| logged.message));
            }
            self.keep_alive()?;
            // A refresh receives log messages as well.
            if self.client.logs.is_empty() && !self.receive_until(deadline)? {
                return Ok(None);
            }
        }
    }

    /// Ends the session, so that the device stops the log and serves the next
    /// host.
    pub fn close(self) -> Result<(), Error> {
        self.client.request(&SessionId(0)).map(|_| ())
    }

    /// Sends a request within the session. The other methods combine such
    /// calls.
    pub fn call<O: Operation>(&mut self, operation: &O) -> Result<O::Reply, Error> {
        self.keep_alive()?;
        let result = self.client.request(operation);
        if let Err(error) = &result
            && let Some(Failure::NoSession | Failure::NotOpen) = error.failure()
        {
            // The device may have lost the session since the last refresh.
            self.refresh()?;
        }
        result
    }

    /// Refreshes the session when it is due.
    fn keep_alive(&mut self) -> Result<(), Error> {
        if self.client.clock.now() < self.refreshed + REFRESH_AGE {
            return Ok(());
        }
        self.refresh()
    }

    fn refresh(&mut self) -> Result<(), Error> {
        let now = self.client.clock.now();
        match self.client.request(&SessionId(self.id)) {
            Ok(SessionReply::Confirmed) => {
                self.refreshed = now;
                Ok(())
            }
            Ok(SessionReply::Opened(information)) => {
                self.refreshed = now;
                self.information = information;
                self.client.streams.end_all();
                Err(Error::SessionRestarted)
            }
            Ok(SessionReply::OtherVersion(version)) => Err(Error::Version(version)),
            Err(Error::NoReply { .. }) => Err(Error::LinkLost),
            Err(error) => Err(error),
        }
    }

    /// Reads once, at most until `deadline` or the next refresh. Returns false
    /// at the deadline.
    fn receive_until(&mut self, deadline: Duration) -> Result<bool, Error> {
        let now = self.client.clock.now();
        if now >= deadline {
            return Ok(false);
        }
        let end = deadline.min(self.refreshed + REFRESH_AGE);
        let timeout = end.saturating_sub(now);
        if !timeout.is_zero() {
            self.client.receive(timeout)?;
        }
        Ok(true)
    }

    /// Waits for `duration` and keeps the session alive. The log messages that arrive stay
    /// in the client.
    pub fn pause(&mut self, duration: Duration) -> Result<(), Error> {
        let deadline = self.client.clock.now() + duration;
        while self.receive_until(deadline)? {
            self.keep_alive()?;
        }
        Ok(())
    }
}
