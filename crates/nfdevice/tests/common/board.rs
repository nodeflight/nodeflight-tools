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

//! Board whose firmware speaks NFCP and whose boot loader changes its flash.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nf_device::connect::{PortInfo, PortKind};
use nf_dfu::simulator::{self as dfu, Command, Presence, SimulatedDevice};
use nf_dfu::{Bus, Port as UsbPort, UsbError};
use nf_sim::Image;
use nfcp::Clock;
use nfcp::identity::BuildId;
use nfcp::simulator::{Port, Setup, SimulatedClock, SimulatedTransport, Simulator, Volume};
use nfdevice::{ConnectError, Connector};

use super::host::usb;
use super::{Output, bench, scratch};

/// Sectors of the simulated chip. The disk `/int` is the last one.
const SECTORS: &str = r#"size="256K" sectors="16K*4 64K 128K""#;
pub const LAYOUT: &str = "0x08000000 16K*4 64K 128K";
/// The same flash with the disk in two sectors.
const TWO_SECTORS: &str = r#"size="256K" sectors="16K*4 64K*3" l1conf="128K""#;
const TWO_SECTORS_LAYOUT: &str = "0x08000000 16K*4 64K*3";
pub const ORIGIN: u32 = 0x0800_0000;
pub const FLASH: usize = 256 << 10;
/// Start of the region of `/int`.
pub const SPLIT: usize = 128 << 10;

pub const TARGET: &str = "stm32f746xg";
pub const F722: &str = "stm32f722xe";
/// Target whose address of the chip ID is not confirmed.
pub const F446: &str = "stm32f446xe";
/// Addresses at which boot loaders tell the chip ID.
const ID_ADDRESSES: [(&str, u32); 2] = [(TARGET, 0x1ff0_f420), (F722, 0x1ff0_7a10)];
pub const BOARD: &str = "NUCLEO-F746ZG test bed";

/// ID of the simulated chip, its form in a backup, and the shown one, which is the USB serial
/// number.
const CHIP_ID: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 0xa, 0xb, 0xc, 0xd];
pub const CHIP: &str = "01020304050607080a0b0c0d";
pub const SERIAL: &str = "0D0C0B0A0807060504030201";

/// Time from the request to the boot loader on the bus.
const START_TIME: Duration = Duration::from_millis(600);

pub type FileMap = BTreeMap<String, Vec<u8>>;

/// Output of a firmware build, made of the catalog of the bench and a program of
/// synthetic bytes.
#[derive(Clone)]
pub struct Build {
    /// Digit that the build ID and the program consist of.
    pub digit: u8,
    /// Files of the catalog by their path.
    pub catalog: FileMap,
    /// Files of `/int`.
    pub internal: FileMap,
    pub program_size: usize,
    /// Sectors of the chip, as the boot loader reports them.
    layout: &'static str,
    target: &'static str,
}

impl Build {
    pub fn new(digit: u8) -> Self {
        let mut catalog = FileMap::new();
        for directory in ["", "hw/", "int/", "modules/"] {
            for entry in fs::read_dir(bench().join("catalog").join(directory)).unwrap() {
                let entry = entry.unwrap();
                if entry.path().is_file() {
                    let name = format!("{directory}{}", entry.file_name().to_str().unwrap());
                    catalog.insert(name, fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut build = Self {
            digit,
            catalog,
            internal: FileMap::new(),
            program_size: 20_000,
            layout: LAYOUT,
            target: TARGET,
        };
        build.edit_catalog(
            "hw/stm32f7xx.nfchip",
            r#"size="1M" sectors="32K*4 128K 256K*3""#,
            SECTORS,
        );
        let id = build.id();
        build.edit_catalog("catalog.nfcat", &super::bench_id(), &id);
        build.pack();
        build
    }

    /// Gives the disk two sectors.
    pub fn split_disk(&mut self) -> &mut Self {
        self.layout = TWO_SECTORS_LAYOUT;
        self.edit_catalog("hw/stm32f7xx.nfchip", SECTORS, TWO_SECTORS)
    }

    /// Gives the build another target than [`TARGET`]. Comes after all other changes
    /// of the chip.
    pub fn retarget(&mut self, target: &'static str) -> &mut Self {
        self.target = target;
        // The sectors of the simulated chip stay.
        let chips = self.catalog.get_mut("hw/stm32f7xx.nfchip").unwrap();
        let text = String::from_utf8(chips.clone()).unwrap();
        let text = text.replace(&format!("chip {target} "), "chip stm32f7other ");
        let text = text.replace(&format!("chip {TARGET} "), &format!("chip {target} "));
        *chips = text.into_bytes();
        for name in ["catalog.nfcat", "board.nfboard"] {
            self.edit_catalog(name, TARGET, target);
        }
        self.pack()
    }

    pub fn id(&self) -> String {
        char::from(self.digit).to_string().repeat(40)
    }

    pub fn edit_catalog(&mut self, name: &str, from: &str, to: &str) -> &mut Self {
        edit(&mut self.catalog, name, from, to);
        self
    }

    pub fn edit_internal(&mut self, name: &str, from: &str, to: &str) -> &mut Self {
        edit(&mut self.internal, name, from, to);
        self
    }

    /// Leaves out the modules that `/int` does not use, for tests with many runs.
    pub fn shrink(&mut self) -> &mut Self {
        let boot = str::from_utf8(&self.catalog["int/boot.nfnet"]).unwrap();
        // `mod <name> <module> ...`
        let used = boot.lines().filter_map(|line| line.strip_prefix("mod "));
        let used = used.filter_map(|line| line.split_whitespace().nth(1));
        let used: Vec<_> = used.map(|name| format!("module {name} ")).collect();
        self.catalog.retain(|path, bytes| {
            let text = String::from_utf8_lossy(bytes);
            !path.starts_with("modules/") || used.iter().any(|module| text.contains(module))
        });
        self.pack()
    }

    /// Makes `/int` from the catalog, as the firmware build does.
    pub fn pack(&mut self) -> &mut Self {
        self.internal = FileMap::new();
        for (path, bytes) in &self.catalog {
            let path = match path.as_str() {
                "board.nfboard" => path.clone(),
                "units.nfunits" => "modules/units.nfunits".to_owned(),
                path if path.starts_with("modules/") && path.ends_with(".nfmod") => path.to_owned(),
                path => match path.strip_prefix("int/") {
                    Some(name) => name.to_owned(),
                    None => continue,
                },
            };
            self.internal.insert(path, bytes.clone());
        }
        let id = format!("{}\n", self.id()).into_bytes();
        self.internal.insert("modules/build.id".to_owned(), id);
        self
    }

    /// Returns the program: vector table, build ID and bytes without a pattern.
    pub fn program(&self) -> Vec<u8> {
        let mut random = fastrand::Rng::with_seed(self.digit.into());
        let mut program: Vec<u8> = (0..self.program_size).map(|_| random.u8(..)).collect();
        program[..4].copy_from_slice(&0x2001_0000u32.to_le_bytes());
        program[4..8].copy_from_slice(&0x0800_0201u32.to_le_bytes());
        let mut note = b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0".to_vec();
        note.extend(self.id_bytes());
        program[0x1f8..0x1f8 + note.len()].copy_from_slice(&note);
        program
    }

    fn id_bytes(&self) -> [u8; 20] {
        let digit = char::from(self.digit).to_digit(16).unwrap() as u8;
        [digit << 4 | digit; 20]
    }

    /// Returns the content of the flash with program and `/int`.
    pub fn flash(&self) -> Vec<u8> {
        let mut flash = self.program();
        flash.resize(SPLIT, 0xff);
        flash.extend(image(&self.internal));
        flash.resize(FLASH, 0xff);
        flash
    }

    /// Writes the directory of the build and returns its path.
    pub fn write(&self, root: &Path) -> String {
        self.write_flash(root, &self.flash())
    }

    pub fn write_flash(&self, root: &Path, flash: &[u8]) -> String {
        for (path, bytes) in &self.catalog {
            let path = root.join("catalog").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        fs::write(root.join("flash.hex"), hex(ORIGIN, flash)).unwrap();
        root.to_str().unwrap().to_owned()
    }
}

fn edit(files: &mut FileMap, name: &str, from: &str, to: &str) {
    let file = files.get_mut(name).unwrap();
    let text = String::from_utf8(file.clone()).unwrap();
    // The first one: a chip file has the same line for several chips.
    let place = match name.ends_with(".nfchip") {
        true => text.find("chip stm32f746xg").unwrap(),
        false => 0,
    };
    assert!(text[place..].contains(from), "{name} has {from}");
    let changed = format!("{}{}", &text[..place], text[place..].replacen(from, to, 1));
    *file = changed.into_bytes();
}

fn image(files: &FileMap) -> Vec<u8> {
    let files = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), &bytes[..]));
    Image::new(files).unwrap().as_bytes().to_vec()
}

/// Returns an Intel HEX file without the blank parts.
pub fn hex(origin: u32, data: &[u8]) -> String {
    let record = |kind: u8, address: u16, data: &[u8]| {
        let mut bytes = vec![data.len() as u8];
        bytes.extend(address.to_be_bytes());
        bytes.push(kind);
        bytes.extend(data);
        let sum = bytes.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
        bytes.push(sum.wrapping_neg());
        let digits: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
        format!(":{digits}\n")
    };
    let mut text = String::new();
    for (index, bank) in data.chunks(1 << 16).enumerate() {
        let base = (origin >> 16) as u16 + index as u16;
        text.push_str(&record(4, 0, &base.to_be_bytes()));
        for (index, part) in bank.chunks(32).enumerate() {
            if part.iter().any(|&byte| byte != 0xff) {
                text.push_str(&record(0, (index * 32) as u16, part));
            }
        }
    }
    text.push_str(&record(1, 0, &[]));
    text
}

/// Value that a test and the thread with the port change.
#[derive(Default)]
pub struct Shared<T>(Mutex<T>);

impl<T> Shared<T> {
    fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    pub fn borrow_mut(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap()
    }

    pub fn borrow(&self) -> MutexGuard<'_, T> {
        self.borrow_mut()
    }

    pub fn replace(&self, value: T) -> T {
        std::mem::replace(&mut self.borrow_mut(), value)
    }

    pub fn set(&self, value: T) {
        self.replace(value);
    }

    pub fn get(&self) -> T
    where
        T: Copy,
    {
        *self.borrow()
    }

    pub fn take(&self) -> T
    where
        T: Default,
    {
        self.replace(T::default())
    }
}

/// Things that go wrong around the update.
pub struct Conditions {
    /// The boot loader never appears.
    pub absent: Shared<bool>,
    /// Number of further devices in the boot loader.
    pub others: Shared<usize>,
    /// Number of further devices that appear with the boot loader of the board.
    pub followers: Shared<usize>,
    /// Number of further devices that appear with a USB reset of the board.
    pub successors: Shared<usize>,
    /// The system offers the USB reset.
    pub can_reset: Shared<bool>,
    /// Errors of the next openings, the last one first.
    pub open_errors: Shared<Vec<UsbError>>,
    /// Serial number of the USB device of the port.
    pub serial: Shared<Option<String>>,
    /// Name of the port after the next start of the firmware.
    pub next_port: Shared<Option<String>>,
    /// Name of the port since the request for the boot loader.
    pub port_at_request: Shared<Option<String>>,
    /// Link that leads to the port of the board, whatever its name is.
    pub link: Shared<Option<String>>,
    /// Ports of other devices since the request for the boot loader.
    pub strangers: Shared<Vec<PortInfo>>,
    /// The firmware does not start after the boot loader.
    pub hangs: Shared<bool>,
}

struct Parts {
    nfcp: Simulator,
    dfu: dfu::Simulator,
    port: Shared<String>,
    /// The boot loader runs, since the request or by the boot button.
    is_loader: Shared<bool>,
    /// Contents of `/int` by their image. A flash with another one has none.
    known: Shared<Vec<(Vec<u8>, FileMap)>>,
    conditions: Conditions,
}

/// Simulated board. Clones refer to the same board.
#[derive(Clone)]
pub struct Board(Arc<Parts>);

impl Board {
    /// Starts a board with the content of a build.
    pub fn new(build: &Build) -> Self {
        Self::with(build, |_| {})
    }

    pub fn with(build: &Build, change: impl FnOnce(&mut Setup)) -> Self {
        let mut setup = Setup {
            port: Port::UsbCdc,
            max_packet: 512,
            build_id: BuildId::new(&build.id_bytes()).unwrap(),
            target: format!("nodeflight-{}", build.target),
            chip_id: CHIP_ID.to_vec(),
            volumes: vec![volume(&build.internal), Volume::writable("ext")],
            ..Setup::default()
        };
        change(&mut setup);
        let nfcp = Simulator::new(setup);
        nfcp.advance(Duration::from_secs(1));
        let mut chip = dfu::Setup::new(build.layout.parse().unwrap());
        chip.flash = build.flash();
        let addresses = ID_ADDRESSES.iter();
        let own = addresses.filter(|(target, _)| *target == build.target);
        chip.outside = own.map(|(_, at)| (*at, CHIP_ID.to_vec())).collect();
        let board = Self(Arc::new(Parts {
            dfu: dfu::Simulator::new(chip, nfcp.clock()),
            nfcp,
            port: Shared::new("usb0".to_owned()),
            is_loader: Shared::new(false),
            known: Shared::default(),
            conditions: Conditions {
                absent: Shared::new(false),
                others: Shared::new(0),
                followers: Shared::new(0),
                successors: Shared::new(0),
                can_reset: Shared::new(true),
                open_errors: Shared::default(),
                serial: Shared::new(Some(SERIAL.to_owned())),
                next_port: Shared::default(),
                port_at_request: Shared::default(),
                link: Shared::default(),
                strangers: Shared::default(),
                hangs: Shared::new(false),
            },
        }));
        board.know(build);
        board
    }

    /// Tells the board the files behind the image of a build.
    pub fn know(&self, build: &Build) -> &Self {
        let image = build.flash()[SPLIT..].to_vec();
        let entry = (image, build.internal.clone());
        self.0.known.borrow_mut().push(entry);
        self
    }

    pub fn nfcp(&self) -> &Simulator {
        &self.0.nfcp
    }

    pub fn dfu(&self) -> &dfu::Simulator {
        &self.0.dfu
    }

    pub fn conditions(&self) -> &Conditions {
        &self.0.conditions
    }

    pub fn flash(&self) -> Vec<u8> {
        self.0.dfu.flash()
    }

    /// Starts the boot loader by the boot button.
    pub fn press_button(&self) {
        self.0
            .nfcp
            .configure(|setup| setup.boot_time = Duration::MAX / 4);
        self.0.nfcp.restart();
        self.0.dfu.start();
        self.0.is_loader.set(true);
    }

    /// Returns how often the device got the request for the boot loader.
    pub fn boot_loader_requests(&self) -> usize {
        let requests = self.0.nfcp.requests();
        let is_request = |packet: &[u8]| packet[..2] == [0x02, 0x05];
        requests.iter().filter(|r| is_request(&r.packet)).count()
    }

    pub fn run(&self, arguments: &[&str]) -> Output {
        let program = ["nfdevice", "--port", "usb0", "update"];
        self.run_whole(&[&program, arguments].concat())
    }

    /// Runs the update with a link in place of the port.
    pub fn run_at(&self, port: &str, arguments: &[&str]) -> Output {
        self.run_whole(&[&["nfdevice", "--port", port, "update"], arguments].concat())
    }

    /// Returns the ports of other devices.
    fn strangers(&self) -> Vec<PortInfo> {
        match self.boot_loader_requests() {
            0 => Vec::new(),
            _ => self.0.conditions.strangers.borrow().clone(),
        }
    }

    pub fn deploy(&self, build: &str) -> Output {
        self.run_whole(&["nfdevice", "--port", "usb0", "deploy", build])
    }

    /// Runs a command line without a port.
    pub fn run_without_port(&self, arguments: &[&str]) -> Output {
        self.run_whole(&[&["nfdevice", "update"], arguments].concat())
    }

    fn run_whole(&self, arguments: &[&str]) -> Output {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let arguments = arguments.iter().map(OsString::from);
        let code = nfdevice::run(arguments, self, &mut out, &mut err);
        self.check_commands();
        Output {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    /// Checks that no command reached the chip that changes more than sectors of
    /// the flash.
    fn check_commands(&self) {
        for command in self.0.dfu.commands() {
            let is_harmless = matches!(
                command,
                Command::SetAddress(_)
                    | Command::Erase(_)
                    | Command::Write { .. }
                    | Command::Read { .. }
                    | Command::Leave(ORIGIN)
            );
            assert!(is_harmless, "{command:?}");
        }
    }

    /// Lets the parts of the board follow each other.
    fn follow(&self) {
        let parts = &self.0;
        let now = parts.nfcp.clock().now();
        if self.boot_loader_requests() > 0
            && let Some(port) = parts.conditions.port_at_request.take()
        {
            parts.port.replace(port);
        }
        if let Some(since) = parts.nfcp.boot_loader_since()
            && !parts.is_loader.get()
            && now >= since + START_TIME
            && !parts.conditions.absent.get()
        {
            parts.dfu.start();
            parts.is_loader.set(true);
            parts
                .conditions
                .others
                .set(parts.conditions.followers.get());
        }
        if parts.is_loader.get() && matches!(parts.dfu.presence(), Presence::Left(_)) {
            self.start_firmware();
        }
    }

    /// Starts what the flash has. An erased start runs nothing.
    fn start_firmware(&self) {
        let parts = &self.0;
        let flash = self.flash();
        if flash[4..8] == [0xff; 4] || parts.conditions.hangs.get() {
            return;
        }
        parts.is_loader.set(false);
        let id = BuildId::new(&flash[0x208..0x208 + 20]).unwrap();
        let known = parts.known.borrow();
        let files = known.iter().find(|(image, _)| *image == flash[SPLIT..]);
        parts.nfcp.replace_volume(match files {
            Some((_, files)) => volume(files),
            None => Volume::read_only("int"),
        });
        parts.nfcp.configure(|setup| {
            setup.build_id = id;
            setup.boot_time = Duration::from_millis(300);
        });
        parts.nfcp.restart();
        if let Some(port) = parts.conditions.next_port.take() {
            parts.port.replace(port);
        }
    }
}

fn volume(files: &FileMap) -> Volume {
    let volume = Volume::read_only("int");
    files.iter().fold(volume, |volume, (path, bytes)| {
        volume.with_file(path, bytes)
    })
}

impl Connector for Board {
    type Transport = SimulatedTransport;
    type Clock = SimulatedClock;
    type Bus = Self;

    fn open(&self, port: &Path) -> Result<SimulatedTransport, ConnectError> {
        self.follow();
        let port = self.resolve(port);
        let is_other = self.strangers().iter().any(|other| other.path == port);
        assert!(!is_other, "port of another device is never opened");
        if port != Path::new(self.0.port.borrow().as_str()) {
            return Err(ConnectError::new(format!(
                "Missing port {}",
                port.display()
            )));
        }
        Ok(self.0.nfcp.transport())
    }

    fn clock(&self) -> SimulatedClock {
        self.0.nfcp.clock()
    }

    fn bus(&self) -> Self {
        self.clone()
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        self.follow();
        let mut ports = self.strangers();
        // The boot loader has no port.
        if !self.0.is_loader.get() {
            let path = self.0.port.borrow().clone();
            ports.push(match &*self.0.conditions.serial.borrow() {
                Some(serial) => usb(&path, serial, None),
                None => PortInfo {
                    path: path.into(),
                    kind: PortKind::Other,
                },
            });
        }
        Ok(ports)
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        let link = self.0.conditions.link.borrow();
        if link.as_deref().is_some_and(|link| Path::new(link) == path) {
            return self.0.port.borrow().as_str().into();
        }
        path.to_owned()
    }

    fn usb_serial(&self, _: &Path) -> Option<String> {
        self.0.conditions.serial.borrow().clone()
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        let own = self.0.conditions.serial.borrow().as_deref() == Some(serial);
        let port = PathBuf::from(self.0.port.borrow().as_str());
        own.then_some(port).into_iter().collect()
    }
}

/// Device in the boot loader.
pub enum Found {
    Board(dfu::Connection),
    /// Another device, by the number of its port.
    Other(u8),
}

impl Bus for Board {
    type Found = Found;
    type Device = SimulatedDevice;

    fn devices(&self) -> Result<Vec<Found>, UsbError> {
        self.follow();
        let parts = &self.0;
        let others = (100..).take(parts.conditions.others.get());
        let mut devices: Vec<Found> = others.map(Found::Other).collect();
        if parts.is_loader.get() {
            devices.extend(parts.dfu.devices()?.into_iter().map(Found::Board));
        }
        Ok(devices)
    }

    fn open(&self, found: &Found) -> Result<SimulatedDevice, UsbError> {
        let Found::Board(connection) = found else {
            panic!("another device is never opened");
        };
        match self.0.conditions.open_errors.borrow_mut().pop() {
            Some(error) => Err(error),
            None => self.0.dfu.open(connection),
        }
    }

    fn port(&self, found: &Found) -> Option<UsbPort> {
        match found {
            Found::Board(connection) => self.0.dfu.port(connection),
            Found::Other(number) => UsbPort::new("001", &[*number]),
        }
    }

    fn can_reset(&self) -> bool {
        self.0.conditions.can_reset.get()
    }

    fn reset(&self, found: &Found) -> Result<(), UsbError> {
        let Found::Board(connection) = found else {
            panic!("another device is never reset");
        };
        let conditions = &self.0.conditions;
        assert!(conditions.can_reset.get(), "system offers the reset");
        conditions.others.set(conditions.successors.get());
        self.0.dfu.reset(connection)
    }
}

/// Returns an empty directory with a directory for each name.
pub fn directories<const N: usize>(test: &str, names: [&str; N]) -> [PathBuf; N] {
    let root = scratch(test);
    names.map(|name| {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    })
}
