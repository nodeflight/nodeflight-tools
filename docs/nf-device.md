# nf-device

Crate for the work with a device: read its state, deploy a build, compare its values
with a project, and replace its firmware. [`nfdevice`](nfdevice.md) prints what the crate returns. The
crate is a library for programs with a window as well: it prints nothing, and its
texts name no option of a command line. The clients below it are [`nfcp`](nfcp.md),
and `nf-dfu` for the boot loader.

```rust
use std::convert::Infallible;
use std::path::Path;

use nf_device::deploy::{Event, Options, deploy};
use nf_device::observer::Reason;
use nf_device::serial::SerialPorts;
use nf_device::{Build, Port};

fn run(port: &Path, build: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Port::new(port, &SerialPorts).client()?;
    let Ok(build) = Build::read(build) else {
        return Err("no build".into());
    };
    let mut observer = |event: Event| {
        println!("{event:?}");
        Ok::<(), Infallible>(())
    };
    match deploy(&mut client, &build, Options::default(), &mut observer) {
        Ok(deployed) => println!("{deployed:?}"),
        Err(failed) => {
            if let Reason::Failed(failure) = &failed.reason {
                println!("{}", failure.messages().join("\n"));
            }
            println!("{:?}", failed.left);
        }
    }
    Ok(())
}
```

## Modules

| Module | Contents |
| - | - |
| `connect`, `serial` | `Connector`, the trait that lists and opens ports, and `SerialPorts` for those of the host; `PortInfo` with the names of a USB device; `Port`; `close` for a session |
| `port` | `PortIdentity`: what a port is known by over restarts, and the paths that lead to its device; `Tracked`: the transport of `Port::client`, which looks for the device when it opens again |
| `build` | `Build`: the output of `nfbuild`, or of the compiler, with every file checked against the manifest; `Origin` of a line of a netlist |
| `cancel` | `Cancel`: requests of another thread to stop work or to end its connection; `Cancellable`, the observer, and `Interruptible`, the port, that obey them |
| `state` | `State`: target, load, identity, health and schedules; `Comparison` with a manifest |
| `stored` | `Stored`: netlists and running configuration of a device, compared with the manifest on the device |
| `deploy` | `deploy`, its events and its outcome; `look` at a device before a deployment |
| `update` | `update`, the content that it writes, its events and its outcome; `look` at a board in the boot loader |
| `difference` | `compare`: the values of a device and of a project with the same configuration |
| `running` | `RunningConfiguration`: what a device runs, kept after the end of the session, and its comparison with a project |
| `since_start` | `Changes`: the parameters that were set on the running device, and whether a project of any wiring can keep their values |
| `remove` | `remove`: removal of one file that the configuration of the device does not use |
| `parameters` | `Parameters`: the parameters of a device at one time, and the digest that tells of a change; `Listing`: these, or the refusal to tell them; `write` and `set` for one value |
| `monitor` | Choice of a monitor: `choose` for one stream, `choose_live` for live values, `choose_beside` for a stream beside them, and `MonitorError` |
| `live` | `LiveValues`: the present values of many sources, and its events |
| `signals` | `SignalStream`: the samples of chosen signals of one schedule, for a plot, and its events |
| `compatibility`, `descriptions` | Check of a build against the modules and the files of `/int` of a device |
| `configuration` | Files of a device as the loader of `nf-core` reads them |
| `restart` | Restart, also with a comparison before it, and the wait for the end of a load |
| `values`, `show` | Syntax, type and range of a value; texts of a load, a log line, a value, the heap and a schedule |
| `load` | `StoppedLoad`: place, reason, item of the project and log; `Stop::of` finds the item for a load status |
| `local` | Files of the host. `create`: a new file, never in place of another one; `replace`: another content for an existing file in one step; `write`: one of both |
| `observer` | `Observer`, `Progress` and `Reason`, for work that reports its progress |
| `failure` | `Failure`, the reasons why work with a device ends early |

`Failure::messages` returns the text of a failure, one line per item, in the format
`[error code]: Headline`. A detail of the line before, such as `origin: `, has no
code.

## Ports of a restarted device

A USB device can get another path when it restarts, and another device its old one.
The client of `Port::client` finds the device again in `Session::restart` and
`Client::reconnect`:

- A USB port with a serial number is known by this number and the number of its
  interface. The last path goes first while it leads to the device, also when it is a
  link. No port of another USB device is opened.
- Without the number of the interface, the ports of the device are tried in turn. A port
  without a packet of NFCP gives way to the next one.
- A port without a serial number stays at its path. The path is not opened while a USB
  device with a serial number has it.

`Session::restart` compares the chip ID before and after the restart, and fails with
`Error::OtherChip` for another one. After `Client::reconnect`, the caller compares
with `Session::check_chip` before it writes.

## Deployment

`deploy` takes an open client, a `Build`, `Options` and an observer. It opens a
session, and does the steps of [`nfdevice deploy`](nfdevice.md#deploy).

### Look before a deployment

`deploy::look` takes a session, a `Build` and the catalog of `Options`, and returns a `Look`.
It sends no request that changes the device: temporary files of an earlier deployment stay. It
waits up to 10 s for the end of a load, and fails as `deploy` does for a build that does not
fit the device. The caller keeps its session.

| Getter | Result |
| - | - |
| `chip` | Chip ID; `None` for a device without one |
| `firmware` | `Same` as the build, or `Other` with compatible modules |
| `load` | End of the load of the configuration |
| `files` | Path of every file of the build: `New`, `Differs` or `Unchanged` |
| `unused_files` | Other files in the directory of the build |
| `parameters` | `Complete`; `BeforeStop`: those that a stopped load created, possibly none; `Refused`: the device does not tell them |
| `is_running` | The device runs the build, so a deployment ends without a restart |

`Options::basis` is `Basis::Any` for a deployment to any device, or `Basis::Seen` with the
`Look` that the user has confirmed. With `Seen`, the deployment compares twice:

- Before the first write: build, chip ID, load, firmware, files, unused files, and the digests
  of the configuration and of the parameters. The removal of a temporary file counts as a
  write. After a difference, `left` is `Unchanged`. A file that differed from the build and
  now differs in another way is no difference, unless the device runs it.
- After `Restarting`, before the request: the digest of the parameters. After a difference, the
  new files are on the device, no restart is requested, and the next restart loads them.

A difference is `Failure::Changed`. A restart of the device is no difference by itself:

- Before the first write, only its effects count, such as other values.
- After the first write, it has dropped the seen values, and can have loaded old and new files
  together. The deployment goes on, unless a parameter was written since that restart.

NFCP has no write and no restart with a condition. A change between a comparison and the next
request is overwritten or lost. Two devices without a chip ID are not told apart.

### Events

| Event | Meaning |
| - | - |
| `DeviceLoad` | End of the load of the configuration that the device had |
| `Firmware` | The build fits the firmware: the same one, or another one with compatible modules |
| `Compared` | Number of files to write |
| `UnusedFile`, `TemporaryRemoved` | Other file in the directory of the build; leftover of an earlier deployment |
| `AlreadyRunning` | The device runs the build. The deployment ends here |
| `Uploading` | A file goes to the device under its temporary name |
| `Renaming` | Every upload is complete, and the files get their names |
| `RenameUnconfirmed`, `RestartedMeanwhile` | The device did not confirm a rename; it restarted by itself |
| `Stored` | Every file is on the device; which of them were written |
| `WritesDropped` | Number of writes of parameters that the restart drops |
| `Restarting` | The restart is requested next, with `Basis::Seen` after the last comparison |
| `RestartLog` | Log lines of the restarted device up to the end of its load, each with the time of its arrival by the clock of the client. Comes before the check of what the device runs, also after a load that stopped. No event without a line |
| `Verified` | The device runs the build |

An observer stops the deployment by an error. A stop within the renames takes effect
after the last one: the device would load old and new files together. After
`Renaming`, a stop leaves the new files on the device.

### Outcome

`Ok` is `AlreadyRunning` or `Restarted`. `Failed` has two parts:

- `reason`: a `Failure`, or the error of the observer. `Failure::StoppedLoad` has
  the line of the netlist and the item of the project that it comes from.
  `Failure::OtherDigests` has the expected and the found digests. `Failure::Changed` has
  the difference from the look.
- `left`: what the device has now.

| `left` | Meaning |
| - | - |
| `Unchanged` | No file written, no restart requested |
| `Known` | Answers of the device: content of every file, temporary files, restart, configuration |
| `Unreachable` | The device did not answer, or another chip answers in its place. The last known step of every file |

### Cancel and end of the connection

`Cancel` is shared between the thread that owns the client and the one of the user. Clones
have one state. `Cancellable` wraps the observer of the work, and `Interruptible` the port
below the client:

```rust
let port = Interruptible::new(port, clock.clone(), cancel.clone());
let mut client = Client::new(port, clock);
let mut observer = Cancellable::new(&cancel, observer);
let result = deploy(&mut client, &build, options, &mut observer);
```

| Request | In time | Too late |
| - | - | - |
| `cancel` | The work stops at its next event with `Stopped::Cancelled`. The connection goes on | No effect |
| `end` | The port gives up the request that runs, and the work ends | The port goes on until the end of a critical part, and then gives up the next request |

Both return `Request::InTime` or `Request::TooLate`. In time is before the point of no return
of the work:

| Work | Point of no return | Critical part |
| - | - | - |
| Deployment with files to write | `Renaming` | Up to the event after the last rename, or the failure |
| Deployment without a file to write | `Restarting` | None |
| Update | `Writing` | Up to `FlashVerified`, or the failure |
| Update of a flash with the content | `FlashUnchanged` | None |

- The step over the point and a request are one atomic exchange each of the same state. After
  `InTime`, no rename begins. After the step, the port does not fail before the answer to the
  last rename, so the device has no mixture of files by the request.
- A stop of the inner observer within the renames leaves the work without a further event. The
  critical part then ends when the `Cancellable` is dropped, after the return of `deploy`.
- `renew` prepares a `Cancel` for the next work in the connection. The thread of the user calls
  it after the last work has ended, before it asks for the next one.
- After `end`, one call of the port fails. The next ones work for 300 ms, for the end of the
  session on the device, and fail after that. An `Interruptible` looks at the state every
  50 ms while it waits.
- After an `end`, `deploy` still asks for `left`, and tries for up to 90 s when the farewell
  is too short for the answers.
- `update` opens its ports itself, so only `cancel` applies to it.

## Restart

`restart::restart` restarts the device and waits up to 30 s for the end of the load.
`restart::restart_seen` does the same for the device that the user has seen. It takes the chip
ID and a `parameters::Listing`: `Known` with the `Parameters`, or `Refused` for a device that
does not tell them. `Listing::read` returns either.

| Difference | Result |
| - | - |
| Another chip ID, or an ID on one side only | `Failure::Changed` with `Changed::Chip` |
| Other values, or parameters that the device tells at one of both times only | `Failure::Changed` with `Changed::Parameters` |

A restart since the user has seen the device is no difference by itself. The function waits up
to 10 s for a load in progress. NFCP has no restart with a condition: a write between the
comparison and the restart is lost.

A failure is an `Unrestarted`. After `Refused`, the device was not asked or has refused: a
difference, a load without an end, or a link that was lost before. After `Unknown`, the request
was possibly sent, and the device can have restarted.

## Update

`update` takes a connector, a `Content`, `Options` and an observer, and opens the
port and the boot loader itself. It does the steps of
[`nfdevice update`](nfdevice.md#update).

- `Content::deployment` reads and checks the output of a firmware build.
  `Content::backup` takes the bytes of a backup file. `Content::digest` is the digest of the
  whole flash in either, to tell whether a later read has the same content.
- `Options::reach` is the way to the boot loader: `Nfcp` with the port of the
  firmware, or `BootLoader` for a device that the boot button brought there.
- `chip` of `Reach::Nfcp` is the device that the caller means: `ExpectedChip::Any`, `Id`
  with its chip ID, or `WithoutId` for one that has none. It is compared before all other
  checks, for a deployment and for a backup. Another device is `Refused::OtherChip` with
  both sides, and stays as it is: `left` is `Running`. The port of a device without a chip
  ID is not known as its USB port, so `WithoutId` needs `any_port`.
- `board` of `Reach::BootLoader` is the board that the caller means, see
  [boards in the boot loader](#boards-in-the-boot-loader).
- `Options::backup` is the place of the backup: a directory, where the file gets a name
  of its own, or a `NewFile`, which does not exist yet. `None` writes no file: the
  update then has no way back to the present firmware.

### Boards in the boot loader

The serial number of the boot loader has no relation to the chip. The boot loaders of the
targets `stm32f722xe` and `stm32f746xg` return the unique device ID, which is the chip ID
over NFCP. For other targets, the address is not confirmed on a board, and nothing is
read. A boot loader with a confirmed address that refuses the read is
`Refused::ChipUnreadable`, never a reason to compare less.

With `Reach::Nfcp`, the ID is compared with the one of the firmware before the read of the
flash. The build ID in the flash is compared in every case.

`LoaderBoard` names the board of `Reach::BootLoader`:

| Board | Compared before the first erase |
| - | - |
| `Any` | Nothing, except the chip ID of a backup to write. `target` serves a flash that does not tell it |
| `Looked` | The chip ID. For a target without a confirmed address, the USB port and the content of the flash |
| `Repair` | The chip ID. For a target without a confirmed address, the USB port, and that the flash is one that the failed update can have left |

With an equal chip ID, the board can be at another USB port and have another content.

`look` reads the flash of the one board in the boot loader, changes nothing, and leaves
the boot loader running. `Looked` has the USB port, target and board name from the disk in
the flash, build ID, whether the program has its start, and the chip ID. A refused read of
the ID is the value `LoaderChip::Unreadable` there; an update of that board is refused. No
board, several boards, and a flash without a target are `Refused::MissingBootLoader`,
`SeveralBootLoaders` and `MissingTarget`. `look` sends `BootLoaderFound`,
`BootLoaderReset` and `Reading`, and the progress of the step `Read`.

`Failed::repair` is the board of an update that failed after it tried a change. The value
lives in memory only and holds the old and the new content of the flash. It accepts:

- Sectors with the old content.
- Sectors with the new content, with erased bytes in any place.
- One place that a loss of power cut in the whole flash: a sector whose erase has set some
  bits of the old content, or 8 bytes whose write has not cleared all bits yet.

A repair writes the new content again, or the backup of the failed update, which stays the
backup in `recovery` of a repair. A flash with a part of a program gives no backup to
restore: the file has no start of a program, or is left out with
`BackupLeftOut`. A kept `/int` has to be the whole old or the whole new one.

Without a chip ID, two boards with the same content, swapped at the same USB port, cannot
be told apart. The same holds for a repair and a board with an erased flash, or one with
the whole old or new content.

A loss of power during the erase of the first sector can leave a start in front of an
incomplete program. Only a repair finds this: `Any`, `Looked` and `look` take a program
with a start for a whole one.

### Events of an update

| Event | Meaning |
| - | - |
| `ExpectedChipNotCompared` | The device has no chip ID, as the caller expects, so it can be another one without an ID |
| `ChipNotCompared` | A chip ID is not compared. `Missing`: the backup or the firmware has none. `BootLoader`: its address is not confirmed for the target. `AnyBoard`: a deployment for any board in the boot loader |
| `KeptFile`, `KeptModules` | A file of `/int` stays and differs from the deployment; the module descriptions stay and are those of another firmware |
| `CardErrors`, `CardUnreadable` | Files outside `/int` do not load with the new firmware, or cannot be read. The update goes on |
| `Device` | Target, board and build ID of the device, which fits the content |
| `BootLoaderFound`, `BootLoaderReset` | The boot loader is there; it does not answer and gets a USB reset next |
| `Reading` | The read of the whole flash starts |
| `BackupWritten` | Path of the backup, and whether its program is whole |
| `BackupLeftOut` | No file gets the backup, and whether the program in the flash is whole |
| `FlashUnchanged`, `Writing` | The flash has the content already; the change of the flash starts next |
| `FlashVerified` | The flash has the new content |
| `Answered`, `Confirmed` | The device answers after its start; it runs the new firmware |
| `StartNotChecked` | The new firmware is not asked, with the reason |

An observer can stop the update at every event. No event comes between `Writing` and
`FlashVerified`, so a stop leaves the old or the new content. A stop before the write starts
the old firmware again when the update has started the boot loader. A stop at
`BootLoaderReset` does the USB reset for this. A stop at `FlashVerified` leaves the device in
the boot loader.

### Progress of an update

`Observer::progress` takes a `Progress`: a `Step`, and the bytes `done` of `total`. It
returns nothing and cannot stop the update. The default does nothing, also for a closure.

| Step | Calls | Total |
| - | - | - |
| `Read` | After `Reading`, one per block | Size of the flash |
| `Write` | After `Writing`, one per erased sector and one per written block | Bytes of the written blocks, and an eighth of the size of each erased sector |
| `Compare` | After `Write`, one per block | Size of the flash |

- A block has up to 2048 bytes. Blocks of 0xff are not written and do not count.
- `done` rises with every call of a step and ends at `total`, unless the step fails. No
  call follows a failure.
- The share of an erase is an estimate of its time.
- With `FlashUnchanged`, only `Read` has progress.
- The end of `Compare` is not the end of the change: the boot sector of `/int`, the start
  of the program and the result of the comparison follow without progress.
  `FlashVerified` is the end.

### Outcome of an update

`Ok` is `Running` with the end of the load, or `NotChecked`. `Failed` has the `reason`,
`left`, and `repair` for [another update from the boot
loader](#boards-in-the-boot-loader):

| `left` | Meaning |
| - | - |
| `Absent` | No device in the boot loader, and none was asked to start it |
| `Silent`, `Running`, `Refused` | Not changed: no firmware answered; the firmware runs; it runs and refused the boot loader |
| `Requested` | Not changed: the boot loader was requested and is not found |
| `BootLoader`, `Unanswered` | In the boot loader, flash not changed, with what is known about the program |
| `Restarted` | Not changed: the old firmware was started again |
| `Changing` | The program is incomplete, or possibly so. `recovery` has the target, and the backup if it restores the old firmware |
| `Complete` | In the boot loader, with the new content |
| `Mute` | The new content was compared and started, and no firmware answered |
| `Started` | The new content was started, and the firmware did not answer as expected |

## Values

`difference::compare` needs a device that runs the configuration of the project,
apart from the values of its parameters. For another one,
`Failure::OtherConfiguration` has the first differing line of both sides.
`Failure::UnknownConfiguration` means that the files at hand are not what the
device runs; the deployed build helps.

Each value that differs from the project has `SinceStart`: `Changed` was set on the
running device and has the value from the start, `Unchanged` is the value from its start,
so the project moved on. `firmware` has the changed parameters that belong to the
firmware. The crate writes no project file.

### Comparison without a session

An editor compares after each edit, while the device goes on with its configuration. It
reads `RunningConfiguration` and `Parameters` once, and compares them with each build.
Both values can move to another thread.

```rust
use nf_device::connect::{Connector, SessionOf};
use nf_device::difference::Difference;
use nf_device::parameters::Parameters;
use nf_device::running::RunningConfiguration;
use nf_device::{Build, Failure};

struct Known {
    running: RunningConfiguration,
    parameters: Parameters,
}

/// Reads again what has changed. Two requests without a change.
fn refresh<C: Connector>(
    session: &mut SessionOf<'_, '_, C>,
    known: Option<Known>,
) -> Result<Known, Failure> {
    let identity = session.identity()?;
    match known {
        Some(known) if known.running.is_run_by(&identity) => {
            if known.parameters.is_current(session)? {
                return Ok(known);
            }
            let parameters = Parameters::read(session)?;
            Ok(Known { parameters, ..known })
        }
        _ => Ok(Known {
            running: RunningConfiguration::read(session, None)?,
            parameters: Parameters::read(session)?,
        }),
    }
}

fn compare(known: &Known, project: &Build) -> Result<Difference, Failure> {
    known.running.compare(project, &known.parameters)
}
```

- `RunningConfiguration::read` takes the files from the device or from the deployed
  build, and fails with `Failure::UnknownConfiguration` when their digest is not the one
  that the device reports. A project that the device runs unchanged serves as the
  deployed build as well.
- `Parameters::digest` is computed from names, types and values. A value that changes
  during `Parameters::read` gives another digest at the next `is_current`.
- `PartialParameters` and `PartialConfiguration` read the same with one request per call of
  `advance`, so that a caller with a window can send other requests in between. The list of
  the volumes is the one step with several requests. A device has one open file: while
  `PartialConfiguration::has_open_file`, the caller opens no other one.
- `RunningConfiguration::compare` fails with `Failure::OtherConfiguration` as
  `difference::compare` does.

### Values set since the start

A deployment drops the values that were set on the running device.
`RunningConfiguration::changes_since_start` returns them for a project whose wiring differs
from the one of the device, where `compare` fails. It needs no session and has no failure.

| Field of `Changes` | Contents |
| - | - |
| `changed` | Per parameter: `name`, the value from the `start`, the one of the `device`, and `project` |
| `missing` | Parameters that the device does not report. Whether they changed is not known |
| `unknown` | Reported parameters that the configuration does not have. The parameters are of another configuration |

`project` is an `InProject`. Only `Keepable` allows a caller to take the value of the device
into the project. The first reason of the table counts:

| `InProject` | Meaning |
| - | - |
| `Keepable` | Same name and type, the same inputs of the same modules, and a valid value. Has the value of the project |
| `Firmware` | Parameter of `/int`, for which a project has no place |
| `MissingParam` | The project has no param of this name |
| `OtherType` | Another type. Has the value of the project |
| `UnknownModule` | An instance without a name uses the parameter, or no module uses it on either side |
| `OtherUse` | Other modules use it, or the same ones for another input. Has the uses of both sides |
| `OutOfRange` | Outside of the range of the project, which it has |

The uses of a parameter are the arguments `@<name>` of the `mod` lines, by instance name,
module type and place of the argument. The digest of the configuration covers these lines. It does not cover the
annotation `#@ origin`, so `Build::origin` does not take part. The comparison has these limits:

- A renamed block is another module.
- A text argument that starts with `@` counts as a use.

### Write of a value

`parameters::check` compares the chip ID and the present value with those that the user has
seen, and writes nothing. `parameters::set` does the same before its write, and returns the
value that the device then has. `SetError` tells why nothing was written: another chip,
an unknown parameter, or another present value. After `SetError::Write` with
`WriteError::Device`, the device can have the new value. NFCP has no write with a
condition, so a change between the comparison and the write is lost.

## Live values

`LiveValues` reads the present values of up to some hundreds of sources, for a window that shows
them. It lives in one session of a device:

```rust
let mut live = LiveValues::new(&mut session, port.clock())?;
live.show([Source::new("gyro.gyro_x")?, Source::new("@kp")?]);
loop {
    for event in live.advance(&mut session, &claimed, Duration::from_millis(50))? {
        println!("{event:?}");
    }
}
```

- `new` fails with `LiveError::MissingMonitor` or `LiveError::MissingSchedule` on a device
  that has no live values. The load of the configuration has ended before the call.
- `show` sets the sources, and sends nothing. Call it at each change of the view. The sources
  that stay keep the order of their turns. An equal set changes nothing.
- `advance` does one piece of work, or waits until the timeout. It returns as soon as there is
  an event. With an empty set, it stops the stream and then only keeps the session alive.
- `stop` ends the stream and frees the monitor. The next `advance` starts another one.

| Event | Meaning |
| - | - |
| `Reading` | Present value of a source |
| `Refused` | The device refuses the source with `TYPE` or `NOT_FOUND`. The session never requests it again |
| `NoSamples` | The schedule does not run. Comes once until the next reading |
| `NoMonitor` | Every monitor is claimed or in use. Comes once until the next stream |

An error of `advance` or `stop` ends the use of the value. The caller creates another one in
the next session, or after the next state for `SessionRestarted`.

### Monitor of the live values

One stream runs at a time, on the monitor with the most channels, then with the larger buffer,
then the first. `claimed` has the monitors that another use of the program has, such as a
plot. The other use claims its monitor before it opens it, and can count
`LiveValues::monitor` as free. The next `advance` stops a stream on a claimed monitor and
goes on with another one.

A monitor that answers `BUSY` belongs to another link. The next choice leaves it out until
another list of the monitors shows it as free. The list is read at most once per second, and
only while an unclaimed monitor has more channels than the one in use and the sources need
them. Without any monitor, no other request goes out.

### Sampling

The device samples every source in one schedule, whichever schedule writes it. This is the
slowest running schedule with a period of at most 10 ms, or the fastest running one without
such a schedule.

| Sources | Stream | Time between samples | Requests |
| - | - | - | - |
| Fit the monitor | Runs on | 200 ms | None after the start |
| More | One per group, in turns | 20 ms, of which a turn uses the first sample | `OPEN`, `SET_CHANNEL` per channel and `START` per turn |

A schedule with a longer period gives one sample per run.

- Two turns of a source start at least 200 ms (`ROUND_INTERVAL`) apart, so a round through all
  groups takes at least this time, and a source has at most 5 values per second. The next
  group starts after the first sample of the one before.
- The device takes the first sample at the first run after `START`. A frame that is not full
  follows about 50 ms after `START`, so a turn on a monitor with few channels takes longer.
- Two turns start at least 20 ms (`TURN_INTERVAL`) apart. With the time between samples, this
  limits the device to 100 samples per second (`MAX_SAMPLE_RATE`), whatever the number
  of sources is.
- A turn without a sample ends after 1 s (`SILENCE`), or after two sample intervals if they are
  longer.

`advance` exceeds its timeout by the requests of one start: `STOP`, `OPEN`, `SET_CHANNEL` per
channel, `START`, and a refresh of the session. A lost reply adds 1 s per attempt, as in every
call of the session. On a link that is lost during a start, the error comes after about 6 s: three
attempts of the request, and three of the `STOP` that the client sends after it.

## Samples of chosen signals

`SignalStream` streams every sample of up to one monitor of sources, for a plot. It lives in one
session of a device, beside `LiveValues`:

```rust
let mut signals = SignalStream::new(port.clock());
signals.select(&mut session, Some(Selection { schedules, sources, rate: DEFAULT_RATE }))?;
loop {
    for event in signals.advance(&mut session, live.monitor(), Duration::ZERO)? {
        println!("{event:?}");
    }
    let claimed = signals.monitor().into_iter().collect();
    live.advance(&mut session, &claimed, Duration::from_millis(50))?;
}
```

- `select` sets the signals, or none. An equal selection changes nothing; another one stops the
  stream.
- `advance` starts the stream when that is due, or returns the samples that have arrived.
  Without a selection, it returns at once and sends nothing.
- `stop` ends the stream and frees the monitor. The next `advance` starts another one.
- `schedules` has the names of the schedules that write the signals. The fastest running one
  takes the samples, and without a name the fastest running one of the device.

| Event | Meaning |
| - | - |
| `Started` | A stream has its first sample: schedule, channels, nominal period, decimation and time. The numbers and times of the samples begin again |
| `Samples` | Samples in order, each with the gap before it |
| `Refused` | The device refuses the source with `TYPE` or `NOT_FOUND`. Comes once per selection; the stream has the other sources |
| `Silent` | The schedule gives no samples for 1 s (`SILENCE`), or for two sample intervals if they are longer. Comes once until the next sample |
| `Blocked` | No stream runs: no monitor, no running schedule, or no source with a value. Comes once per reason |

`advance` tries a blocked stream again after 1 s (`RETRY_INTERVAL`). An error of a method ends
the use of the value, as for `LiveValues`.

The stream takes the free monitor with the largest buffer that has enough channels. Without one,
it takes the monitor of the live values, which leave it at their next `advance` and go on with
another monitor, or report `NoMonitor`. A monitor that answers `BUSY` is passed over.

`rate` is the largest number of samples per second, 500 (`DEFAULT_RATE`) without a choice of
the user. The stream has the smallest decimation for it, from the nominal period of the
schedule. Only the reply to `OPEN` has this period, so a start with a measured period that
gives another decimation is followed by a second one. A schedule without a period source uses
the measured period. The device takes every n-th sample without a filter: a vibration above
half of the sample rate appears as a slower one.

## Rules for a caller

- One thread owns the client. Every call blocks, and a deployment to a device that
  is out of reach returns after some minutes. `Observer::failed` has the failure
  before the questions for `left`.
- `update` blocks as well, and must not be killed after `Writing`: the device then has
  no program that starts, until another update from the boot loader.
- `update` waits for the return of `Observer::progress`. A caller with a window passes the
  value on to its thread and returns.
- A caller that shows a device passes its chip ID in `Reach::Nfcp`: the port can lead to
  another device since then.
- A caller that shows a board in the boot loader passes its `Looked` in
  `Reach::BootLoader`, and after a failed update its `Repair`: another board can be there
  since then. `LoaderBoard::Any` writes to whichever board is there.
- A caller that shows a device before a deployment passes its `Look` in `Options::basis`.
  After `Failure::Changed`, it looks again and asks the user again.
- `Failed::repair` is `None` when a repair fails before its first change. The caller keeps
  the value that it passed.
- `deploy` opens a session of its own and ends it. A session does not outlast
  the call.
- After `Unreachable`, or an `Error::Transport`, the port can be closed.
  `Client::reconnect` opens it again; `deploy` does not.
- A device ends a session without requests after 5 s. A caller that waits uses
  `Session::wait_log`.
- `deploy` drops the log lines from before the restart. A caller that shows them
  takes them first, with `Client::take_logs`. The event `RestartLog` has those of the restart.
- With a name in `Difference::missing`, the comparison is not complete: a caller takes
  no value.
