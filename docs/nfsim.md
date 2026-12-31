# nfsim

Runs [scenarios](formats/nfscen.md) with the native firmware in simulated time,
records their signals and checks them against their limits.

```sh
nfsim run <scenario.nfscen>... --firmware <program> --out <directory> [--jobs <number>] [--time-limit <seconds>]
```

| Option | Effect |
| - | - |
| `--firmware <program>` | Native firmware of `nodeflight-fw`, required. It is the program of the build that exported the catalog of the scenarios |
| `--out <directory>` | Directory of the [output](#output), required |
| `--jobs <number>` | [Scenarios](#several-scenarios) that run at the same time. Default: the number of available processors |
| `--time-limit <seconds>` | Wall-clock time after which the firmware is ended, 60 by default. It counts for each scenario from the writing of its inputs on. The report does not depend on it |
| `-h`, `--help` | Prints the help |
| `-V`, `--version` | Prints the version |

The firmware runs on Linux. On other platforms the program checks the scenario
and ends with an error.

```console
$ nfsim run scenarios/loop.nfscen --firmware nodeflight --out result
loop.nfscen: passed
duration 1 s

firmware and configuration
  build ID 4438976d814bc11c6cbc9a6f8e09da46a6a5a5bf
  config digest 914b8204ec2c35915794dfb51efc061eb1d8216c855f2b5f480145bc7075376a
  parameter digest 62599676d98ba8e83dee69e52e75d71b22d0271786e675f64f6a3afa5ad93d21

schedules
  loop: 1000 Hz, priority 4
  plant: 1000 Hz, priority 3

inputs
  setpoint: schedule loop

delays
  plant/err.neg: reads plant/int.out of the previous run

records
  y: plant.nfrec
  ctrl.u: loop.nfrec

checks
  y: passed, settle to=1.0 tolerance=0.02 after=0.6
    worst 0.9998705 at 0.6 s, bounds 0.98 to 1.02
  y: passed, overshoot from=0.0 to=1.0 max=0.1 after=0.1
    worst 0.9999591 at 0.999 s, bound 1.1 above
  ctrl.u: passed, range min=-12.0 max=12.0 after=0
    worst 10.02 at 0.1 s, bounds -12.0 to 12.0
```

## Test bench

The program builds a project in memory from the graph of the scenario, and
compiles it as [`nfbuild`](nfbuild.md) does. No file of the project changes. The
quantities of the inports count as they do in the project.

| Item of the scenario | Block of the test bench |
| - | - |
| Inport | `sim_in_f`, for a bool `sim_in_b`, on the schedule that reads it. Of several schedules, the fastest one, then the one with the highest priority |
| Output of a block in `cut` | `sim_in_f` or `sim_in_b` in the place of the block, on its schedule |
| `sim_in_f` or `sim_in_b` of the graph | The block itself, by its `name` |
| Recorded or checked signal | `sim_out_f`, for a bool `sim_out_b`, on the schedule that computes it |
| `frequency` of a `schedule` | `sch_sim`; with `override=#true` in place of the source of the project |
| `pause` of a `schedule` | `sch_sim_pause`, in the stage of the `sch_sim` |

A signal of an instance, such as `ctrl/i.out`, needs no outport in its graph.

The blocks that run keep the execution order of the graph with all of its
blocks, and the inputs with a feedback delay are the same. The block for an output
of a `cut` block has the turn of that block: a reader before it gets the
value of the run before, as on the device.

Added blocks have names of their own. A signal gives its record channel its name.
The report shows the name of the channel where it differs: the graph has a
`sim_out_f` or `sim_out_b` of the name, or the signal has more than 64 bytes.

Warnings and infos of the compiler go to stderr. They point to the files of the
project, for an added block to the inport, block or schedule that it belongs to.

### Plant

A control loop in simulation has its plant in the graph. A block runs once in a run of
its schedule, so with the controller and the plant on one schedule, an input of the loop
reads the value of the run before. The rules of the
[execution order](formats/nfgraph.md#execution-order) choose it, and it can be an input
inside the controller. On a device, the plant is outside of the graph, and the
controller has no such delay.

A schedule of its own for the plant keeps the delay out of the controller:

```kdl
schedule loop frequency=1000 priority=4
schedule plant frequency=1000 priority=3
```

Both schedules have the same rate, and that of the plant the lower number, which is the
lower priority. Of two runs that are due at the same time, the one of the controller
comes first. The controller thus reads what the plant computed in the period before, and
the plant reads the output of the controller of the same period. Neither input counts as
a delay: the wires between the schedules are rate transitions.
`scenarios/loop.nfscen` of the example `loop-sim` has these schedules.

The report lists the inputs that read the value of the previous run under `delays`, those
in instances with their full path:

```
delays
  err.neg: reads plant/int.out of the previous run
  plant/err.neg: reads plant/int.out of the previous run
```

This is the same loop on one schedule. The first line is the delay between the plant and
the controller, and is gone with the second schedule. The second one is in the plant,
which integrates its own output, and stays. Without an input of this kind, the report has
no `delays`. The [infos of the compiler](formats/nfgraph.md#errors) on stderr
name the same inputs with their places in the files.

An output of a `cut` block has the name of its signal here. The blocks that the test bench
adds have no delay: those that record run last, and the others read nothing.

### Rates

A schedule follows the simulated time through a `sch_sim`, or a `sch_decim` after
one. Another source, such as `sch_timer`, is an error; name it in `cut` and give
the schedule a `frequency`.

A `sch_decim` keeps its `decimation_factor` when the scenario replaces the rate of
its source, and the firmware calculates the nominal period of its schedule from both.

An older catalog has the argument `out_frequency`, from which its firmware takes the
nominal period. The schedule then runs at another rate than the argument says, and a
warning at the rate in the scenario names the block:

```
loop.nfscen:12:15: warning: [rate warning]: divide drives slow at 50 Hz, out_frequency is 100 Hz
```

The run goes on. A difference below 1 Hz counts as equal, since `out_frequency` is
an integer. There is no warning when `out_frequency` is wrong in the project too.
A source whose rate the program cannot read, such as a `cut` block of a module
that the catalog lacks, does not suppress the warning.

## Evaluation

The firmware records each signal at every run of its schedule, after the last
block. Run n of a schedule at the rate `f` is due at n / `f`; behind a `sch_decim`
with the factor `d`, at ((n + 1) × `d` − 1) / `f`. These times count for
`after` and `until`, and the report shows them rounded down to a microsecond.

A [pause](formats/nfscen.md#pauses) skips the runs that are due in it. The numbers
of the samples have no gap, so sample n is the one of the n-th run that takes
place, and the times come from the due times that are left. A `sch_decim` counts the
runs that take place.

The times in a record count from its first sample. The file of a schedule with a pause
from 0 thus starts at its first run after the pause, with the time 0, as that of a
schedule behind a `sch_decim` starts at its first run. The report has the times of
the simulation. To play back such a record at its own times, `start` of the
`playback` is the time of that run.

A record counts only as a whole: its build ID, config digest and parameter digest
are those of the catalog, the test bench and its params, and it has one sample
for each run of its schedule that takes place, at the expected time. Any
difference is an error.

[Limits](formats/nfscen.md#limits) defines when a check passes. The report has for
each limit of a float:

| Result | Values |
| - | - |
| `passed` | `worst`: the sample nearest to a bound |
| `failed` | `first`: the first sample beyond a bound; `worst`: the one farthest beyond |
| `failed`, not finite | `first`: the first sample that is not finite, at any time |

Of equal samples, the first one is shown.

For each limit of a bool, the report has:

| Limit | Result | Values |
| - | - | - |
| `holds` | `passed` | None |
| `holds` | `failed` | `first`: the first sample with the other value |
| `changes` | `passed` | `changes`: every change, with the new value and the time of its first sample |
| `changes` | `failed` | `first difference`: an `unexpected` change, or a `missing` one with the times of the first and the last sample that could have it |

```
checks
  armed: passed, holds #false after=0.4 until=0.79
  armed: passed, changes 0.2 0.4 0.8 from=#false within=0.0
    changes: true at 0.2 s, false at 0.4 s, true at 0.8 s
  gate: failed, changes 0.2 0.4 from=#false within=0.05
    first difference: missing false from 0.4 s to 0.45 s
```

## Several scenarios

With more than one scenario, each one runs in a process of the firmware of its
own, up to `--jobs` at the same time:

```console
$ nfsim run scenarios/*.nfscen --firmware nodeflight --out result
...
summary: 1 passed, 1 failed, 1 error
  1-loop: passed
  2-step: failed
  3-start: error
```

An error in one scenario does not stop the others. The output of the program and
its files are in the order of the arguments, and are the same for every number at
the same time.

Each scenario has a name: the number of the argument, `-`, and the file name
without `.nfscen`. The numbers have the same count of digits, such as `01-loop` of
12 scenarios. Equal file names in different directories thus have different names,
and a scenario can be given twice.

## Signals

The program ends each firmware process that it started before it ends itself, also
after an error.

| Signal | Effect |
| - | - |
| SIGINT (Ctrl+C), SIGTERM, SIGHUP | Ends the firmware processes, removes the temporary files, and ends with `[run error]: Stopped by signal` and the exit code 128 + the number of the signal. A second signal, or 5 s, ends the program at once |
| SIGKILL, or another signal | The kernel ends the firmware processes with the program. Temporary directories `nf-sim-*` stay |

A signal that the program ignores from its start on, such as SIGHUP after `nohup`, has no
effect.

A run that is stopped writes nothing. Of [several scenarios](#several-scenarios), the
files of those that ended before stay, and there is no summary.

## Output

| File | Content |
| - | - |
| `report.txt` | The report, also printed on stdout |
| `report.json` | The report as [JSON](#json) |
| `<schedule>.nfrec` | [Record](formats/README.md) of a schedule with recorded signals, as the firmware wrote it. `nfutil record to-csv` converts it |

The directory of `--out` is missing or empty, and its parent exists. The program
creates the directory when it is missing. A directory with files is an error, and
nothing in it changes. A scenario with an error has no files; when writing fails,
the program removes those that it wrote of the scenario.

[Several scenarios](#several-scenarios) have these files in a directory each, and
a summary beside them:

| File | Content |
| - | - |
| `<name>/` | `report.txt`, `report.json` and the records of a scenario without an error |
| `summary.txt` | Result of each scenario, in the order of the arguments |
| `summary.json` | The summary as [JSON](#json-of-the-summary) |

The program prints each report below the name of its scenario, then the summary.
The reason of an error is on stderr only, also below the name, since it can have a
path of the machine. The summary is there as soon as every scenario has ended,
whatever the results are.

The files depend on the contents of the scenario, its project, catalog and records
to play back, and on the firmware. They have no date and no path. The same input
gives the same bytes on every machine, as far as the firmware computes the same values.

### JSON

| Key | Value |
| - | - |
| `version` | `1` |
| `scenario` | File name of the scenario |
| `result` | `passed` or `failed` |
| `duration` | Simulated time in seconds |
| `build_id`, `config_digest`, `parameter_digest` | Hexadecimal digits |
| `schedules` | List with `name`, `frequency` in Hz and `priority` |
| `overrides` | List of replaced values: `schedule`, `item` (`frequency` or `priority`), and the values of `scenario` and `project`. The frequency of the project is `null` when its source does not tell one |
| `inputs` | List with `signal`, `schedule` and `channel` |
| `delays` | List of the inputs that read the value of the previous run: `input` as `<block>.<input>`, and the `signal` that it reads. Sorted by the name of the block, then in the order of its arguments |
| `records` | List with `signal`, `file` and `channel` |
| `checks` | List with one entry per limit: `signal`, `limit` as in the scenario, the bounds `min` and `max` as far as there are any, `result` (`passed`, `failed` or `not_finite`), `first` and `worst` with `time` in seconds and `value`. A limit of a bool has [other keys](#json-of-a-bool) |

A `value` that is not finite is the text `NaN`, `inf` or `-inf`.

### JSON of a bool

An entry of `checks` for a bool has `signal`, `limit` and `result` (`passed` or
`failed`), and no `min`, `max` or `worst`. A `value` is `true` or `false`, a time is
in seconds.

| Limit | Result | Key | Value |
| - | - | - | - |
| `holds` | `failed` | `first` | `time` and `value` |
| `changes` | `passed` | `changes` | List with `time` and `value` |
| `changes` | `failed` | `first` | `difference` with `unexpected`, then `time` and `value`; or `difference` with `missing`, then `from`, `until` and `value` |

### JSON of the summary

| Key | Value |
| - | - |
| `version` | `1` |
| `result` | `error` if any scenario has an error, else `failed` if a check of any failed, else `passed` |
| `scenarios` | List in the order of the arguments: `name`, which is the directory, `scenario` with the file name, and `result` (`passed`, `failed` or `error`) |

## Exit codes

| Exit code | Meaning |
| - | - |
| 0 | Every check passed, or there is none |
| 1 | A check failed, and no scenario has an error |
| 2 | An error. One scenario: no statement about the checks. Several: the summary has the results of the others |
| 129, 130, 143 | SIGHUP, SIGINT or SIGTERM [stopped](#signals) the program |

## CI

A project repository has its scenarios in `scenarios/` and the catalog of the
native firmware beside the catalog of its board. A job runs all of them and keeps
the reports, here for GitHub Actions:

```yaml
jobs:
  scenarios:
    runs-on: ubuntu-24.04
    timeout-minutes: 15
    steps:
      - uses: actions/checkout@v5
        with:
          submodules: true
      # Provides nfsim, nfutil and the native firmware in tools/
      - run: ./fetch-tools.sh
      - run: tools/nfutil check scenarios/*.nfscen
      - run: tools/nfsim run scenarios/*.nfscen --firmware tools/nodeflight --out result
      - uses: actions/upload-artifact@v4
        if: always()
        with:
          name: scenarios
          path: result
          if-no-files-found: ignore
```

`fetch-tools.sh` stands for the way in which the repository gets its programs. The
native firmware is the one that exported the catalog of the scenarios: another
build is an `[identity error]`, so the two change in the same commit. Exit code 1
or 2 fails the job, and `if: always()` keeps the reports of a failed one.

## Errors

Errors go to stderr, with several scenarios below the name of the scenario. Those
of the scenario and the project have the
[common form](formats/common.md#diagnostics), with paths relative to the
directory of the scenario.

| Error | Condition |
| - | - |
| `[usage error]: <headline>` | Wrong arguments |
| `[output error]: Expected empty directory, found files in <path>` | The directory of `--out` is not empty |
| `[scenario error]: Missing module <module> in <catalog>` | The catalog is not one of the native firmware, or its build has no module `sch_sim_pause` for a `pause` |
| `[scenario error]: Missing schedule in <graph>` | The graph that runs has no schedule |
| `[scenario error]: Invalid source <block> of schedule <name>, expected sch_sim or sch_decim` | The schedule does not follow the simulated time |
| `[scenario error]: Invalid pause of schedule <name>, expected source sch_sim, found sch_decim` | Another schedule drives this one: the pause belongs to that schedule |
| `[scenario error]: Invalid pause <after> to <until> of <schedule>, overlaps <after> to <until> of <block>` | The graph has a `sch_sim_pause` at the same time |
| `[scenario error]: Invalid override of schedule <name>, expected <block> in cut` | The source drives another schedule too, or has outputs |
| `[value error]: Invalid frequency <value> Hz, expected below half of schedule rate <rate> Hz` | The samples of a `sine` or `chirp` show another frequency |
| `[value error]: Schedule period >2^32 us: <rate> Hz, decimation <factor>, <count> runs in pauses` | Two samples can be further apart than a record can tell; without pauses, the count is left out |
| `[playback error]: <headline>` | A record to play back lacks the channel, has it with another type than the input, or has a `float` that is not finite |
| `[check error]: Missing samples in time of limit: <limit>` | No run of the schedule is within the time, or a pause skips all of them |
| `[check error]: Missing sample from time <time> on: <limit>` | No run of the schedule is at or after a time of `changes`, or a pause skips all of them |
| `[check error]: Overlapping samples of times <time> and <time>: <limit>` | One run can have both changes: the schedule is too slow for the times, a pause has both, or `within` is too long |
| `[run error]: Firmware not finished within <limit> s` | The process was ended after `--time-limit` |
| `[run error]: Inputs not written within <limit> s` | The records of the inputs took longer than `--time-limit`: the duration or a rate is too high |
| `[run error]: Stopped by signal` | A [signal](#signals) ended the program |
| `[run error]: <headline>` | The firmware ended with an error; its log precedes the message |
| `[identity error]: Expected <value> <expected>, found <found> in <path>` | The record is of another firmware, configuration or set of params |
| `[record error]: <headline>` | A record is missing or incomplete |
| `[platform error]: Unsupported platform, expected Linux` | The platform cannot run the firmware |
| `[io error]: <headline>` | A file or the program cannot be used |

## Limits

- A scenario records at least one signal, or its graph has a `sim_out_f` or
  `sim_out_b`: a run without a record is an error. Only a record tells which firmware and
  configuration ran.
- The catalog of the scenario may lack the module of a `cut` block. The program
  then derives the inputs of the module from the wires, in the order of their
  names. Where a loop has several places for its feedback delay at the same
  distance, the order in the description of the module decides on the device.
- The values of the signals with a limit are held in memory, for each scenario that runs
  at the same time: 4 bytes per sample of a float, 1 of a bool. The evaluation of a limit
  of a bool takes 24 bytes per sample more. A signal that is only recorded takes none.
- `variables` files apply by name, also when `test` names another graph than the
  top graph.
