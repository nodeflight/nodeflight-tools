# nfdevice

Deploys the output of [`nfbuild`](nfbuild.md) to a device, and reads files, log,
state and parameters of a device over the NodeFlight Control Protocol. The client
is the crate [`nfcp`](nfcp.md). [`update`](#update) replaces the firmware of the
device.

`--port` is the path of a serial port: the USB port of the device, or a UART,
which runs at 230400 baud, 8N1. On Linux, the paths in `/dev/serial/by-id/` stay
the same after a restart of the device, while the number of `/dev/ttyACM0` can
change. The program uses the port alone: a second program cannot open it
meanwhile.

`reset`, `deploy`, `log`, `monitor` and `update` find a USB device that restarts and comes back at
another path, by its USB serial number and the number of its interface. They open no
port of another USB device. A port without a serial number is expected at the same path.
Another chip in place of the device is an error, `[device error]: Expected chip ID ...`,
and gets no file.

```sh
nfdevice --port <port> info [<build>]
nfdevice --port <port> deploy <build directory> [--catalog <catalog directory>]
nfdevice --port <port> pull <project.nfproj> [--build <build directory>] [--all] [--dry-run]
nfdevice --port <port> vars
nfdevice --port <port> vars get <name>
nfdevice --port <port> vars set <name>=<value>...
nfdevice --port <port> log [--for <seconds>]
nfdevice --port <port> monitor [<schedule> <source>...] [--decimation <n>] [--monitor <name>] [--for <seconds>]
nfdevice --port <port> record <file> <schedule> <source>... [--decimation <n>] [--monitor <name>] [--for <seconds>] [--force]
nfdevice --port <port> reset
nfdevice --port <port> ls <device path>
nfdevice --port <port> get <device path> [<local>] [--force]
nfdevice --port <port> put <local> <device path>
nfdevice --port <port> rm <device path> [--used]
nfdevice --port <port> update <deployment directory> [--int] [--other-board] [--other-port] [--backup <file> | --no-backup]
nfdevice --port <port> update --restore <backup> [--other-chip] [--other-port] [--backup <file> | --no-backup]
nfdevice [--port <port>] update (<deployment directory> | --restore <backup>) --dfu [--target <target>] ...
```

`--port` may also follow the command. `nfdevice --help` and
`nfdevice <command> --help` print the arguments. Results go to stdout, messages
to stderr. Control characters in text of the device are escaped, apart from the
content of `get` to stdout.

`--wait <seconds>` is an option of every command, before or after its name. A port that cannot
be opened is tried again every 100 ms, until it opens or the time is over. The command then ends
with the error of the last attempt. A script needs the option right after a restart of the
device, when its USB port is missing for about a second.

```sh
nfdevice --port <port> --wait 5 info
```

- With the option, the port opens before the command reads its local files.
- `update --dfu` opens the port after the update only and waits for it there, with or without
  the option. Without `--port`, the option is a usage error.

One host at a time uses a port. `nfdevice` ends its session after each command.
The device ends the session of a killed `nfdevice` after 5 s.

## info

Prints what the device runs.

```console
$ nfdevice --port <port> info build
target: nodeflight-stm32f746xg
version: 0.1
build: 1b477265ed75637bcef5fc917911a7baf21b9d98
commit: 82c84b5895c389c1e0c59c3bacf104f50ae45e21
load: complete
stages: 1
config: a6ef65a741dd29be6fc0a376fba8664a1d35d93f5fc3aef5f4a6e50f9e4f5dcc
parameters: a5ec0888ae9ce657b52e37e93d0fdd5286519338a1215389ebd4df0af5dc0fa5
uptime: 12.541 s
reset: power-on
heap: 1024 of 65536 bytes
schedule  runs   period us  max   exec us  max
fast      12001  1000       1012  41       58
slow      1200   10000      10009 63       71
files of /ext/nf/main.nfman: equal
firmware of build: equal
config of build: equal
parameters of build: equal
```

| Line | Value |
| - | - |
| `version` | Version of the firmware, which the `begin` line of a netlist has to match |
| `build`, `commit` | Build ID and commit of the firmware; `-dirty` after a commit marks a build with local changes |
| `load` | `complete`, `loading`, or `stopped at` with path, line and reason |
| `stages` | Number of configuration stages that started, without one that failed. After a stop, the started stages go on |
| `config` | Digest of the executed lines |
| `parameters` | Digest of the present values of all parameters |
| `reset` | Cause of the last start of the device: `power-on`, `brown-out`, `pin`, `software`, `watchdog` or `unknown`. The documentation of the firmware tells which ones a chip can report. After `deploy`, `reset` and `update` it is `software` |
| `schedule` | Last and longest period and execution time; `-` before the first run |
| `files of` | Netlists of the device, compared with the [manifest](formats/nfman.md) on the device. See below |

The device does not read a manifest, and loads netlists of two builds together without a
warning. `info` reads the manifest `main.nfman` in the directory of each netlist that
`/int/boot.nfnet` includes, and compares the SHA-256 of its netlists. It reads the whole
files, which takes seconds at a UART:

| Line | Meaning |
| - | - |
| `manifest: none` | No manifest, such as with netlists that were copied by hand. Nothing is compared |
| `files of <manifest>: equal` | The device has every netlist of the manifest |
| `files of <manifest>: <file> differs`, `missing` | The netlist is another one or missing, such as after an interrupted [`deploy`](#failures) or a change by hand |
| `files of <manifest>: <file> not checked, <reason>` | The device did not give the file, such as one of a card that the USB host has |
| `files of <manifest>: not checked, <reason>` | The manifest cannot be read |
| `config of <manifest>: not running, loaded at next restart` | The netlists are equal, and the device still runs another configuration |
| `config of <manifest>: not running, other files in /int` | The netlists are equal, and the files of `/int` are not those of the build |
| `config of <manifest>: not running, next restart not checked, <reason>` | The device did not give the files that a restart loads |

There is no line `config of` during a load or after one that stopped, which `load` tells.

`<build>` names the output directory of `nfbuild` or its `main.nfman`, and adds
the last three lines. `differs` is followed by the digest of the build. The
exit code is 1 when anything differs or is not checked, also for the firmware alone,
and when the load stopped. `vars set` changes the digest of the parameters only.

`info`, `reset` and `deploy` need a firmware that reports the cause of its last start,
and end with `[protocol error]: Firmware too old for this program` at an older one.
[`update`](#update) works with both, and replaces the old one.

## deploy

Writes the netlists and the manifest of a build to the directory that the
manifest names, `/ext/nf` for example, restarts the device, and compares what it
runs with the build.

```console
$ nfdevice --port <port> deploy build
firmware: as build
/ext/nf/main.nfman: written
/ext/nf/vars.nfnet: written
/ext/nf/bench.nfnet: unchanged
/ext/nf/main.nfnet: unchanged
load: complete
config: 0da8946a7bf6f41513fef74108aa7715e822fde827ba1064f037f18caec9c9e6
parameters: 234111f1ea31a921423762bf78c4b34d17c7655d8b70a53bcd6b1bc40f57e016
deployed: bench
```

1. Compares every netlist of the directory with its SHA-256 in `main.nfman`. The
   port is not opened when one differs.
2. Checks the build against the [firmware](#compatibility).
3. Compares the files of the device with the build. Identical files are not
   written. A device that has all files and runs them stays as it is, without a
   restart.
4. Uploads the other files under temporary names and compares their checksums.
5. Renames them: the manifest, the netlists, and `main.nfnet` last.
6. Restarts the device and waits for the end of the load.
7. Compares the digests of configuration and parameters. Only a complete load
   with both digests of the manifest is a success.

The state of the configuration on the device does not matter: a missing or
broken `main.nfnet`, or a load that stopped, is replaced.

A restart drops the values of `vars set`. An info tells how many writes are lost;
[`pull`](#pull) takes them into the project before.

### Compatibility

These checks come before the first write. There is no option to skip them.

| Check | Refused |
| - | - |
| Digests | The device would not compute the digests of the manifest from its own `/int` files and the netlists of the build. The files of `/int` that differ are named. The check also runs for the same build ID, which does not cover the files of `/int` |
| Modules | For another build ID: the device has no [descriptions of its running program](#descriptions-of-the-running-program), or a module that the build uses is missing on the device or is not compatible |

A module whose description file is the same as in the build is compatible. The
manifest has only the digest of a description file, so for a changed file the
command needs `--catalog` with the catalog of the build. Its description files are
compared with the manifest first. Arguments, outputs and their quantities then
have to be equal; the text of the documentation does not count.

```console
$ nfdevice --port <port> deploy build
[compatibility error]: Changed /int/boot.nfnet on device, other than catalog/int/boot.nfnet of build
[compatibility error]: Expected config digest a6ef65a741dd29be6fc0a376fba8664a1d35d93f5fc3aef5f4a6e50f9e4f5dcc, found f1b0996533147f843ee3e4a0929a5d10cb3ff0e69eb35d999ccfec3056449b71 with /int of device
device: no file written
```

Import the catalog of the firmware into the project with `nfutil catalog import`
and build again.

The target and the peripherals are not compared by themselves: a `per` line that
the firmware does not accept stops the load.

#### Descriptions of the running program

The program and `/int` are written separately, so the files in `/int/modules` can
describe the modules of another program, such as after an [`update`](#update)
without `--int`. They count only if `/int/modules/build.id` has the build ID that
the device reports. Without them, `deploy` accepts only builds of the running
firmware:

```console
$ nfdevice --port <port> deploy build
[compatibility error]: Other firmware 1b477265 in /int/modules/build.id of device, needs nfdevice update --int or build of running firmware
device: no file written
```

| Start of the error | State of the device |
| - | - |
| `Missing /int/modules on device` | No directory with descriptions |
| `Missing /int/modules/build.id on device` | Descriptions of an unknown program |
| `Damaged /int/modules/build.id on device` | The file has other content than exactly 40 lowercase hexadecimal digits and a newline |
| `Other firmware <digits> in /int/modules/build.id of device` | Descriptions of the program whose build ID starts with these digits |

Either replace `/int` with [`update --int`](#update) and the deployment of the
firmware, or import the catalog of the running firmware into the project and
build again. `--catalog` does not replace the descriptions on the device.

### Failures

After an interruption, such as with Ctrl-C, [`info`](#info) shows whether the device has files
of two builds, and a second `deploy` repairs it.

After a failure, the command opens a new session if the device is there, and
prints what the device has. It removes temporary files, apart from those whose
target is missing.

```console
$ nfdevice --port <port> deploy build
firmware: as build
[transport error]: Port removed, target unknown, temporary file /ext/nf/main.tmp
device: /ext/nf/main.nfman: new
device: /ext/nf/vars.nfnet: new
device: /ext/nf/bench.nfnet: new
device: /ext/nf/main.nfnet: missing
device: /ext/nf/main.tmp: temporary file left
device: mixture of old and new files, loaded at every restart
device: restarted since start of deployment
device: runs other configuration 2a8f2d20df37a3f58a87003666872c74a76e65c736eeab1fb541bb0ab16341f8, load stopped
device: deploy can be repeated
```

| State of a file | Meaning |
| - | - |
| `new` | Content of the build, written by this deployment |
| `unchanged` | Content of the build, as before the deployment |
| `old` | Other content |
| `missing` | No file |
| `unknown` | The device did not answer after the rename was sent |

`device: out of reach` heads the last known state of a device that does not come
back within 30 s, three times, or whose place another chip has. The last line then
tells of the restart: `device: restart possibly requested, end unknown` when the
failure came at the request for it or later, and `device: restart unknown` before.
`device: no file written` replaces the list when the failure came before the first upload.

Repeating the command completes the deployment from every one of these states.

A load that stops is reported with the line, the origin of the line in the
project, and the log of the restart:

```console
[load error]: Load stopped at /ext/nf/bench.nfnet:12: Cannot start timer
origin: system.nfgraph block=fast_src
log: loader: /ext/nf/bench.nfnet:12: Cannot start timer
```

The origin of a block in a library graph has the library and the instance, such
as `nf-wave/sine_gen.nfgraph block=sin instance=gen`. The
stages before the one that stops keep running.

### Interruption

No file has incomplete content under its final name at any time. The device
cannot replace several files in one step, and does not replace a single file in
one step either: it removes the target before it renames.

A loss of power between the first rename of a netlist and the last leaves a
mixture of old and new netlists, or a missing one, which the device loads at its
next start. Between these renames, the command sends nothing but the renames and
the refresh of the session. A mixture usually stops the load or gives another
digest, but an old and a new netlist can also run together.

- The report after a failure names the mixture.
- When the device restarted within a deployment that went on, the command prints
  `[deploy warning]: Device restarted during deployment`, and ends with a restart
  into the complete build.
- A killed `nfdevice` or a computer without power prints nothing. `info build`
  shows the state afterwards.

`[deploy warning]: Unconfirmed rename to <path>, content as build` reports a
rename whose reply was lost and which took effect.

A device whose prohibit-write input is active refuses the restart, after the
files are written. The report shows `device: not restarted`; the next restart
loads the build.

### Other files

`[deploy info]: Unused file <path>` lists a file in the directory of the build that
the build does not have, such as the netlist of a stage with an old name. It stays;
[`rm`](#rm) removes it.
Temporary files of an earlier deployment are overwritten or removed.

## pull

Takes the values of the parameters of the device into the `.nfvars` files of the
project.

```console
$ nfdevice --port <port> vars set gen_amp=0.1
gen_amp: 1 -> 0.1
$ nfdevice --port <port> pull bench.nfproj
variables.nfvars: gen_amp 1 -> 0.1
$ nfbuild bench.nfproj --out build
$ nfdevice --port <port> deploy build
```

| Option | Effect |
| - | - |
| `--dry-run` | Prints the changes and writes nothing |
| `--build <build directory>` | Output of `nfbuild` that the device runs, see below |
| `--all` | Also takes values that did not change on the device |

### Same configuration

The device has to run the configuration that the project gives. The digest of a
configuration includes the values of the variables at the start, so a project
with an edited value has another digest than the device. The command therefore
compares the lines:

1. It compiles the project, and checks the result with the files of `/int` of the
   device, as `deploy` does.
2. It takes the configuration that the device runs from the project, else from the
   files of the device. The digest of the files has to be the one that the device
   reports. When the files changed since the start, `--build` names the build that
   was deployed.
3. Every executed line of both has to be equal, apart from the value of a `var`
   line of the project. The ranges count.

The first line that differs is printed, and nothing is written:

```console
[compatibility error]: Device runs other configuration than project
project: `mod fast_src sch_timer bench_tim fast 500` in /ext/nf/bench.nfnet
device: `mod fast_src sch_timer bench_tim fast 1000` in /ext/nf/bench.nfnet
```

The device therefore has every parameter of the project with the same type and
range, and no value of the device is out of the range of the project. A device
whose load stopped is refused as well.

### Values

| Value of the device | Result |
| - | - |
| Same as in the project | Nothing |
| Changed since the start | Taken into the project |
| Not changed since the start, other than in the project | The project was edited. Its value stays, with an info; `--all` takes the one of the device |
| Changed, of a parameter that `/int` defines | Info, not written |

A value goes into the last variables file that has the parameter, whose value is
the one that counts. A parameter that no file has, and that had its default until
now, is added to the last variables file of the project. A project without a
variables file is an error.

The parameter of an [instance](formats/nfgraph.md) has its hierarchical name on
the device and in the variables files:

```console
$ nfdevice --port <port> vars set gen/amp=0.25
gen/amp: 1 -> 0.25
$ nfdevice --port <port> pull bench-lib.nfproj
variables.nfvars: gen/amp 1 -> 0.25
```

A value never goes into the `default` of a graph, which other instances and
projects use.

Comments, order and layout of the files stay. Numbers get the shortest spelling
that gives the same binary32 value. The command compiles the project with the new
files in memory before it writes, and checks that it has exactly the new values.
A `.nfvars` file with a [`lock`](formats/nfproj.md#ai-access) is not changed: the
command ends with `[ai error]: Changed file <path>, differs from lock`, also with
`--dry-run`, and writes no file.
Each file is replaced as a whole; several files are replaced one after another.

## vars

`vars` lists the parameters with type, value and range; `-` is a limit of the
type. `vars get` prints a value alone.

```console
$ nfdevice --port <port> vars
name        type   value      min    max
gen_amp     float  1          -100   100
gen_omega   float  6.2831855  -1000  1000
nfcp_lock   bool   false      -      -
tf_scale    float  1000000    -      -
```

`vars set` writes values at once, while the device runs. They have the syntax of
a `var` line: a decimal number without exponent, `true` or `false`. All values
are checked with type and range of the device before the first is written. The
values are written one after another, not in one step.

A value of `vars set` is lost when the device restarts. `pull`, `nfbuild` and
`deploy` make it permanent.

A float prints as the shortest decimal that reads back to the same binary32
value.

## log

Prints the log until it is interrupted, or for the seconds of `--for`. The command
sends the request for the chip ID, and then nothing but the refresh of the session.

A device sends its log within a session only. These lines are missing:

- Lines before the command starts, and after it ends.
- Lines from a restart until the session is open again, which include the first
  lines of the start. The command goes on after a restart or a removed port, with
  `[session warning]: Session opened anew, log lines missed`. A device that is
  away for 30 s ends the command.

`reset` and `deploy` print the log lines of a load that stops, from the opening of
the session on.

## monitor

Prints the values of module outputs and parameters, sampled in the task of a schedule,
until it is interrupted, or for the seconds of `--for`.

```console
$ nfdevice --port <port> monitor
name  channels  buffer  state
fast  8         8192    free
slow  4         2048    free
$ nfdevice --port <port> monitor ctrl gyro.gyro_x @kp --decimation 10 --for 0.03
number,time_us,gyro.gyro_x,@kp
0,0,0.0125,1.5
1,10002,0.015,1.5
2,20001,0.0135,1.5
```

Without a schedule, the command lists the monitors of the device. `-` stands for the name
of an unnamed instance, and `buffer` is in bytes.

- A stream needs a `monitor` module in the configuration of the device. One module serves one
  stream at a time.
- A source is `<instance>.<output>` of a module, or `@<name>` of a parameter. It has at most
  64 bytes, and each source is given once.
- `--decimation` samples every n-th run of the schedule. The default is 1.
- `--monitor` names the monitor to use. The default is the free one with enough channels and the
  largest buffer, the first of equal ones.

The output is the table of [`nfutil record to-csv`](nfutil.md): the number of the sample,
its time since the first one in microseconds as the device measures it, and a column per source. The
command writes nothing to the device and drops its log lines.

The number counts missing samples too. At the end, a message tells how many are missing, by the
cause:

| Message | Remedy |
| - | - |
| `[stream warning]: Missing <n> samples, buffer of device full` | A larger decimation, fewer sources, or a monitor with a larger buffer |
| `[stream warning]: Missing <n> samples, frames lost on link` | The link loses or damages bytes |

A stream takes time of the processor for each sample, most of it outside the task of the
schedule. Measured on a NUCLEO-F746ZG at 8000 samples per second over USB:

| Sources | Load of the processor |
| - | - |
| No stream | 11 % |
| 1 | 22 % |
| 4 | 38 % |
| 8 | 55 % |

16 sources at this rate need more time than the processor has, so the device drops samples. With
`--decimation 2` they fit, by calculation. On any device with a high load, set `--decimation` so
that the device samples less often. `info` prints the times of the schedules.

`[stream warning]: No samples from schedule <name>` appears when a stream has no sample
after 2 s. The schedule does not run, or its period times the decimation is longer. The command
goes on.

The command goes on after a restart or a removed port. It waits for the end of the load, chooses
the monitor again and starts a new stream, with
`[session warning]: Session opened anew, samples missed`. Numbers and times start
from 0 again, without a second line of names. The command ends when the new
configuration lacks the schedule, a source or a monitor, or when the device is away for 30 s.

## record

Writes the samples of a stream to a [record](formats/README.md).

```console
$ nfdevice --port <port> record flight.nfrec ctrl gyro.gyro_x @kp --for 10
10000 samples -> flight.nfrec
$ nfutil record to-csv flight.nfrec flight.csv
```

Schedule, sources, options and messages are those of [`monitor`](#monitor). The record also has the
build ID, the digests of configuration and parameters at its start, and the nominal
period of the schedule.

- An existing file is an error without `--force`. The file is created, or
  replaced, once the stream has started: a wrong source leaves everything as it was.
- Samples go to the file as they arrive. An interrupted command leaves a readable record.
- A restart or a lost link ends the record, with an error. The file has the samples from before.
  A record has one start only, so the command does not go on.

## reset

Restarts the device, waits for the end of the load, and prints it. The exit code
is 1 when the load stopped.

```console
$ nfdevice --port <port> reset
load: stopped at /ext/nf/bench.nfnet:12: Cannot start timer
log: loader: /ext/nf/bench.nfnet:12: Cannot start timer
```

## ls, get, put

Device paths are absolute, such as `/ext/nf/main.nfnet`. `ls /` lists the volumes.

```console
$ nfdevice --port <port> ls /ext/nf
file  rw  1443  bench.nfnet
file  rw  5470  main.nfman
file  rw  130   main.nfnet
file  rw  509   vars.nfnet
```

The columns are type, access, size in bytes and name. A name that ends with `...`
is cut by the device.

`get` copies a file to `<local>`, a file or a directory, or into the current
directory. `-` is stdout. An existing file is an error; `--force` replaces it.

`put` copies a local file, or stdin for `-`, to the device. It writes a temporary
file, compares its checksum and renames it, and replaces an existing file. The
directory has to exist. `put` does not check netlists.

## rm

Removes one file of the device.

```console
$ nfdevice --port <port> rm /ext/nf/old.nfnet
/ext/nf/old.nfnet removed, 1447 bytes
```

The path names a file as `ls` lists it, in any case below the volume. There are no patterns, and
a directory is an error.

A file that the configuration uses stays, unless `--used` is given. These are the netlists that
the device reads at its next start, from `/int/boot.nfnet` on, and a manifest `main.nfman` in the
directory of one of them. The command loads the files of the device to find them. When this
fails, such as with a missing or damaged netlist, the use of every file is unknown, and
the removal needs `--used` as well. The option skips the load.

The device refuses the removal of a file on a read-only volume such as `/int`, of a file that is
open for writing, and of all files of a volume that the USB host has.

## update

Replaces the firmware of a board with an STM32 chip over its USB port. The boot
loader in the ROM of the chip (USB ID 0483:df11) writes the flash; the device
starts it on a request over NFCP, without the boot button.

The command is tested on the NUCLEO-F746ZG and the NUCLEO-F722ZE, on Linux. Not tested
are other boards and chips, a loss of power during the erase of a sector, and Windows
and macOS.

```console
$ nfdevice --port <port> update out/nucleo-f746zg
[update info]: Kept /int/modules, descriptions of another firmware, --int replaces them
target: stm32f746xg
board: NUCLEO-F746ZG test bed
build: 1b477265ed75637bcef5fc917911a7baf21b9d98
boot loader: found
flash: reading 1024 KiB
backup: <current directory>/nodeflight-stm32f746xg-0ccda4f1ac54.nfbackup
flash: writing 5 sectors, keep USB cable in
flash: verified
load: complete
updated: <build ID of the deployment>
```

`<deployment directory>` is the output of the firmware build for the board, with
`flash.hex` and `catalog/`. The program is replaced. The files of `/int` stay,
unless `--int` replaces all of them with those of the deployment.

| Option | Effect |
| - | - |
| `--int` | Replaces `/int` with the one of the deployment |
| `--other-board` | Accepts a board with another name than the deployment, or a missing name on either side |
| `--other-port` | Accepts a port that is not known as the USB port of the device. The USB port still has to be connected to this computer |
| `--backup <file>` | File for the backup. The default is `nodeflight-<target>-<digits of its digest>.nfbackup` in the current directory |
| `--no-backup` | Writes no file for the [backup](#backup) |
| `--restore <backup>` | Writes a [backup](#backup) in place of a deployment, with `/int` |
| `--other-chip` | Accepts a backup of another chip of the same target |
| `--dfu` | Uses a board that is in the boot loader already, see [Boot button](#boot-button) |
| `--target <target>` | Target of the board, with `--dfu` |

1. Reads the deployment. The build ID of the catalog, the one in the program and
   the one in `/int/modules/build.id` have to be equal, and the netlists and the
   board of `/int` the ones of the catalog. The catalog gives the sectors of the
   flash and the region of `/int`.
2. Compares target and board name of the device over NFCP.
3. Checks the `/int` that the board has afterwards: `boot.nfnet` with the files
   that it includes from `/int` has to load with the new firmware, and to have the
   module `nfcp` on a USB port. Without that, the next update would need the boot
   button. Files of other disks do not count: errors in them are a warning, and so
   is a card that is missing or cannot be read. Files of a kept `/int` that differ
   from the deployment are listed, without `/int/modules`.
4. Checks that the port is the USB port of the device: its serial number is the
   chip ID.
5. Requests the boot loader once, when no other device is in it, and waits up to
   10 s for exactly one device. A boot loader that answers nothing gets one
   [USB reset](#stuck-boot-loader).
6. Compares the sectors that the boot loader reports with those of the target, and the
   [chip ID](#chip-id-in-the-boot-loader) with the one of the firmware. Then reads
   the whole flash, compares the build ID in it with the one of the device, and
   writes the backup, unless `--no-backup` is given.
7. Erases the first sector. When something in the region of `/int` changes, erases
   the first sector of the region next, before the rest of the region. Then erases
   and writes the other sectors that differ, without the first 8 bytes of the
   program and the boot sector of `/int`. Sectors behind a shorter program are
   erased.
8. Reads the whole flash and compares it, a kept `/int` included. A write-protected
   sector reports no error by itself.
9. Writes the boot sector of a changed `/int`, 512 bytes with the label of the disk,
   and reads it again. Then writes the first 8 bytes of the flash, stack pointer and
   reset vector, and reads them again.
10. Starts the firmware, waits up to 20 s for it, on the same port or another port of
    the device, and compares the build ID. The exit code is 1 when the load stopped.

The command never erases the whole flash at once, never removes a read
protection, which erases it as well, and never writes option bytes. It has no
function for them.

After an update that keeps `/int`, the module descriptions in `/int/modules` are
those of the older firmware. `deploy` does not read them, and accepts only
[builds of the new firmware](#descriptions-of-the-running-program).

### Backup

Every update, also `--restore`, writes the content of the whole flash to a new file
before the first change, unless `--no-backup` is given. An existing file is never
replaced. When the file cannot be written, nothing changes and the old firmware
starts again.

`--no-backup` leaves out the file only: the command reads, compares and checks the
whole flash as with a file. Without the file, there is no way back to the present
firmware, unless a build of it or an older backup exists. When the program in the
flash is whole, the command warns about this before the first change. It prints no
`backup:` line, and after a failure it offers no restore.

A backup has a text header, an empty line, and the bytes of the flash:

```text
nodeflight-backup 1
target stm32f746xg
board NUCLEO-F746ZG test bed
build-id 1b477265ed75637bcef5fc917911a7baf21b9d98
chip-id <24 digits>
layout 0x08000000 32K*4 128K 256K*3
sha256 <64 digits>
```

`sha256` covers the lines before it and the bytes of the flash. `board`, `build-id`
and `chip-id` are missing when they are not known. With `--dfu`, the chip ID is known
for the targets whose [boot loader tells it](#chip-id-in-the-boot-loader).
`chip-id` has the bytes in the reverse order of the chip ID that messages show, in
lowercase digits: `0D0C0B0A0807060504030201` is `01020304050607080a0b0c0d` in the file.

`--restore` refuses a backup of another target, one of another chip without
`--other-chip`, and one whose program is incomplete.

### Chip ID in the boot loader

The boot loaders of the targets `stm32f722xe` and `stm32f746xg` return the chip ID that
the firmware reports. `update` compares it before the first change:

- Without `--dfu`, with the ID of the firmware that was asked for the boot loader.
- With `--restore`, with the ID in the backup, also with `--dfu`. `--other-chip` accepts
  another one.

A boot loader of these targets that refuses the read ends the command, and the flash is
not changed. For all other targets, the address of the ID is not confirmed on a board:
the command does not read it, and compares the build ID in the flash only.

A message tells when no ID is compared:

| `[update info]: Chip ID not compared, ...` | Reason |
| - | - |
| `unknown in boot loader` | The address is not confirmed for the target |
| `any board with --dfu` | A deployment with `--dfu` names no chip |
| `missing in backup or device` | The backup or the firmware has no chip ID |

### Boot button

`--dfu` serves a board whose firmware does not run, has no request for the boot
loader, or is not NodeFlight. Hold the boot button while the board gets its power,
then run:

```sh
nfdevice update <deployment directory> --dfu
```

Target and board name come from `board.nfboard` in the `/int` of the flash, and the
checks are the same. `--port` only names the port of the new firmware for the
comparison at the end. The command takes the board that is in the boot loader,
whichever it is. After a refusal, the boot loader keeps running for the
next command.

A flash without the disk of NodeFlight has another firmware, such as Betaflight.
The **first installation** replaces the whole flash and needs the target from the
user, who has to know the chip of the board:

```sh
nfdevice update <deployment directory> --dfu --int --target <target>
```

The sectors of the chip have to be those of the target. Chips of different targets
can have the same sectors, such as the STM32F745xG and the STM32F746xG. The backup
brings the other firmware back with `--restore`; after `--no-backup`, there is none.

After an interrupted `--int` or `--restore`, the disk can be missing too. The update
needs the same options then.

### After a failure

The lines `device:` after an error tell what the board has, and give the commands
for the ways back.

| State | What to do |
| - | - |
| `not changed` | No firmware answered at the port. Check the port and the USB cable, or use the [boot button](#boot-button) |
| `not changed, firmware runs` | Repeat the command after a correction |
| `flash not changed, old firmware started` | Same |
| `flash not changed, boot loader runs` | A reset or a power cycle starts the old firmware. The command goes on from the boot loader with `--dfu` |
| `flash not changed, boot loader requested and not found` | Check the USB cable. The boot loader uses the first port with data, also a UART: disconnect a receiver and repeat after a power cycle |
| `flash not changed, boot loader does not answer` | Keep the power on where the next line asks for it, and repeat the command. See [stuck boot loader](#stuck-boot-loader) |
| `flash not changed, program incomplete before this command` | An earlier update was interrupted: repeat with `--dfu`, after an interrupted `--int` with `--dfu --int --target <target>` |
| `program incomplete, only boot loader runs` | Repeat with the printed command, or restore the backup if the update wrote one. After a loss of power, the boot button is needed first |
| `program possibly incomplete` | Same. The device was gone before it told whether a change took place |
| `flash complete, boot loader runs` | A reset or a power cycle starts the new firmware |
| `firmware written and checked, but no reply after start` | The flash has the new content. The firmware can have another version of the protocol, which this `nfdevice` does not detect: run [`info`](#info) of the `nfdevice` that belongs to the release of the firmware. Without an answer there, check the USB cable and the name of the port, and reset the board. If the update wrote a backup, it can be restored after the boot button |
| `flash complete, firmware started` | The firmware has another build ID, or the command was interrupted after the start. Check the build ID with [`info`](#info). If it is another one, check the name of the port, reset the board, or, if the update wrote a backup, restore it after the boot button |

The start of the program is erased first and written last, so an interrupted update
leaves no firmware that starts and is incomplete. A killed `nfdevice` prints
nothing. When the board does not answer afterwards, repeat the command with `--dfu`.

The boot sector of `/int` is missing as long as other parts of a changed `/int` are
incomplete. An update without `--int` refuses such a flash and never keeps a part of
`/int`. Repeat an interrupted `--int` with `--dfu --int --target <target>`.

### Stuck boot loader

After an interrupted write, the boot loader of some chips can refuse every request
or not answer at all. A USB reset ends that state without a loss of power. The state
was seen on the STM32F722 and the STM32F746.

When the first requests to the boot loader stall or time out, `update` resets the USB
device once and goes on, also with `--dfu` and `--restore`:

```text
boot loader: found
boot loader: no answer, USB reset
flash: reading 512 KiB
```

The first requests read the names of the memories, select the flash and bring the
boot loader into its idle state. A stall or a timeout after them ends the command
without a reset, and so do all other errors. The reset does not change the flash.

Only the device that was found gets the reset. Afterwards the command waits up to
10 s for a device at the same USB port, the same bus and the same chain of port
numbers, and never opens one at another port.

With `--dfu`, an error at this point asks to keep the power on: the program can be
incomplete, and after a loss of power only the boot button leads back to the boot
loader. Without `--dfu`, the firmware ran just before, so a reset or a power cycle
starts it again.

| System | USB reset |
| - | - |
| Linux | Yes |
| macOS | Yes, not tested |
| Windows | No: the driver WinUSB does not offer it. The command ends with the error of the first request |

### Access to the boot loader

On Linux, a user needs a udev rule for the boot loader. This rule gives access to
the user at the computer; as `/etc/udev/rules.d/70-stm32-dfu.rules`:

```text
SUBSYSTEM=="usb", ATTR{idVendor}=="0483", ATTR{idProduct}=="df11", TAG+="uaccess"
```

```sh
sudo udevadm control --reload
```

On Windows, the device needs the driver WinUSB, which programs such as Zadig
install.

The rule is tested on Linux, the driver on Windows is not. This command tests the
access with a board that the boot button brought into the boot loader. It reads the
flash and always ends with an error, since no target has the name `none`; it writes
neither the flash nor a backup:

```console
$ nfdevice update <deployment directory> --dfu --target none
boot loader: found
flash: reading 1024 KiB
[compatibility error]: Target stm32f746xg in /int of device, other than --target none
device: flash not changed, boot loader runs
device: reset or power cycle starts firmware
```

### Errors of update

| Message | Meaning |
| - | - |
| `[deployment error]` | Files of the deployment are missing, damaged or of different builds, or its own `/int` does not load |
| `[backup error]` | The file of `--restore` is damaged, incomplete or no backup |
| `[compatibility error]: Target ... of device` | Deployment or backup for another chip; no option accepts it |
| `[compatibility error]: Board ... of device` | Other board name; `--other-board` accepts it |
| `[compatibility error]: Chip ID ... of device` | Backup of another chip; `--other-chip` accepts it |
| `[compatibility error]: Unusable /int of device with new firmware` | The errors before it tell the lines; `--int` replaces the files |
| `[compatibility error]: Missing disk of NodeFlight in flash` | The flash has another firmware, or an `--int` or `--restore` was interrupted. Both need `--int --target`, see [first installation](#boot-button) |
| `[compatibility error]: Damaged file system of /int` | `--int` with `--target` replaces it |
| `[compatibility error]: Missing target in /int of device` | `--target` names it |
| `[compatibility error]: Expected flash ...` | The chip in the boot loader has other sectors than the target |
| `[compatibility error]: Expected build ID ... in flash` | The boot loader is the one of another board |
| `[compatibility error]: Chip ID ... in boot loader` | The boot loader is the one of another board |
| `[boot loader error]: Cannot read chip ID` | The boot loader refused the read, which works on other boards with the target |
| `[port error]: Port ... not known as USB port of device` | The boot loader appears at the USB port of the chip, not at a UART or a debug probe |
| `[boot loader error]: Blocked by prohibit-write input` | The prohibit-write input of the module `nfcp` is true, or the configuration loads |
| `[boot loader error]: Not supported by device`, `Unknown request` | The firmware has no request for the boot loader: use the boot button |
| `[boot loader error]: Request without effect` | The request was lost. It is never sent twice: repeat the command |
| `[boot loader error]: Read protection active`, `Cannot read chip ID: Read protection active` | The chip gives no access to its flash. Removing the protection erases the whole flash, which this command does not do |
| `[update warning]: Cannot read ..., not checked with new firmware` | The card is missing or damaged. The update goes on, and the configuration on the card can fail to load afterwards |
| `[usb error]: Unexpected device in boot loader` | A second board could not be told from the first: disconnect it |
| `[usb error]: Several devices in boot loader` | Same |
| `[usb error]: Missing device in boot loader` | The boot loader did not appear |
| `[usb error]: No answer from device`, `Request refused by device` | The boot loader did not answer a request. At the first requests, the USB reset did not help or is not available, see [stuck boot loader](#stuck-boot-loader) |
| `[usb error]: Missing device at same USB port after USB reset` | The device did not come back within 10 s, or at another port only |
| `[usb error]: Missing right to open`, `Missing WinUSB driver` | See [access](#access-to-the-boot-loader) |
| `[usb error]: Device ... in use` | Another program has the boot loader open |
| `[flash error]: Other content than written` | The comparison failed, such as with a write-protected sector |
| `[update error]` | The new firmware did not answer in time, or has another build ID |

## Errors

Diagnostics of project files and netlists have the
[common form](formats/common.md#diagnostics). All other errors have the form
`[<code>]: <headline>`.

| Code | Condition |
| - | - |
| `usage error` | Wrong arguments; the usage follows where it is known |
| `port error` | The port cannot be opened: missing, in use, or without permission |
| `transport error`, `timeout error` | The device is gone or does not answer. `No reply to MGMT SESSION_ID`: nothing answered the first request. The port can be a wrong one, or the firmware can have another version of the protocol: use the tool of its release |
| `device error`, `reset error` | The device refuses a request |
| `protocol error` | The device sends a packet that does not follow the protocol. `Firmware too old for this program`: the firmware does not report the cause of its last start. Update the firmware with [`update`](#update) |
| `remove error` | See [rm](#rm): the file is missing, is a directory, or needs `--used` |
| `monitor error` | The configuration has no monitor, or none that is free and has enough channels |
| `load error` | The load of the device stopped |
| `digest error` | A local netlist is not the one of the manifest, or the device runs other digests than the build |
| `manifest error`, `catalog error` | A manifest without `main.nfnet` or with an unexpected file; a catalog that is not the one of the build |
| `compatibility error` | See [Compatibility](#compatibility) and [Same configuration](#same-configuration) |
| `deployment error`, `backup error`, `boot loader error`, `usb error`, `flash error`, `update error` | See [Errors of update](#errors-of-update) |
| `parameter error` | Unknown or repeated parameter, or invalid value |
| `pull error` | A value cannot be put into the variables files |
| `output error` | A local file exists already, or changed while the command ran |
| `io error` | A local file cannot be read or written |

| Exit code | Meaning |
| - | - |
| 0 | The command did its work |
| 1 | The device refuses a request, its load stopped, a comparison found a difference, or the input has errors or cannot be read |
| 2 | Usage error, a port that cannot be opened, a device that does not answer, the directory of `--catalog` cannot be read, or output that cannot be written, an existing file of `get` or `record` included |

## Limits

- Files are compared by size and CRC-32. The digests after the restart cover the
  executed lines.
- `deploy` creates the directory of the build, and removes no file but its own
  temporary ones. [`rm`](#rm) removes a file.
- `pull` does not add or remove parameters of the graph.
- `update` serves STM32 chips only.
- A device without [descriptions of its running
  program](#descriptions-of-the-running-program) takes builds of its own firmware
  only.
