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

//! Simulated device that loads its netlists, and builds of the examples.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

pub mod board;
#[path = "../../../nf-core/tests/common/mod.rs"]
pub mod core;
pub mod host;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nf_core::catalog::{Catalog, Descriptions};
use nf_core::compile::compile;
use nf_core::diagnostic::Severity;
use nf_core::digest::Digest;
use nf_core::model::{self, LoadedProject, Manifest};
use nf_core::netlist::{
    DeviceDirectory, Directory, Files, Instruction, Load, Netlist, PathMap, ReadError, SourceFile,
    VarValue, inspect, load,
};
use nf_device::connect::PortInfo;
use nf_dfu::UsbError;
use nfcp::Transport;
use nfcp::identity::{self, BuildId, Commit};
use nfcp::param::{Parameter, ParameterName, Setting};
use nfcp::simulator::{Port, Setup, SimulatedClock, SimulatedTransport, Simulator, Volume};
use nfcp::state::{LoadStatus, Schedule, Timing};
use nfdevice::{ConnectError, Connector};

/// Files with their paths on the device.
pub type Held = Vec<(String, Vec<u8>)>;

/// Files of a build of the bench, in the order of the renames.
pub const FINAL: [&str; 4] = [
    "/ext/nf/main.nfman",
    "/ext/nf/vars.nfnet",
    "/ext/nf/bench.nfnet",
    "/ext/nf/main.nfnet",
];

/// File with the build ID of the program that `/int` belongs to.
pub const ID_FILE: &str = "/int/modules/build.id";

pub fn bench() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/examples/bench")
}

/// Returns the index of the catalog of the bench.
fn bench_index() -> nf_core::catalog::Index {
    match Catalog::export(&Directory(bench().join("catalog"))) {
        Ok(Catalog::Export(export)) => export.index,
        other => panic!("{other:?}"),
    }
}

/// Returns the build ID of the firmware of the bench.
pub fn bench_id() -> String {
    bench_index().build_id.to_string()
}

/// Returns the manifest of the build of the bench.
pub fn bench_manifest() -> Manifest {
    let name = "main.nfman".to_owned();
    let bytes = fs::read(bench().join("build").join(&name)).unwrap();
    Manifest::parse(&model::SourceFile { name, bytes }).unwrap()
}

/// Returns an empty directory for the test `name`.
pub fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("scratch directory is writable");
    path
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::write(target, fs::read(entry.path()).unwrap()).unwrap();
        }
    }
}

/// Copy of the project of an example, with its catalog and its build.
pub struct Project {
    pub root: PathBuf,
    /// Name of the project file.
    file: &'static str,
}

impl Project {
    pub fn new(name: &str) -> Self {
        let root = scratch(name);
        copy(&bench(), &root);
        Self {
            root,
            file: "bench.nfproj",
        }
    }

    /// Writes the files of a project and builds it.
    pub fn of(name: &str, file: &'static str, files: &core::projects::Files) -> Self {
        let root = scratch(name);
        for (path, bytes) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        fs::create_dir_all(root.join("build")).unwrap();
        let project = Self { root, file };
        project.build();
        project
    }

    pub fn file(&self) -> String {
        self.path(self.file)
    }

    pub fn out(&self) -> String {
        self.path("build")
    }

    pub fn path(&self, name: &str) -> String {
        self.root.join(name).to_str().unwrap().to_owned()
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap()
    }

    pub fn write(&self, name: &str, text: &str) {
        fs::write(self.root.join(name), text).unwrap();
    }

    /// Replaces `from` in a file, which has it.
    pub fn edit(&self, name: &str, from: &str, to: &str) -> &Self {
        let text = self.read(name);
        assert!(text.contains(from), "{name} has {from}");
        self.write(name, &text.replace(from, to));
        self
    }

    /// Compiles the project into its directory `build`, as `nfbuild` does.
    pub fn build(&self) -> &Self {
        let project = LoadedProject::open(&self.root.join(self.file));
        let compiled = compile(&project.expect("project loads")).expect("project compiles");
        for file in &compiled.files {
            fs::write(self.root.join("build").join(&file.name), &file.bytes).unwrap();
        }
        self
    }

    /// Returns the files of the build by their paths on the device, in the
    /// order of the renames.
    pub fn built(&self) -> Held {
        let name = "main.nfman".to_owned();
        let bytes = fs::read(self.root.join("build").join(&name)).unwrap();
        let manifest = Manifest::parse(&model::SourceFile { name, bytes }).unwrap();
        let mut paths: Vec<String> = manifest.files.iter().map(|f| f.path.to_string()).collect();
        paths.sort_by_key(|path| path.ends_with("/main.nfnet"));
        paths.insert(0, "/ext/nf/main.nfman".to_owned());
        let content = |path: &str| {
            let name = path.rsplit('/').next().unwrap();
            fs::read(self.root.join("build").join(name)).unwrap()
        };
        let files = paths.into_iter().map(|path| {
            let bytes = content(&path);
            (path, bytes)
        });
        files.collect()
    }
}

/// Exit code and output of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub code: u8,
    pub out: String,
    pub err: String,
}

impl Output {
    #[track_caller]
    pub fn expect(self, code: u8) -> Self {
        assert_eq!(self.code, code, "out:\n{}\nerr:\n{}", self.out, self.err);
        self
    }
}

/// Load of a configuration that the device stops although the netlists have no
/// error, such as one of a peripheral that does not answer.
#[derive(Clone)]
struct Stop {
    path: String,
    line: NonZeroU32,
    reason: String,
}

struct State {
    simulator: Simulator,
    /// Restarts of the simulator whose load is computed.
    loads: Mutex<u32>,
    /// Lines of the log that wait for a session.
    logs: Mutex<Vec<(String, String)>>,
    stop: Mutex<Option<Stop>>,
    /// Files of the card at each restart.
    cards: Mutex<Vec<Held>>,
    /// Descriptions of the modules in the running program.
    modules: Vec<SourceFile>,
    /// Number of writes of the host until the port is gone.
    unplug: Mutex<Option<u32>>,
}

/// Device that loads the netlists that it holds at each restart. Clones refer
/// to the same device, also in other threads.
#[derive(Clone)]
pub struct Device(Arc<State>);

impl Device {
    /// Starts a device with the firmware of a catalog and an empty card.
    pub fn new(catalog: &Path) -> Self {
        Self::with_port(catalog, Port::UsbCdc, true)
    }

    pub fn with_port(catalog: &Path, port: Port, stored_reply: bool) -> Self {
        let mut internal = Volume::read_only("int");
        let mut modules = Vec::new();
        for (directory, target) in [("int", ""), ("modules", "modules/")] {
            for entry in fs::read_dir(catalog.join(directory)).unwrap() {
                let entry = entry.unwrap();
                // The device has no symbol files.
                if entry.path().extension().is_some_and(|e| e == "nfsym") {
                    continue;
                }
                let name = format!("{target}{}", entry.file_name().to_str().unwrap());
                let bytes = fs::read(entry.path()).unwrap();
                internal = internal.with_file(&name, &bytes);
                if directory == "modules" {
                    let name = format!("/int/{name}");
                    modules.push(SourceFile { name, bytes });
                }
            }
        }
        let name = "modules/units.nfunits";
        let bytes = fs::read(catalog.join("units.nfunits")).unwrap();
        internal = internal.with_file(name, &bytes);
        modules.push(SourceFile {
            name: format!("/int/{name}"),
            bytes,
        });
        let index = fs::read_to_string(catalog.join("catalog.nfcat")).unwrap();
        let after = |text: &str| index.split_once(text).unwrap().1;
        let build_id = after("build-id=\"").split('"').next().unwrap();
        internal = internal.with_file("modules/build.id", format!("{build_id}\n").as_bytes());
        let id: Vec<u8> = (0..build_id.len() / 2)
            .map(|at| u8::from_str_radix(&build_id[2 * at..2 * at + 2], 16).unwrap())
            .collect();
        let target = after("\ntarget ").lines().next().unwrap();
        let simulator = Simulator::new(Setup {
            port,
            max_packet: 512,
            stored_reply,
            build_id: BuildId::new(&id).unwrap(),
            commit: Some(Commit {
                hash: [0xab; 20],
                modified: false,
            }),
            target: format!("nodeflight-{target}"),
            volumes: vec![internal, Volume::writable("ext")],
            ..Setup::default()
        });
        let device = Self(Arc::new(State {
            simulator,
            loads: Mutex::default(),
            logs: Mutex::default(),
            stop: Mutex::default(),
            cards: Mutex::default(),
            modules,
            unplug: Mutex::default(),
        }));
        device.restart();
        device.simulator().advance(Duration::from_secs(1));
        device
    }

    /// Starts a device that runs a build.
    pub fn running(project: &Project) -> Self {
        let device = Self::new(&project.root.join("catalog"));
        device.hold(&project.built());
        device
    }

    /// Stores files and restarts.
    pub fn hold(&self, files: &[(String, Vec<u8>)]) {
        for (path, bytes) in files {
            self.simulator().put(path, bytes);
        }
        self.restart();
        self.simulator().advance(Duration::from_secs(1));
    }

    pub fn simulator(&self) -> &Simulator {
        &self.0.simulator
    }

    pub fn restart(&self) {
        self.simulator().restart();
        self.update();
    }

    /// Gives the program and `/int` another build ID.
    pub fn set_build_id(&self, id: [u8; 20]) {
        self.set_program_id(id);
        let id = BuildId::new(&id).unwrap();
        self.simulator().put(ID_FILE, format!("{id}\n").as_bytes());
    }

    /// Gives the program another build ID and keeps `/int`.
    pub fn set_program_id(&self, id: [u8; 20]) {
        self.simulator()
            .configure(|setup| setup.build_id = BuildId::new(&id).unwrap());
    }

    /// Removes the files of `/int` whose path starts with `path`.
    pub fn remove_internal(&self, path: &str) {
        let files = self.simulator().files().into_iter();
        let kept = files.filter(|file| file.starts_with("/int/") && !file.starts_with(path));
        let volume = kept.fold(Volume::read_only("int"), |volume, file| {
            let bytes = self.simulator().file(&file).unwrap();
            volume.with_file(&file["/int/".len()..], &bytes)
        });
        self.simulator().replace_volume(volume);
    }

    /// Stops every load that includes `path` at a line.
    pub fn stop_at(&self, path: &str, line: u32, reason: &str) {
        *self.0.stop.lock().unwrap() = Some(Stop {
            path: path.to_owned(),
            line: NonZeroU32::new(line).unwrap(),
            reason: reason.to_owned(),
        });
    }

    pub fn stop_no_more(&self) {
        *self.0.stop.lock().unwrap() = None;
    }

    /// Removes the port after `writes` further packets, or plugs it in.
    pub fn unplug(&self, writes: Option<u32>) {
        *self.0.unplug.lock().unwrap() = writes;
    }

    pub fn run(&self, arguments: &[&str]) -> Output {
        Self::run_with(self, "sim", arguments)
    }

    /// Runs a command with the ports of another connector.
    pub fn run_with<C: Connector>(connector: &C, port: &str, arguments: &[&str]) -> Output {
        let program = ["nfdevice", "--port", port];
        let arguments = program.iter().chain(arguments).map(OsString::from);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = nfdevice::run(arguments, connector, &mut out, &mut err);
        Output {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    pub fn holds(&self, files: &[(String, Vec<u8>)]) -> bool {
        let same =
            |(path, bytes): &(String, Vec<u8>)| self.simulator().file(path).as_ref() == Some(bytes);
        files.iter().all(same)
    }

    /// Returns the files of the card.
    pub fn card(&self) -> Held {
        let simulator = self.simulator();
        let files = simulator
            .files()
            .into_iter()
            .filter(|path| path.starts_with("/ext/"));
        files
            .map(|path| (path.clone(), simulator.file(&path).unwrap()))
            .collect()
    }

    /// Returns the numbers of class and operation of the requests since the
    /// request `start`.
    pub fn operations(&self, start: usize) -> Vec<(u8, u8)> {
        let requests = self.simulator().requests();
        requests[start..]
            .iter()
            .map(|r| (r.packet[0] >> 2, r.packet[1]))
            .collect()
    }

    /// Computes the load after a restart, and sends the log lines that wait.
    fn update(&self) {
        let restarts = self.simulator().restarts();
        let last = std::mem::replace(&mut *self.0.loads.lock().unwrap(), restarts);
        if last != restarts {
            self.load();
        }
        self.0.logs.lock().unwrap().retain(|(task, text)| {
            let sent = self.simulator().logs_sent();
            self.simulator().log(task, text);
            self.simulator().logs_sent() == sent
        });
    }

    /// Returns the files of the card at each restart, the oldest first.
    pub fn cards(&self) -> Vec<Held> {
        self.0.cards.lock().unwrap().clone()
    }

    fn load(&self) {
        let card = self.card();
        self.0.cards.lock().unwrap().push(card);
        let mut end = self.outcome();
        if let Some(stop) = &*self.0.stop.lock().unwrap()
            && let Some(at) = end.files.iter().position(|(path, _)| *path == stop.path)
        {
            end = Outcome::stopped_at_line(end.files, at, stop.line, stop.reason.clone());
        }
        let mut logs = Vec::new();
        if let LoadStatus::StoppedAtLine { path, line, reason } = &end.status {
            logs.push(("loader".to_owned(), format!("{path}:{line}: {reason}")));
        }
        *self.0.logs.lock().unwrap() = logs;
        let stream: String = end
            .files
            .iter()
            .map(|(_, n)| n.canonical_stream())
            .collect();
        let statements = end
            .files
            .iter()
            .flat_map(|(_, netlist)| netlist.statements());
        let (mut parameters, mut schedules) = (Vec::new(), Vec::new());
        for statement in statements {
            match statement.instruction() {
                Ok(Instruction::Var { name, value }) => parameters.push(Parameter {
                    name: ParameterName::new(&name.value).unwrap(),
                    setting: setting(value),
                }),
                Ok(Instruction::Sch { .. }) => schedules.push(Schedule {
                    name: statement.arguments[0].value.clone(),
                    timing: Timing::NotRun,
                }),
                _ => {}
            }
        }
        self.simulator().configure(|setup| {
            setup.load = end.status;
            setup.config_digest = identity::Digest(*Digest::of(stream).as_bytes());
            setup.parameters = parameters;
            setup.schedules = schedules;
        });
    }

    fn outcome(&self) -> Outcome {
        let volume = |name: &str| HeldVolume {
            volume: name.to_owned(),
            simulator: self.simulator().clone(),
        };
        let mut map = PathMap::default();
        map.insert(DeviceDirectory::internal(), volume("/int"));
        map.insert(DeviceDirectory::external(), volume("/ext"));
        let name = "/int/boot.nfnet".to_owned();
        let bytes = self.simulator().file(&name).unwrap();
        let start = SourceFile { name, bytes };
        let of = |files: &[nf_core::netlist::LoadedFile]| -> Vec<(String, Netlist)> {
            files
                .iter()
                .map(|f| (f.name.clone(), f.netlist.clone()))
                .collect()
        };
        if let Load::Stopped { loaded, path } = load(start.clone(), &map) {
            return Outcome {
                files: of(loaded.files()),
                status: LoadStatus::StoppedAtFile {
                    path,
                    reason: "Cannot open file".to_owned(),
                },
            };
        }
        let inspection = inspect(start, &map, Some(&self.catalog()));
        let files = of(&inspection.files);
        let errors = inspection
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error);
        let place = |path: &str| files.iter().position(|(name, _)| name == path).unwrap();
        let first = errors
            .map(|d| (place(&d.path), d.position.line, &d.headline))
            .min_by_key(|(file, line, _)| (*file, *line));
        match first {
            Some((at, line, reason)) => {
                let line = NonZeroU32::new(u32::try_from(line).unwrap()).unwrap();
                let reason = reason.clone();
                Outcome::stopped_at_line(files, at, line, reason)
            }
            None => Outcome {
                files,
                status: LoadStatus::Complete,
            },
        }
    }

    fn catalog(&self) -> Catalog {
        Descriptions::read(&self.0.modules)
            .unwrap()
            .into_catalog(None)
            .unwrap()
    }
}

/// End of a load with the executed lines.
struct Outcome {
    files: Vec<(String, Netlist)>,
    status: LoadStatus,
}

impl Outcome {
    fn stopped_at_line(
        mut files: Vec<(String, Netlist)>,
        at: usize,
        line: NonZeroU32,
        reason: String,
    ) -> Self {
        files.truncate(at + 1);
        let (path, netlist) = files.pop().unwrap();
        let text = String::from_utf8_lossy(netlist.source());
        let before: String = text
            .split_inclusive('\n')
            .take(line.get() as usize - 1)
            .collect();
        files.push((path.clone(), Netlist::parse(before)));
        Self {
            files,
            status: LoadStatus::StoppedAtLine { path, line, reason },
        }
    }
}

struct HeldVolume {
    volume: String,
    simulator: Simulator,
}

impl Files for HeldVolume {
    fn name(&self, path: &str) -> String {
        format!("{}/{path}", self.volume)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.simulator
            .file(&self.name(path))
            .ok_or(ReadError::Missing)
    }
}

fn setting(value: VarValue) -> Setting {
    match value {
        VarValue::Float { value, range } => Setting::Float {
            value,
            min: range.map_or(f32::NEG_INFINITY, |range| range.min),
            max: range.map_or(f32::INFINITY, |range| range.max),
        },
        VarValue::Int { value, range } => Setting::Int {
            value,
            min: range.map_or(i32::MIN, |range| range.min),
            max: range.map_or(i32::MAX, |range| range.max),
        },
        VarValue::Bool(value) => Setting::Bool { value },
    }
}

/// Port of a [`Device`].
pub struct Wire {
    inner: SimulatedTransport,
    device: Device,
}

impl Wire {
    fn check(&self) -> io::Result<()> {
        if *self.device.0.unplug.lock().unwrap() == Some(0) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "Port removed"));
        }
        Ok(())
    }
}

impl Transport for Wire {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.check()?;
        self.inner.read(buffer, timeout)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        if let Some(writes) = &mut *self.device.0.unplug.lock().unwrap() {
            *writes -= 1;
        }
        self.inner.write(bytes)?;
        self.device.update();
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.check()?;
        self.inner.reopen()
    }
}

/// USB bus without a device in the boot loader.
pub struct EmptyBus;

impl nf_dfu::Bus for EmptyBus {
    type Found = ();
    type Device = nf_dfu::simulator::SimulatedDevice;

    fn devices(&self) -> Result<Vec<()>, UsbError> {
        Ok(Vec::new())
    }

    fn open(&self, (): &()) -> Result<Self::Device, UsbError> {
        Err(UsbError::Disconnected)
    }

    fn port(&self, (): &()) -> Option<nf_dfu::Port> {
        None
    }

    fn can_reset(&self) -> bool {
        false
    }

    fn reset(&self, (): &()) -> Result<(), UsbError> {
        Err(UsbError::Disconnected)
    }
}

impl Connector for Device {
    type Transport = Wire;
    type Clock = SimulatedClock;
    type Bus = EmptyBus;

    fn bus(&self) -> EmptyBus {
        EmptyBus
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Ok(Vec::new())
    }

    fn usb_serial(&self, _: &Path) -> Option<String> {
        None
    }

    fn ports_of(&self, _: &str) -> Vec<PathBuf> {
        Vec::new()
    }

    fn open(&self, port: &Path) -> Result<Wire, ConnectError> {
        if port != Path::new("sim") {
            return Err(ConnectError::new(format!(
                "Missing port {}",
                port.display()
            )));
        }
        Ok(Wire {
            inner: self.simulator().transport(),
            device: self.clone(),
        })
    }

    fn clock(&self) -> SimulatedClock {
        self.simulator().clock()
    }
}
