# Queries

A query describes an open project, or a part of it, as one JSON object. The
crate `nf-app` answers queries; this file defines their JSON form.
[`nfutil query`](nfutil.md#query) prints an answer, and [`nfmcp`](nfmcp.md) gives
them to AI clients.

| Subject | Answer |
| - | - |
| [`project`](#project) | Project file, firmware build of the catalog, libraries with their graphs, access of AI clients, access to each file |
| [`graph [GRAPH]`](#graph) | One graph with what the compiler computes for it, by default the top graph |
| [`block <GRAPH> <BLOCK>`](#block) | One block with the description of its module or graph |
| [`params`](#params) | Params of the netlist with their values |
| [`peripherals`](#peripherals) | Peripherals of the hardware file and of the board |
| [`catalog`](#catalog) | Names of the modules, the quantities and the peripheral instances of the chip |
| [`module <MODULE>`](#module) | One module of the catalog |
| [`chip [INSTANCE]`](#chip) | Pins and DMA streams of the chip with the slots that accept them, or one peripheral instance with the resources of its slots |
| [`diagnostics`](#diagnostics) | Errors, warnings and infos |

`GRAPH` is the path of a file, the name of a graph of the project, or
`<library>/<graph>`. A path wins over an equal name.

## Common rules

- The names are those of the nodes and properties of the
  [file formats](formats/README.md) and of the fields of the
  [edit commands](commands.md). A list has the singular name of its node, and
  the order of the file.
- An item of `block`, `param`, `schedule`, `inport`, `outport`, `note` or
  `peripheral` has the fields of the command that adds it. With `op`, and with
  `in` for an item of a graph, it is this command. `peripherals` adds `type` and
  `block`, which are no fields of the command.
- `in` is the path of the file that has the item, and the field `in` of a
  command.
- A field that is left out in what a file stores is not in the file: its default
  applies.
- The samples leave out items of lists and some fields, and have shorter descriptions than
  the projects.
- A field that is left out elsewhere is not known, or is an empty list, an empty
  map or `false`. The lists `param` of `params`, `peripheral`, `board`,
  `computed` and `diagnostic` tell the two apart: an empty one is `[]`.
- What the compiler computes is below `computed`. The other fields that no file
  stores in this place are `interface`, `reader`, `default_size`, `found`,
  `type` and `block` of a peripheral, `file` and `revision`.
- `revision` maps the path of each file that the answer describes to its
  [revision](commands.md#revisions), for a batch that is made from the answer. The
  examples below leave it out. It has:

  | Subject | Files |
  | - | - |
  | `project` | The project file |
  | `graph` | The graph, and the graphs that its blocks instantiate |
  | `block` | The graph, and the graph of the block |
  | `params` | The variables files, and the graphs with the params |
  | `peripherals` | The hardware file |
  | `module` | The [module file](formats/descriptions.md) of the catalog, when the project loads |

  `catalog`, `chip` and `diagnostics` have none.
- The same files give the same bytes. The keys of a map are sorted.

The files are described one by one, so an error in one of them leaves the
answers about the others as they are. `computed` needs a project that loads:
every file is readable, and the references between files are right.

## project

```json
{"name": "bench_lib", "doc": "Sine generator and low-pass.",
 "catalog": {"path": "catalog", "deployment": "nucleo-f746zg", "target": "stm32f746xg", "format": "0.1",
             "firmware": {"commit": "82c84b5895c389c1e0c59c3bacf104f50ae45e21", "build-id": "1b477265ed75637bcef5fc917911a7baf21b9d98"}},
 "top": "system.nfgraph", "hardware": "bench.nfhw", "variables": ["variables.nfvars"],
 "library": [{"name": "wave", "path": "lib/nf-wave", "version": "0.1", "found": "0.1.0", "doc": "Signal generators and filters.",
              "graph": [{"name": "wave/lowpass1", "path": "lib/nf-wave/lowpass1.nfgraph"}]}],
 "output": {"dir": "/ext/nf"},
 "ai": {"default": "read", "level": [{"path": "system.nfgraph", "access": "edit"}],
        "file": {"bench-lib.nfproj": "read", "lib/nf-wave/wave.nflib": "read", "system.nfgraph": "edit"}},
 "file": {"bench-lib.nfproj": "edit", "lib/nf-wave/wave.nflib": "read", "system.nfgraph": "edit"}}
```

| Field | Value |
| - | - |
| `catalog` | `path` is the directory. The others come from the [index](formats/nfcat.md) of the catalog, and are left out when it is not known. `firmware` is the build, with `commit` and `build-id` as the firmware reports them |
| `top` | Path of the top graph |
| `variables` | Paths in the order in which the files apply |
| `library` | `version` is the lowest accepted one, `found` the one that the library has. `graph` has the names that a block of the project gives as `graph`. `found`, `doc` and `graph` are left out when the library is not known |
| `graph` | Graphs of the project beside the top graph, each with `name` and `path` |
| `output` | `dir` on the device, and each `stage` with `name` and `include`, the blocks that it names |
| `ai` | The [`ai` node](formats/nfproj.md#ai-access): `default`, each `level` with `path` and `access`, and each `lock` with `path` and `sha256`. `file` has what a command of an AI client can do with each file, by the levels, the locks and the libraries, without the limit by the consent of the user: `read` or `edit`. It has `read` for every file when a path of the node cannot be resolved. Without `ai`, the level of every file is `read` |
| `file` | Files of the project without those of the catalog. `edit`: a command can change the file; `read`: it cannot, as for each file of a library. For an AI client, `ai` and the consent of the user limit it |

A block of the top graph belongs to the `stage` that includes it, else to the first
one. Without `stage`, every block belongs to one stage with the name of the project.

Without a readable project file, the answer has only `file` and `revision`.

## graph

```json
{"in": "lib/nf-wave/lowpass1.nfgraph", "doc": "First-order low-pass.",
 "schedule": [{"name": "loop"}],
 "param": [{"name": "gain", "type": "float", "quantity": "1/time", "default": 10.0, "min": 0.0, "max": 500.0}],
 "inport": [{"name": "in", "quantity": "x", "at": [0, 60]}],
 "outport": [{"name": "out", "from": "int.out", "at": [620, 60]}],
 "block": [
   {"name": "err", "module": "sub_f", "at": [100, 50], "arg": {"schedule": "loop"},
    "input": {"neg": {"from": "int.out", "side": "bottom", "via": [[580, 70], [580, 130], [120, 130]]}, "pos": {"from": "in"}}},
   {"name": "int", "module": "int_f", "at": [420, 50], "arg": {"schedule": "loop"}, "input": {"in": {"from": "rate.out"}}},
   {"name": "rate", "module": "mul_f", "at": [260, 50], "arg": {"schedule": "loop"},
    "input": {"a": {"from": "err.out"}, "b": {"param": "gain"}}}],
 "interface": {"module": {
   "int_f": {"arg": ["schedule"], "input": ["in"], "output": ["out"]},
   "mul_f": {"arg": ["schedule"], "input": ["a", "b"], "output": ["out"]},
   "sub_f": {"arg": ["schedule"], "input": ["pos", "neg"], "output": ["out"]}}},
 "default_size": {"err": [40, 40], "int": [60, 40], "rate": [80, 40]},
 "computed": [
   {"name": "lp", "schedule": {"loop": "fast"}, "param": {"gain": "lp/gain"},
    "rate": {"fast": 1000},
    "place": {"fast": {"err": 1, "int": 3, "rate": 2}},
    "delay": ["err.neg"],
    "transition": {"err.pos": {"from": "slow", "to": "fast"}},
    "quantity": {"err.neg": "1", "err.pos": "1", "int.in": "1/time", "rate.a": "1", "rate.b": "1/time"},
    "range": {"err.pos": "-200 to 200", "rate.b": "0 to 500"}}]}
```

- `block` has the fields of [`add_block`](commands.md#blocks): `orient`, `size`,
  `doc`, `show` and `output` only where the file has them. `show` has the names whose
  values the block [shows](formats/nfgraph.md#shown-values), in the order of the file.
- An outport without a [source](formats/nfgraph.md#wires) has no `from`, and an input
  without one is `{}`.
- `label` has the [labels](formats/nfgraph.md#labels) with the fields of
  [`add_label`](commands.md#labels), and `reader` the readers of their tags by label and
  tag, `{"filtered": {"t1": ["lp_err.neg", "out"]}}`: inputs as `<block>.<input>`, and
  outports by name. A label or a tag that nothing reads is not in `reader`, which is left
  out when it is empty. `from` of an input or an outport is the tag that it reads.
- `interface` lists the names that a block can use, by module and by graph
  reference: `arg` for `set_arg`, `param` for `bind_param`, `input`, `output`.
  An empty list is left out. A module or graph that is not known is left out. A
  [list of inputs](formats/descriptions.md#lists-of-inputs) has the name of its argument.
- `default_size` has the sizes of the blocks without `size`, `[width, height]`.
  They follow from the ports of the block; for an unknown module or graph, from
  the ports that the graph shows. A block with a
  [symbol](formats/nfsym.md#in-a-diagram) has the size of the symbol here, which
  can follow from the ports too, also when the file has a `size`.

`computed` has one item per instance of the graph; the top graph is one of
itself. `[]` means that no block uses the graph. A graph that is used often has a
long list; `block` gives the part of one block.

| Field | Value |
| - | - |
| `name` | Hierarchical name of the instance. The top graph has none, and no `schedule` and `param` |
| `schedule` | Schedules of the top graph by schedule port |
| `param` | Names of [`params`](#params) by param of the graph |
| `rate` | Rates in Hz of the schedules that run the instance. A rate that is not known is left out |
| `place` | Places in the [execution order](formats/nfgraph.md#execution-order) by schedule and block, counted from 1 over all graphs |
| `delay` | Inputs that read the value of the previous run |
| `transition` | Inputs that read an output of another schedule, with the schedules of the top graph |
| `quantity` | Quantities of the inputs. One that is not known is left out |
| `range` | [Ranges](formats/nfgraph.md#ranges) of the values that reach the inputs, `<min> to <max>`, with `inf` or `-inf` for one limit that is not known. One without a known limit is left out |

Without `place`, a block of the project cannot be resolved: `delay`,
`transition` and `range` are not known either. With `place`, an item without them has none.

## block

```json
{"in": "system.nfgraph",
 "block": {"name": "lp", "module": "int_f", "at": [1040, 67], "arg": {"schedule": "fast"}, "input": {"in": {"from": "lp_rate.out"}}},
 "interface": {"name": "int_f", "doc": "Integrates a float link over time.",
   "arg": [{"name": "schedule", "kind": "scheduler", "dir": "in", "doc": "Schedule that runs the integration."},
           {"name": "in", "kind": "link", "type": "float", "quantity": "x", "doc": "Value to integrate."}],
   "output": [{"name": "out", "type": "float", "quantity": "x*time", "doc": "Sum of in * period over all runs."}]},
 "reader": {"out": ["filt.in", "lp_err.neg"]},
 "default_size": [60, 40],
 "computed": [{"rate": {"fast": 1000, "slow": 100}, "place": {"fast": {"lp": 6}}, "quantity": {"lp.in": "1/time"}}]}
```

- `interface` is the answer of [`module`](#module) without `revision`, or for a block
  of a graph the fields `in`, `doc`, `schedule`, `param`, `inport` and `outport` of
  [`graph`](#graph). It is left out when the module or graph is not known.
- `reader` has the inputs, `<block>.<input>`, and the outports that read each
  output, directly or by a [label](formats/nfgraph.md#labels). An output without reader
  is left out.
- `computed` has the items of the graph, with the values of this block.

## params

```json
{"param": [
  {"name": "gen/amp", "type": "float", "quantity": "1", "default": 1.0, "min": -100.0, "max": 100.0, "doc": "Amplitude.",
   "value": 1.0, "in": "variables.nfvars"},
  {"name": "gen/offset", "type": "float", "quantity": "1", "default": 0.0, "value": 0.0}]}
```

- `name`, `value` and `in` are the fields of
  [`set_value`](commands.md#values). The list is sorted by the name. A param that an instance
  binds to one of its graph has no entry of its own.
- `unit` is there beside `quantity` for a param that has a
  [unit](formats/descriptions.md#units-of-angular-velocities), here and in
  [`graph`](#graph). All numbers stay in rad/s.
- `value` is the one that applies. `in` is the variables file that gives it;
  without `in` it is the default. `value` is left out when a variables file that
  is not known can have another one.
- `unknown` lists the instances whose graph is not known, so their params are
  missing. It is left out when there is none.
- Without a readable top graph, the answer is `{}`.

## peripherals

```json
{"in": "bench.nfhw",
 "peripheral": [{"name": "bench_tim", "instance": "tim4_ch1", "type": "pwm", "block": ["fast_src"]}],
 "board": [],
 "computed": {"resource": [{"name": "pin_d14", "peripheral": "sdcard_cs", "slot": "pin"}]}}
```

- `peripheral` has the fields of `add_peripheral`, with `slot` where the file
  assigns resources.
- `board` has the peripherals that the board sets up, each with `name`, `instance` and
  `type`, without those that the hardware file replaces.
- `type` is the type that an argument of a module accepts. `block` lists the
  blocks of the top graph that use the peripheral, among those with a known
  module.
- `peripheral` is left out when the hardware file is not known, `board` when the
  catalog is not known.
- `computed.resource` lists the pins and DMA streams in use, sorted by name, with
  the tag and the slot that have each one. `block` lists the blocks of the top
  graph that use the peripheral. It is left out for a peripheral that a module of
  an `/int` file uses. Two items with one `name` are a conflict, which the
  compiler reports: as one of the instance when both peripherals have the same
  one. Two peripherals in use with one `instance` are a conflict without a common
  resource as well. A peripheral without a block takes nothing, and neither does
  one with an error in the hardware file.

## catalog

```json
{"module": [{"name": "add_f", "doc": "Adds any number of float links on each run of a schedule."}],
 "quantity": [{"name": "angle", "symbol": "rad", "doc": "Plane angle, in radians."}],
 "peripheral": [{"name": "usb_vcp", "type": "serial", "doc": "Serial port over USB.", "instance": ["usb_vcp", "usb_vcp2"]}]}
```

A module also has `class` and `warning`, as in [`module`](#module).

`quantity` has the base quantities; a quantity of a param or a port is a product
of their powers. `instance` lists the names for `add_peripheral`.

## module

```json
{"name": "print_f", "doc": "Logs a float link on every n-th run of a schedule.",
 "arg": [
   {"name": "schedule", "kind": "scheduler", "dir": "in", "doc": "Schedule that runs the block."},
   {"name": "in", "kind": "link", "type": "float", "quantity": "x", "downsample": true, "doc": "Value to log."},
   {"name": "every", "kind": "const", "type": "int", "quantity": "1", "min": 1, "doc": "Runs per line."}]}
```

The arguments have the order and the properties of the
[module file](formats/descriptions.md). A `link` is an input of the block, for `connect`
and `bind_input`; the others are for `set_arg`. `output` lists the outputs.

`class`, such as `dangerous`, and `warning` come after `doc`. Each is left out for a
module without it. [Class and warning](formats/descriptions.md#class-and-warning) has
their meaning.

`revision` belongs to the file with the module, such as
`catalog/modules/arithmetic.nfmod`. A change of another module in the same file changes
it as well; a change of another file of the catalog does not.

| `kind` | Further fields |
| - | - |
| `peripheral` | `type` that it accepts |
| `scheduler` | `dir`: `in` for a schedule that runs the block, `out` for one that it is the source of, then with the `rate` in Hz if the module fixes it. `"any_stage": true` for a schedule that can be one of an [earlier stage](formats/descriptions.md#schedules-of-any-stage) |
| `link` | `type`: `float`, `int`, `bool`, `arming` or `heartbeat`. For a number `quantity`, `min` and `max`. `size` for a [vector](formats/descriptions.md#vectors) of floats: the number of its values, without `min` and `max`. `unit`, see below. `"downsample": true` for an input that is meant to read single samples of a faster source |
| `const` | `type`: `float`, `int` or `bool`. For a number `quantity`, `min` and `max`. `unit`, see below. `default` |
| `string` | `instance` for the [name of a block](formats/descriptions.md#names-of-blocks): the module of the block |

An `output` has the `type` with the same fields, without `downsample`.

`unit` is `Hz` or `rpm` for a `float` whose description chooses the
[unit](formats/descriptions.md#units-of-angular-velocities) in which tools show the
values. It is left out otherwise. The numbers of the answer are in rad/s in both cases.

`"optional": true` marks an argument that can be left out. A `const` can be left
out with `default` as well. [Rates](formats/descriptions.md#rates) has the meaning of
`rate` and `downsample`.

`"list": 0` or `"list": 1` marks a [list of inputs](formats/descriptions.md#lists-of-inputs)
and is their least number. For an input of the list, `connect` and `bind_input` take any
name that no other argument has.

## chip

With `INSTANCE`, one peripheral instance:

```json
{"instance": "spi1", "peripheral": "spi", "type": "spi",
 "slot": [{"name": "pin_sck", "doc": "Clock pin.", "resource": ["pin_a05", "pin_b03"]}]}
```

`slot` has the slots of `add_peripheral` with the resources that each one
accepts. `pin_none` and `dma_none` stand for a slot that is left out.

Without `INSTANCE`, the pins and DMA streams of the chip:

```json
{"target": "stm32f746xg",
 "pin": [{"name": "pin_a00", "slot": {"gpio_a00": ["pin"], "tim2_ch1": ["pin"], "tim5_ch1": ["pin"], "uart4": ["pin_tx"]}}],
 "dma": [{"name": "dma_1_0", "slot": {"spi3": ["dma_rx"], "tim4_ch1": ["dma"], "uart8": ["dma_tx"]}}]}
```

- `slot` has the slots that accept the resource, by the `instance` for `add_peripheral`.
- `target` is the name of the chip. A resource that no peripheral takes is left out.
- The answer describes the chip and not the project. The resources in use are those in
  `computed.resource` of [`peripherals`](#peripherals).

## diagnostics

```json
{"diagnostic": [
  {"path": "system.nfgraph", "line": 70, "column": 5, "severity": "info", "code": "feedback info",
   "headline": "lp_err.neg reads lp.out of the previous run"}]}
```

The fields are those of [`nfutil check --format json`](nfutil.md#output).

## Access of AI clients

An AI client with the consent of the user gets the answers of the user, whatever the
levels of the [`ai` node](formats/nfproj.md#ai-access) are, also while the project has
errors. Only `file` of `project` differs, which has what the asking client can change.
Without consent, each query is an error.

## Errors

| Error | Condition |
| - | - |
| `[query error]: Unknown <kind> <name>` | `<kind>` is `graph`, `block`, `module` or `instance` |
| `[project error]: Unknown top graph` | `graph` without name, and the project file is not known |
| `[project error]: Unknown catalog` | The catalog cannot be read |
| `[project error]: Cannot read <path>, file with errors` | The graph has an error of its text or its nodes |
| `[access error]: Cannot access project, access off` | An AI client without the consent of the user |
