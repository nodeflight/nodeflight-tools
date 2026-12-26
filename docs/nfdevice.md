# nfdevice

Deploys the output of [`nfbuild`](nfbuild.md) to a device, and reads files, log,
state and parameters of a device over the NodeFlight Control Protocol. The client
is the crate [`nfcp`](nfcp.md).

`--port` is the path of a serial port: the USB port of the device, or a UART,
which runs at 230400 baud, 8N1. On Linux, the paths in `/dev/serial/by-id/` stay
the same after a restart of the device, while the number of `/dev/ttyACM0` can
change. The program uses the port alone: a second program cannot open it
meanwhile.

```sh
nfdevice --port <port> info [<build>]
nfdevice --port <port> deploy <build directory> [--catalog <catalog directory>]
nfdevice --port <port> pull <project.nfproj> [--build <build directory>] [--all] [--dry-run]
nfdevice --port <port> vars
nfdevice --port <port> vars get <name>
nfdevice --port <port> vars set <name>=<value>...
nfdevice --port <port> log [--for <seconds>]
nfdevice --port <port> reset
nfdevice --port <port> ls <device path>
nfdevice --port <port> get <device path> [<local>] [--force]
nfdevice --port <port> put <local> <device path>
```

`--port` may also follow the command. `nfdevice --help` and
`nfdevice <command> --help` print the arguments. Results go to stdout, messages
to stderr. Control characters in text of the device are escaped, apart from the
content of `get` to stdout.

One host at a time uses a port. `nfdevice` ends its session after each command.
The device ends the session of a killed `nfdevice` after 5 s.

## info

Prints what the device runs.

```console
$ nfdevice --port <port> info build
target: nodeflight-stm32f746xg
build: 929f1424f160d7439436326bf8e1a77061602b50
commit: dfff8de1a4271d43bad799e96e3d68c5ea5ed5e5
load: complete
config: 784d78c4118211c044795263fd47a294646a765de0adb7f53eafa6a4ffa1ae61
parameters: a5ec0888ae9ce657b52e37e93d0fdd5286519338a1215389ebd4df0af5dc0fa5
uptime: 12.541 s
heap: 1024 of 65536 bytes
schedule  runs   period us  max   exec us  max
fast      12001  1000       1012  41       58
slow      1200   10000      10009 63       71
firmware of build: equal
config of build: equal
parameters of build: equal
```

| Line | Value |
| - | - |
| `build`, `commit` | Build ID and commit of the firmware; `-dirty` after a commit marks a build with local changes |
| `load` | `complete`, `loading`, or `stopped at` with path, line and reason |
| `config` | Digest of the executed lines |
| `parameters` | Digest of the present values of all parameters |
| `schedule` | Last and longest period and execution time; `-` before the first run |

`<build>` names the output directory of `nfbuild` or its `main.nfman`, and adds
the last three lines. `differs` is followed by the digest of the build. The
exit code is 1 when anything differs, also for the firmware alone, and when the
load stopped. `vars set` changes the digest of the parameters only.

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
| Modules | For another build ID: a module that the build uses is missing on the device or is not compatible |

A module whose description file is the same as in the build is compatible. The
manifest has only the digest of a description file, so for a changed file the
command needs `--catalog` with the catalog of the build. Its description files are
compared with the manifest first. Arguments, outputs and their quantities then
have to be equal; the text of the documentation does not count.

```console
$ nfdevice --port <port> deploy build
[compatibility error]: Changed /int/boot.nfnet on device, other than catalog/int/boot.nfnet of build
[compatibility error]: Expected config digest 784d78c4118211c044795263fd47a294646a765de0adb7f53eafa6a4ffa1ae61, found 0f309aa282996a0a520b54a2b8540a428d2624ea282a31fe3e7c891e811dce69 with /int of device
device: no file written
```

Import the catalog of the firmware into the project with `nfutil catalog import`
and build again.

The target and the peripherals are not compared by themselves: a `per` line that
the firmware does not accept stops the load.

### Failures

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
| `new` | Content of the build |
| `old` | Other content |
| `missing` | No file |
| `unknown` | The device did not answer after the rename was sent |

`device: out of reach` heads the last known state of a device that does not come
back within 30 s, three times. `device: no file written` replaces the list when
the failure came before the first upload.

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
the build does not have, such as the netlist of a stage with an old name. It stays.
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
sends nothing but the refresh of the session.

A device sends its log within a session only. These lines are missing:

- Lines before the command starts, and after it ends.
- Lines from a restart until the session is open again, which include the first
  lines of the start. The command goes on after a restart or a removed port, with
  `[session warning]: Session opened anew, log lines missed`. A device that is
  away for 30 s ends the command.

`reset` and `deploy` print the log lines of a load that stops, from the opening of
the session on.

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
file  rw  1449  bench.nfnet
file  rw  4081  main.nfman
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

## Errors

Diagnostics of project files and netlists have the
[common form](formats/common.md#diagnostics). All other errors have the form
`[<code>]: <headline>`.

| Code | Condition |
| - | - |
| `usage error` | Wrong arguments; the usage follows where it is known |
| `port error` | The port cannot be opened: missing, in use, or without permission |
| `transport error`, `timeout error` | The device is gone or does not answer |
| `device error`, `reset error` | The device refuses a request |
| `load error` | The load of the device stopped |
| `digest error` | A local netlist is not the one of the manifest, or the device runs other digests than the build |
| `manifest error`, `catalog error` | A manifest without `main.nfnet` or with an unexpected file; a catalog that is not the one of the build |
| `compatibility error` | See [Compatibility](#compatibility) and [Same configuration](#same-configuration) |
| `parameter error` | Unknown or repeated parameter, or invalid value |
| `pull error` | A value cannot be put into the variables files |
| `output error` | A local file exists already, or changed while the command ran |
| `io error` | A local file cannot be read or written |

| Exit code | Meaning |
| - | - |
| 0 | The command did its work |
| 1 | The device refuses a request, its load stopped, a comparison found a difference, or the input has errors or cannot be read |
| 2 | Usage error, a port that cannot be opened, a device that does not answer, the directory of `--catalog` cannot be read, or output that cannot be written, an existing file of `get` included |

## Limits

- Files are compared by size and CRC-32. The digests after the restart cover the
  executed lines.
- `deploy` creates the directory of the build, and removes no file but its own
  temporary ones.
- `pull` does not add or remove parameters of the graph.
- A device without `/int/modules` takes builds of its own firmware only.
