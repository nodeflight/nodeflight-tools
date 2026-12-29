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

//! Thread that owns the port of a device and does everything on it, one action after
//! another.

use std::convert::Infallible;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use nf_core::digest::Digest;
use nf_device::connect::{ConnectError, Connector, PortInfo, close};
use nf_device::failure::is_silent;
use nf_device::state::State;
use nfcp::client::UptimeSample;
use nfcp::file::DevicePath;
use nfcp::state::ChipId;
use nfcp::{Client, Clock, Error, Session, Transport};

use crate::host::Wake;
use crate::kept::LastBoard;

/// Time between two readings of the state.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// Time between two attempts to reach a device whose link is lost.
const RETRY: Duration = Duration::from_secs(1);
/// Longest wait on the port before the thread looks for requests and for its end.
const SLICE: Duration = Duration::from_millis(50);
/// Time for a device to confirm the end of its session.
const FAREWELL: Duration = Duration::from_millis(300);
/// Longest wait of the program for the end of the thread: the farewell with some time for
/// the port. An operation of the system that takes longer ends with the program.
const LAST_WAIT: Duration = Duration::from_millis(600);

/// Work of the thread for the window. Each one has its [`Answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Reads a file of the device for its digest.
    Digest(DevicePath),
}

/// Result of a [`Request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Digest of the content, or the refusal of the device.
    Digest {
        path: DevicePath,
        digest: Result<Digest, String>,
    },
}

/// What the thread tells the window.
#[derive(Debug)]
pub enum Message {
    /// The device answers for the first time.
    Connected {
        chip: Option<ChipId>,
        reading: Reading,
    },
    /// The same device again, also after a lost link and then possibly at another path.
    /// `has_restarted` tells that it has started anew since the last state.
    State {
        path: PathBuf,
        reading: Reading,
        has_restarted: bool,
    },
    /// The device answers, and refuses to give its state.
    Refused(String),
    Answer(Answer),
    /// The device is out of reach. The thread tries again.
    Lost(String),
    /// The last message: the thread ends.
    Ended(End),
}

/// State of a device with the time at which it was read.
#[derive(Debug, Clone)]
pub struct Reading {
    pub state: Box<State>,
    pub at: Instant,
}

/// Reason why a connection ends by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The port does not open, or the device at it refuses the connection.
    Failed(String),
    /// Nothing answers at the port.
    Silent {
        error: String,
        /// Paths of the other ports of the same USB device.
        others: Vec<PathBuf>,
    },
    /// The port leads to another chip than before.
    OtherChip {
        path: PathBuf,
        expected: Option<ChipId>,
        found: Option<ChipId>,
    },
}

/// Access to the devices of the host. Every [`Connector`] that threads can share gives it.
pub trait DeviceAccess: Send + Sync {
    /// Returns the ports of the host. Opens none of them.
    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError>;

    /// Serves the device at a port until the connection ends. The device of a USB port with a
    /// serial number can come back at another path.
    fn serve(&self, port: &PortInfo, line: Line);
}

impl<C: Connector + Send + Sync> DeviceAccess for C {
    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Connector::ports(self)
    }

    fn serve(&self, port: &PortInfo, line: Line) {
        let Line {
            requests,
            outbox,
            is_ended,
        } = line;
        let mut server = Server {
            patience: Rc::new(Patience {
                clock: self.clock(),
                is_ended,
            }),
            port: port.clone(),
            requests,
            outbox,
            known: None,
            unanswered: None,
        };
        if let Some(end) = server.run(self) {
            server.outbox.send(Message::Ended(end));
        }
    }
}

/// Side of the thread in a connection.
pub struct Line {
    requests: Receiver<Request>,
    outbox: Outbox,
    is_ended: Arc<AtomicBool>,
}

struct Outbox {
    messages: Sender<Message>,
    wake: Wake,
}

impl Outbox {
    fn send(&self, message: Message) {
        // The window can have ended the connection.
        if self.messages.send(message).is_ok() {
            (self.wake)();
        }
    }
}

/// Side of the window in a connection. The thread ends soon after this value.
pub struct Worker {
    requests: Sender<Request>,
    messages: Receiver<Message>,
    done: Leaving,
    _hold: Hold,
}

/// Lets the connection go on for as long as it lives.
struct Hold(Arc<AtomicBool>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Thread whose connection has ended, and which can still have the port.
pub struct Leaving(Receiver<Infallible>);

impl Leaving {
    /// Waits a moment for the end of the thread, which ends its session on the device.
    pub fn finish(self) {
        let ended: Result<Infallible, RecvTimeoutError> = self.0.recv_timeout(LAST_WAIT);
        let _ = ended;
    }
}

impl Worker {
    /// Starts a thread that opens the port. A port is exclusive, so the thread waits for the
    /// one that can still have it.
    pub fn start(
        access: Arc<dyn DeviceAccess>,
        port: PortInfo,
        last: Option<Leaving>,
        wake: Wake,
    ) -> Self {
        let (requests, waiting) = channel();
        let (sender, messages) = channel();
        let (done, end) = channel();
        let is_ended = Arc::new(AtomicBool::new(false));
        let line = Line {
            requests: waiting,
            outbox: Outbox {
                messages: sender,
                wake,
            },
            is_ended: is_ended.clone(),
        };
        thread::spawn(move || {
            let _done: Sender<Infallible> = done;
            if let Some(Leaving(last)) = last {
                // Fails once the thread has ended.
                let _ = last.recv();
            }
            access.serve(&port, line);
        });
        Self {
            requests,
            messages,
            done: Leaving(end),
            _hold: Hold(is_ended),
        }
    }

    /// Asks for some work. The answer comes as a message, unless the link is lost before.
    pub fn ask(&self, request: Request) {
        // A thread that has ended has told so.
        let _ = self.requests.send(request);
    }

    /// Returns the next message.
    pub fn next(&self) -> Option<Message> {
        self.messages.try_recv().ok()
    }

    /// Ends the connection. A request to the device that runs is given up.
    pub fn end(self) -> Leaving {
        self.done
    }
}

/// Bounds the waits of the thread once the window has ended the connection.
struct Patience<K> {
    clock: K,
    is_ended: Arc<AtomicBool>,
}

impl<K: Clock> Patience<K> {
    fn is_ended(&self) -> bool {
        self.is_ended.load(Ordering::Acquire)
    }

    /// Waits. Returns whether the connection goes on.
    fn rest(&self, duration: Duration) -> bool {
        let end = self.clock.now() + duration;
        while !self.is_ended() {
            let rest = end.saturating_sub(self.clock.now());
            if rest.is_zero() {
                return true;
            }
            self.clock.sleep(rest.min(SLICE));
        }
        false
    }
}

/// Clock of every client of a connection. The uptimes of a device tell of a restart only with
/// the time of one clock.
impl<K: Clock> Clock for &Patience<K> {
    fn now(&self) -> Duration {
        self.clock.now()
    }

    fn sleep(&self, duration: Duration) {
        self.clock.sleep(duration);
    }
}

/// Port whose waits end soon after the end of the connection.
struct Interruptible<T, K> {
    port: T,
    patience: Rc<Patience<K>>,
    /// Time at which the port has noticed the end of the connection.
    noticed: Option<Duration>,
}

impl<T, K: Clock> Interruptible<T, K> {
    /// Fails once after the end of the connection, which gives up the request that runs, and
    /// again after the time for the farewell.
    fn check(&mut self) -> io::Result<()> {
        if !self.patience.is_ended() {
            return Ok(());
        }
        let now = self.patience.clock.now();
        match self.noticed {
            None => {
                self.noticed = Some(now);
                let error = "Connection ended by user";
                Err(io::Error::new(ErrorKind::ConnectionAborted, error))
            }
            Some(since) if now >= since + FAREWELL => Err(ErrorKind::TimedOut.into()),
            Some(_) => Ok(()),
        }
    }
}

impl<T: Transport, K: Clock> Transport for Interruptible<T, K> {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let end = self.patience.clock.now().saturating_add(timeout);
        loop {
            self.check()?;
            let rest = end.saturating_sub(self.patience.clock.now());
            let count = self.port.read(buffer, rest.min(SLICE))?;
            if count > 0 || self.patience.clock.now() >= end {
                return Ok(count);
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        self.port.write(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.check()?;
        self.port.reopen()
    }
}

/// Device of the connection.
struct Known {
    chip: Option<ChipId>,
    uptime: UptimeSample,
}

/// End of the work in a session.
enum Break {
    Error(Error),
    OtherChip(End),
}

impl From<Error> for Break {
    fn from(error: Error) -> Self {
        Self::Error(error)
    }
}

/// What follows a session.
enum Next {
    /// The connection is over: the user has ended it, or for this reason.
    End(Option<End>),
    Reconnect,
}

/// Reason why an attempt has no session.
enum Miss {
    Failed(String),
    /// The port opens, and nothing answers there.
    Silent(String),
}

/// The thread in its connection.
struct Server<K> {
    patience: Rc<Patience<K>>,
    /// Port at which the device was last.
    port: PortInfo,
    requests: Receiver<Request>,
    outbox: Outbox,
    /// `None` until the first state.
    known: Option<Known>,
    /// Request that a new session of the device has interrupted.
    unanswered: Option<Request>,
}

impl<K: Clock> Server<K> {
    /// Works until the connection ends. Returns the reason, unless the user has ended it.
    fn run<C: Connector<Clock = K>>(&mut self, connector: &C) -> Option<End> {
        if self.patience.is_ended() {
            return None;
        }
        let chosen = self.port.path.clone();
        let mut next = match self.attempt(connector, chosen) {
            Ok(next) => next,
            Err(_) if self.patience.is_ended() => return None,
            Err(Miss::Failed(error)) => return Some(End::Failed(error)),
            Err(Miss::Silent(error)) => {
                let others = self.others(connector);
                return Some(End::Silent { error, others });
            }
        };
        // The same text comes again with each attempt.
        let mut last: Option<String> = None;
        loop {
            if let Next::End(end) = next {
                return end;
            }
            if !self.patience.rest(RETRY) {
                return None;
            }
            next = match self.search(connector) {
                Ok(next) => {
                    last = None;
                    next
                }
                Err(_) if self.patience.is_ended() => return None,
                Err(error) => {
                    if last.as_ref() != Some(&error) {
                        self.outbox.send(Message::Lost(error.clone()));
                        last = Some(error);
                    }
                    Next::Reconnect
                }
            };
        }
    }

    /// Returns the paths of the other ports of the USB device.
    fn others<C: Connector>(&self, connector: &C) -> Vec<PathBuf> {
        if self.port.usb_serial().is_none() {
            return Vec::new();
        }
        // Without a list, the error of the port stands alone.
        let ports = connector.ports().unwrap_or_default().into_iter();
        let others = ports.filter(|port| port.is_sibling(&self.port));
        others.map(|port| port.path).collect()
    }

    /// Looks once for the device whose link is lost. Returns the error of its first port when no
    /// port has a session.
    fn search<C: Connector<Clock = K>>(&mut self, connector: &C) -> Result<Next, String> {
        let last = LastBoard::of(&self.port);
        let paths = match &last {
            LastBoard::Path(path) => vec![path.clone()],
            // The system gives a device that comes back any free path, and its old one to
            // another device.
            LastBoard::Usb {
                serial, interface, ..
            } => {
                let ports = connector.ports().map_err(|error| error.to_string())?;
                let ports = last.candidates(&ports).into_iter();
                let paths: Vec<PathBuf> = ports.map(|port| port.path.clone()).collect();
                if paths.is_empty() {
                    let interface = interface.map(|number| format!(", interface {number}"));
                    let error = format!(
                        "Missing port with USB serial number {serial}{}",
                        interface.unwrap_or_default()
                    );
                    return Err(ConnectError::new(error).to_string());
                }
                paths
            }
        };
        let mut errors = Vec::new();
        for path in paths {
            match self.attempt(connector, path) {
                Ok(next) => return Ok(next),
                Err(Miss::Failed(error) | Miss::Silent(error)) => errors.push(error),
            }
            if self.patience.is_ended() {
                break;
            }
        }
        Err(errors.swap_remove(0))
    }

    /// Opens a port and works in a session there. Fails without a session.
    ///
    /// The port is closed on return: the system gives the path of a port that is still open to
    /// no device that comes back.
    fn attempt<C: Connector<Clock = K>>(
        &mut self,
        connector: &C,
        path: PathBuf,
    ) -> Result<Next, Miss> {
        let port = connector.open(&path);
        let port = port.map_err(|error| Miss::Failed(error.to_string()))?;
        let port = Interruptible {
            port,
            patience: self.patience.clone(),
            noticed: None,
        };
        let patience = self.patience.clone();
        let mut client = Client::new(port, &*patience);
        let session = client.open().map_err(|error| match error {
            Error::NoReply { .. } => Miss::Silent(error.to_string()),
            error => Miss::Failed(error.to_string()),
        })?;
        self.port.path = path;
        Ok(self.talk(session))
    }

    /// Works in a session until it breaks, and ends it on a device that answers.
    fn talk<T: Transport, C: Clock>(&mut self, mut session: Session<'_, T, C>) -> Next {
        let Err(reason) = self.converse(&mut session);
        if self.patience.is_ended() {
            // The port has given up a request for the end of the connection, and gives the
            // farewell a short time.
            let _ = session.close();
            return Next::End(None);
        }
        match reason {
            Break::Error(error) => {
                let next = self.broken(&error);
                close(session, Some(&error));
                next
            }
            Break::OtherChip(end) => {
                close(session, None);
                Next::End(Some(end))
            }
        }
    }

    /// Tells about an error that ends a session.
    fn broken(&mut self, error: &Error) -> Next {
        if self.patience.is_ended() {
            return Next::End(None);
        }
        let text = error.to_string();
        if self.known.is_none() {
            return Next::End(Some(End::Failed(text)));
        }
        // The window asks again when the device is back.
        self.unanswered = None;
        self.requests.try_iter().for_each(drop);
        self.outbox.send(Message::Lost(text));
        Next::Reconnect
    }

    /// Reads the state again and again, and does what the window asks for.
    fn converse<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<Infallible, Break> {
        loop {
            // The device behind the port can be another one after each start of a session.
            let chip = match session.chip_id() {
                Err(Error::SessionRestarted) => continue,
                chip => chip?,
            };
            if let Some(known) = &self.known
                && known.chip != chip
            {
                return Err(Break::OtherChip(End::OtherChip {
                    path: self.port.path.clone(),
                    expected: known.chip.clone(),
                    found: chip,
                }));
            }
            match self.watch(session, &chip) {
                Err(Error::SessionRestarted) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Reads the state of a chip until the session restarts or fails.
    fn watch<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
    ) -> Result<Infallible, Error> {
        let mut last_refusal = None;
        loop {
            match read(session) {
                Ok((uptime, reading)) => {
                    last_refusal = None;
                    let chip = chip.clone();
                    let known = self.known.replace(Known { chip, uptime });
                    self.outbox.send(match known {
                        None => Message::Connected {
                            chip: self.known.as_ref().and_then(|known| known.chip.clone()),
                            reading,
                        },
                        Some(known) => Message::State {
                            path: self.port.path.clone(),
                            has_restarted: known.uptime.is_before_restart(&uptime),
                            reading,
                        },
                    });
                }
                Err(error) if self.known.is_none() || ends_session(&error) => return Err(error),
                Err(error) => {
                    let refusal = error.to_string();
                    if last_refusal.as_ref() != Some(&refusal) {
                        self.outbox.send(Message::Refused(refusal.clone()));
                        last_refusal = Some(refusal);
                    }
                }
            }
            self.pause(session)?;
        }
    }

    /// Carries out requests until the next reading is due, and keeps the session alive.
    fn pause<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        let end = self.patience.clock.now() + INTERVAL;
        loop {
            while let Some(request) = self
                .unanswered
                .take()
                .or_else(|| self.requests.try_recv().ok())
            {
                self.carry_out(session, request)?;
            }
            let rest = end.saturating_sub(self.patience.clock.now());
            if rest.is_zero() {
                return Ok(());
            }
            // The window does not show the log, whose lines would pile up in the client.
            session.wait_log(rest.min(SLICE))?;
        }
    }

    fn carry_out<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        request: Request,
    ) -> Result<(), Error> {
        let answer = match &request {
            Request::Digest(path) => match session.read_file(path) {
                Err(error) if ends_session(&error) => {
                    self.unanswered = Some(request);
                    return Err(error);
                }
                content => Answer::Digest {
                    path: path.clone(),
                    digest: content.map(Digest::of).map_err(|error| error.to_string()),
                },
            },
        };
        self.outbox.send(Message::Answer(answer));
        Ok(())
    }
}

/// Returns whether nothing more can be asked in the session as it was.
fn ends_session(error: &Error) -> bool {
    is_silent(error) || matches!(error, Error::SessionRestarted)
}

fn read<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<(UptimeSample, Reading), Error> {
    let uptime = session.sample_uptime()?;
    let state = Box::new(State::read(session)?);
    let at = Instant::now();
    Ok((uptime, Reading { state, at }))
}
