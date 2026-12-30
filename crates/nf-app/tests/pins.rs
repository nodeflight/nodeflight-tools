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

//! Pins and peripherals: what a hardware block can have, against the compiler.

mod support;

use std::collections::BTreeSet;

use nf_app::command::Command;
use nf_app::{
    Basis, InstanceState, NamedPeripheral, Origin, PeripheralEdit, SlotChange, Snapshot, TagState,
    natural,
};
use nf_core::catalog::ArgumentKind;
use nf_core::compile::{Availability, Conflict, compile};
use nf_core::diagnostic::Severity;
use nf_core::model::{BlockKind, Name, Named};
use support::{Memory, projects};

const SERVO: &str = "servo-wave.nfproj";

fn name(text: &str) -> Name {
    Name::new(text).expect("text is a name")
}

fn servo() -> Memory {
    support::open(&projects::servo_wave(), SERVO)
}

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

/// Returns the contents of the files of the project.
fn texts(workspace: &Memory) -> Vec<(String, Vec<u8>)> {
    let project = snapshot(workspace);
    let inputs = project.project().inputs();
    inputs
        .map(|file| (file.name.clone(), file.bytes.to_vec()))
        .collect()
}

/// Applies an edit and returns the errors of the compiler.
fn errors(workspace: &mut Memory, edit: &PeripheralEdit) -> Vec<String> {
    let basis = Basis::Complete(&edit.revisions);
    let applied = workspace.apply_from(Origin::User, "Test", &edit.commands, basis);
    applied.unwrap_or_else(|error| panic!("{error}: {:?}", edit.commands));
    let found = match compile(snapshot(workspace).project()) {
        Ok(_) => Vec::new(),
        Err(found) => found,
    };
    let errors = found.into_iter().filter(|d| d.severity == Severity::Error);
    errors.map(|found| found.headline).collect()
}

/// Returns the arguments of the top graph that take a peripheral.
fn arguments(project: &Snapshot) -> Vec<(Name, Name)> {
    let mut found = Vec::new();
    for block in &project.project().top().content().blocks {
        let BlockKind::Module(module) = &block.kind else {
            continue;
        };
        let modules = &project.project().catalog().modules;
        let module = modules.get(&module.value).expect("module is known");
        for argument in &module.arguments {
            if matches!(argument.kind, ArgumentKind::Peripheral { .. }) {
                found.push((name(block.name()), name(&argument.name)));
            }
        }
    }
    found
}

#[test]
fn free_and_used_resources_agree_with_the_compiler() {
    let (mut free, mut used) = (0, 0);
    let mut projects = support::all();
    // A pin of each servo has another use.
    let mut crossed = projects::servo_wave();
    let hardware = "servo-wave.nfhw";
    projects::edit(
        &mut crossed,
        hardware,
        "gpio_d04 pin=pin_d04",
        "gpio_a05 pin=pin_a05",
    );
    projects::edit(
        &mut crossed,
        hardware,
        "gpio_c00 pin=pin_c00",
        "gpio_c08 pin=pin_c08",
    );
    projects.push((SERVO, crossed));
    for (file, files) in projects {
        let mut workspace = support::open(&files, file);
        let project = snapshot(&workspace);
        for (block, argument) in arguments(&project) {
            let named = project.named_peripheral(&block, &argument);
            let instance = named.and_then(NamedPeripheral::instance);
            let Some(instance) = instance else { continue };
            let instance = project.project().catalog().hardware.instance(instance);
            for (slot, _) in instance.expect("instance is known").slots() {
                let slot = name(&slot.name);
                for choice in project.resource_choices(&block, &argument, &slot) {
                    let resource = choice.resource.map(name);
                    let edit = project.choose_resource(&block, &argument, &slot, resource.as_ref());
                    if edit.commands.is_empty() {
                        assert_eq!(choice.state, Availability::Free);
                        continue;
                    }
                    let found = errors(&mut workspace, &edit);
                    match choice.state {
                        Availability::Free | Availability::Idle(_) => {
                            free += 1;
                            assert_eq!(found, [""; 0], "{file} {block} {slot} {resource:?}");
                        }
                        Availability::Used(by) => {
                            used += 1;
                            let resource = resource.expect("no resource is free");
                            let of =
                                |tag: &str| format!("Duplicate resource {resource}, also in {tag}");
                            // The first of the two in the order of the compiler has it.
                            let own = named.and_then(NamedPeripheral::tag).unwrap_or_default();
                            assert!(
                                found == [of(&by.tag)] || found == [of(own)],
                                "{file} {block} {slot}: {found:?}"
                            );
                        }
                    }
                    workspace.undo(Origin::User).expect("step is there");
                }
            }
        }
    }
    assert!(free > 10 && used > 0, "{free} free, {used} used");
}

#[test]
fn available_instances_have_no_conflict() {
    let mut workspace = servo();
    let project = snapshot(&workspace);
    let (mut free, mut blocked, mut used) = (0, 0, 0);
    for (block, argument) in arguments(&project) {
        for choice in project.instance_choices(&block, &argument) {
            let edit = project.choose_instance(&block, &argument, &name(choice.name));
            if edit.commands.is_empty() {
                assert!(choice.state.is_available());
                continue;
            }
            let found = errors(&mut workspace, &edit);
            // A slot with several resources stays open.
            let is_open = |headline: &String| headline.starts_with("Missing slot ");
            match choice.state {
                InstanceState::Free | InstanceState::Idle(_) => {
                    free += 1;
                    assert!(found.iter().all(is_open), "{}: {found:?}", choice.name);
                }
                InstanceState::Blocked { .. } => {
                    blocked += 1;
                    assert!(!found.is_empty(), "{}", choice.name);
                }
                InstanceState::Mismatch(found) => panic!("{}: {found:?}", choice.name),
                InstanceState::Used(_) => {
                    used += 1;
                    let is_duplicate = |text: &String| text.starts_with("Duplicate instance ");
                    // An open slot hides the instance from the check.
                    let mut found = found.iter();
                    assert!(
                        found.any(|text| is_duplicate(text) || is_open(text)),
                        "{}",
                        choice.name
                    );
                }
            }
            workspace.undo(Origin::User).expect("step is there");
        }
    }
    assert!(
        free > 10 && blocked > 0 && used > 0,
        "{free} free, {blocked} blocked, {used} used"
    );
}

/// Returns the project with a schedule of 1000 Hz on `tim4_ch1`, and a catalog that tells
/// the rate of the servos.
fn shared_timers() -> Memory {
    const HARDWARE: &str = "servo-wave.nfhw";
    const TOP: &str = "system.nfgraph";
    let mut files = projects::servo_wave();
    let files = &mut files;
    let servo = "catalog/modules/servo.nfmod";
    let clock = "catalog/modules/sch_timer.nfmod";
    projects::edit(files, servo, "version=1", "version=2");
    projects::edit(files, clock, "version=1", "version=2");
    projects::edit(files, servo, "type=pwm", "type=pwm rate=50");
    projects::edit(files, clock, "type=pwm", "type=pwm rate=frequency");
    let timer = "catalog/hw/timer.nfperiph";
    projects::edit(files, timer, "first=1", "first=1 shared=#true");
    let more = "peripheral clk instance=tim4_ch1\nperipheral motion_cs";
    projects::edit(files, HARDWARE, "peripheral motion_cs", more);
    let more = "schedule tick priority=1
block tick module=sch_timer { at 500 0; arg timer=clk schedule=tick frequency=1000; }
block accel_map";
    projects::edit(files, TOP, "block accel_map", more);
    support::open(files, SERVO)
}

#[test]
fn channels_of_a_timer_with_another_rate_agree_with_the_compiler() {
    let mut workspace = shared_timers();
    let project = snapshot(&workspace);
    let (block, argument) = (name("tick"), name("timer"));
    let mut found = Vec::new();
    for choice in project.instance_choices(&block, &argument) {
        let edit = project.choose_instance(&block, &argument, &name(choice.name));
        if edit.commands.is_empty() {
            assert!(choice.state.is_available());
            continue;
        }
        let errors = errors(&mut workspace, &edit);
        let is_rate = |text: &String| text.starts_with("Different rates ");
        let is_mismatch = matches!(choice.state, InstanceState::Mismatch(_));
        // What the instance has besides hides the rate from the list.
        if !matches!(
            choice.state,
            InstanceState::Used(_) | InstanceState::Blocked { .. }
        ) {
            assert_eq!(errors.iter().any(is_rate), is_mismatch, "{}", choice.name);
        }
        if is_mismatch {
            assert!(!choice.state.is_available());
            found.push(choice.name);
        }
        workspace.undo(Origin::User).expect("step is there");
    }
    // The servos have a channel of each of these timers.
    let is_of = |timer: &str| found.iter().any(|name| name.starts_with(timer));
    assert!(
        is_of("tim2_") && is_of("tim3_") && !is_of("tim4_"),
        "{found:?}"
    );
}

#[test]
fn a_tag_whose_timer_has_another_rate_says_so() {
    let mut workspace = shared_timers();
    let spare = r#"{"op": "add_peripheral", "name": "spare", "instance": "tim3_ch1"}"#;
    support::apply(&mut workspace, Origin::User, spare).expect("tag is free");
    let project = snapshot(&workspace);
    let choices = project.tag_choices("tick", "timer");
    let state = |tag: &str| {
        let choice = choices.iter().find(|choice| choice.peripheral.tag == tag);
        choice.expect("tag fits").state
    };
    assert_eq!(state("clk"), TagState::Free);
    let TagState::Mismatch(found) = state("spare") else {
        panic!("{:?}", state("spare"));
    };
    let holder = found.holder().expect("another one has the timer");
    assert_eq!(holder.peripheral.tag, "pwm2");
}

#[test]
fn tags_in_use_are_not_free() {
    let mut workspace = servo();
    let project = snapshot(&workspace);
    let mut used = 0;
    for (block, argument) in arguments(&project) {
        for choice in project.tag_choices(&block, &argument) {
            let tag = name(&choice.peripheral.tag);
            let edit = project.choose_tag(&block, &argument, Some(&tag));
            if edit.commands.is_empty() {
                continue;
            }
            let found = errors(&mut workspace, &edit);
            let is_duplicate = |text: &String| text.starts_with("Duplicate use of ");
            assert_eq!(
                found.iter().any(is_duplicate),
                matches!(choice.state, TagState::Used(_)),
                "{tag}: {found:?}"
            );
            used += usize::from(matches!(choice.state, TagState::Used(_)));
            workspace.undo(Origin::User).expect("step is there");
        }
    }
    assert!(used > 0);
}

#[test]
fn a_tag_whose_instance_is_in_use_has_a_conflict() {
    let mut files = projects::servo_wave();
    let more = "peripheral another instance=tim3_ch3\nperipheral motion_cs";
    projects::edit(&mut files, "servo-wave.nfhw", "peripheral motion_cs", more);
    let mut workspace = support::open(&files, SERVO);
    let project = snapshot(&workspace);
    // The peripheral is not in use, and neither is its instance twice.
    assert_eq!(project.allocation().conflicts(), []);
    let (block, argument) = servo_block(&project, "pwm1");
    let choices = project.tag_choices(&block, &argument);
    let choice = choices.iter().find(|c| c.peripheral.tag == "another");
    let state = choice.expect("tag fits").state;
    assert!(
        matches!(state, TagState::Conflict { part: "tim3_ch3", with } if with.tag == "pwm2"),
        "{state:?}"
    );
    let edit = project.choose_tag(&block, &argument, Some(&name("another")));
    let expected = ["Duplicate instance tim3_ch3, also in another"];
    assert_eq!(errors(&mut workspace, &edit), expected);
    let project = snapshot(&workspace);
    let conflicts = project.allocation().conflicts();
    assert!(
        matches!(
            conflicts[..],
            [Conflict::Instance { instance: "tim3_ch3", peripheral, holder }]
                if peripheral.tag == "pwm2" && holder.tag == "another"
        ),
        "{conflicts:?}"
    );
}

/// Returns the first block of the module type of `pwm1`.
fn servo_block(project: &Snapshot, tag: &str) -> (Name, Name) {
    let mut arguments = arguments(project).into_iter();
    let found = arguments.find(|(block, argument)| {
        let named = project.named_peripheral(block, argument);
        named.and_then(NamedPeripheral::tag) == Some(tag)
    });
    found.expect("tag is in use")
}

#[test]
fn another_instance_names_the_resources_that_it_does_not_accept() {
    let mut workspace = servo();
    let project = snapshot(&workspace);
    let (block, argument) = servo_block(&project, "pwm1");
    let before = texts(&workspace);
    let edit = project.choose_instance(&block, &argument, &name("tim3_ch4"));
    assert!(matches!(
        &edit.commands[..],
        [Command::ChangePeripheral { slot, .. }] if slot.values().all(Option::is_none)
    ));
    let pin = SlotChange {
        peripheral: "pwm1".to_owned(),
        slot: "pin".to_owned(),
        from: "pin_a00".to_owned(),
        to: None,
    };
    assert_eq!(edit.changes, [pin]);
    // No pin is a valid choice, so the compiler has no error to show.
    assert_eq!(errors(&mut workspace, &edit), [""; 0]);
    workspace.undo(Origin::User).expect("step is there");
    assert_eq!(texts(&workspace), before);
}

#[test]
fn the_only_resource_of_a_slot_is_set() {
    let workspace = servo();
    let project = snapshot(&workspace);
    let (block, argument) = servo_block(&project, "motion_cs");
    let edit = project.choose_instance(&block, &argument, &name("gpio_d05"));
    assert_eq!(edit.changes[0].from, "pin_d04");
    assert_eq!(edit.changes[0].to.as_deref(), Some("pin_d05"));
}

#[test]
fn an_argument_without_a_tag_gets_a_peripheral() {
    let mut workspace = servo();
    let project = snapshot(&workspace);
    let (block, argument) = servo_block(&project, "pwm1");
    errors(&mut workspace, &project.choose_tag(&block, &argument, None));
    let project = snapshot(&workspace);
    let named = project.named_peripheral(&block, &argument);
    assert_eq!(named, Some(NamedPeripheral::Unset));
    let old = project.allocation().peripheral("pwm1").expect("tag stays");
    assert!(!old.is_used());

    let edit = project.choose_instance(&block, &argument, &name("tim3_ch4"));
    assert_eq!(edit.commands.len(), 2);
    assert_eq!(errors(&mut workspace, &edit), [""; 0]);
    let project = snapshot(&workspace);
    let named = project
        .named_peripheral(&block, &argument)
        .expect("argument is there");
    assert_eq!(named.tag(), Some(block.as_str()));
    assert_eq!(named.instance(), Some("tim3_ch4"));
}

#[test]
fn a_peripheral_of_the_board_gets_a_node_that_replaces_it() {
    let mut files = projects::project("bench");
    let line = "per bench_tim tim3_ch1 pin_none dma_none\nend defaults";
    projects::edit(
        &mut files,
        "catalog/int/defaults.nfnet",
        "end defaults",
        line,
    );
    let mut workspace = support::open(&files, "bench.nfproj");
    let project = snapshot(&workspace);
    let (block, argument) = servo_block(&project, "bench_tim");
    let own = project.named_peripheral(&block, &argument);
    assert!(matches!(own, Some(NamedPeripheral::Project(_))));

    let remove = Command::RemovePeripheral {
        name: name("bench_tim"),
    };
    let clear = project.choose_tag(&block, &argument, None);
    errors(&mut workspace, &clear);
    workspace
        .apply(Origin::User, "Remove", &[remove])
        .expect("peripheral is unused");
    let tag = name("bench_tim");
    let set = snapshot(&workspace).choose_tag(&block, &argument, Some(&tag));
    errors(&mut workspace, &set);

    let project = snapshot(&workspace);
    let board = project
        .named_peripheral(&block, &argument)
        .expect("argument is there");
    assert!(matches!(board, NamedPeripheral::Board(_)));
    assert_eq!(board.instance(), Some("tim3_ch1"));
    let edit = project.choose_instance(&block, &argument, &name("tim4_ch1"));
    assert!(matches!(&edit.commands[..], [Command::AddPeripheral { name, .. }] if *name == tag));
    assert_eq!(errors(&mut workspace, &edit), [""; 0]);
    let project = snapshot(&workspace);
    let own = project
        .named_peripheral(&block, &argument)
        .expect("argument is there");
    assert!(matches!(own, NamedPeripheral::Project(_)));
}

#[test]
fn an_edit_from_an_outdated_state_is_refused() {
    let mut workspace = servo();
    let project = snapshot(&workspace);
    let (block, argument) = servo_block(&project, "pwm1");
    let pin = name("pin_a05");
    let old = project.choose_resource(&block, &argument, &name("pin"), Some(&pin));
    // Another client takes the tag for another instance.
    let other = project.choose_instance(&block, &argument, &name("tim3_ch4"));
    errors(&mut workspace, &other);
    let before = texts(&workspace);
    let basis = Basis::Complete(&old.revisions);
    let refused = workspace.apply_from(Origin::User, "Test", &old.commands, basis);
    let refused = refused.expect_err("hardware file has changed").to_string();
    assert!(refused.contains("[conflict error]"), "{refused}");
    assert_eq!(texts(&workspace), before);
}

#[test]
fn resources_of_the_device_count() {
    let project = snapshot(&servo());
    let allocation = project.allocation();
    let used: BTreeSet<_> = allocation.claims().map(|claim| claim.resource).collect();
    assert!(
        used.contains("pin_d02") && used.contains("pin_a00"),
        "{used:?}"
    );
    let device = allocation.instance("usb_vcp2", "");
    // It has no pin, so only its instance is taken.
    assert!(matches!(device, Availability::Used(by) if by.uses().is_empty()));
}

#[test]
fn numbers_in_names_have_the_order_of_numbers() {
    let mut names = [
        "pin_a10", "pin_b1", "pin_a2", "pin_a02", "pin_a", "dma_1_5", "dma_1_10",
    ];
    names.sort_by(|a, b| natural(a, b));
    let expected = [
        "dma_1_5", "dma_1_10", "pin_a", "pin_a02", "pin_a2", "pin_a10", "pin_b1",
    ];
    assert_eq!(names, expected);
}
