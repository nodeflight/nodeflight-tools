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

//! Question for the port of a device.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use eframe::egui::{
    Align, Button, Context, Id, Label, Modal, RadioButton, Rect, RichText, ScrollArea,
    TextWrapMode, Ui,
};
use nf_device::connect::{ConnectError, PortInfo, PortKind};
use nf_device::port::PortIdentity;

use super::DeviceAccess;
use crate::dialogs::WIDTH;
use crate::host::Wake;

/// Largest height of the list of ports.
const HEIGHT: f32 = 260.0;

/// Part of a path, in the order of the list: ttyACM2 comes before ttyACM10.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// Digits without leading zeros, after their count. A serial number in a path can be too
    /// long for an integer.
    Number(usize, String),
    Text(String),
}

fn parts(path: &Path) -> Vec<Part> {
    let path = path.to_string_lossy();
    let chars: Vec<char> = path.chars().collect();
    let runs = chars.chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit());
    let parts = runs.map(|run| {
        let text: String = run.iter().collect();
        if run[0].is_ascii_digit() {
            let digits = text.trim_start_matches('0');
            Part::Number(digits.len(), digits.to_owned())
        } else {
            Part::Text(text)
        }
    });
    parts.collect()
}

/// Answer to the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Connect(PortInfo),
    Cancel,
}

/// Dialog with the ports of the computer. It opens none of them.
pub struct Chooser {
    access: Arc<dyn DeviceAccess>,
    wake: Wake,
    /// Board that was connected last with the project.
    last: Option<PortIdentity>,
    ports: Ports,
    /// Port that the user has chosen in place of the proposed one.
    chosen: Option<PathBuf>,
    /// A widget gets the focus in the next frame.
    is_new: bool,
}

enum Ports {
    Listing(Receiver<Result<Vec<PortInfo>, ConnectError>>),
    Listed(Vec<PortInfo>),
    Failed(String),
}

impl Ports {
    /// Asks the system in a thread, since the answer can take long.
    fn list(access: Arc<dyn DeviceAccess>, wake: Wake) -> Self {
        let (sender, list) = channel();
        thread::spawn(move || {
            // The dialog can be closed by now.
            let _ = sender.send(access.ports());
            wake();
        });
        Self::Listing(list)
    }

    /// Takes the answer. The ports of USB devices come first. Returns whether it is new.
    fn poll(&mut self) -> bool {
        let Self::Listing(list) = self else {
            return false;
        };
        *self = match list.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                Self::Failed("[port error]: Cannot list ports, search ended early".to_owned())
            }
            Ok(Err(error)) => Self::Failed(error.to_string()),
            Ok(Ok(mut ports)) => {
                ports.sort_by_cached_key(|port| (port.kind == PortKind::Other, parts(&port.path)));
                Self::Listed(ports)
            }
        };
        true
    }
}

impl Chooser {
    pub(super) fn new(
        access: Arc<dyn DeviceAccess>,
        wake: Wake,
        last: Option<PortIdentity>,
    ) -> Self {
        Self {
            ports: Ports::list(access.clone(), wake.clone()),
            access,
            wake,
            last,
            chosen: None,
            is_new: true,
        }
    }

    /// Returns the port of the last board; `None` when it is not there.
    fn proposed<'a>(&self, ports: &'a [PortInfo]) -> Option<&'a PortInfo> {
        self.last.as_ref()?.candidates(ports).first().copied()
    }

    /// Returns the port that a confirmation opens.
    fn selected(&self) -> Option<&PortInfo> {
        let Ports::Listed(ports) = &self.ports else {
            return None;
        };
        let chosen = self.chosen.as_ref();
        let chosen = chosen.and_then(|path| ports.iter().find(|port| port.path == *path));
        chosen.or_else(|| self.proposed(ports))
    }

    /// Shows the question. Returns the answer and the place of the dialog.
    pub fn ask(&mut self, ctx: &Context) -> (Option<Choice>, Rect) {
        self.is_new |= self.ports.poll();
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading("Connect device");
            ui.add_space(8.0);
            self.list(ui);
            ui.add_space(12.0);
            self.buttons(ui)
        });
        let closed = modal.should_close().then_some(Choice::Cancel);
        (modal.inner.or(closed), modal.response.rect)
    }

    fn list(&mut self, ui: &mut Ui) {
        let ports = match &self.ports {
            Ports::Listing(_) => {
                ui.label("Listing the ports");
                return;
            }
            Ports::Failed(error) => {
                let text = RichText::new(error).color(ui.visuals().error_fg_color);
                ui.add(Label::new(text).wrap());
                return;
            }
            Ports::Listed(ports) => ports,
        };
        if ports.is_empty() {
            ui.label("The computer has no serial port");
        } else {
            ui.label("Port of the device:");
        }
        let proposed = self.proposed(ports);
        let selected = self.selected();
        let mut clicked = None;
        let list = ScrollArea::vertical().max_height(HEIGHT);
        list.show(ui, |ui| {
            // The names of a device can be longer than the dialog is wide.
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            for (index, port) in ports.iter().enumerate() {
                let mut text = port.path.display().to_string();
                if let PortKind::Usb(device) = &port.kind {
                    text = format!("{text}, {device}");
                    if let Some(interface) = device.interface
                        && ports.iter().any(|other| other.is_sibling(port))
                    {
                        text += &format!(", interface {interface}");
                    }
                }
                if Some(port) == proposed {
                    text += " (last used with this project)";
                }
                let is_selected = Some(port) == selected;
                let radio = ui.add(RadioButton::new(is_selected, text));
                // Not the button: a key that is still down would connect at once.
                let is_first = is_selected || (selected.is_none() && index == 0);
                if self.is_new && is_first {
                    radio.request_focus();
                    radio.scroll_to_me(Some(Align::Center));
                }
                if radio.clicked() {
                    clicked = Some(port.path.clone());
                }
            }
        });
        if let Some(last) = &self.last
            && proposed.is_none()
        {
            ui.add_space(4.0);
            let name = match last {
                PortIdentity::Usb { serial, .. } => format!("serial {serial}"),
                PortIdentity::Path(path) => path.display().to_string(),
            };
            let text = format!("Last device of the project is not there: {name}");
            ui.add(Label::new(RichText::new(text).weak()).wrap());
        }
        if clicked.is_some() {
            self.chosen = clicked;
        }
    }

    fn buttons(&mut self, ui: &mut Ui) -> Option<Choice> {
        let is_new = std::mem::take(&mut self.is_new);
        let selected = self.selected().cloned();
        let mut answer = None;
        ui.horizontal(|ui| {
            let connect = ui.add_enabled(selected.is_some(), Button::new("Connect"));
            let connect = connect.on_hover_text("Open the port and read the state of the device");
            let connect = connect.on_disabled_hover_text("No selected port");
            if connect.clicked() {
                answer = selected.map(Choice::Connect);
            }
            let is_listing = matches!(self.ports, Ports::Listing(_));
            let again = ui.add_enabled(!is_listing, Button::new("List again"));
            let again = again.on_disabled_hover_text("The list is not complete yet");
            if again.clicked() {
                self.ports = Ports::list(self.access.clone(), self.wake.clone());
            }
            let cancel = ui.button("Cancel").on_hover_text("Escape");
            let has_ports = matches!(&self.ports, Ports::Listed(ports) if !ports.is_empty());
            if is_new && !has_ports {
                cancel.request_focus();
            }
            if cancel.clicked() {
                answer = Some(Choice::Cancel);
            }
        });
        answer
    }
}
