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

//! The window as the user sees and uses it.

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Theme, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use nf_device::observer::{Progress, Step};
use nf_dfu::simulator::Fault;

use super::common::board::BOARD;
use super::*;
use crate::device::update::{Choice, show};

/// Name of the button for the board of the tests.
const START: &str = "Update NUCLEO-F746ZG test bed";
const WRITE: &str = "Write to NUCLEO-F746ZG test bed";

/// What the owner of the window has.
struct Owner {
    update: Update,
    backups: PathBuf,
    /// What the user has done.
    acts: Vec<Act>,
    /// Width that the content has taken.
    width: f32,
}

type Screen = Harness<'static, Owner>;

fn screen(update: Update, backups: &Path) -> Screen {
    screen_in(update, backups, vec2(460.0, 700.0), Theme::Light)
}

fn screen_in(update: Update, backups: &Path, size: Vec2, theme: Theme) -> Screen {
    let owner = Owner {
        update,
        backups: backups.to_owned(),
        acts: Vec::new(),
        width: 0.0,
    };
    let harness = Harness::builder()
        .with_size(size)
        .with_step_dt(0.1)
        .with_theme(theme)
        .with_context_setup(crate::theme::install)
        .build_ui_state(
            |ui, owner: &mut Owner| {
                let act = show(ui, &mut owner.update, &mut owner.backups);
                owner.acts.extend(act);
                owner.width = ui.min_rect().width();
            },
            owner,
        );
    let mut screen = harness;
    rest(&mut screen);
    screen
}

/// Lets the time pass in which the start button takes no click.
fn rest(screen: &mut Screen) {
    screen.run_steps(8);
}

fn acts(screen: &mut Screen) -> Vec<Act> {
    std::mem::take(&mut screen.state_mut().acts)
}

fn has(screen: &Screen, text: &str) -> bool {
    screen.query_all_by_label_contains(text).next().is_some()
}

fn click(screen: &mut Screen, name: &str) {
    screen.get_by_role_and_label(Role::Button, name).click();
    screen.run_steps(2);
}

#[test]
fn only_a_click_on_the_button_starts() {
    let case = Case::new("view_keys");
    let mut screen = screen(case.question(), &case.backups);
    // Nothing has the focus at first.
    let focused = |screen: &Screen| screen.ctx.memory(|memory| memory.focused());
    assert_eq!(focused(&screen), None);
    let keys = [Key::Enter, Key::Space];
    for key in keys {
        screen.key_press(key);
        rest(&mut screen);
    }
    for field in [
        "Output directory of firmware build",
        "Directory for backups",
    ] {
        let role = Role::MultilineTextInput;
        screen.get_by_role_and_label(role, field).focus();
        screen.step();
        assert!(focused(&screen).is_some());
        screen.key_press(Key::Enter);
        rest(&mut screen);
    }
    screen.get_by_role_and_label(Role::Button, START).focus();
    screen.step();
    for key in keys {
        screen.key_press(key);
        rest(&mut screen);
    }
    assert_eq!(acts(&mut screen), []);
    click(&mut screen, START);
    assert_eq!(acts(&mut screen), [Act::Start]);
}

/// The second click of a double click is not meant for what comes after the first one.
#[test]
fn a_new_question_takes_no_click_at_once() {
    let case = Case::new("view_guard");
    let mut screen = screen(case.question(), &case.backups);
    let connected = case.connected();
    screen.state_mut().update.poll(None);
    screen.state_mut().update.poll(Some(&connected));
    screen.step();
    click(&mut screen, START);
    assert_eq!(acts(&mut screen), []);
    rest(&mut screen);
    click(&mut screen, START);
    assert_eq!(acts(&mut screen), [Act::Start]);
}

#[test]
fn the_question_names_the_connected_board() {
    let case = Case::new("view_question");
    let mut screen = screen(case.question(), &case.backups);
    for text in [
        BOARD,
        "stm32f746xg",
        "0D0C0B0A0807060504030201",
        "usb0",
        "Program and /int of build bbbbbbbbbbbb",
    ] {
        assert!(has(&screen, text), "{text}");
    }
    let lost = "Present firmware cannot be restored from this computer";
    assert!(!has(&screen, lost));
    let toggle = "Write backup of present firmware";
    screen.get_by_label(toggle).click();
    screen.run_steps(2);
    assert!(has(&screen, lost) && !has(&screen, "Directory for backups"));
    screen.get_by_label("Keep").click();
    screen.run_steps(2);
    assert!(has(&screen, "Files of /int on board stay"));
    click(&mut screen, "Choose: Output directory of firmware build");
    assert_eq!(acts(&mut screen), [Act::Choose(Choice::Deployment)]);
    screen.get_by_label("Backup").click();
    screen.run_steps(2);
    let source = question(&screen.state().update).source().clone();
    assert_eq!(source, backup_source(Path::new("")));
    let start = screen.get_by_role_and_label(Role::Button, START);
    assert!(start.accesskit_node().is_disabled());
}

#[test]
fn a_question_without_a_device_leads_to_the_boot_loader() {
    let case = Case::new("view_look");
    case.board.press_button();
    let mut screen = screen(case.unconnected(), &case.backups);
    assert!(has(&screen, "nfdevice update --dfu"));
    let start = screen.get_by_role_and_label(Role::Button, "Update firmware");
    assert!(start.accesskit_node().is_disabled());
    click(&mut screen, "Board in boot loader");
    assert_eq!(acts(&mut screen), [Act::Look]);
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.flash[..16 << 10].fill(0xff));
    case.look(&mut screen.state_mut().update);
    settle(&mut screen.state_mut().update);
    rest(&mut screen);
    for text in [
        BOARD,
        "001-1",
        "No program that starts in flash",
        "Flash has no whole firmware",
    ] {
        assert!(has(&screen, text), "{text}");
    }
    click(&mut screen, WRITE);
    assert_eq!(acts(&mut screen), [Act::Start]);
    click(&mut screen, "Other board");
    assert_eq!(acts(&mut screen), [Act::LeaveBoard]);
}

#[test]
fn an_exception_is_a_box_with_its_reason() {
    let case = Case::new("view_exception");
    case.board.conditions().serial.replace(None);
    let mut screen = screen(case.question(), &case.backups);
    let accept = "Accept port that is not known as USB port of device";
    assert!(screen.query_by_label(accept).is_none());
    case.start(&mut screen.state_mut().update);
    screen.run_steps(2);
    assert!(has(
        &screen,
        "[port error]: Port usb0 not known as USB port"
    ));
    click(&mut screen, "Try again");
    assert_eq!(acts(&mut screen), [Act::Go(Way::TryAgain)]);
    case.go(&mut screen.state_mut().update, Way::TryAgain);
    rest(&mut screen);
    assert!(has(
        &screen,
        "[port error]: Port usb0 not known as USB port"
    ));
    screen.get_by_label(accept).click();
    screen.run_steps(2);
    let expected = [(Exception::Port, true)];
    assert_eq!(offered(&screen.state().update), expected);
}

#[test]
fn a_write_has_no_cancel() {
    let case = Case::new("view_write");
    let mut screen = screen(case.question(), &case.backups);
    let update = &mut screen.state_mut().update;
    assert!(update.act(Act::Start, &case.backups).is_some());
    screen.run_steps(2);
    let keep = "Keep USB cable in";
    assert!(!has(&screen, keep));
    click(&mut screen, "Cancel");
    assert_eq!(acts(&mut screen), [Act::Cancel]);
    let take = |screen: &mut Screen, report| {
        screen.state_mut().update.take(report);
        screen.run_steps(2);
    };
    let not_compared = Event::ExpectedChipNotCompared;
    take(&mut screen, Report::Event(not_compared));
    take(&mut screen, Report::Event(Event::Writing { sectors: 3 }));
    for step in [Step::Write, Step::Compare] {
        for done in [1, 2] {
            let progress = Progress {
                step,
                done,
                total: 2,
            };
            take(&mut screen, Report::Progress(progress));
            assert!(screen.query_by_label("Cancel").is_none());
            assert!(has(&screen, keep));
            assert!(has(&screen, "Device not compared, missing chip ID"));
            // The end of the comparison is not the one of the change.
            assert!(!has(&screen, "verified") && !has(&screen, "updated"));
        }
    }
    assert!(has(&screen, "Completing flash"));
    take(&mut screen, Report::Event(Event::FlashVerified));
    assert!(screen.query_by_label("Cancel").is_none());
}

#[test]
fn the_end_names_build_backup_and_what_was_not_compared() {
    let case = Case::without_loader_id("view_end");
    let mut update = case.question();
    let files = InternalFiles::Keep;
    update.question_mut().unwrap().set_internal(files);
    case.start(&mut update);
    let mut screen = screen(update, &case.backups);
    for text in [
        "Firmware updated",
        &format!("Firmware runs, build {}", case.new.id()),
        case.files()[0].to_str().unwrap(),
        "Chip ID not compared, unknown in boot loader",
        "Kept /int/modules, descriptions of another firmware",
        "Configuration loaded",
    ] {
        assert!(has(&screen, text), "{text}");
    }
    click(&mut screen, "Close");
    assert_eq!(acts(&mut screen), [Act::Close]);
}

#[test]
fn an_interrupted_write_has_its_ways() {
    let case = Case::new("view_repair");
    let mut update = case.question();
    case.board.dfu().inject(350, Fault::Unplug);
    case.start(&mut update);
    let mut screen = screen(update, &case.backups);
    assert!(has(&screen, "Update failed") && has(&screen, "Program "));
    for (name, way) in [
        ("Try again", Way::TryAgain),
        ("Restore backup", Way::RestoreBackup),
    ] {
        click(&mut screen, name);
        assert_eq!(acts(&mut screen), [Act::Go(way)]);
    }
    assert!(screen.query_by_label("Board in boot loader").is_none());
    case.go(&mut screen.state_mut().update, Way::TryAgain);
    rest(&mut screen);
    assert!(has(&screen, "Update of this board did not finish"));
    click(&mut screen, WRITE);
    assert_eq!(acts(&mut screen), [Act::Start]);
}

#[test]
fn long_names_do_not_widen_the_window() {
    let width = 300.0;
    let name = "W".repeat(300);
    let case = Case::with("view_long", |old, _| {
        let to = format!("name \"{name}\"");
        old.edit_internal("board.nfboard", "name \"NUCLEO-F746ZG test bed\"", &to);
    });
    let check = |update: Update| -> Update {
        let backups = PathBuf::from(format!("/{}", "b".repeat(200)));
        let size = vec2(width, 700.0);
        let mut screen = screen_in(update, &backups, size, Theme::Light);
        screen.run_steps(2);
        assert!(screen.state().width <= width, "{}", screen.state().width);
        std::mem::replace(&mut screen.state_mut().update, window())
    };
    case.board.press_button();
    let mut update = case.unconnected();
    case.look(&mut update);
    settle(&mut update);
    let mut update = check(update);
    assert_eq!(question(&update).board().unwrap().name(), Some(&*name));
    case.start(&mut update);
    let update = check(update);
    let refused = end(&update).refused();
    assert!(refused.is_some());
    let mut update = update;
    case.go(&mut update, Way::TryAgain);
    check(update);
    let mut update = case.unconnected();
    update.enter(format!("/{}", "a".repeat(200)).into());
    settle(&mut update);
    check(update);
}

#[test]
fn a_content_that_the_board_has_leaves_nothing_to_cancel() {
    let case = Case::new("view_unchanged");
    let mut screen = screen(case.question(), &case.backups);
    let update = &mut screen.state_mut().update;
    assert!(update.act(Act::Start, &case.backups).is_some());
    update.take(Report::Event(Event::FlashUnchanged));
    assert!(!update.is_writing());
    screen.run_steps(2);
    assert!(screen.query_by_label("Cancel").is_none());
    assert!(!has(&screen, "Keep USB cable in"));
}

/// A running board stops first. A board in the boot loader runs nothing until the end.
#[test]
fn every_board_has_the_warning_for_its_state() {
    const STOPS: &str = "Everything on the board stops, then it starts again with the new \
                         firmware. Vehicle has to be safe to approach: no propellers, or no \
                         motor power";
    const STARTS: &str = "The board starts its firmware at the end. Vehicle has to be safe to \
                          approach: no propellers, or no motor power";
    let warnings = |update: Update, case: &Case| {
        let screen = screen(update, &case.backups);
        [STOPS, STARTS].map(|warning| has(&screen, warning))
    };
    let case = Case::new("view_stops");
    assert_eq!(warnings(case.question(), &case), [true, false]);
    assert_eq!(warnings(case.unconnected(), &case), [false, false]);
    case.board.press_button();
    let mut update = case.unconnected();
    case.look(&mut update);
    settle(&mut update);
    assert!(matches!(question(&update).board(), Some(Board::Looked(_))));
    assert_eq!(warnings(update, &case), [false, true]);

    let case = Case::new("view_stops_repair");
    let mut update = case.question();
    case.board.dfu().inject(350, Fault::Unplug);
    case.start(&mut update);
    case.go(&mut update, Way::TryAgain);
    assert!(question(&update).is_repair());
    assert_eq!(warnings(update, &case), [false, true]);
}
