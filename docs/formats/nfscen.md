# Scenario, `.nfscen`

A test bench of a graph in simulated time: the values of its inputs, the
signals to record, and limits on them. Types, paths and the canonical form:
[Common rules](common.md).

A scenario names blocks, params, schedules, inports and outports of its project. The rename
of [`nflsp`](../nflsp.md#rename) changes these names as well. A rename through an
[edit command](../commands.md#scenarios-after-a-rename) changes no scenario, and names those
below the directory of the project that have the old name.

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-scenario` | file | none | 1 | | Format node |
| `doc` | file | text | 0..1 | | Description |
| `project` | file | path | 1 | | The [`.nfproj`](nfproj.md) with the libraries, graphs and variables |
| `catalog` | file | path | 1 | | Directory of the [catalog](nfcat.md) of the native firmware, in place of the one of the project |
| `graph` | file | name, path | 0..n | sorted | One graph for this scenario, beside those of the project |
| `test` | file | graph reference | 0..1 | | Graph that runs. Default: the top graph of the project |
| `cut` | file | one or more names | 0..1 | sorted arguments | Blocks of that graph that are left out |
| `duration` | file | float from 0.000001 to 18446744073709 | 1 | | Simulated time in seconds |
| `schedule` | file | name | 0..n | file | Rate, priority and pauses of one schedule |
| `pause` | `schedule` | none | 0..n | sorted by `after` | Time in which the schedule does not [run](#pauses) |
| `param` | file | hierarchical name; int, float or bool | 0..n | sorted | Value of one param |
| `stimulus` | file | signal | 0..n | file | One input, with exactly one [waveform](#waveforms) |
| `record` | file | one or more signals | 0..n | file | Signals to record |
| `check` | file | signal | 0..n | file | One signal, with one or more [limits](#limits) |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-scenario` | `version` | int | yes | `1` |
| `schedule` | `frequency` | int from 1 to 1000000 | no | Runs per second |
| `schedule` | `priority` | int from 0 to 7 | no | Priority, as in a [graph](nfgraph.md#nodes) |
| `schedule` | `override` | bool | default `#false` | Replaces values that the project has |
| `pause` | `after` | float from 0 to 2147.483647 | yes | Time of the first skipped run |
| `pause` | `until` | float from 0 to 2147.483647 | yes | Time from which the schedule runs again |

A `schedule` has at least one of `frequency`, `priority` and `pause`.

Groups of the canonical form: `nodeflight-scenario`, `doc`; `project`,
`catalog`, `graph`, `test`, `cut`, `duration`; `schedule`, `param`;
`stimulus`, `record`; `check`.

### Waveforms

| Node | Parent | Arguments | Signal |
| - | - | - | - |
| `constant` | `stimulus` | float or bool | The value |
| `step` | `stimulus` | none | `from` before the time `at`, `to` from then on |
| `ramp` | `stimulus` | none | `from` until the time `at`, a straight line to `to` at the time `until`, then `to` |
| `sine` | `stimulus` | none | `offset` plus a sine of the size `amplitude` that starts at phase 0 |
| `chirp` | `stimulus` | none | As `sine`, with a frequency that goes logarithmically from `from` to `to` over the duration |
| `switch` | `stimulus` | one or more floats from 0 | A bool: `from` before the first time, the other value from each time on |
| `playback` | `stimulus` | path | Samples of one channel of a [record](README.md), `.nfrec`, whose first sample is at the time `start`. A value holds until the next sample; the first one also holds before `start` |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `step` | `at` | float from 0 | yes | Time |
| `step` | `from` | float | default 0 | Value |
| `step` | `to` | float | yes | Value |
| `ramp` | `at` | float from 0 | yes | Time |
| `ramp` | `until` | float from 0 | yes | Time |
| `ramp` | `from` | float | default 0 | Value |
| `ramp` | `to` | float | yes | Value |
| `sine` | `frequency` | float from 0.000000001 | yes | Frequency in Hz |
| `sine` | `amplitude` | float | yes | Value |
| `sine` | `offset` | float | default 0 | Value |
| `chirp` | `from` | float from 0.000000001 | yes | Frequency in Hz |
| `chirp` | `to` | float from 0.000000001 | yes | Frequency in Hz |
| `chirp` | `amplitude` | float | yes | Value |
| `chirp` | `offset` | float | default 0 | Value |
| `switch` | `from` | bool | yes | Value before the first time |
| `playback` | `channel` | channel name | yes | Channel of the record |
| `playback` | `start` | float from 0 | default 0 | Time of the first sample in the simulation |

`constant` and `playback` have the type of the signal, `switch` is for a bool,
and the others are for a float.

Each run of a schedule reads the value at its time. Two times of a `switch`
between the same two runs thus have no effect on that schedule.

### Limits

| Node | Parent | Count | Order | Passes when |
| - | - | - | - | - |
| `range` | `check` | 0..n | file | Every sample from the time `after` to the time `until` is at least `min` and at most `max` |
| `settle` | `check` | 0..n | file | Every sample from the time `after` on differs from `to` by at most `tolerance` |
| `overshoot` | `check` | 0..n | file | No sample from the time `after` on passes `to`, seen from `from`, by more than `max` times the distance between `from` and `to` |
| `holds` | `check` | 0..n | file | Every sample from the time `after` to the time `until` has the value of the argument, a bool |
| `changes` | `check` | 0..n | file | The signal starts with `from`, changes once at each time of the arguments, and does not change at any other time of the run |

`range`, `settle` and `overshoot` are for a float, `holds` and `changes` for a
bool. `changes` has one or more times, floats from 0. A signal that never changes
has a `holds` over the whole run.

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `range` | `min` | float | one of the two | Value |
| `range` | `max` | float | one of the two | Value |
| `range` | `after` | float from 0 | default 0 | Time |
| `range` | `until` | float from 0 | no: the end of the simulation | Time |
| `settle` | `to` | float | yes | Value |
| `settle` | `tolerance` | float from 0 | yes | Difference, in the unit of the signal |
| `settle` | `after` | float from 0 | yes | Time |
| `overshoot` | `from` | float | yes | Value before the step |
| `overshoot` | `to` | float | yes | Value after the step |
| `overshoot` | `max` | float from 0 | yes | Part of the size of the step: `0.1` is 10 % |
| `overshoot` | `after` | float from 0 | yes | Time |
| `holds` | `after` | float from 0 | default 0 | Time |
| `holds` | `until` | float from 0 | no: the end of the simulation | Time |
| `changes` | `from` | bool | yes | Value before the first change |
| `changes` | `within` | float from 0 | yes | Allowed delay of each change in seconds |

A `range` has `min`, `max` or both.

The time of a change starts with the first sample at or after its argument, and
ends with the last sample that comes at most `within` later than that one. A
`within` of `0.0` thus stands for the first sample itself, whatever the rate of the
schedule is. Between two samples, a delay counts in whole microseconds. A change
at the time 0 is a first sample that differs from `from`. Two changes that share a
sample are an error of the run.

### Pauses

```kdl
schedule radio frequency=100 priority=3 {
    pause after=0.5 until=0.8
}
```

A pause stops a schedule while the simulated time goes on, as when a receiver
drops out:

- A run that is due at the time `after` or later, and before `until`, is skipped. The
  runs from `until` on have the due times that they have without the pause.
- Only a schedule that a `sch_sim` drives can have a pause: one with a `frequency` in
  the scenario, or with a `sch_sim` in the graph. The pauses of a
  `sch_sim_pause` in the graph count as well.
- A `sch_decim` counts the runs of its source that take place. A pause of the source
  thus stops its schedule too, and can shift the later runs of it: behind a source at
  1000 Hz with the factor 4, a pause from 0.002 to 0.005 moves the runs from
  0.003, 0.007 and 0.011 s to 0.006, 0.01 and 0.014 s.
- A skipped run gives no sample, to a record or to a check. A limit counts the
  samples in its time that are left, and one without any is an error of the
  run. The delay of a `changes` starts with the first sample after the pause when its
  time is in the pause.
- An input keeps its value while its schedule is paused, also for a reader on another
  schedule. At the first run after the pause, it has the value of that time. Two
  times of a `switch` in one pause thus have no effect on that schedule.
- A pause between two due times skips no run, and has no effect.

The pauses of a schedule do not overlap. One can start at the end of another.

## Rules

- Times are seconds from the start of the simulation. Values are in the base
  unit of the quantity of the signal.
- `at`, `after`, `start` and the times of `switch` and `changes` are below the
  duration. The times of one `switch` or `changes` rise. `until` is above the `at` or
  `after` of its node and at most the duration.
- `after` and `until` of a `pause` are whole microseconds. As for the other times,
  `after` is below the duration, and `until` at most the duration: a pause that
  starts after the simulation is an error.
- `min` is at most `max`. `from` and `to` of an `overshoot` differ. The sum of
  the sizes of `amplitude` and `offset` is a finite `float`.
- A signal has one `stimulus` and one `check`, and is recorded once. A checked
  signal is recorded without a `record`, and may have one.
- The bounds of a limit, `to` ± `tolerance` among them, are computed from the
  numbers of the file and rounded to `float` once, so a signal that is set to
  `0.1` is within `max=0.1`. Both ends of a time belong to it.
- A signal that is not finite at any time fails every `check` on it. A check
  without a sample in its time is an error of the run, and so is a time of
  `changes` without a sample at or after it. A scenario without `check`
  runs, records and passes.
- [`nfsim`](../nfsim.md) runs a scenario. `nfbuild` does not read scenarios, and a
  project does not list them.

### Files

- Every path is relative to the directory of the scenario and may start with
  `..`. The paths in the files of the project keep their meaning.
- The catalog of the project is not read, so it can be missing.
- The names of the `graph` nodes differ from those of the project. A graph of the
  scenario refers to the graphs of the project and of its libraries as a
  [graph of the project](common.md#references) does.
- `test` names a graph of the scenario, of the project or of a library.

### Signals

| Signal | Names |
| - | - |
| `"<port>"` | An inport or an outport of the graph that runs. An outport comes before an inport of the same name, except in a `stimulus` |
| `"<block>.<output>"` | An output of a block, or an outport of an instance. The hierarchical name of the block reaches into instances |

These signals are inputs, and each needs a `stimulus`; there is no silent 0:

- every inport of the graph that runs
- every output of a block in `cut` that another block or an outport reads
- the `name` of every module `sim_in_f` and `sim_in_b`, also in an instance. A
  graph can thus have the modules of the simulation itself

A `stimulus` may also name an output of a `cut` block that nothing reads. `check`
and `record` take inputs as well.

A signal is a `float` or a `bool`, and its `stimulus` and `check` have nodes of the
same type. A permit of the type `arming` is no signal of a scenario: a block of
`arming_to_bool` shows it as a `bool`. A [vector](descriptions.md#vectors) is no signal
either: a `check` reads the output of the block that uses it. An input that nothing
reads has the type of its waveform, a `float` for a `playback`.

### Blocks, schedules and params

- `cut` names blocks of the graph that runs, not of its instances. Every other
  block has a module of the catalog.
- A schedule keeps the source and the priority of the project. A `schedule` node
  gives the `frequency` where no running block is the source, since the graph
  has a schedule port or the source is in `cut`, and the `priority` of a
  schedule port.
- `override=#true` replaces a source or a priority that the project has. Without
  it, a second value is an error.
- A `param` has the name that it has in the graph that runs, as in
  [`.nfvars`](nfvars.md#rules). Its value replaces the one of the `variables`
  files.

## Errors

`nfutil check` reports these errors:

| Error | Severity | Condition |
| - | - | - |
| `[schema error]: Expected one of constant, step, ramp, sine, chirp, switch, playback` | E | A `stimulus` has no waveform, or a second one |
| `[schema error]: Expected at least one of <list>` | E | A `schedule` without `frequency`, `priority` and `pause`, a `range` without `min` and `max`, or a `check` without limits |
| `[schema error]: Invalid signal <name>` | E | Also the `name` of a `sim_in_f` or `sim_in_b` that is no signal |
| `[name error]: Duplicate record <signal>` | E | A signal is recorded twice; `Duplicate cut <name>` for a block |
| `[name error]: Duplicate graph <name>, also <project file>` | E | The project has a graph of the name |
| `[name error]: Duplicate signal <name>` | E | A `sim_in_f` or `sim_in_b` has the name of another input |
| `[path error]: Expected suffix <suffix>, found <path>` | E | `project`, `graph` or `playback` names another kind of file |
| `[path error]: Duplicate file <path>` | E | Two `graph` nodes name one file |
| `[range error]: Invalid value <value> of <key>, expected below duration <duration>` | E | `at`, `after`, `start`, or a time of `switch` or `changes`, leaves no time for a sample. For the times, `<key>` is the node |
| `[range error]: Invalid value <value> of <node>, expected above <value>` | E | A time of `switch` or `changes` is not after the one before |
| `[range error]: Invalid value <value> of until, expected above <key> <value>` | E | The window ends before it starts |
| `[range error]: Invalid value <value> of until, expected at most duration <duration>` | E | The window ends after the simulation |
| `[range error]: Invalid value <value> of <key>, expected whole microseconds` | E | `after` or `until` of a `pause` has a part of a microsecond |
| `[range error]: Invalid pause <after> to <until> of <schedule>, overlaps <after> to <until>` | E | Two pauses of a schedule have a common time; at the later one |
| `[range error]: Invalid range <min> to <max> of <signal>` | E | The minimum is above the maximum |
| `[range error]: Invalid value <value> of to, equal to from` | E | An `overshoot` without a step |
| `[range error]: Invalid amplitude <value> at offset <value>, expected finite float` | E | The extremes exceed the `float` range |
| `[reference error]: Unknown graph <reference>` | E | `test` names no graph |
| `[reference error]: Unknown block <name>` | E | `cut` names no block of the graph that runs |
| `[reference error]: Unknown signal <signal>` | E | No such input for a `stimulus`, no such signal for a `check` or `record` |
| `[reference error]: Unknown schedule <name>` | E | The graph that runs has no such schedule |
| `[reference error]: Unknown parameter <name>` | E | No such param, or an instance [binds](nfgraph.md#params) it |
| `[reference error]: Unknown module <module> of block <name>` | E | The catalog lacks the module of a block that is not in `cut` |
| `[reference error]: Unknown source <reference>` | E | A wire reads an output that the `cut` block does not have |
| `[scenario error]: Missing stimulus <signal>` | E | An input without a `stimulus`; at the format node |
| `[scenario error]: Missing <item> of schedule <name>` | E | Neither the project nor the scenario gives the `frequency` or `priority`; at the `schedule`, else at the format node |
| `[scenario error]: Duplicate <item> of schedule <name>, expected override=#true` | E | The project has the `frequency` or `priority` too |
| `[type error]: Expected <type> for <signal>, found <type> of <node>` | E | A waveform or limit has another type than the signal |
| `[type error]: Expected float or bool for <signal>, found <type>` | E | The signal is an `int`, an `arming`, a `heartbeat` or a vector such as `float size 4`, which cannot be simulated |

A `param` has the errors of a [`value`](nfvars.md#errors) with an error for the
wrong type or range. The files of the project have the errors of their formats
that concern references between graphs; `nfutil check` of the project reports
the others. The arguments of the blocks, the quantities, and the content of
records are not checked with the scenario.

## Examples

`scenarios/loop.nfscen` of `loop-sim` tests a controller. Its graph beside the
scenario has the controller and the plant, each on a schedule of its own. The plant has
the lower priority, so it runs after the controller, as [`nfsim`](../nfsim.md#plant)
describes:

```kdl
// Tests a control loop by itself: the graph of the scenario has the controller and the plant, which runs after it
nodeflight-scenario version=1
doc "The loop settles within 2 % in 0.5 s, with an overshoot below 10 %."

project "../loop-sim.nfproj"
catalog "../catalog"
graph loop_test "loop.nfgraph"
test "loop_test"
duration 1.0

schedule loop frequency=1000 priority=4
schedule plant frequency=1000 priority=3
param "ctrl/ki" 20.0
param "ctrl/kp" 10.0
param "plant/gain" 2.0

stimulus "setpoint" {
    step at=0.1 to=1.0
}
record "ctrl.u"

check "y" {
    settle to=1.0 tolerance=0.02 after=0.6
    overshoot from=0.0 to=1.0 max=0.1 after=0.1
}
check "ctrl.u" {
    range min=-12.0 max=12.0
}
```

`scenarios/lowpass.nfscen` of `bench` tests the top graph of the project without
its timer and its signal source:

```kdl
// Tests the whole project: the timer and the sine are cut, the scenario takes their place
nodeflight-scenario version=1
doc "The low-pass follows a step within 2 % in 0.4 s and does not pass it."

project "../bench.nfproj"
catalog "../../../sim/catalog"
cut fast_src gen
duration 1.0

schedule fast frequency=1000
param lp_gain 20.0

stimulus "gen.out" {
    step at=0.1 to=1.0
}
record "tf.out"

check "lp.out" {
    settle to=1.0 tolerance=0.02 after=0.5
    overshoot from=0.0 to=1.0 max=0.01 after=0.1
}
```

A scenario of an arming gate, whose graph has four `bool` inports and the outport
`armed` of an `arming_to_bool`. True is good for each input. It arms, stays armed without
`arm_criteria`, disarms without `run_criteria`, and arms again after the whole sequence:

```kdl
nodeflight-scenario version=1

project "../loop-sim.nfproj"
catalog "../catalog"
graph arming "arming.nfgraph"
test "arming"
duration 1.0

schedule radio frequency=100 priority=3

stimulus "pre_arm" {
    switch 0.1 0.3 0.7 from=#false
}
stimulus "arm" {
    switch 0.2 0.6 0.8 from=#false
}
stimulus "arm_criteria" {
    switch 0.3 0.4 from=#true
}
stimulus "run_criteria" {
    switch 0.4 0.5 from=#true
}

check "armed" {
    holds #false after=0.4 until=0.79
    changes 0.2 0.4 0.8 from=#false within=0.0
}
```

The same graph loses its receiver for 0.3 s while it is armed. A permit ends after
0.2 s without a run, so the gate stays blocked after the dropout, although `arm` is
still on, until the whole sequence comes again:

```kdl
nodeflight-scenario version=1

project "../loop-sim.nfproj"
catalog "../catalog"
graph arming "arming.nfgraph"
test "arming"
duration 1.5

schedule radio frequency=100 priority=3 {
    pause after=0.5 until=0.8
}

stimulus "pre_arm" {
    switch 0.1 0.3 1.1 from=#false
}
stimulus "arm" {
    switch 0.2 1.0 1.2 from=#false
}
stimulus "arm_criteria" {
    constant #true
}
stimulus "run_criteria" {
    constant #true
}

check "armed" {
    holds #true after=0.2 until=0.49
    holds #false after=0.8 until=1.19
    changes 0.2 0.8 1.2 from=#false within=0.0
}
```
