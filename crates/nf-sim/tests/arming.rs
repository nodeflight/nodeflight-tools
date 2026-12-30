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

//! Arming permits in simulated time, with the native firmware in its
//! interactive mode. The environment variable `NF_SIM_FIRMWARE` names the
//! program; the tests are skipped without it.
//!
//! A permit is valid while fewer than 200 whole milliseconds of simulated time
//! have passed since its issue.

#![cfg(unix)]

mod common;

use std::path::Path;
use std::thread;
use std::time::Duration;

use common::firmware;
use common::interactive::{CONTROL, Sample, Simulation};

const LIFETIME_MS: u64 = 200;
/// Real time that is longer than the life of a permit.
const PAUSE: Duration = Duration::from_millis(300);

/// Rate of the schedule that shows the permit in the tests of expiry.
const OBSERVER_HZ: u64 = 1000;

/// Returns the samples of a permit that is issued every 500 ms and checked every
/// 1 ms. Real time passes between two parts of the run, which end at the times
/// `ends_ms`.
fn permits(program: &Path, ends_ms: &[u64], pause: Duration) -> Vec<Sample> {
    // The schedule of a higher priority runs first at a common time.
    let netlist = format!(
        "begin test 0.1\n{CONTROL}\
         sch slow 4\nsch fast 3\n\
         mod - sch_sim slow 2\nmod - sch_sim fast {OBSERVER_HZ}\n\
         mod permit arming_always slow\n\
         mod armed arming_to_bool fast permit.out\n\
         end test\n"
    );
    let mut simulation = Simulation::start(program, &netlist, "fast", "armed.out");
    for (index, end) in ends_ms.iter().enumerate() {
        if index > 0 {
            thread::sleep(pause);
        }
        simulation.run_until_ms(*end);
    }
    let end = ends_ms.last().expect("run has an end");
    finish(simulation, OBSERVER_HZ, *end)
}

/// Returns all samples of a simulation that stands at `end_ms`, one for each run
/// of the schedule.
fn finish(simulation: Simulation, rate: u64, end_ms: u64) -> Vec<Sample> {
    let count = end_ms * rate / 1000;
    let samples = simulation.samples(usize::try_from(count).expect("count fits"));
    let times = samples.iter().map(|sample| sample.time_us);
    assert!(times.eq((0..count).map(|run| run * 1_000_000 / rate)));
    samples
}

/// Returns the first value and each change, with its time in milliseconds.
fn changes(samples: &[Sample]) -> Vec<(u64, bool)> {
    samples
        .chunk_by(|a, b| a.value == b.value)
        .map(|equal| (equal[0].time_us / 1000, equal[0].value))
        .collect()
}

#[test]
fn a_permit_expires_after_its_lifetime() {
    let Some(program) = firmware("a_permit_expires_after_its_lifetime") else {
        return;
    };
    let samples = permits(&program, &[1000], Duration::ZERO);
    assert_eq!(samples.len(), 1000);
    let expected = [(0, true), (200, false), (500, true), (700, false)];
    assert_eq!(changes(&samples), expected);
}

#[test]
fn a_permit_expires_after_each_issue_of_a_long_run() {
    let Some(program) = firmware("a_permit_expires_after_each_issue_of_a_long_run") else {
        return;
    };
    let samples = permits(&program, &[10_000], Duration::ZERO);
    assert_eq!(samples.len(), 10_000);
    let expected: Vec<_> = (0..20)
        .map(|issue| issue * 500)
        .flat_map(|issued| [(issued, true), (issued + LIFETIME_MS, false)])
        .collect();
    assert_eq!(changes(&samples), expected);
}

#[test]
fn real_time_does_not_end_a_permit() {
    let Some(program) = firmware("real_time_does_not_end_a_permit") else {
        return;
    };
    let paused = permits(&program, &[100, 1000], PAUSE);
    let expected = [(0, true), (200, false), (500, true), (700, false)];
    assert_eq!(changes(&paused), expected);
    assert!(paused == permits(&program, &[1000], Duration::ZERO));
}

/// State of the inputs of the gate.
#[derive(Clone, Copy)]
struct Inputs {
    pre_arm: bool,
    arm: bool,
    arm_criteria: bool,
    run_criteria: bool,
}

const OFF: Inputs = Inputs {
    pre_arm: false,
    arm: false,
    arm_criteria: true,
    run_criteria: true,
};
const PRE_ARM: Inputs = Inputs {
    pre_arm: true,
    ..OFF
};
const ARM: Inputs = Inputs { arm: true, ..OFF };
const BOTH: Inputs = Inputs {
    pre_arm: true,
    ..ARM
};
/// Both switches on, without the criteria to arm.
const NOT_ALLOWED: Inputs = Inputs {
    arm_criteria: false,
    ..BOTH
};
/// Both switches on, without the criteria to run.
const UNHEALTHY: Inputs = Inputs {
    run_criteria: false,
    ..BOTH
};

/// Part of a run with constant inputs, from the end of the previous phase on.
struct Phase {
    name: &'static str,
    inputs: Inputs,
    end_ms: u64,
    /// Expected output at every sample of the phase.
    armed: bool,
}

const fn phase(name: &'static str, inputs: Inputs, end_ms: u64, armed: bool) -> Phase {
    Phase {
        name,
        inputs,
        end_ms,
        armed,
    }
}

/// Runs a gate through `phases`, checks its output in each, and returns the
/// samples. The gate has its own schedule of a higher priority, so a sample at
/// the time of a run of the gate shows its result. Real time passes before each
/// phase.
fn run_gate(program: &Path, gate_hz: u64, phases: &[Phase], pause: Duration) -> Vec<Sample> {
    let inputs = ["pre_arm", "arm", "arm_criteria", "run_criteria"];
    let inputs = inputs.map(|name| format!("mod {name} sim_in_b gate {name}\n"));
    let netlist = format!(
        "begin test 0.1\n{CONTROL}\
         sch gate 4\nsch fast 3\n\
         mod - sch_sim gate {gate_hz}\nmod - sch_sim fast {OBSERVER_HZ}\n\
         {}\
         mod permit arming_gate gate pre_arm.out arm.out arm_criteria.out run_criteria.out\n\
         mod armed arming_to_bool fast permit.out\n\
         end test\n",
        inputs.concat()
    );
    let mut simulation = Simulation::start(program, &netlist, "fast", "armed.out");
    for phase in phases {
        thread::sleep(pause);
        let Inputs {
            pre_arm,
            arm,
            arm_criteria,
            run_criteria,
        } = phase.inputs;
        for (name, is_on) in [
            ("pre_arm", pre_arm),
            ("arm", arm),
            ("arm_criteria", arm_criteria),
            ("run_criteria", run_criteria),
        ] {
            simulation.set_input(name, is_on);
        }
        simulation.run_until_ms(phase.end_ms);
    }
    let end = phases.last().expect("run has a phase").end_ms;
    let samples = finish(simulation, OBSERVER_HZ, end);
    let mut start = 0;
    for phase in phases {
        let wrong = samples.iter().find(|sample| {
            (start..phase.end_ms * 1000).contains(&sample.time_us) && sample.value != phase.armed
        });
        assert_eq!(wrong, None, "gate at {gate_hz} Hz: {}", phase.name);
        start = phase.end_ms * 1000;
    }
    samples
}

#[test]
fn arm_without_pre_arm_does_not_arm() {
    let Some(program) = firmware("arm_without_pre_arm_does_not_arm") else {
        return;
    };
    let phases = [
        phase("both switches off", OFF, 50, false),
        phase("arm without pre_arm", ARM, 100, false),
        phase("pre_arm after arm", BOTH, 150, false),
        phase("both switches off again", OFF, 200, false),
        phase("pre_arm and arm in one run", BOTH, 250, false),
        phase("both switches off a third time", OFF, 300, false),
        phase("pre_arm", PRE_ARM, 350, false),
        phase("arm after pre_arm", BOTH, 400, true),
        phase("pre_arm off while armed", ARM, 450, true),
        phase("arm off", OFF, 500, false),
    ];
    let samples = run_gate(&program, 100, &phases, Duration::ZERO);
    let expected = [(0, false), (350, true), (450, false)];
    assert_eq!(changes(&samples), expected);
}

/// A complete sequence, a fault while armed, and a second sequence.
const FAULT: [Phase; 9] = [
    phase("both switches off", OFF, 50, false),
    phase("pre_arm", PRE_ARM, 100, false),
    phase("arm after pre_arm", BOTH, 150, true),
    phase("armed without a change", BOTH, 200, true),
    phase("run_criteria off while armed", UNHEALTHY, 300, false),
    phase("run_criteria back, switches still on", BOTH, 400, false),
    phase("both switches off after the fault", OFF, 450, false),
    phase("pre_arm after the fault", PRE_ARM, 500, false),
    phase("arm after the whole sequence", BOTH, 600, true),
];

const FAULT_CHANGES: [(u64, bool); 4] = [(0, false), (100, true), (200, false), (500, true)];

#[test]
fn run_criteria_disarms_until_the_sequence_runs_again() {
    let Some(program) = firmware("run_criteria_disarms_until_the_sequence_runs_again") else {
        return;
    };
    let samples = run_gate(&program, 100, &FAULT, Duration::ZERO);
    assert_eq!(changes(&samples), FAULT_CHANGES);
}

/// The criteria to arm count only in the run in which `arm` turns on.
#[test]
fn a_refused_arming_needs_the_whole_sequence() {
    let Some(program) = firmware("a_refused_arming_needs_the_whole_sequence") else {
        return;
    };
    let phases = [
        phase("both switches off", OFF, 50, false),
        phase("pre_arm", PRE_ARM, 100, false),
        phase("arm without arm_criteria", NOT_ALLOWED, 150, false),
        phase("arm_criteria on, switches still on", BOTH, 200, false),
        phase("arm off, pre_arm still on", PRE_ARM, 250, false),
        phase("arm again without pre_arm off", BOTH, 300, false),
        phase("both switches off after the refusal", OFF, 350, false),
        phase("pre_arm after the refusal", PRE_ARM, 400, false),
        phase("arm after the whole sequence", BOTH, 450, true),
        phase("arm_criteria off while armed", NOT_ALLOWED, 500, true),
    ];
    let samples = run_gate(&program, 100, &phases, Duration::ZERO);
    assert_eq!(changes(&samples), [(0, false), (400, true)]);
}

#[test]
fn a_gate_is_not_ready_without_run_criteria() {
    let Some(program) = firmware("a_gate_is_not_ready_without_run_criteria") else {
        return;
    };
    let stopped = Inputs {
        run_criteria: false,
        ..OFF
    };
    let phases = [
        phase("both switches off without run_criteria", stopped, 50, false),
        phase("pre_arm", PRE_ARM, 100, false),
        phase("arm after pre_arm", BOTH, 150, false),
    ];
    run_gate(&program, 100, &phases, Duration::ZERO);
}

#[test]
fn real_time_does_not_change_the_sequence() {
    let Some(program) = firmware("real_time_does_not_change_the_sequence") else {
        return;
    };
    // One of the pauses is between the two phases that are armed.
    let paused = run_gate(&program, 100, &FAULT, PAUSE);
    assert_eq!(changes(&paused), FAULT_CHANGES);
    assert!(paused == run_gate(&program, 100, &FAULT, Duration::ZERO));
}

#[test]
fn a_gate_arms_only_at_a_period_below_the_lifetime() {
    let Some(program) = firmware("a_gate_arms_only_at_a_period_below_the_lifetime") else {
        return;
    };
    // Every rate has a run at each whole second. The period is 250 ms, exactly
    // 200 ms, and 166 or 167 whole milliseconds.
    for (gate_hz, arms) in [(4, false), (5, false), (6, true)] {
        let phases = [
            phase("both switches off", OFF, 1000, false),
            phase("pre_arm", PRE_ARM, 2000, false),
            phase("arm after pre_arm", BOTH, 3000, arms),
            phase("arm off", OFF, 4000, false),
        ];
        run_gate(&program, gate_hz, &phases, Duration::ZERO);
    }
}
