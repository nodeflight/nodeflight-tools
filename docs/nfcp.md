# nfcp

Crate with a blocking host client of the NodeFlight Control Protocol, version 1.
`docs/nfcp-specification.md` in `nodeflight-fw` specifies the protocol. The crate
covers the classes `MGMT`, `CAP`, `FILE`, `MONITOR`, `STATE` and `PARAM`, and
drops the packets of `SIM`.

```rust
use std::time::Duration;
use nfcp::file::DevicePath;
use nfcp::{Client, SystemClock, Transport};

fn deploy(port: impl Transport, netlist: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Client::new(port, SystemClock::new());
    let mut session = client.open()?;
    session.replace_file(&DevicePath::new("/ext/nf/main.nfnet")?, netlist)?;
    let load = session.restart(Duration::from_secs(20))?;
    println!("{load:?}");
    session.close()?;
    println!("{:?}", client.take_logs());
    Ok(())
}
```

## Layers

| Modules | Contents |
| - | - |
| `frame` | CRC-16, byte stuffing, incremental `Decoder` |
| `packet`, `operation` | Header, and the trait `Operation` that ties a request to the type of its reply |
| `mgmt`, `cap`, `file`, `monitor`, `state`, `param`, `identity` | One type per request, with its reply |
| `transport`, `clock` | Traits for the byte stream and the time |
| `client` | `Client` and `Session` |
| `simulator` | Simulated device, with the cargo feature `simulator` |

The modules above `transport` do no I/O. Their decoders accept any bytes without
a panic.

`cap::LinkType` is the type of a link or an output: a `ValueType`, `Arming`, `Heartbeat` or
`Floats`. A constant with the code of `Arming`, `Heartbeat` or `Floats` is
`ArgumentType::Unknown`, and a parameter with it is a `DecodeError`: none of the three has
a value in the protocol.

| Value type | `LinkType` |
| - | - |
| 1 to 3 | `Value` |
| 4 | `Arming` |
| 5 | `Heartbeat` |
| 0x82 to 0x90 | `Floats`: 0x80 plus the [size](formats/descriptions.md#vectors), 2 to 16 |

Every other code, 0x80, 0x81 and 0x91 included, is unknown: `ArgumentType::Unknown` for
an argument and a `DecodeError` for an output.

## Client and session

`Client::open` opens a session and returns a `Session`, which borrows the client.
All operations are methods of the session. `Session::call` sends any single
`Operation`; the other methods combine such calls.

- A request is sent up to 3 times, 1 s apart, with the same sequence number.
- Each call first refreshes the session if the last refresh is 500 ms old. A
  caller without requests calls `wait_log` or `pause`, which refresh as well. The device
  ends a session after 5 s without a refresh.
- `Error::SessionRestarted` reports that the device opened the session anew,
  after a restart or a timeout. The open file of the old session is gone. The
  session is usable again.
- Log messages arrive during any call. The client keeps them until `take_logs` or
  `wait_log`, without a limit, also after the end of a session.
- `take_timed_logs` returns them as `Logged`, with the time of the clock of the client at the
  arrival. The protocol has no time of the device for a line. After `SessionRestarted`,
  `take_ended_logs` returns the lines of the old session alone.
- Dropping a session sends nothing. `close` ends it on the device.

### Files

`read_file` reads a whole file. `open_file`, `read_part` and `close_file` read it in parts, one
request each, with other work of the caller in between:

```rust
let mut file = session.open_file(&path)?;
while !file.is_complete() {
    data.extend(session.read_part(&mut file)?);
    println!("{} of {} bytes", file.position(), file.size());
}
session.close_file(file)?;
```

A session has one open file on the device. These requests are possible while it is open:

| Request | Effect on the open file |
| - | - |
| Listing, `STAT`, `CHECKSUM`, classes `MGMT`, `CAP`, `MONITOR`, `STATE` and `PARAM` | None |
| Any operation that opens a file, `read_file` included | Closes it. The next `read_part` reads the other file or fails |
| `RENAME`, `REMOVE`, `EXPORT` | None: the device refuses them |

A `FileRead` that is dropped leaves the file open until the next open or the end of the
session.

`write_file` compares the stored file with the data by `FILE CHECKSUM`, as a
`FILE CLOSE` also succeeds after a restart that lost the data. A failure leaves a
part of the data under the path.

`replace_file` writes to `DevicePath::temporary`, compares, and renames over the
target. An existing file with the temporary name is overwritten.
`ReplaceError::outcome` tells what a failure left:

| Outcome | Target | Temporary file |
| - | - | - |
| `Unchanged` | As before | Removed, or `leftover` |
| `Replaced` | New content; the reply to the rename did not arrive | None |
| `TargetMissing` | Removed: the device does not replace in one step | New content |
| `Unknown` | Device unreachable during the rename | Unknown |

`stage_file` and `commit_file` are the two halves of `replace_file`, for several
files that belong together: every file is written and compared before the first
one is renamed. A commit sends one request, unless it fails. The caller gives the
temporary name, as `DevicePath::temporary` is the same for names that differ in
the suffix only; `DevicePath::with_suffix` builds another one. An error of
`stage_file` has the outcome `Unchanged`. Dropping a `StagedFile` leaves the
temporary file.

### Streams

A stream delivers the values of module outputs and parameters, sampled in the task of a
schedule. Each stream needs a monitor, a `monitor` module of the configuration, which
`monitors` lists. Several streams run at a time.

```rust
let setup = StreamSetup {
    monitor: 0,
    schedule: "fast".to_owned(),
    decimation: NonZeroU16::new(2).unwrap(),
    sources: vec![Source::new("gyro.gyro_x")?, Source::new("@kp")?],
};
let mut stream = session.start_stream(&setup)?;
for sample in session.wait_samples(&mut stream, Duration::from_secs(1))? {
    println!("{:?} {:?}", sample.at, sample.values);
}
let rest = session.stop_stream(stream)?;
```

- `StreamError::step` tells the request that failed: `Open` with the schedule, `SetChannel`
  with the source, or `Start`. The client then stops the monitor. An earlier stream of the
  monitor goes on if the device refuses the schedule, and ends otherwise.
- Frames arrive during any call of the session, and the `Stream` keeps the samples without
  a limit. `take_samples` returns them. `wait_samples` waits for samples of one stream and
  `wait_frames` for samples of any; both refresh the session.
- A schedule that never runs gives no samples and no error.
- Dropping a `Stream` discards its samples. The device streams on until another stream takes
  the monitor or the session ends.

`StreamSample::at` is the time since the first received sample, on the clock of the device.
`Stream::start` estimates the time of that sample on the clock of the client, to align
streams of different schedules. The estimate decreases as frames with less delay arrive.

`StreamSample::gap` reports missing samples:

| Gap | Cause | `at` |
| - | - | - |
| `Device` | The buffer of the device was full | Measured |
| `Link` | Frames were lost or damaged on the link | Includes `estimated`, as the times are lost with the frames |

The client tells them apart by the time of the sample after the gap. It compares the time with the
mean interval of the samples so far, or with the nominal one before the first interval. A
gap without a known interval counts as `Device`. After a loss of the first frame, `at` starts
at the first sample that arrives. A gap with both causes counts as `Link`, unless the time
covers 90 % of it.

`SessionRestarted`, `Client::open` and `Client::reconnect` end every stream. An ended stream keeps
its samples; without any left, `wait_samples` returns `Error::StreamEnded`. The caller starts a new
stream with the same `StreamSetup`.

### Restart

`Session::restart` sends `MGMT RESET`, opens the transport again, opens a new
session, and waits for the end of the load. It compares the uptime of the device
before and after, so a lost reply neither hides a restart nor claims one.
`Client::reconnect` opens transport and session again after a removed port.

The transport can lead to another device afterwards. `restart` compares the chip ID
and returns `Error::OtherChip` for another one. After `reconnect`, the caller compares
with `Session::check_chip`. A device without a chip ID is not compared.

`FILE RENAME`, `STAT` and `CHECKSUM` need no session, so a restart can pass
unnoticed between them. Two samples of `Session::sample_uptime` show it, also
across the sessions of a client: `first.is_before_restart(&second)`.

### Boot loader

`Session::start_boot_loader` sends `MGMT BOOTLOADER` once and never repeats it.
`BootLoaderStart::Unconfirmed` means that no reply arrived: the device can have
restarted all the same, and only the boot loader shows it. A refusal is
`Error::BootLoader`. A firmware without the operation rejects the packet,
`Error::Rejected`. NFCP does not run in the boot loader.

## Transport

`Transport` has three methods: `read` with a timeout, `write`, and `reopen`. A
read returns the bytes that are available, or 0 at the timeout. Any I/O error
means that the port is gone; the client returns `Error::Transport`. `reopen` makes
one attempt; the client repeats it. A transport can look for a device that has moved
to another port. [nf-device](nf-device.md) has the
implementation for serial ports.

## Simulator

`Simulator::new(Setup)` starts a device in memory. `transport()` and `clock()`
connect a client; time passes only while the client waits.

```rust
let simulator = Simulator::new(Setup::default());
simulator.inject(Fault::LoseReply, Trigger::on(2, 4).after(3));
let mut client = Client::new(simulator.transport(), simulator.clock());
```

`Fault` lists the faults of link and device, and `Trigger` selects the requests by
class and operation. `file`, `files`, `requests` and `restarts` show what the
device did. `Setup::stored_reply` turns off the stored reply of section 5.7, which
not every firmware has, and `Setup::reports_reset_cause` the cause of the last start.
The simulator frames, encodes and decodes by code of its own. It shares the types of
the data and the CRC-32 with the client.

`Setup::monitors` and `Setup::signals` add monitors and the outputs that they stream. A
schedule with `Timing::Running` runs at the multiples of its last period. `Fault::LoseFrame`
and `Fault::CorruptFrame` apply to frames, which `Trigger` counts like requests.
`stall_frames` holds the frames back, so that the buffers overflow.

`boot_loader_since` returns when the device started its boot loader, and `restart`
starts the firmware again. `Setup::has_boot_loader` turns off the operation.

## Errors

| Type | Failure of |
| - | - |
| `Error` | A client operation. `failure()` returns the status that the device answered |
| `ReplaceError` | `replace_file`, `stage_file` and `commit_file`: the `Error` and what is left on the device |
| `StreamError` | `start_stream`: the `Error` and the request that failed |
| `DecodeError` | Decoding of a packet. `OldFirmware`: the reply to `STATE GET_HEALTH` ends before the cause of the last start, so the firmware needs an update |
| `Failure`, `ResetRefusal`, `BootLoaderRefusal` | The device; `Unknown` keeps a number that the specification does not define |

`NoReply` leaves open whether the device executed the request. `NotOpened` is the missing reply to
the request that opens a session. A device with another protocol version can be silent as well;
the client does not detect this.

## Limits

| Value | Limit |
| - | - |
| Received packet | 65535 bytes |
| Chunk of a transfer | Maximum packet size of the device, and 4096 bytes, which stay within the reply timeout at 230400 baud |
| Path | 60 bytes |
| Parameter name | 64 bytes |
| Source of a stream | 123 bytes, which fit a packet of 128 bytes |
| Channels of a stream | 29, or fewer by the `monitor` module |
| File | 4 GiB − 1 byte, held in memory |
| Requests at a time | 1 |
