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

//! Panel with the state of the device, and its line in the status bar.

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{Button, Grid, Label, Rect, RichText, ScrollArea, Ui, WidgetInfo};
use egui_phosphor::regular as icon;
use nf_device::connect::{PortInfo, PortKind};
use nf_device::show;
use nfcp::state::ChipId;

use super::compare::{Basis, Place, Relation, Verdict};
use super::worker::End;
use super::{Act, Board, Cause, DeployWanted, Device, Link, files, params};
use crate::bars::counted;
use crate::command::{Request, ViewCommand};
use crate::dock::PanelKind;
use crate::document::Document;
use crate::focus::revealing;
use crate::jump::description;

/// Width of the names of the values.
const NAMES: f32 = 64.0;
/// Least width of the text in the status bar. In less, the icon stands alone.
const LEAST: f32 = 70.0;
/// Greatest number of refused sources in a tooltip.
const REFUSED: usize = 12;
/// Height of the panel from which on its buttons stay when the content scrolls.
const LOW: f32 = 280.0;

/// Device as the window shows it in a frame.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub device: &'a Device,
    /// Comparison with the open project; `None` without a present state.
    pub verdict: Option<&'a Verdict>,
}

/// Shows the connection.
///
/// Lines come and go without the user, such as those about a lost link or the comparison with the
/// project. No button is below one of them, except for those of the params, so that a click finds
/// the button that the user has seen.
pub fn show(ui: &mut Ui, view: View<'_>, document: Option<&Document>, requests: &mut Vec<Request>) {
    let device = view.device;
    // Shorter content moves a panel that the user has scrolled. In a low panel, the content would
    // have no place beside the buttons.
    let is_low = ui.available_height() < LOW;
    if !is_low {
        buttons(ui, device, document, requests);
        ui.separator();
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        revealing(ui, |ui| {
            if is_low {
                buttons(ui, device, document, requests);
                ui.separator();
            }
            content(ui, view, document, requests);
        });
    });
}

/// Shows the buttons that are there in every state, each one always at the same place, and below
/// them what the user has to know of an update or a deployment.
fn buttons(ui: &mut Ui, device: &Device, document: Option<&Document>, requests: &mut Vec<Request>) {
    ui.horizontal(|ui| match &device.link {
        Link::Disconnected(_) => connect(ui, device, requests),
        Link::Opening { .. } | Link::Working { .. } => disconnect(ui, device, requests),
        Link::Connected { board, .. } | Link::Lost { board, .. } => {
            disconnect(ui, device, requests);
            age(ui, board);
        }
    });
    // Work on the device as a whole. A button that cannot act now is dimmed and not left out, as
    // the row would have others at its place.
    ui.horizontal_wrapped(|ui| {
        update(ui, requests);
        let deploy = (
            "Deploy...",
            "Write the project to the device. A question comes first",
        );
        let barrier = device.deployment_barrier(document);
        ask(ui, DeployWanted::Deployment, deploy, barrier, requests);
        let restart = (
            "Restart device...",
            "Start the device again with its files. A question comes first",
        );
        let barrier = device.restart_barrier();
        ask(ui, DeployWanted::Restart, restart, barrier, requests);
    });
    live(ui, device, requests);
    device.updates.summary(ui);
    if device.deployments.is_leaving() {
        let text = "Deployment failed. The device is asked for its state, which can take minutes";
        ui.add(Label::new(text).wrap());
    }
}

/// Shows what is known of the device.
fn content(ui: &mut Ui, view: View<'_>, document: Option<&Document>, requests: &mut Vec<Request>) {
    let View { device, verdict } = view;
    match &device.link {
        Link::Disconnected(cause) => {
            ui.label("Not connected");
            if let Cause::Ended(end) = cause {
                error(ui, ended(end));
                if let End::Silent { others, .. } = end {
                    self::others(ui, others);
                }
            }
        }
        Link::Opening { port, .. } => {
            ui.add(Label::new(format!("Connecting to {}", port.path.display())).wrap());
        }
        Link::Working {
            kind, port, board, ..
        } => {
            let path = port.path.display();
            let text = format!("{} in place of connection at {path}", kind.title());
            ui.add(Label::new(text).wrap());
            ui.separator();
            ui.weak("Last state");
            state(ui, port, board);
        }
        Link::Connected {
            port,
            board,
            refusal,
            contents,
            ..
        } => {
            files::show(ui, &contents.folders, device.file(), requests);
            ui.separator();
            if let Some(verdict) = verdict {
                compared(ui, verdict, document, requests);
            }
            if let Some(reason) = refusal {
                error(ui, format!("Device gives no state: {reason}"));
            }
            ui.separator();
            state(ui, port, board);
            schedules(ui, board);
            ui.separator();
            let matched = device.matched();
            let refusals = &device.refusals;
            let relation = verdict.map(|verdict| &verdict.relation);
            let values = &contents.values;
            params::show(ui, values, matched, refusals, relation, document, requests);
        }
        Link::Lost {
            port, board, error, ..
        } => {
            let place = match port.usb_serial() {
                Some(serial) => format!("USB device with serial {serial}"),
                None => port.path.display().to_string(),
            };
            self::error(ui, format!("Link to device lost, next attempts at {place}"));
            ui.add(Label::new(RichText::new(error).weak()).wrap());
            ui.separator();
            ui.weak("Last state");
            state(ui, port, board);
            schedules(ui, board);
        }
    }
}

/// Shows the switch for the values at the wires, and what keeps them away. The text comes and goes
/// without the user: in a line of its own, it would move the buttons below.
fn live(ui: &mut Ui, device: &Device, requests: &mut Vec<Request>) {
    let live = device.live();
    ui.horizontal(|ui| {
        let mut is_on = live.is_on();
        let switch = ui.checkbox(&mut is_on, "Live values");
        let switch = switch.on_hover_text("Show the present values of the device at the wires");
        if switch.changed() {
            requests.push(Request::View(ViewCommand::ShowLiveValues(is_on)));
        }
        let refused = live.refused().count();
        let capture = device.capture_text(ui.ctx());
        let text = match (capture, live.reason(), refused) {
            (Some(text), ..) => text,
            (None, Some(reason), _) => reason.to_owned(),
            (None, None, 0) => return,
            (None, None, _) => format!("{} without a value", counted(refused, "source")),
        };
        let label = Label::new(RichText::new(&text).weak()).truncate();
        let label = ui.add(label.show_tooltip_when_elided(false));
        label.on_hover_ui(|ui| {
            ui.label(&text);
            for (source, reason) in live.refused().take(REFUSED) {
                ui.label(format!("No value of {source}: {reason}"));
            }
            if refused > REFUSED {
                ui.label(format!("{} more", refused - REFUSED));
            }
        });
    });
}

fn error(ui: &mut Ui, text: String) {
    let text = RichText::new(text).color(ui.visuals().error_fg_color);
    ui.add(Label::new(text).wrap());
}

fn connect(ui: &mut Ui, device: &Device, requests: &mut Vec<Request>) {
    let job = device.job();
    let button = ui.add_enabled(job.is_none(), Button::new("Connect..."));
    let mut button = button.on_hover_text("Choose the port of a device");
    if let Some(job) = job {
        button = button.on_disabled_hover_text(job.barrier());
    }
    if button.clicked() {
        requests.push(Request::ChooseDevice);
    }
}

fn disconnect(ui: &mut Ui, device: &Device, requests: &mut Vec<Request>) {
    let barrier = if device.updates.is_writing() {
        Some("Firmware is being written")
    } else if device.deployments.is_replacing() {
        Some("Files are being replaced")
    } else {
        None
    };
    let button = ui.add_enabled(barrier.is_none(), Button::new("Disconnect"));
    let button = button.on_disabled_hover_text(barrier.unwrap_or_default());
    if button.clicked() {
        requests.push(Request::Disconnect);
    }
}

/// Shows the way to the window for updates.
fn update(ui: &mut Ui, requests: &mut Vec<Request>) {
    let button = ui.button("Update firmware...");
    let button = button.on_hover_text("Write a firmware build or a backup to the board");
    if button.clicked() {
        requests.push(Request::Device(Act::OpenUpdate));
    }
}

/// Shows the way to the question before a deployment or a restart, or why there is none now.
fn ask(
    ui: &mut Ui,
    wanted: DeployWanted,
    (label, hint): (&str, &str),
    barrier: Option<&'static str>,
    requests: &mut Vec<Request>,
) {
    let button = ui.add_enabled(barrier.is_none(), Button::new(label));
    let button = button.on_hover_text(hint);
    let button = button.on_disabled_hover_text(barrier.unwrap_or_default());
    if button.clicked() {
        requests.push(Request::Device(Act::Open(wanted)));
    }
}

/// Shows the age of an old state in a line that is there in any case. It comes and goes with the
/// time alone: in a line of its own, it would move the buttons below between the look of the user
/// and the click.
fn age(ui: &mut Ui, board: &Board) {
    let Some(age) = board.age() else {
        ui.ctx().request_repaint_after(super::FRESH);
        return;
    };
    // A silent device wakes the window no more.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    let text = format!("State is {} s old", age.as_secs());
    let text = RichText::new(text).color(ui.visuals().warn_fg_color);
    ui.add(Label::new(text).truncate());
}

/// Returns why a connection has ended.
fn ended(end: &End) -> String {
    match end {
        End::Failed(error) | End::Silent { error, .. } => error.clone(),
        End::BootLoader => "[update error]: Connection ended, no firmware after update".to_owned(),
        End::OtherChip {
            path,
            expected,
            found,
        } => {
            let [expected, found] = [expected, found].map(chip);
            let path = path.display();
            format!(
                "[device error]: Connection ended, other chip at {path}: expected ID {expected}, \
                 found {found}"
            )
        }
    }
}

/// Names the other ports of a silent device.
fn others(ui: &mut Ui, others: &[PathBuf]) {
    let paths: Vec<String> = others
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let name = match paths.len() {
        0 => return,
        1 => "another port",
        _ => "other ports",
    };
    let text = format!("Device has {name}: {}", paths.join(", "));
    ui.add(Label::new(text).wrap());
}

fn chip(chip: &Option<ChipId>) -> String {
    chip.as_ref().map_or("none".to_owned(), ChipId::to_string)
}

/// Tells how the device compares with the project.
fn compared(
    ui: &mut Ui,
    verdict: &Verdict,
    document: Option<&Document>,
    requests: &mut Vec<Request>,
) {
    let relation = &verdict.relation;
    let color = match relation {
        Relation::Same(_) => ui.visuals().strong_text_color(),
        Relation::Stopped | Relation::NoOutput(_) => ui.visuals().error_fg_color,
        Relation::OtherValues(_)
        | Relation::UnknownValues(_)
        | Relation::Differs(..)
        | Relation::OtherConfiguration(_)
        | Relation::ProjectErrors => ui.visuals().warn_fg_color,
        Relation::NoProject
        | Relation::Loading
        | Relation::Checking
        | Relation::Comparing(_)
        | Relation::SameValues(_) => ui.visuals().text_color(),
    };
    ui.add(Label::new(RichText::new(relation.text()).color(color)).wrap());
    // The text of a stopped load above this button is always the same.
    if let Some(place) = &verdict.place {
        self::place(ui, place, document, requests);
        ui.add_space(4.0);
    }
    if relation.basis() == Some(Basis::Unsaved) {
        let text = "Compared with the unsaved changes of the project";
        ui.add(Label::new(RichText::new(text).weak()).wrap());
    }
    if let Some(firmware) = &verdict.firmware {
        let text = format!(
            "Other firmware than the catalog of the project: device {}, catalog {}",
            firmware.device, firmware.catalog
        );
        let text = RichText::new(text).color(ui.visuals().warn_fg_color);
        ui.add(Label::new(text).wrap());
    }
}

/// Shows the values of the state with the words of `nfdevice info`.
fn state(ui: &mut Ui, port: &PortInfo, board: &Board) {
    let state = board.state();
    let port = match &port.kind {
        PortKind::Usb(device) => {
            let mut device = device.clone();
            // The line of the chip has the same number.
            let id = chip(&board.run.chip);
            device.serial.take_if(|serial| *serial == id);
            format!("{}\n{device}", port.path.display())
        }
        PortKind::Other => port.path.display().to_string(),
    };
    let load = show::load(&state.load);
    let mut rows = vec![
        ("Target", state.target.clone()),
        ("Chip ID", chip(&board.run.chip)),
        ("Port", port),
        ("Version", state.identity.version.to_string()),
        ("Build", state.identity.build_id.to_string()),
        ("Load", load),
        ("Stages", format!("{} started", state.stages)),
        ("Uptime", show::seconds(state.health.uptime)),
        ("Reset", state.health.reset_cause.to_string()),
        ("Heap", show::heap(&state.health)),
    ];
    if board.run.restarts > 0 {
        let restarts = counted(board.run.restarts, "restart");
        rows.push(("Restarts", format!("{restarts} since the connection")));
    }
    for (name, value) in rows {
        ui.horizontal_top(|ui| {
            let start = ui.cursor().left();
            ui.weak(name);
            ui.add_space((start + NAMES - ui.cursor().left()).max(0.0));
            ui.add(Label::new(value).wrap());
        });
    }
}

/// Leads to the item at which the load has stopped, or tells why there is none.
fn place(ui: &mut Ui, place: &Place, document: Option<&Document>, requests: &mut Vec<Request>) {
    ui.add_space(4.0);
    match place {
        Place::Unknown(reason) => {
            ui.add(Label::new(RichText::new(reason).weak()).wrap());
        }
        Place::Item { site, .. } => {
            let text = format!("{} {}", icon::ARROW_SQUARE_OUT, description(site));
            let button = ui.add(Button::new(text).wrap());
            button.widget_info(|| {
                let role = eframe::egui::Role::Button;
                WidgetInfo::labeled(role, true, description(site))
            });
            let shown = document.and_then(Document::shown);
            if button.clicked()
                && let Some(shown) = shown
            {
                requests.push(Request::View(ViewCommand::ShowSite {
                    version: shown.version(),
                    site: site.clone(),
                }));
            }
        }
    }
}

fn schedules(ui: &mut Ui, board: &Board) {
    let schedules = &board.state().schedules;
    if schedules.is_empty() {
        return;
    }
    ui.separator();
    // The table can be wider than the panel.
    ScrollArea::horizontal().show(ui, |ui| {
        let grid = Grid::new("schedules").striped(true);
        grid.show(ui, |ui| {
            for title in show::SCHEDULE_TITLES {
                ui.weak(title);
            }
            ui.end_row();
            for schedule in schedules {
                for value in show::schedule(schedule) {
                    ui.label(value);
                }
                ui.end_row();
            }
        });
    });
}

/// Shows the connection in the rest of the status bar. Returns its place.
pub fn status(ui: &mut Ui, view: View<'_>, requests: &mut Vec<Request>) -> Rect {
    let View {
        device, verdict, ..
    } = view;
    let visuals = ui.visuals();
    let (error, warning) = (visuals.error_fg_color, visuals.warn_fg_color);
    let (text, color) = match &device.link {
        Link::Disconnected(cause) => match (device.job(), cause) {
            (Some(job), _) => (job.title().to_owned(), None),
            (None, Cause::User) => ("Not connected".to_owned(), None),
            (None, Cause::Ended(_)) => ("Connection ended".to_owned(), Some(error)),
        },
        Link::Opening { .. } => ("Connecting".to_owned(), None),
        Link::Connected { board, .. } => {
            let relation = verdict.map(|verdict| &verdict.relation);
            let color = match relation {
                Some(Relation::Stopped) => Some(error),
                Some(
                    Relation::OtherValues(_)
                    | Relation::Differs(..)
                    | Relation::OtherConfiguration(_),
                ) => Some(warning),
                _ => None,
            };
            let short = relation.map_or("connected".into(), Relation::short);
            (format!("{}: {short}", board.state().target), color)
        }
        Link::Working { kind, board, .. } => {
            let text = format!("{}: {}", board.state().target, kind.name());
            (text, None)
        }
        Link::Lost { board, .. } => (format!("{}: link lost", board.state().target), Some(error)),
    };
    let rich = if ui.available_width() < LEAST {
        RichText::new(icon::PLUGS)
    } else {
        RichText::new(format!("{} {text}", icon::PLUGS))
    };
    let rich = color
        .into_iter()
        .fold(rich, |rich, color| rich.color(color));
    let button = Button::new(rich).truncate().frame_when_inactive(false);
    let button = ui.add(button);
    button.widget_info(|| WidgetInfo::labeled(eframe::egui::Role::Button, true, &text));
    let place = button.rect;
    if button.on_hover_text(text).clicked() {
        let command = ViewCommand::OpenPanel(PanelKind::Device);
        requests.push(Request::View(command));
    }
    place
}
