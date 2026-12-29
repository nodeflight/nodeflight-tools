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

//! The client on the simulated boot loader.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nf_dfu::simulator::{Command, Fault, Presence, Reset, Setup, Silence, Simulator, Stuck};
use nf_dfu::{Bus, Client, Device, Error, Layout, Port, Refusal, Status, UsbError};
use nfcp::Clock;

/// Time that passes by a sleep only.
#[derive(Debug, Clone, Default)]
struct TestClock(Arc<Mutex<Duration>>);

impl Clock for TestClock {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }

    fn sleep(&self, duration: Duration) {
        *self.0.lock().unwrap() += duration;
    }
}

const ORIGIN: u32 = 0x0800_0000;

fn setup() -> Setup {
    let mut setup = Setup::new("0x08000000 16K*4 64K 128K".parse().unwrap());
    let mut random = fastrand::Rng::with_seed(1);
    setup.flash.fill_with(|| random.u8(..));
    setup
}

fn start(setup: Setup) -> (Simulator, TestClock) {
    let clock = TestClock::default();
    (Simulator::new(setup, clock.clone()), clock)
}

fn open(
    (simulator, clock): &(Simulator, TestClock),
) -> Result<Client<impl Device + use<>, TestClock>, Error> {
    Client::new(simulator.device().unwrap(), clock.clone())
}

#[test]
fn read_of_any_part() {
    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    let flash = chip.0.flash();
    for part in [
        0..flash.len(),
        0..8,
        8..4096,
        100..5000,
        2048..4096,
        flash.len() - 3..flash.len(),
        7..7,
    ] {
        assert_eq!(client.read(part.clone()).unwrap(), flash[part]);
    }
}

#[test]
fn erase_and_write_change_their_part_only() {
    let chip = start(setup());
    let mut expected = chip.0.flash();
    let mut client = open(&chip).unwrap();
    client.erase(4).unwrap();
    expected[0x10000..0x20000].fill(0xff);
    assert_eq!(chip.0.flash(), expected);
    let mut data: Vec<u8> = (0..9000u32).map(|n| (n % 251) as u8).collect();
    data[2040..4088].fill(0xff);
    client.write(0x10008, &data).unwrap();
    expected[0x10008..0x10008 + data.len()].copy_from_slice(&data);
    assert_eq!(chip.0.flash(), expected);
    let writes: Vec<_> = chip.0.commands().into_iter().filter(is_write).collect();
    let write = |address, length| Command::Write { address, length };
    // The block of 0xff is left out, the others end at multiples of 2048.
    assert_eq!(
        writes,
        [
            write(ORIGIN + 0x10008, 2040),
            write(ORIGIN + 0x11000, 2048),
            write(ORIGIN + 0x11800, 2048),
            write(ORIGIN + 0x12000, 816),
        ]
    );
}

#[test]
fn progress_has_every_block_that_is_transferred() {
    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    let mut blocks = Vec::new();
    client
        .read_with(100..5000, |length| blocks.push(length))
        .unwrap();
    assert_eq!(blocks, [2048, 2048, 804]);

    let mut data = vec![0; 9000];
    data[2040..4088].fill(0xff);
    let size = client.write_size(0x10008, &data);
    client.erase(4).unwrap();
    blocks.clear();
    client
        .write_with(0x10008, &data, |length| blocks.push(length))
        .unwrap();
    assert_eq!(blocks, [2040, 2048, 2048, 816]);
    assert_eq!(size, blocks.iter().sum());
    assert_eq!(client.write_size(0, &[0xff; 5000]), 0);

    // The state, three requests for the address, and the data of the first block
    // come before the cable is out.
    blocks.clear();
    chip.0.inject(5, Fault::Unplug);
    let result = client.write_with(0x10008, &data, |length| blocks.push(length));
    assert_eq!(result, Err(Error::Usb(UsbError::Disconnected)));
    assert!(blocks.is_empty());
}

fn is_write(command: &Command) -> bool {
    matches!(command, Command::Write { .. })
}

#[test]
fn leave_starts_the_program() {
    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    client.read(0x1000..0x2000).unwrap();
    client.leave().unwrap();
    assert_eq!(chip.0.presence(), Presence::Left(ORIGIN));
}

/// Device that is gone before the answer to the request that leaves the boot
/// loader.
struct LostAnswer<D>(D, Cell<bool>);

impl<D: Device> Device for LostAnswer<D> {
    fn memories(&self) -> &[nf_dfu::Memory] {
        self.0.memories()
    }

    fn transfer_size(&self) -> u16 {
        self.0.transfer_size()
    }

    fn select(&mut self, alternate: u8) -> Result<(), UsbError> {
        self.0.select(alternate)
    }

    fn send(&mut self, request: &nf_dfu::request::Out) -> Result<(), UsbError> {
        self.1
            .set(request.request() == 1 && request.data().is_empty());
        self.0.send(request)
    }

    fn receive(&mut self, request: &nf_dfu::request::In) -> Result<Vec<u8>, UsbError> {
        let data = self.0.receive(request)?;
        if self.1.get() {
            return Err(UsbError::Disconnected);
        }
        Ok(data)
    }
}

#[test]
fn leave_without_an_answer() {
    let (simulator, clock) = start(setup());
    let device = LostAnswer(simulator.device().unwrap(), Cell::new(false));
    Client::new(device, clock).unwrap().leave().unwrap();
    assert_eq!(simulator.presence(), Presence::Left(ORIGIN));
}

#[test]
fn write_protection_is_silent() {
    let chip = start(Setup {
        write_protected: vec![1],
        ..setup()
    });
    let before = chip.0.flash();
    let mut client = open(&chip).unwrap();
    client.erase(1).unwrap();
    client.write(0x4000, &[0; 64]).unwrap();
    assert_eq!(chip.0.flash(), before);
}

#[test]
fn read_protection_has_its_own_error() {
    let chip = start(Setup {
        read_protected: true,
        ..setup()
    });
    let before = chip.0.flash();
    let mut client = open(&chip).unwrap();
    assert_eq!(client.read(0..8), Err(Error::ReadProtected));
    assert_eq!(client.erase(0), Err(Error::ReadProtected));
    assert_eq!(client.write(0, &[0; 8]), Err(Error::ReadProtected));
    assert_eq!(chip.0.flash(), before);
    // Section 3: the boot loader can be left all the same.
    client.leave().unwrap();
}

#[test]
fn failures_of_operations() {
    for (status, error) in [
        (3, Error::Status(Status::WRITE)),
        (4, Error::Status(Status::ERASE)),
        (0x0b, Error::ReadProtected),
        (0x42, Error::Status(Status(0x42))),
    ] {
        let chip = start(setup());
        let mut client = open(&chip).unwrap();
        chip.0.inject(0, Fault::Status(status));
        assert_eq!(client.erase(0), Err(error));
        // The next operation clears the error.
        client.erase(0).unwrap();
        assert_eq!(chip.0.flash()[..0x4000], [0xff; 0x4000]);
    }
}

#[test]
fn slow_operations() {
    let chip = start(Setup {
        busy_rounds: 100,
        ..setup()
    });
    open(&chip).unwrap().erase(5).unwrap();
    assert!(chip.1.now() >= Duration::from_secs(50));
    chip.0.configure(|setup| setup.busy_rounds = 200);
    assert_eq!(open(&chip).unwrap().erase(4), Err(Error::Unfinished));
}

#[test]
fn zero_characters_at_the_end_of_a_string() {
    // The strings of the STM32F722: the internal flash with one, the OTP memory with ten.
    let layout = "0x08000000 16K*4 64K 128K*3";
    let mut setup = Setup::new(layout.parse().unwrap());
    setup.description = "@Internal Flash  /0x08000000/04*016Kg,01*64Kg,03*128Kg\0".to_owned();
    assert_eq!(setup.description.encode_utf16().count(), 55);
    let chip = start(setup);
    assert_eq!(open(&chip).unwrap().layout().to_string(), layout);
    let device = chip.0.device().unwrap();
    let mut memories = device.memories().iter();
    assert!(memories.all(|memory| !memory.description.contains('\0')));
}

#[test]
fn unusable_devices() {
    let error = |change: fn(&mut Setup)| {
        let mut setup = setup();
        change(&mut setup);
        open(&start(setup)).err()
    };
    let flash = "@Internal Flash  /0x08000000/x";
    assert_eq!(
        error(|setup| setup.description.clear()),
        Some(Error::MissingFlash)
    );
    assert_eq!(
        error(|setup| setup.description = "@Internal Flash  /0x08000000/x\0".to_owned()),
        Some(Error::Description(flash.to_owned()))
    );
    assert_eq!(
        error(|setup| setup.transfer_size = 0),
        Some(Error::TransferSize(0))
    );
    assert_eq!(
        error(|setup| setup.transfer_size = 4096),
        Some(Error::TransferSize(4096))
    );
    assert_eq!(
        error(|setup| setup.transfer_size = 100),
        Some(Error::TransferSize(100))
    );
    assert_eq!(error(|setup| setup.transfer_size = 64), None);
}

#[test]
fn block_numbers_do_not_wrap() {
    for (transfer_size, fits) in [(16, false), (32, true)] {
        let chip = start(Setup {
            transfer_size,
            ..Setup::new("0x08000000 1024K".parse().unwrap())
        });
        assert_eq!(open(&chip).is_ok(), fits, "{transfer_size}");
    }
}

#[test]
fn command_of_an_interrupted_program_is_dropped() {
    let chip = start(setup());
    let before = chip.0.flash();
    let mut device = chip.0.device().unwrap();
    let mut erase = vec![0x41];
    erase.extend(ORIGIN.to_le_bytes());
    // The status request that starts the erase is missing.
    device.send_raw(1, 0, &erase).unwrap();
    let mut client = open(&chip).unwrap();
    client.read(0..64).unwrap();
    assert_eq!(chip.0.flash(), before);
}

#[test]
fn open_during_an_operation() {
    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    // The cable is out after the status request that starts the erase.
    chip.0.inject(3, Fault::Unplug);
    assert_eq!(client.erase(0), Err(Error::Usb(UsbError::Disconnected)));
    assert_eq!(chip.0.presence(), Presence::Unplugged);
    chip.0.plug();
    let mut client = open(&chip).unwrap();
    assert_eq!(client.read(0..0x4000).unwrap(), [0xff; 0x4000]);
}

#[test]
fn power_loss_leaves_a_part_of_an_operation() {
    let chip = start(setup());
    let before = chip.0.flash();
    let mut client = open(&chip).unwrap();
    chip.0.inject(3, Fault::PowerLoss);
    assert_eq!(client.erase(5), Err(Error::Usb(UsbError::Disconnected)));
    assert_eq!(chip.0.presence(), Presence::Off);
    let flash = chip.0.flash();
    assert_eq!(flash[0x20000..0x30000], [0xff; 0x10000]);
    assert_eq!(flash[0x30000..], before[0x30000..]);
}

/// Runs the command in `data` without the client, and returns the last status
/// and state.
fn run(chip: &(Simulator, TestClock), data: &[u8]) -> (u8, u8) {
    let mut device = chip.0.device().unwrap();
    device.send_raw(1, 0, data).unwrap();
    loop {
        let answer = device.status().unwrap();
        if answer[4] != 4 {
            return (answer[0], answer[4]);
        }
        let poll = u16::from_le_bytes([answer[1], answer[2]]);
        chip.1.sleep(Duration::from_millis(poll.into()));
    }
}

/// The simulated boot loader knows the commands that the client cannot send, so
/// a record without them proves something.
#[test]
fn the_simulator_records_dangerous_commands() {
    let chip = start(setup());
    assert_eq!(run(&chip, &[0x41]), (0, 5));
    assert!(chip.0.flash().iter().all(|&byte| byte == 0xff));
    assert_eq!(chip.0.commands(), [Command::MassErase]);

    let chip = start(setup());
    assert_eq!(run(&chip, &[0x92]), (0x0f, 10));
    assert_eq!(chip.0.commands(), [Command::ReadUnprotect]);
}

#[test]
fn the_simulator_refuses_an_early_status_request() {
    let chip = start(setup());
    let mut device = chip.0.device().unwrap();
    let mut erase = vec![0x41];
    erase.extend(ORIGIN.to_le_bytes());
    device.send_raw(1, 0, &erase).unwrap();
    assert_eq!(chip.0.commands(), []);
    assert_eq!(device.status().unwrap(), [0, 0xf4, 1, 0, 4, 0]);
    assert_eq!(device.status().unwrap()[4], 10);
}

#[test]
fn layout_of_the_device() {
    let chip = start(setup());
    let layout: Layout = "0x08000000 16K*4 64K 128K".parse().unwrap();
    assert_eq!(open(&chip).unwrap().layout(), &layout);
}

/// Returns the only device on the bus.
fn found(simulator: &Simulator) -> <Simulator as Bus>::Found {
    let devices = simulator.devices().unwrap();
    assert_eq!(devices.len(), 1);
    devices[0]
}

#[test]
fn a_stuck_boot_loader_refuses_every_request_until_a_reset() {
    for (silence, error) in [
        (Silence::Stall, UsbError::Stall),
        (Silence::Timeout, UsbError::Timeout),
    ] {
        let (simulator, _) = start(setup());
        let before = found(&simulator);
        let mut device = simulator.open(&before).unwrap();
        let reset = Reset::Frees;
        simulator.stick(Stuck { silence, reset });
        assert_eq!(device.status(), Err(error.clone()));
        assert_eq!(device.select(0), Err(error.clone()));
        assert_eq!(device.send_raw(4, 0, &[]), Err(error.clone()));
        assert_eq!(simulator.open(&before).err(), Some(error));

        simulator.reset(&before).unwrap();
        assert_eq!(simulator.resets(), 1);
        assert_eq!(device.status(), Err(UsbError::Disconnected));
        // The device is another one at the same port.
        assert_eq!(simulator.open(&before).err(), Some(UsbError::Disconnected));
        assert_eq!(simulator.reset(&before), Err(UsbError::Disconnected));
        let after = found(&simulator);
        assert_eq!(simulator.port(&after), simulator.port(&before));
        simulator.open(&after).unwrap().status().unwrap();
    }
}

#[test]
fn a_reset_that_does_not_help() {
    let stick = |reset| {
        let (simulator, _) = start(setup());
        let before = found(&simulator);
        let silence = Silence::Stall;
        simulator.stick(Stuck { silence, reset });
        simulator.reset(&before).unwrap();
        (simulator, before)
    };
    let (simulator, _) = stick(Reset::Fails);
    let error = simulator.open(&found(&simulator)).err();
    assert_eq!(error, Some(UsbError::Stall));

    let (simulator, before) = stick(Reset::Moves(2));
    assert_ne!(simulator.port(&found(&simulator)), simulator.port(&before));

    let (simulator, _) = stick(Reset::Disconnects);
    assert_eq!(simulator.devices().unwrap(), []);
}

#[test]
fn a_port_is_bus_and_port_numbers() {
    let port = Port::new("001", &[1, 4]);
    assert_eq!(port, Port::new("001", &[1, 4]));
    for other in [
        Port::new("002", &[1, 4]),
        Port::new("001", &[1]),
        Port::new("001", &[1, 4, 1]),
    ] {
        assert_ne!(port, other);
    }
    assert_eq!(Port::new("001", &[]), None);
}

const CHIP_ID: (u32, [u8; 12]) = (0x1ff0_7a10, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);

fn setup_with_id() -> Setup {
    Setup {
        outside: vec![(CHIP_ID.0, CHIP_ID.1.to_vec())],
        ..setup()
    }
}

/// Checks that the boot loader still reads, writes and leaves for the program.
fn expect_usable(chip: &(Simulator, TestClock), mut client: Client<impl Device, TestClock>) {
    assert_eq!(client.read(0..5000).unwrap(), chip.0.flash()[..5000]);
    client.erase(1).unwrap();
    client.write(0x4000, &[7; 64]).unwrap();
    assert_eq!(chip.0.flash()[0x4000..0x4040], [7; 64]);
    // The address of the read must not become the one of the program.
    client.read_at(CHIP_ID.0, 12).unwrap().ok();
    client.leave().unwrap();
    assert_eq!(chip.0.presence(), Presence::Left(ORIGIN));
}

#[test]
fn read_outside_of_the_layout() {
    let chip = start(setup_with_id());
    let before = chip.0.flash();
    let mut client = open(&chip).unwrap();
    assert_eq!(client.read_at(CHIP_ID.0, 12), Ok(Ok(CHIP_ID.1.to_vec())));
    assert_eq!(client.read_at(CHIP_ID.0 + 4, 4), Ok(Ok(vec![5, 6, 7, 8])));
    assert_eq!(chip.0.flash(), before);
    expect_usable(&chip, client);
}

#[test]
fn a_refused_read_outside_of_the_layout_is_an_answer() {
    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    let refused = Ok(Err(Refusal::Status(Status::TARGET)));
    assert_eq!(client.read_at(CHIP_ID.0, 12), refused);
    expect_usable(&chip, client);

    // The address itself is refused, before the read.
    let chip = start(setup_with_id());
    let mut client = open(&chip).unwrap();
    chip.0.inject(0, Fault::Status(1));
    assert_eq!(client.read_at(CHIP_ID.0, 12), refused);
    assert!(!chip.0.has_fault());
    expect_usable(&chip, client);

    let chip = start(Setup {
        read_protected: true,
        ..setup_with_id()
    });
    let mut client = open(&chip).unwrap();
    let refused = Ok(Err(Refusal::Status(Status::VENDOR)));
    assert_eq!(client.read_at(CHIP_ID.0, 12), refused);
}

#[test]
fn a_lost_device_is_no_refusal() {
    let chip = start(setup_with_id());
    let mut client = open(&chip).unwrap();
    let before = chip.0.transfers();
    client.read_at(CHIP_ID.0, 12).unwrap().unwrap();
    let transfers = chip.0.transfers() - before;
    let stuck = |silence| {
        let reset = Reset::Frees;
        Fault::Stuck(Stuck { silence, reset })
    };
    for transfer in 0..transfers {
        for (fault, error) in [
            (Fault::Unplug, UsbError::Disconnected),
            (stuck(Silence::Timeout), UsbError::Timeout),
            (stuck(Silence::Stall), UsbError::Stall),
        ] {
            let chip = start(setup_with_id());
            let mut client = open(&chip).unwrap();
            chip.0.inject(transfer, fault);
            let result = client.read_at(CHIP_ID.0, 12);
            assert_eq!(result, Err(Error::Usb(error)), "{fault:?} at {transfer}");
        }
    }
}

#[test]
fn power_loss_between_two_states_of_the_cells() {
    let before = setup().flash;
    let sector = 0x4000..0x8000;
    // The state, the command and its first status request.
    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    chip.0.inject(3, Fault::PowerLossInCells);
    client.erase(1).unwrap_err();
    let flash = chip.0.flash();
    let found = &flash[sector.clone()];
    assert!(
        found
            .iter()
            .zip(&before[sector.clone()])
            .all(|(a, b)| a & b == *b)
    );
    assert!(found != &before[sector.clone()] && found.iter().any(|&byte| byte != 0xff));
    assert_eq!(flash[..0x4000], before[..0x4000]);
    assert_eq!(flash[0x8000..], before[0x8000..]);

    let chip = start(setup());
    let mut client = open(&chip).unwrap();
    client.erase(1).unwrap();
    // Three requests for the idle state, three for the address, and two of the
    // write.
    chip.0.inject(8, Fault::PowerLossInCells);
    client.write(0x4000, &[0x5a; 64]).unwrap_err();
    let flash = chip.0.flash();
    assert_eq!(flash[0x4000..0x4020], [0x5a; 32]);
    let word = &flash[0x4020..0x4024];
    assert!(word.iter().all(|byte| byte & 0x5a == 0x5a), "{word:x?}");
    assert!(word != [0x5a; 4] && word != [0xff; 4], "{word:x?}");
    assert_eq!(flash[0x4024..0x4040], [0xff; 28]);
}

#[test]
fn text_of_a_port() {
    assert_eq!(Port::new("001", &[1, 4]).unwrap().to_string(), "001-1.4");
}

#[test]
fn a_request_to_leave_without_its_status_request_is_dropped() {
    let chip = start(setup());
    let client = open(&chip).unwrap();
    let before = chip.0.transfers();
    client.leave().unwrap();
    let last = chip.0.transfers() - before - 1;
    chip.0.start();
    let client = open(&chip).unwrap();
    chip.0.inject(last, Fault::Unplug);
    // The device can be gone after the request, so this is no error.
    client.leave().unwrap();
    assert_eq!(chip.0.presence(), Presence::Unplugged);
    chip.0.plug();
    let mut client = open(&chip).unwrap();
    assert_eq!(client.read(0..64).unwrap(), chip.0.flash()[..64]);
}
