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

//! Live values of the thread, with a simulated device whose time passes only when a test
//! lets it.

/// Gives the fixtures of `nfdevice` their directory, which Cargo names only for programs in the
/// directory `tests`.
macro_rules! env {
    ("CARGO_TARGET_TMPDIR") => {
        &crate::device::worker::tests::scratch_root()
    };
    ($($name:tt)*) => {
        ::std::env!($($name)*)
    };
}

// Other tests of the editor have their own copy of the fixtures of its projects.
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/mod.rs"]
mod support;

#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/device.rs"]
mod device;

use nfcp::simulator::SignalOutput;

use super::*;
use device::{Bench, PORT, usb};
use support::Place;

/// Real time after which a message counts as missed.
const PATIENCE: Duration = Duration::from_secs(20);
/// Request that sets a param, by its class and operation.
const SET: (u8, u8) = (5, 3);
/// Class of the requests to a monitor.
const MONITOR: u8 = 3;
const STOP: u8 = 4;

const SIGNALS: [(&str, SignalOutput); 4] = [
    ("gen.out", SignalOutput::Float(|run| run.at.as_secs_f32())),
    ("lp/err.out", SignalOutput::Bool(|_| true)),
    ("lp/int.out", SignalOutput::Int(|_| -7)),
    ("gate.out", SignalOutput::NoValue),
];

/// Returns a directory for files of the tests, which is in the one of the build.
fn scratch_root() -> PathBuf {
    let program = std::env::current_exe().expect("program has a path");
    let directory = program
        .ancestors()
        .nth(2)
        .expect("program is in directory of build");
    directory.with_file_name("tmp")
}

/// Thread of a bench, with the last run that it has told of.
struct Test {
    bench: Bench,
    worker: Worker,
    run: Run,
    _place: Place,
}

impl Test {
    fn new(name: &str, channels: &[u8]) -> Self {
        let place = Place::new();
        let bench = Bench::running(name, &place);
        bench.monitor(channels, &SIGNALS);
        let access = Arc::new(bench.clone());
        let worker = Worker::start(access, usb(PORT, "Probe", "77"), None, Arc::new(|| {}));
        let run = Run {
            chip: None,
            restarts: 0,
            losses: 0,
        };
        let mut test = Self {
            bench,
            worker,
            run,
            _place: place,
        };
        test.until(|message| matches!(message, Message::Connected { .. }).then_some(()));
        // The thread reads the params once.
        test.until(|message| {
            matches!(message, Message::Parameters(DeviceParameters::Known(_))).then_some(())
        });
        test
    }

    /// Lets time pass until a message gives a result.
    #[track_caller]
    fn until<R>(&mut self, mut find: impl FnMut(&Message) -> Option<R>) -> R {
        let end = Instant::now() + PATIENCE;
        loop {
            while let Some(message) = self.worker.next() {
                if let Message::Connected { run, .. } | Message::State { run, .. } = &message {
                    self.run = run.clone();
                }
                if let Some(found) = find(&message) {
                    return found;
                }
            }
            assert!(Instant::now() < end, "missing message");
            self.bench.pass(Duration::from_millis(20));
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Lets this time pass, and returns the news of the live values.
    fn during(&mut self, duration: Duration) -> Vec<Result<Vec<Event>, String>> {
        let clock = self.bench.device().clock();
        let end = clock.now() + duration;
        let mut found = Vec::new();
        self.until(|message| {
            if let Message::Live { news, .. } = message {
                found.push(news.clone());
            }
            // A state comes each second.
            (clock.now() >= end).then_some(())
        });
        found
    }

    fn show(&self, names: &[&str]) {
        let sources = names.iter();
        let sources = sources.map(|name| Source::new(*name).expect("source is valid"));
        self.worker.ask(Request::Show(Sought {
            run: self.run.clone(),
            sources: sources.collect(),
        }));
    }

    /// Waits for a value of a source.
    #[track_caller]
    fn value(&mut self, name: &str) -> Value {
        let present = self.run.clone();
        let (run, value) = self.until(|message| {
            let Message::Live {
                run, news: Ok(all), ..
            } = message
            else {
                return None;
            };
            all.iter().find_map(|event| match event {
                Event::Reading { source, value } if source.as_str() == name => {
                    Some((run.clone(), *value))
                }
                _ => None,
            })
        });
        assert_eq!(run, present);
        value
    }

    /// Returns the operations since a number of them, as class and operation.
    fn operations(&self, start: usize) -> Vec<(u8, u8)> {
        self.bench.device().operations(start)
    }

    fn count(&self) -> usize {
        self.operations(0).len()
    }
}

fn is_reading(news: &Result<Vec<Event>, String>) -> bool {
    let mut events = news.iter().flatten();
    events.any(|event| matches!(event, Event::Reading { .. }))
}

#[test]
fn values_arrive_while_the_state_goes_on() {
    let mut test = Test::new("gui_live_values", &[16]);
    test.show(&["gen.out", "lp/err.out", "lp/int.out", "@lp/gain"]);
    assert_eq!(test.value("lp/err.out"), Value::Bool(true));
    assert_eq!(test.value("lp/int.out"), Value::Int(-7));
    assert_eq!(test.value("@lp/gain"), Value::Float(10.0));
    let Value::Float(first) = test.value("gen.out") else {
        panic!("output is a float");
    };
    let mut states = 0;
    test.until(|message| {
        states += usize::from(matches!(message, Message::State { .. }));
        (states == 3).then_some(())
    });
    let Value::Float(later) = test.value("gen.out") else {
        panic!("output is a float");
    };
    assert!(later > first + 1.0, "{first} {later}");
}

#[test]
fn more_sources_than_channels_take_turns() {
    let mut test = Test::new("gui_live_turns", &[2]);
    test.show(&["gen.out", "lp/err.out", "lp/int.out", "@lp/gain"]);
    for name in ["@lp/gain", "gen.out", "lp/int.out", "lp/err.out"] {
        test.value(name);
    }
}

#[test]
fn a_thread_without_sources_sends_what_it_did_before() {
    let mut test = Test::new("gui_live_off", &[16]);
    let start = test.count();
    assert!(test.during(Duration::from_secs(3)).is_empty());
    let classes = test.operations(start).into_iter().map(|(class, _)| class);
    assert!(!classes.into_iter().any(|class| class == MONITOR));
}

#[test]
fn the_stream_ends_when_no_source_is_shown() {
    let mut test = Test::new("gui_live_stop", &[16]);
    test.show(&["gen.out"]);
    test.value("gen.out");
    let start = test.count();
    test.show(&[]);
    test.during(Duration::from_secs(2));
    let operations = test.operations(start);
    let of_monitor = operations.iter().filter(|(class, _)| *class == MONITOR);
    assert_eq!(of_monitor.collect::<Vec<_>>(), [&(MONITOR, STOP)]);
    assert!(test.during(Duration::from_secs(2)).is_empty());
    // The next sources begin another stream.
    test.show(&["lp/int.out"]);
    test.value("lp/int.out");
}

#[test]
fn writes_go_before_the_live_values() {
    let mut test = Test::new("gui_live_write", &[2]);
    test.show(&["gen.out", "lp/err.out", "lp/int.out", "@lp/gain"]);
    test.value("gen.out");
    // The time stands still, so the thread finds all of them at once.
    let start = test.count();
    let set = |ticket: u64, seen: f32, new: f32| {
        Request::Values(Task {
            ticket: Ticket(ticket),
            run: test.run.clone(),
            job: Job::Set {
                name: ParameterName::new("lp/gain").expect("name is valid"),
                seen: Value::Float(seen),
                new: Value::Float(new),
            },
        })
    };
    for (ticket, seen, new) in [(1, 10.0, 11.0), (2, 11.0, 12.0), (3, 12.0, 13.0)] {
        test.worker.ask(set(ticket, seen, new));
    }
    let result = test.until(|message| match message {
        Message::Answer(Answer::Values { ticket, result }) if ticket.0 == 3 => Some(result.clone()),
        _ => None,
    });
    assert_eq!(result, Ok(()));
    let operations = test.operations(start);
    let sets = operations.iter().enumerate();
    let sets = sets.filter(|(_, own)| **own == SET).map(|(index, _)| index);
    let sets: Vec<usize> = sets.collect();
    assert_eq!(sets.len(), 3);
    let between = &operations[sets[0]..sets[2]];
    assert!(!between.iter().any(|(class, _)| *class == MONITOR));
    assert_eq!(test.value("@lp/gain"), Value::Float(13.0));
}

#[test]
fn a_restart_ends_the_values_of_the_run() {
    let mut test = Test::new("gui_live_restart", &[16]);
    test.show(&["gen.out"]);
    test.value("gen.out");
    let before = test.run.clone();
    test.bench.device().restart();
    test.bench.run_schedules();
    test.until(|message| match message {
        Message::State { run, .. } => (*run != before).then_some(()),
        _ => None,
    });
    assert_eq!(test.run.restarts, before.restarts + 1);
    // The window has not asked for this run.
    assert!(!test.during(Duration::from_secs(3)).iter().any(is_reading));
    test.show(&["gen.out"]);
    test.value("gen.out");
}

#[test]
fn a_lost_link_ends_the_values_of_the_run() {
    let mut test = Test::new("gui_live_lost", &[16]);
    test.show(&["gen.out"]);
    test.value("gen.out");
    test.bench.device().unplug(Some(0));
    test.until(|message| matches!(message, Message::Lost(_)).then_some(()));
    test.bench.device().unplug(None);
    test.until(|message| matches!(message, Message::State { .. }).then_some(()));
    assert_eq!(test.run.losses, 1);
    assert!(!test.during(Duration::from_secs(3)).iter().any(is_reading));
    test.show(&["gen.out"]);
    test.value("gen.out");
}

#[test]
fn another_chip_ends_the_connection_and_the_values() {
    let mut test = Test::new("gui_live_chip", &[16]);
    test.show(&["gen.out"]);
    test.value("gen.out");
    let simulator = test.bench.device().simulator();
    simulator.configure(|setup| setup.chip_id = vec![9, 9]);
    test.bench.device().restart();
    test.until(|message| match message {
        Message::Live { news, .. } if is_reading(news) => panic!("value of another chip"),
        Message::Ended(End::OtherChip { .. }) => Some(()),
        _ => None,
    });
}

#[test]
fn a_refused_source_comes_once() {
    let mut test = Test::new("gui_live_refused", &[16]);
    test.show(&["gate.out", "gen.out", "gone.out"]);
    let news = test.during(Duration::from_secs(4));
    let events: Vec<Event> = news.into_iter().flatten().flatten().collect();
    let refused = events.iter().filter_map(|event| match event {
        Event::Refused { source, .. } => Some(source.as_str()),
        _ => None,
    });
    let mut refused: Vec<&str> = refused.collect();
    refused.sort_unstable();
    assert_eq!(refused, ["gate.out", "gone.out"]);
    test.value("gen.out");
}

#[test]
fn a_configuration_without_a_monitor_gives_the_reason_once() {
    let mut test = Test::new("gui_live_none", &[]);
    test.show(&["gen.out"]);
    let news = test.during(Duration::from_secs(4));
    let missing = "[monitor error]: Missing monitor in configuration";
    assert_eq!(news, [Err(missing.to_owned())]);
    // The next switch asks again.
    test.show(&[]);
    test.during(Duration::from_secs(1));
    test.show(&["gen.out"]);
    let news = test.during(Duration::from_secs(2));
    assert_eq!(news, [Err(missing.to_owned())]);
}

#[test]
fn schedules_that_start_later_give_values() {
    let mut test = Test::new("gui_live_later", &[16]);
    let simulator = test.bench.device().simulator();
    simulator.configure(|setup| {
        for schedule in &mut setup.schedules {
            schedule.timing = nfcp::state::Timing::NotRun;
        }
    });
    test.show(&["gen.out"]);
    let news = test.during(Duration::from_secs(4));
    let missing = "[schedule error]: Missing running schedule";
    assert_eq!(news, [Err(missing.to_owned())]);
    test.bench.run_schedules();
    test.value("gen.out");
}
