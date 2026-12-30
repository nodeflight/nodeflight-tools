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

//! Looks between the other work of a session, and what the work leaves of it.

use nf_device::signals::{DEFAULT_RATE, Selection};
use nfcp::file::DevicePath;
use nfcp::monitor::Source as Signal;
use nfcp::simulator::MonitorSetup;
use nfcp::state::{Spans, Timing};

use super::*;
use crate::device::DeviceFile;
use crate::device::content::FileState;
use crate::device::values::Source as Files;
use crate::device::worker::{Plotted, Request, Sought, Ticket};

const LARGE: &str = "/ext/large.txt";
/// Start of a stream, and its end.
const STREAM: (u8, u8) = (3, 3);
const STOP: (u8, u8) = (3, 4);

fn path(text: &str) -> DevicePath {
    DevicePath::new(text).unwrap()
}

/// Puts a file on the device whose read takes several requests.
fn add_large(window: &Window) {
    window.simulator().put(LARGE, &vec![b'x'; 40_000]);
}

#[track_caller]
fn failure(window: &Window) -> &str {
    match &window.device.file().expect("file is open").state {
        FileState::Failed(reason) => reason,
        FileState::Read { .. } => panic!("file was read"),
        FileState::Reading { .. } => panic!("file is being read"),
    }
}

#[test]
fn a_look_ends_the_read_of_the_user() {
    let mut window = Window::new("look_read");
    add_large(&window);
    let stopped = window.site.stop_at(Some(READ), 2);
    assert!(window.device.read_file(path(LARGE)));
    stopped.wait();
    let mark = window.mark();
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    stopped.release();
    window.until_question();
    let expected = "[file error]: Read ended by look before deployment";
    assert_eq!(failure(&window), expected);
    // The session goes on.
    window.pass();
    assert_eq!(window.run().losses, 0);
    assert!(window.device.read_file(path(LARGE)));
    window.until("file", |device| {
        matches!(device.file().unwrap().state, FileState::Read { .. })
    });
    window.assert_untouched(mark);
}

/// Without files, the look for a restart disturbs no read.
#[test]
fn a_look_for_a_restart_leaves_the_read_of_the_user() {
    let mut window = Window::new("look_restart");
    add_large(&window);
    let stopped = window.site.stop_at(Some(READ), 2);
    assert!(window.device.read_file(path(LARGE)));
    stopped.wait();
    window.device.open_restart(None).unwrap();
    stopped.release();
    window.until_question();
    window.until("file", |device| {
        matches!(device.file().unwrap().state, FileState::Read { .. })
    });
}

#[test]
fn a_read_of_the_window_goes_on_after_a_look() {
    let mut window = Window::new("look_background");
    add_large(&window);
    let stopped = window.site.stop_at(Some(READ), 2);
    let worker = window.device.link.worker().unwrap();
    worker.ask(Request::Digest(path(LARGE)));
    stopped.wait();
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    stopped.release();
    window.until_question();
    window.until("digest", |device| match &device.link {
        Link::Connected { contents, .. } => {
            matches!(contents.digests.get(LARGE), Some(DeviceFile::Read(_)))
        }
        _ => false,
    });
}

#[test]
fn a_restart_of_the_device_during_a_look_ends_it() {
    let mut window = Window::new("look_restarted");
    let device = window.site.device.clone();
    window.site.at(Some(CHECKSUM), 1, move || device.restart());
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    let outcome = window.finish();
    assert!(matches!(outcome, Outcome::NoQuestion(_)), "{outcome:?}");
    window.pass();
    assert_eq!(window.count(0, WRITE), 0);
}

#[test]
fn a_look_for_an_earlier_run_is_refused() {
    let mut window = Window::new("look_run");
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    window.site.device.restart();
    stopped.release();
    let outcome = window.finish();
    assert!(matches!(outcome, Outcome::NoQuestion(_)), "{outcome:?}");
    window.pass();
}

#[test]
fn a_question_tells_the_values_that_the_restart_drops() {
    let mut window = Window::new("dropped");
    window.pass();
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    let ticket = window
        .device
        .ask(|ticket| {
            Request::Values(crate::device::worker::Task {
                ticket,
                run: Run {
                    chip: nfcp::state::ChipId::new(&[0xa1, 0xb2]),
                    restarts: 0,
                    losses: 0,
                },
                job: crate::device::worker::Job::Set {
                    name: nfcp::param::ParameterName::new("gen_amp").unwrap(),
                    seen: Value::Float(1.0),
                    new: Value::Float(3.0),
                },
            })
        })
        .unwrap();
    assert!(ticket.0 > 0);
    stopped.release();
    // The look sees the write from before it.
    window.ask();
    let Dropped::Unknown { reasons, writes } = window.question().dropped() else {
        panic!("configuration was not asked for");
    };
    let expected = ["[device error]: Configuration of device not read yet"];
    assert_eq!(
        (&reasons[..], *writes),
        (&expected.map(String::from)[..], Some(1))
    );

    let Link::Connected {
        worker, contents, ..
    } = &mut window.device.link
    else {
        unreachable!()
    };
    let ticket = Ticket(1_000_000);
    contents.values.ask(ticket, Files::Card);
    worker.ask(Request::Running {
        ticket,
        deployed: None,
    });
    window.until("values", |device| match device.deployments().phase() {
        Phase::Question(question) => matches!(question.dropped(), Dropped::Known(_)),
        _ => false,
    });
    let Dropped::Known(changes) = window.question().dropped() else {
        unreachable!()
    };
    let changed = changes.changed.iter();
    let changed: Vec<_> = changed
        .map(|own| (own.name.as_str(), own.start, own.device))
        .collect();
    let expected = ("gen_amp", Value::Float(1.0), Value::Float(3.0));
    assert_eq!(changed, [expected]);

    // A question for a restart without a project compares nothing.
    window.device.open_restart(None).unwrap();
    window.until_question();
    window.pass();
    let Dropped::Unknown { reasons, writes } = window.question().dropped() else {
        panic!("no project to compare");
    };
    assert_eq!(*reasons, ["[deploy error]: Missing build of project"]);
    assert_eq!(*writes, Some(1));
}

#[test]
fn a_deployment_ends_the_reads_of_the_session() {
    let mut window = Window::new("read_ended");
    add_large(&window);
    window.ask();
    let stopped = window.site.stop_at(Some(READ), 2);
    assert!(window.device.read_file(path(LARGE)));
    stopped.wait();
    window.begin();
    stopped.release();
    window.assert_deployed();
    let reason = failure(&window);
    let expected = [
        "[file error]: Read ended by deployment",
        "[device error]: Request ended by deployment",
    ];
    assert!(expected.contains(&reason), "{reason}");
}

/// Returns the places of the requests of an operation.
fn places(window: &Window, operation: (u8, u8)) -> Vec<usize> {
    let operations = window.site.device.operations(0).into_iter().enumerate();
    let own = operations.filter(|(_, own)| *own == operation);
    own.map(|(place, _)| place).collect()
}

/// Gives the device two monitors and schedules that run. A restart drops them.
fn run_schedules(window: &Window) {
    let spans = |time| Spans {
        last: time,
        max: time,
    };
    window.simulator().configure(|setup| {
        setup.monitors = ["mon", "plot"]
            .map(|name| MonitorSetup {
                name: name.to_owned(),
                channels: 4,
                buffer: 4096,
            })
            .into();
        for schedule in &mut setup.schedules {
            schedule.timing = Timing::Running {
                runs: 2,
                period: spans(Duration::from_millis(2)),
                execution: spans(Duration::from_micros(20)),
            };
        }
    });
}

fn show(window: &Window) {
    let worker = window.device.link.worker().unwrap();
    worker.ask(Request::Show(Sought {
        run: window.run(),
        sources: vec![Signal::new("@gen_amp").unwrap()],
    }));
}

fn plot(window: &Window) {
    let worker = window.device.link.worker().unwrap();
    worker.ask(Request::Plot(Some(Plotted {
        ticket: Ticket(1_000_000),
        run: window.run(),
        selection: Selection {
            schedules: Vec::new(),
            sources: vec![Signal::new("@gen_amp").unwrap()],
            rate: DEFAULT_RATE,
        },
    })));
}

/// Returns a window that reads values in a stream.
fn streaming(name: &str) -> Window {
    let mut window = Window::new(name);
    run_schedules(&window);
    window.site.device.restart();
    run_schedules(&window);
    window.until("restart", |device| match &device.link {
        Link::Connected { board, .. } => board.run.restarts == 1,
        _ => false,
    });
    window.pass();
    show(&window);
    window.pass();
    assert_eq!(places(&window, STREAM).len(), 1);
    window
}

#[test]
fn live_values_stop_before_the_deployment_and_come_back() {
    let mut window = streaming("live");
    window.ask();
    // The look leaves the stream.
    assert!(places(&window, STOP).is_empty());
    window.begin();
    window.assert_deployed();
    let stops = places(&window, STOP);
    assert_eq!(stops.len(), 1);
    assert!(stops[0] < places(&window, WRITE)[0]);

    run_schedules(&window);
    window.pass();
    show(&window);
    window.pass();
    assert_eq!(places(&window, STREAM).len(), 2);
}

/// The thread has taken the deployment, and the port is not free yet.
#[test]
fn a_link_that_is_lost_at_the_end_of_the_stream_starts_nothing() {
    let mut window = streaming("live_lost");
    window.ask();
    let mark = window.mark();
    let device = window.site.device.clone();
    window.site.at(Some(STOP), 1, move || {
        device.unplug(Some(0));
    });
    window.begin();
    window.assert_unstarted(Unstarted::Link);
    window.plug();
    window.pass();
    window.assert_untouched(mark);
    assert!(!window.gaps().contains(&DEPLOYMENT.to_owned()));
}

/// Returns a window that reads values in a stream, and has another one for the plot.
fn plotting(name: &str) -> Window {
    let mut window = streaming(name);
    plot(&window);
    window.pass();
    assert_eq!(places(&window, STREAM).len(), 2);
    window
}

#[test]
fn a_plot_stops_before_the_deployment_and_comes_back() {
    let mut window = plotting("plot");
    window.ask();
    // The look leaves both streams.
    assert!(places(&window, STOP).is_empty());
    window.begin();
    window.assert_deployed();
    let stops = places(&window, STOP);
    assert_eq!(stops.len(), 2);
    assert!(stops[1] < places(&window, WRITE)[0]);

    run_schedules(&window);
    window.pass();
    plot(&window);
    window.pass();
    assert_eq!(places(&window, STREAM).len(), 3);
}

/// The session is over after the first stream, so nothing waits for the end of the other one.
#[test]
fn a_link_that_is_lost_at_the_end_of_the_first_stream_starts_nothing() {
    let mut window = plotting("plot_lost");
    window.ask();
    let mark = window.mark();
    let device = window.site.device.clone();
    window.site.at(Some(STOP), 1, move || {
        device.unplug(Some(0));
    });
    window.begin();
    window.assert_unstarted(Unstarted::Link);
    window.plug();
    window.pass();
    window.assert_untouched(mark);
}

#[test]
fn both_streams_go_on_after_a_refused_restart() {
    let mut window = plotting("plot_refused");
    window.ask_restart();
    window.set(3.0);
    let mark = window.mark();
    window.begin();
    window.until("answer", |device| !device.deployments().is_working());
    window.until_question();
    window.assert_changed(&Changed::Parameters);
    assert_eq!(places(&window, STOP).len(), 2);
    // The window does not ask for them again.
    window.pass();
    window.pass();
    assert_eq!(places(&window, STREAM).len(), 4);
    window.assert_untouched(mark);
}
