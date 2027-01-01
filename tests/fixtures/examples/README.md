# Example projects

Example files of the NodeFlight project formats, with the expected compiler
output. The KDL files keep to the KDL subset that the module description
format of `nodeflight-fw` defines.

| Directory | Shows |
| - | - |
| `bench/` | The first bench setup of the NUCLEO-F746ZG as a flat project; `build/` is the expected output, equivalent in function to the card `bench.nfnet` of the NUCLEO-F746ZG; `scenarios/lowpass.nfscen` runs it without its timer and its signal source, on the catalog in `../sim/` |
| `nf-wave/` | Library `wave`: `sine_gen`, and `lowpass1` with its feedback wire routed below the forward path |
| `bench-lib/` | The bench from the library: two instances, names flattened to `gen/ph`, `lp/err` |
| `servo-wave/` | NUCLEO-F722ZE: the same `sine_gen` on servo 1; another hardware patch and other variables; two stages (`sensors`, `wave`) |
| `loop-sim/` | Sketch: PI loop in simulation; the measurement filter faces left on the feedback path; a project graph (`pi`) beside library graphs; scenario `step.nfscen` runs the top graph, `scenarios/loop.nfscen` a graph of its own beside it, with the plant on a second schedule. The catalog lacks the modules `sch_sim`, `sim_in_f` and `sim_out_f` of the native firmware |

## Files of a project

| File | Content |
| - | - |
| `<name>.nfproj` | Catalog, top graph, hardware file, variables files, libraries, local graphs, output stages, AI access |
| `system.nfgraph` | Top graph: the hardware patch (schedule sources, sensor and actuator blocks) and instances of library graphs |
| `<name>.nfhw` | `per` lines by slot name |
| `variables.nfvars` | Values by hierarchical name |
| `<scenario>.nfscen` | Scenario: stimuli, recorded signals and limits for a simulation; the project does not list it |
| `catalog/` | Copy of the firmware side: `catalog.nfcat`, `board.nfboard`, `int/boot.nfnet`, `int/defaults.nfnet`, `units.nfunits`, `modules/*.nfmod`, `hw/*.nfperiph`, `hw/<family>.nfchip`. Only `bench/` has it; the other examples expect a copy of their board |
| `lib/nf-wave/` | The library as a git submodule; in these examples its content is `nf-wave/` |
| `build/` | Compiler output, not under git in a project repository |

## What to look at

- `bench/system.nfgraph` against `bench/build/bench.nfnet`: arguments by name
  become positional words; `input ... param=` becomes `@name`; the compiler
  orders each schedule, places the feedback delay on `lp_err.neg` and
  annotates the rate transitions (`#@ feedback`, `#@ rate`, comments outside
  the digest).
- `bench/build/vars.nfnet`: values of `variables.nfvars` merged with the
  declarations of `system.nfgraph` (`tf_scale` has no value there: its default).
- `servo-wave/` against `bench-lib/`: the library is the same; the project
  files differ in the hardware patch, the variables and the blocks.
- No example has a `label`: a graph can name a source with one, in place of long
  wires, without a change of its netlist
  ([Labels](../../../docs/formats/nfgraph.md#labels)).
- `servo-wave/build/wave.nfnet`: `decim` triggers the schedule of a later stage from one
  of an earlier stage; if `wave` fails to load, `sensors` keeps running.
- `nf-wave/lowpass1.nfgraph` and `loop-sim/system.nfgraph`: `via` lines
  route feedback wires right to left below the forward path; `side=bottom`
  takes the one of `lowpass1` into the block from below; `orient=left` turns a
  block on the feedback path.

## Expected diagnostics

`nfutil check bench/bench.nfproj`:

```
system.nfgraph:36:5: info: [heartbeat info]: filt.in on slow reads lp.out on fast, slow stops with fast
system.nfgraph:36:5: info: [rate info]: filt.in reads lp.out at 100 Hz from 1000 Hz
system.nfgraph:69:5: info: [rate info]: lp_err.pos reads gen.out at 1000 Hz from 100 Hz
system.nfgraph:70:5: info: [feedback info]: lp_err.neg reads lp.out of the previous run
```

`nfutil check bench-lib/bench-lib.nfproj`:

```
lib/nf-wave/lowpass1.nfgraph:23:5: info: [rate info]: lp/err.pos reads gen/add.out at 1000 Hz from 100 Hz
lib/nf-wave/lowpass1.nfgraph:25:5: info: [feedback info]: lp/err.neg reads lp/int.out of the previous run
system.nfgraph:15:5: info: [heartbeat info]: filt.in on slow reads lp/int.out on fast, slow stops with fast
system.nfgraph:15:5: info: [rate info]: filt.in reads lp/int.out at 100 Hz from 1000 Hz
```

`nfutil check servo-wave/servo-wave.nfproj`:

```
system.nfgraph:28:5: warning: [range warning]: servo_1.value takes -1 to 1, gen/add.out spans -200 to 200 by the ranges of gen/amp and gen/offset
```

`nfutil check loop-sim/loop-sim.nfproj`:

```
system.nfgraph:7:13: error: [reference error]: Unknown module sch_sim
system.nfgraph:30:13: error: [reference error]: Unknown module sim_out_f
system.nfgraph:44:16: error: [reference error]: Unknown module sim_in_f
```

`nfutil check bench/scenarios/lowpass.nfscen` prints nothing. The scenarios of
`loop-sim` need the library and a catalog in place, as its project does; the
catalog in `../sim/` has the modules of the simulation.

Once the compiler propagates ranges, it can add for `servo-wave`:

```
system.nfgraph:28:5: warning: [range warning]: servo_1.value takes -1 to 1, gen.out spans -200 to 200 by the ranges of gen/amp and gen/offset
```

## Git and CI in a project repository

```sh
# CI job
nfutil fmt --check .
nfutil check bench.nfproj
rm -rf build && nfbuild bench.nfproj --out build
nfutil render system.nfgraph -o system.svg

# The checkout matches the sources listed in the manifest
sed -n 's/^source "\(.*\)" sha256="\(.*\)"$/\2  \1/p' build/main.nfman | sha256sum -c

# Reproducibility: a second build elsewhere gives identical bytes
second=$(mktemp -d) && nfbuild bench.nfproj --out "$second" && diff -r build "$second"

# Variables from a script: canonical files allow sed, nfutil vars is safer
nfutil vars set variables.nfvars lp_gain=20.0

# Semantic diff of a graph between two commits
git difftool -x 'nfutil diff' HEAD~1 -- system.nfgraph
```
