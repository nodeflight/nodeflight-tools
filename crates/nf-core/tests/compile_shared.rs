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

//! Hardware that peripherals share: the channels of a timer, and the edge interrupts.

mod common;

use common::descriptions::{Case, check, file, lines, replace};
use common::projects::{Files, edit, load, servo_wave, texts};
use nf_core::catalog::{Catalog, Descriptions};
use nf_core::compile::compile;
use nf_core::netlist::{self, PathMap};

const HARDWARE: &str = "servo-wave.nfhw";
const TOP: &str = "system.nfgraph";
const SERVO: &str = "catalog/modules/servo.nfmod";
const CLOCK: &str = "catalog/modules/sch_timer.nfmod";
const MOTION: &str = "catalog/modules/motion_mpu6500.nfmod";
const TIMER: &str = "catalog/hw/timer.nfperiph";
const GPIO: &str = "catalog/hw/gpio.nfperiph";

/// Modules that the firmware of the fixtures does not have.
const MODULES: &str = r#"nodeflight-modules version=2
module motor {
    doc "Motor."
    arg pwm kind=peripheral type=pwm rate=rate factor=1000 { doc "P."; }
    arg rate kind=const type=int quantity="1" default=300 { doc "R."; }
}
module motor_speed {
    doc "Motor with its speed."
    arg pwm kind=peripheral type=pwm rate=rate factor=1000 mode=capture { doc "P."; }
    arg rate kind=const type=int quantity="1" { doc "R."; }
}
module wait {
    doc "Waits for an edge."
    arg pin kind=peripheral type=gpio edge=#true { doc "P."; }
}
module look {
    doc "Reads a pin."
    arg pin kind=peripheral type=gpio { doc "P."; }
}
module tell_nothing {
    doc "Has a timer."
    arg pwm kind=peripheral type=pwm { doc "P."; }
}
"#;

/// Returns the project with nodes in the hardware file and in the top graph, and a
/// catalog that tells nothing of shared hardware.
fn old(hardware: &str, blocks: &str) -> Files {
    let mut files = servo_wave();
    files.insert("catalog/modules/more.nfmod".to_owned(), MODULES.into());
    for (path, text) in [(HARDWARE, hardware), (TOP, blocks)] {
        let file = files.get_mut(path).expect("file exists");
        file.extend_from_slice(b"\n");
        file.extend_from_slice(text.as_bytes());
        file.extend_from_slice(b"\n");
    }
    files
}

/// Returns the project with the descriptions of shared hardware in the catalog.
fn new(hardware: &str, blocks: &str) -> Files {
    let mut files = old(hardware, blocks);
    for path in [SERVO, CLOCK, MOTION] {
        edit(&mut files, path, "version=1", "version=2");
    }
    edit(&mut files, SERVO, "type=pwm", "type=pwm rate=50");
    edit(&mut files, CLOCK, "type=pwm", "type=pwm rate=frequency");
    let pin = "arg int kind=peripheral type=gpio";
    edit(&mut files, MOTION, pin, &format!("{pin} edge=#true"));
    edit(&mut files, TIMER, "first=1", "first=1 shared=#true");
    edit(
        &mut files,
        GPIO,
        "    arg",
        "    edge shared=member\n    arg",
    );
    files
}

/// Returns the errors without their place.
fn errors(files: &Files) -> Vec<String> {
    let project = load(files, "servo-wave.nfproj").expect("project loads");
    let Err(found) = compile(&project) else {
        return Vec::new();
    };
    let found = texts(&found);
    let errors = found.iter().filter_map(|line| line.split_once("error: "));
    errors.map(|(_, error)| error.to_owned()).collect()
}

const CLOCKED: &str = "schedule tick priority=1
block tick module=sch_timer { at 0 0; arg timer=clk schedule=tick frequency=1000; }";
const CLK: &str = "peripheral clk instance=tim3_ch1";

#[test]
fn channels_of_a_timer_have_one_rate() {
    let expected = "[hardware error]: Different rates on one timer, 1000 Hz of tick on tim3_ch1, \
                    50 Hz of servo_2 on tim3_ch3";
    assert_eq!(errors(&new(CLK, CLOCKED)), [expected]);
    // An old catalog has no check.
    assert!(errors(&old(CLK, CLOCKED)).is_empty());
    let same = CLOCKED.replace("=1000", "=50");
    assert!(errors(&new(CLK, &same)).is_empty());
    // A timer without another user, and a peripheral that no block uses.
    let alone = CLK.replace("tim3", "tim4");
    assert!(errors(&new(&alone, CLOCKED)).is_empty());
    assert!(errors(&new(CLK, "")).is_empty());
    // The two servos on one timer.
    let mut files = new("", "");
    edit(&mut files, HARDWARE, "tim2_ch1 pin=pin_a00", "tim3_ch4");
    assert!(errors(&files).is_empty());
}

#[test]
fn only_one_side_of_the_descriptions_is_no_error() {
    let mut files = new(CLK, CLOCKED);
    edit(&mut files, TIMER, " shared=#true", "");
    assert!(errors(&files).is_empty());
    let mut files = new(CLK, CLOCKED);
    edit(&mut files, SERVO, " rate=50", "");
    assert!(errors(&files).is_empty());
    let block = "block m module=tell_nothing { at 0 0; arg pwm=clk; }";
    assert!(errors(&new(CLK, block)).is_empty());
}

#[test]
fn a_rate_comes_from_a_constant_and_its_default() {
    let hardware = "peripheral a instance=tim4_ch1\nperipheral b instance=tim4_ch2";
    let motors = |rates: [&str; 2]| {
        let [a, b] = rates;
        format!(
            "block one module=motor {{ at 0 0; arg pwm=a{a}; }}
block two module=motor {{ at 0 0; arg pwm=b{b}; }}"
        )
    };
    let found = |rates| errors(&new(hardware, &motors(rates)));
    assert!(found(["", " rate=300"]).is_empty());
    assert!(found([" rate=600", " rate=600"]).is_empty());
    let expected = "[hardware error]: Different rates on one timer, 600000 Hz of two on tim4_ch2, \
                    300000 Hz of one on tim4_ch1";
    assert_eq!(found(["", " rate=600"]), [expected]);
}

#[test]
fn channels_of_a_timer_have_one_mode() {
    let hardware = "peripheral a instance=tim4_ch1\nperipheral b instance=tim4_ch2";
    let blocks = "block one module=motor_speed { at 0 0; arg pwm=a rate=300; }
block two module=motor_speed { at 0 0; arg pwm=b rate=300; }";
    assert!(errors(&new(hardware, blocks)).is_empty());
    let mixed = blocks.replacen("motor_speed", "motor", 1);
    let expected = "[hardware error]: Different modes on one timer, capture of two on tim4_ch2, \
                    output of one on tim4_ch1";
    assert_eq!(errors(&new(hardware, &mixed)), [expected]);
}

#[test]
fn pins_with_one_number_share_an_edge_interrupt() {
    let hardware = "peripheral other instance=gpio_d00 pin=pin_d00";
    let waits = "block other module=wait { at 0 0; arg pin=other; }";
    let expected = "[hardware error]: Duplicate edge interrupt of other on gpio_d00, also of \
                    motion on gpio_c00";
    assert_eq!(errors(&new(hardware, waits)), [expected]);
    assert!(errors(&old(hardware, waits)).is_empty());
    let looks = waits.replace("wait", "look");
    assert!(errors(&new(hardware, &looks)).is_empty());
    let next = hardware.replace("d00", "d01");
    assert!(errors(&new(&next, waits)).is_empty());
}

#[test]
fn a_chip_has_a_number_of_edge_interrupts() {
    let hardware = "peripheral other instance=gpio_d01 pin=pin_d01";
    let waits = "block other module=wait { at 0 0; arg pin=other; }";
    let with = |max: &str| {
        let mut files = new(hardware, waits);
        edit(&mut files, GPIO, "shared=member", max);
        errors(&files)
    };
    assert!(with("max=2").is_empty());
    let expected = "[hardware error]: Too many edge interrupts with other on gpio_d01, \
                    expected at most 1";
    assert_eq!(with("max=1"), [expected]);
}

#[test]
fn modules_of_the_device_count() {
    let mut files = new(CLK, CLOCKED);
    edit(
        &mut files,
        "catalog/int/boot.nfnet",
        "begin boot 0.1\n",
        "begin boot 0.1\nper own tim3_ch2 pin_none dma_none\nmod - motor own 600\n",
    );
    let expected = [
        "[hardware error]: Different rates on one timer, 1000 Hz of tick on tim3_ch1, 600000 Hz of \
         own on tim3_ch2",
        "[hardware error]: Different rates on one timer, 50 Hz of servo_2 on tim3_ch3, 600000 Hz of \
         own on tim3_ch2",
    ];
    let mut found = errors(&files);
    found.sort_unstable();
    assert_eq!(found, expected);
}

/// Returns the errors of a stage with the modules and the chip of a project.
fn stage(files: &Files, text: &str) -> Vec<String> {
    let project = load(files, "servo-wave.nfproj").expect("project loads");
    let catalog = Catalog::Export(Box::new(project.catalog().clone()));
    let text = format!("begin s 0.1\n{text}\nend s\n");
    let found = netlist::check(file("s", &text), &PathMap::default(), Some(&catalog));
    lines("s", &found)
}

#[test]
fn a_netlist_has_the_same_check() {
    let timers = "per a tim4_ch1 pin_none dma_none\nper b tim4_ch2 pin_none dma_none\n";
    let motors = |a: &str, b: &str| format!("{timers}mod one {a}\nmod - {b}");
    let files = new("", "");
    assert!(stage(&files, &motors("motor a 300", "motor b 300")).is_empty());
    assert_eq!(
        stage(&files, &motors("motor a 300", "motor b 600")),
        [
            "5:13: [hardware error]: Different rates on one timer, 600000 Hz of b on tim4_ch2, \
             300000 Hz of one on tim4_ch1"
        ]
    );
    assert_eq!(
        stage(&files, &motors("motor a 300", "motor_speed b 300")),
        [
            "5:19: [hardware error]: Different modes on one timer, capture of b on tim4_ch2, \
             output of one on tim4_ch1"
        ]
    );
    // A module that tells nothing, and a catalog that tells nothing.
    assert!(stage(&files, &motors("motor a 300", "tell_nothing b")).is_empty());
    let silent = old("", "");
    assert!(stage(&silent, &motors("motor a 300", "motor_speed b 600")).is_empty());

    let pins = "per a gpio_a00 pin_a00\nper b gpio_c00 pin_c00\nmod one wait a\n";
    assert_eq!(
        stage(&files, &format!("{pins}mod two wait b")),
        [
            "5:14: [hardware error]: Duplicate edge interrupt of two on gpio_c00, also of one on gpio_a00"
        ]
    );
    assert!(stage(&files, &format!("{pins}mod two look b")).is_empty());
}

#[test]
fn invalid_properties_of_modules_are_errors() {
    const BASE: &str = r#"nodeflight-modules version=2
module m {
    doc "M."
    arg p kind=peripheral type=pwm rate=f factor=1000 { doc "P."; }
    arg f kind=const type=int quantity="1" { doc "F."; }
}
"#;
    let cases: &[Case<'_>] = &[
        (
            "version=2",
            "version=1",
            &[
                "4:36: [schema error]: Unexpected rate in version 1, expected version 2",
                "4:43: [schema error]: Unexpected factor in version 1, expected version 2",
            ],
        ),
        (
            "type=pwm rate=f factor=1000",
            "type=gpio rate=50",
            &["4:37: [schema error]: Unexpected rate on type gpio of arg p"],
        ),
        (
            "rate=f factor=1000",
            "edge=#true",
            &["4:36: [schema error]: Unexpected edge on type pwm of arg p"],
        ),
        (
            "rate=f factor=1000",
            "rate=0",
            &["4:36: [range error]: Invalid value 0 of rate, expected above 0"],
        ),
        (
            "rate=f",
            "rate=50",
            &["4:44: [schema error]: Unexpected factor without rate from argument"],
        ),
        (
            "factor=1000",
            "mode=burst",
            &["4:43: [schema error]: Invalid keyword burst, expected capture"],
        ),
        (
            "rate=f",
            "rate=g",
            &["4:36: [reference error]: Invalid rate g, expected number or int constant"],
        ),
        (
            "type=int",
            "type=int optional=#true",
            &["4:36: [reference error]: Invalid rate f, expected number or int constant"],
        ),
    ];
    check("m.nfmod", BASE, cases);
}

#[test]
fn invalid_properties_of_peripheral_types_are_errors() {
    const BASE: &str = r#"nodeflight-peripherals version=1
peripheral p type=gpio {
    doc "P."
    unit storage=1 first=1
    edge max=8
}
"#;
    let cases: &[Case<'_>] = &[
        (
            "first=1",
            "first=1 shared=#true",
            &["4:28: [schema error]: Unexpected shared on type gpio"],
        ),
        (
            "type=gpio",
            "type=pwm",
            &["5:5: [schema error]: Unexpected edge on type pwm"],
        ),
        (
            "max=8",
            "",
            &["5:5: [schema error]: Expected property shared or max of edge"],
        ),
        (
            "max=8",
            "max=8 shared=member",
            &["5:5: [schema error]: Expected property shared or max of edge"],
        ),
        (
            "max=8",
            "max=0",
            &["5:10: [range error]: Invalid value 0 of max, range 1 to 2147483647"],
        ),
        (
            "max=8",
            "shared=unit",
            &["5:10: [schema error]: Invalid keyword unit, expected member"],
        ),
        (
            "edge max=8",
            "edge max=8\n    edge max=8",
            &["6:5: [schema error]: Duplicate node edge"],
        ),
    ];
    let errors = |text: &str| {
        let result = Descriptions::read(&[file("p.nfperiph", text)]);
        lines("p.nfperiph", &result.err().unwrap_or_default())
    };
    assert!(errors(BASE).is_empty());
    for (from, to, expected) in cases {
        assert_eq!(
            errors(&replace(BASE, from, to)),
            *expected,
            "{from} => {to}"
        );
    }
}
