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

//! Restart of the device, also in its boot loader, and reconnection.

use std::time::Duration;

use super::{Client, Session};
use crate::clock::Clock;
use crate::error::Error;
use crate::frame::Decoder;
use crate::mgmt::{BootLoader, Reset, ResetRefusal};
use crate::state::{ChipId, LoadStatus};
use crate::transport::Transport;

/// Time between two attempts to reach a restarting device.
const RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// Silence after which the link holds no bytes from before a restart.
const DRAIN_SILENCE: Duration = Duration::from_millis(50);

/// Reports whether an error is expected while a device restarts.
fn is_transient(error: &Error) -> bool {
    matches!(
        error,
        Error::Transport(_)
            | Error::NoReply { .. }
            | Error::NotOpened
            | Error::LinkLost
            | Error::SessionRestarted
            | Error::NoSessionInformation
    )
}

impl<T: Transport, C: Clock> Client<T, C> {
    /// Opens the transport again and then a session, in attempts until
    /// `timeout`. The last attempt can exceed it by a few seconds.
    pub fn reconnect(&mut self, timeout: Duration) -> Result<Session<'_, T, C>, Error> {
        let deadline = self.clock.now().saturating_add(timeout);
        loop {
            match self.try_reconnect() {
                Ok((id, information, refreshed)) => {
                    return Ok(Session {
                        client: self,
                        id,
                        information,
                        refreshed,
                    });
                }
                Err(error) if !is_transient(&error) || self.clock.now() >= deadline => {
                    return Err(error);
                }
                Err(_) => self.clock.sleep(RETRY_INTERVAL),
            }
        }
    }

    /// Reconnects once and returns the parts of the session, which do not
    /// borrow the client.
    fn try_reconnect(&mut self) -> Result<(u32, crate::mgmt::SessionInformation, Duration), Error> {
        self.transport.reopen()?;
        self.decoder = Decoder::new();
        self.replies.clear();
        let session = self.open()?;
        Ok((session.id, session.information, session.refreshed))
    }

    /// Reads the log messages that the link still holds, until `deadline`.
    fn drain(&mut self, deadline: Duration) {
        while self.clock.now() < deadline {
            // The port of a restarting device fails here, without messages.
            if !matches!(self.receive(DRAIN_SILENCE), Ok(1..)) {
                break;
            }
        }
    }
}

/// Uptime of a device at a time of the host, from
/// [`Session::sample_uptime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UptimeSample {
    uptime: Duration,
    at: Duration,
}

impl UptimeSample {
    /// Reports whether the device restarted between the sample and the later
    /// sample `now`. The limit lies halfway between both cases, so that clocks
    /// may differ.
    pub fn is_before_restart(&self, now: &Self) -> bool {
        now.uptime < (now.at - self.at) + self.uptime / 2
    }
}

/// What is known after the request to start the boot loader was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootLoaderStart {
    /// The device restarts in the boot loader.
    Confirmed,
    /// No valid reply arrived. Only the boot loader itself shows whether the
    /// request took effect.
    Unconfirmed,
}

impl<T: Transport, C: Clock> Session<'_, T, C> {
    /// Requests the restart in the boot loader of the chip, which ends the
    /// session. Sends the request once, also without a reply: the reply can be
    /// lost, not the restart.
    ///
    /// After an error, the device has not restarted.
    pub fn start_boot_loader(&mut self) -> Result<BootLoaderStart, Error> {
        self.keep_alive()?;
        match self.client.request_times(&BootLoader, 1) {
            Ok(Ok(())) => Ok(BootLoaderStart::Confirmed),
            Ok(Err(refusal)) => Err(Error::BootLoader(refusal)),
            Err(Error::NoReply { .. } | Error::Transport(_) | Error::Decode { .. }) => {
                Ok(BootLoaderStart::Unconfirmed)
            }
            Err(error) => Err(error),
        }
    }

    /// Restarts the device, opens the transport and a new session, and waits
    /// until the configuration is loaded. Returns the end of the load.
    ///
    /// Fails with [`Error::OtherChip`] when another chip answers in place of the device.
    ///
    /// `timeout` covers all of it; the last attempt can exceed it by a few
    /// seconds. After an error other than [`Error::Reset`], the session may be
    /// gone; [`Client::reconnect`] opens a new one.
    pub fn restart(&mut self, timeout: Duration) -> Result<LoadStatus, Error> {
        let deadline = self.client.clock.now().saturating_add(timeout);
        let chip = self.chip_id()?;
        let before = self.sample_uptime()?;
        self.keep_alive()?;
        match self.client.request(&Reset) {
            Ok(Ok(())) => {}
            // The answer of a device that restarted before the request was
            // repeated, or whose session timed out. The uptime tells which.
            Ok(Err(ResetRefusal::NoSession)) => match self.refresh() {
                Ok(()) => return Err(Error::Reset(ResetRefusal::NoSession)),
                Err(Error::SessionRestarted) => {
                    let now = self.sample_uptime()?;
                    if !before.is_before_restart(&now) {
                        return Err(Error::SessionRestarted);
                    }
                }
                Err(error) if is_transient(&error) => {}
                Err(error) => return Err(error),
            },
            Ok(Err(refusal)) => return Err(Error::Reset(refusal)),
            // The device may have restarted without its reply arriving.
            Err(Error::NoReply { .. } | Error::Transport(_)) => {}
            Err(error) => return Err(error),
        }
        self.client.drain(deadline);
        loop {
            match self.after_restart(chip.as_ref(), &before, deadline) {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {}
                Err(error) if is_transient(&error) => {}
                Err(error) => return Err(error),
            }
            if self.client.clock.now() >= deadline {
                return Err(Error::RestartTimeout);
            }
            self.client.clock.sleep(RETRY_INTERVAL);
        }
    }

    /// Connects once and waits for the end of the load. Returns `None` when the
    /// device has not restarted yet.
    fn after_restart(
        &mut self,
        chip: Option<&ChipId>,
        before: &UptimeSample,
        deadline: Duration,
    ) -> Result<Option<LoadStatus>, Error> {
        (self.id, self.information, self.refreshed) = self.client.try_reconnect()?;
        self.check_chip(chip)?;
        let now = self.sample_uptime()?;
        if !before.is_before_restart(&now) {
            return Ok(None);
        }
        let rest = deadline.saturating_sub(self.client.clock.now());
        self.wait_loaded(rest).map(Some)
    }

    /// Checks that the device is the one with the chip ID `expected`. A transport can lead to
    /// another device after [`Client::reconnect`]. A device without an ID, `None`, passes.
    pub fn check_chip(&mut self, expected: Option<&ChipId>) -> Result<(), Error> {
        let Some(expected) = expected else {
            return Ok(());
        };
        let found = self.chip_id()?;
        if found.as_ref() == Some(expected) {
            return Ok(());
        }
        Err(Error::OtherChip {
            expected: expected.clone(),
            found,
        })
    }

    /// Requests the uptime. Two samples show whether the device restarted
    /// between them, also across sessions of one client.
    pub fn sample_uptime(&mut self) -> Result<UptimeSample, Error> {
        let uptime = self.health()?.uptime;
        let at = self.client.clock.now();
        Ok(UptimeSample { uptime, at })
    }
}
