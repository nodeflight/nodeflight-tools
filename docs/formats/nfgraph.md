# Graph, `.nfgraph`

One diagram: interface, blocks, wires and layout. The top graph of a project
is the hardware patch; every other graph is a control loop. Both levels have
one format. Types, paths and the canonical form: [Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-graph` | file | none | 1 | | Format node |
| `doc` | file | text | 0..1 | | Description |
| `schedule` | file | name | 0..n | file | Schedule of the hardware patch, or schedule port of a control loop |
| `param` | file | name | 0..n | file | Param: a tunable value |
| `inport` | file | name | 0..n | file | Input of a control loop |
| `outport` | file | name | 0..n | file | Output of a control loop |
| `label` | file | name | 0..n | sorted | Name for the source of several wires, see [Labels](#labels) |
| `block` | file | name | 0..n | sorted | Instance of a module or of a graph |
| `note` | file | text | 0..n | file | Text in the diagram |
| `doc` | `schedule`, `param` | text | 0..1 | | Description |
| `at` | `inport`, `outport`, `note` | int, int | 1 | | Position, x and y |
| `doc` | `inport`, `outport` | text | 0..1 | | Description |
| `at` | `label` | int, int | 1 | | Position, x and y |
| `doc` | `label` | text | 0..1 | | Description |
| `via` | `label` | int, int | 0..n | file | One bend of the wire to the label, x and y |
| `tag` | `label` | name | 0..n | file | Place where wires leave the label |
| `at` | `tag` | int, int | 1 | | Position, x and y |
| `at` | `block` | int, int | 1 | | Position, x and y |
| `size` | `block` | int, int | 0..1 | | Width and height, each at least 1 |
| `doc` | `block` | text | 0..1 | | Description |
| `arg` | `block` | none | 0..1 | | Arguments other than wires |
| `show` | `block` | name... | 0..1 | file | Arguments or params whose values the block shows |
| `param` | `block` | name | 0..n | file | Binding of a param of the instantiated graph |
| `input` | `block` | name | 0..n | file | Source of one input |
| `via` | `input` | int, int | 0..n | file | One bend of the wire, x and y |
| `output` | `block` | name | 0..n | file | Side of the port of one output |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-graph` | `version` | int | yes | `1` |
| `schedule` | `priority` | int, 0 to 7 | by level | Priority of a schedule; a schedule port has none |
| `param` | `type` | keyword `float`, `int` or `bool` | yes | Type of the value |
| `param` | `quantity` | quantity | by type | Quantity; none for `bool` |
| `param` | `unit` | string `"Hz"` or `"rpm"` | no | [Unit](descriptions.md#units-of-angular-velocities) in which tools show and read the values; only for `type=float` with the quantity `angle/time` |
| `param` | `default` | `type` | yes | Value without a `.nfvars` file |
| `param` | `min` | `type` | no | Lower limit, inclusive; none for `bool` |
| `param` | `max` | `type` | no | Upper limit, inclusive; none for `bool` |
| `inport` | `quantity` | quantity | no | Quantity of a `float` or `int` input |
| `outport` | `from` | wire reference | no | Block output, inport or tag of a label that drives the outport |
| `label` | `from` | wire reference | no | Block output or inport that drives the label |
| `at` of `label`, `tag` | `orient` | keyword `right`, `left`, `up` or `down` | default `right` | Direction of the signal flow |
| `block` | `module` | name | one of the two | Module type of the catalog |
| `block` | `graph` | graph reference | one of the two | Graph to instantiate |
| `at` of `block` | `orient` | keyword `right`, `left`, `up` or `down` | default `right` | Direction of the signal flow through the block |
| `arg` | `<argument>` | see [Arguments](#arguments) | see [Arguments](#arguments) | Value of the argument of that name |
| `param` of `block` | `from` | name | yes | Param of this graph |
| `input` | `from` | wire reference | at most one of the two | Wire from a block output, an inport or a tag of a label |
| `input` | `param` | name | at most one of the two | Value of a param of this graph |
| `input` | `side` | keyword `left`, `right`, `top` or `bottom` | default `left` | Side of the port; only with `from` |
| `output` | `side` | keyword `left`, `right`, `top` or `bottom` | default `right` | Side of the port |

Groups of the canonical form: `nodeflight-graph`, top-level `doc`; `schedule`
with `priority`; `schedule` without `priority`, `param`, `inport`, `outport`;
`label`; `block`; `note`.

## Rules

### Levels

| Level | Never holds |
| - | - |
| Hardware patch | `inport`, `outport`, `schedule` without `priority` |
| Control loop | Hardware blocks, sources of schedules, `schedule` with `priority` |

A hardware block is a block of a module with an argument of
`kind=peripheral`. The source of a schedule is a block of a module with an
argument of `kind=scheduler dir=out`. Everything else is valid on both levels;
the hardware patch may hold primitives and params.

### Interface

- The interface of a graph is its `schedule` ports, `param`, `inport` and
  `outport` nodes. The order of a kind is the order of its ports on the block
  of an instance.
- An inport has the structural type of the inputs that read it, which are of
  one type. An outport has type and quantity of the output or the inport that
  drives it.
- An inport without `quantity` has the one that its wires give it.
- A quantity may contain quantity variables, such as `x`. A quantity variable
  has one value in the interface and the params of one instance.

### Params

- `min` and `max` are both given or both left out, `min` is at most `max`, and
  `default` is within them. Without them the range is the one of the type.
- A `float` param takes integers as values. Comparisons use binary32 values.
- `default`, `min` and `max` are in the unit of the quantity, whatever the `unit`:
  `param cutoff type=float quantity="angle/time" unit="Hz" default=628.31854` has the
  default 100 Hz. A param and its readers can have different units.
- The integer `-2147483648` has no spelling in a netlist. Values, defaults and
  limits of params and `const` arguments start at `-2147483647`.
- Every param of an instance is a param of the project, with the hierarchical
  name `<instance>/<param>`, unless the block binds it.
- `param <name> from=<param>` in a block binds the param of the instance to a
  param of the graph that holds the block. Type and quantity are equal, and
  the range of the outer param is within the one of the inner param. Default
  and range of the outer param apply.

### Arguments

`arg` has one property per argument, by the name in the module description:

| Argument of the module | Property value |
| - | - |
| `kind=scheduler` | Name of a schedule of this graph |
| `kind=peripheral` | Tag of a [peripheral](nfhw.md) |
| `kind=const` | Value of the type and within the range of the argument. A `float` takes integers |
| `kind=string` | String of printable ASCII without `"`, other than `-`: the others have no spelling in a netlist |
| `kind=string` with [`instance`](descriptions.md#names-of-blocks) | Name of a block of this graph with the module of the mark, such as a recorder |
| `kind=link` | None: an `input` node |

- On an instance of a graph, `arg` has one property per schedule port, with
  the name of a schedule of the graph that holds the block.
- A left-out argument is `-` in the netlist when the module description has
  `optional=#true`, and its `default` when it has one. Every other argument
  is required, and so are all schedule ports.
- Properties of `arg`, and `param`, `input` and `output` nodes keep the order
  of the file. A tool that adds one inserts it at its place in the order of the
  module description or of the interface.

### Wires

- A wire is stored on the input that it feeds. `<name>` of `input` is an
  argument of `kind=link` of the module, or an inport of the instantiated
  graph.
- A link argument without `input` node is left out: valid with
  `optional=#true` only. Every inport of an instance has an `input` node.
- An `input` node without `from` and `param` and an `outport` without `from` have no
  source, for example because the block that they read is removed. The file is valid to
  read and to write, and each of them is one error of a build. An optional input and an
  input of a list are no exception: only without the `input` node are they left out.
- A reader of an outport without a source gives no error of its own, in any graph.
- For a [list](descriptions.md#lists-of-inputs), every `input` whose name is no other
  argument of the module is one input of the list. The order of the nodes is that of the
  words in the netlist and of the ports in the diagram. Tools add an input after the
  present ones, by default with the first free name of `a` to `z`, `aa`, `ab` and so on.
- An input of an instance may read a param. The inputs that read the inport
  then read the param.
- A wire that passes instances only, from outport to inport, ends at an output
  or a param: it does not return to itself.
- Both ends of a wire have the same structural type: `float`, `int`, `bool`,
  [`arming`](descriptions.md#type-arming) or
  [`heartbeat`](descriptions.md#type-heartbeat). No param and no value has one of the
  last two, so an input of these types takes a wire from an output of the type,
  directly or through inports and outports.
- The [size](descriptions.md#vectors) of a vector is part of its type: an input of
  4 floats takes a wire from an output of 4 floats only. Inports and outports have no
  size in the file; it follows from the ends of their wires.
- A vector does not leave its schedule: the block that reads it and the block that
  writes it run on the same schedule of the top graph, also through instances. A
  schedule can interrupt another one between two values, and the reader would get
  values of two runs. The firmware does not check this rule, so a netlist that is
  written by hand can break it. A feedback on one schedule is valid.
- Quantities agree: each instance of a module and of a graph has its own
  quantity variables, and one assignment of quantities to all quantity
  variables of the project makes the two ends of every wire equal, as
  products of powers of quantities with integer exponents. An input that reads
  a param, and the binding of a param, count as wires. The wires in an instance
  are added before those of the graph that holds it, so an error of a graph
  is in its own file. Those of one graph are added by the name of the reading
  block; for a module in the order of its arguments, for an instance first
  the bindings, then the inputs, both in the order of the interface. The first
  wire that leaves no assignment is the error.
- An output with a [free quantity](descriptions.md#free-quantities) has the one
  of the inputs that it feeds. Inputs of different quantities are an error at
  the second wire. The quantity stays open when it feeds only inputs of any
  quantity, which is valid.
- A graph without an instance is checked by itself. For a graph of a library
  that the project does not use, the rules that need the catalog are left out.

### Labels

A label names a source, so that wires to distant readers need no line across the
diagram. A `tag` is a place of the diagram where such wires start again.

```kdl
label armed from="gate.out" {
    at 300 100
    doc "Permit of all motors."
    tag front {
        at 600 40
    }
    tag rear {
        at 600 400 orient=left
    }
}
block motor_1 module=motor {
    at 700 40
    arg schedule=fast
    input armed from="armed.front"
}
```

- An input or an outport reads a label by the reference `"<label>.<tag>"`. A label
  without tags has no reader. A tag has any number of readers.
- The compiler replaces each wire from a tag by the wire from the source of the label,
  before every other rule. Execution order, feedback, stages, rate transitions, types,
  quantities and the netlist are those of the direct wires.
- An error of such a wire is at the `from` of the reader and names the source of the
  label. An error of the label itself is at the label, once.
- `from` of a label is a block output or an inport, not a tag: a label feeds no label.
- A source has at most one label in a graph: the label is the name of its signal. A second
  label with the same `from` is an error.
- `via` nodes are valid only with `from`.
- A label may have no `from` as long as nothing reads it. Its readers give no error of
  their own.
- A label that nothing reads is no reader of its source. An inport that only feeds
  such a label counts as unread.
- A label belongs to one graph file. Its name and those of its tags have no meaning in
  other graphs, in instances of the graph, in `.nfvars` files and in scenarios.
- Labels and blocks share their names: no label has the name of a block. The tags of
  one label have different names.
- Schedules, params, inports and outports have names of their own. A reference
  without a dot is an inport, one with a dot a block output or a tag, so a label may
  have the name of an inport.
- A label has no `param`: a param is read by its name anywhere in the graph.

### Computed values

These values are never stored in a file: execution order, the wire that takes
the delay of a feedback, rate transitions, rates of schedules, quantities and
[ranges](#ranges) of wires, and types of ports.

### Layout

- Coordinates and sizes are integers in diagram units, one pixel at 100 %
  zoom; x grows to the right, y downwards. `at` is the top left corner.
- Every output has a port, and so has every link argument and inport, wired or
  not. An input that reads a param has none.
- `side` is the side of the port on a block with `orient=right`. The other
  orientations turn it:

  | `side` | `right` | `left` | `down` | `up` |
  | - | - | - | - | - |
  | `left` | left | right | top | bottom |
  | `right` | right | left | bottom | top |
  | `top` | top | top | left | left |
  | `bottom` | bottom | bottom | right | right |

- An input without a wire has no `side` in the file. Its port is on the left, or on
  the side that the [symbol](nfsym.md#in-a-diagram) of the module gives.
- Port i of k on a side of length l is at i*l/(k+1), rounded down, from the
  top or left: first the inputs, then the outputs, both in the order of the
  description.
- `size` is given only when the user set it. The default width for
  `orient=right` and `left` is 20*(n+1), at least 120, where n is the larger
  number of ports of the top and the bottom side. The default height is
  20*(n+1), at least 40, with n of the left and the right side. For `up` and
  `down`, width and height are swapped. Inports and outports are 30 by 20.
- A block of a module with a [symbol](nfsym.md#in-a-diagram) has the size of the
  symbol, whose height can [follow from the ports](nfsym.md#stretched-symbols). A `size`
  in the file has no meaning then, which `[symbol info]` reports, and the next edit of
  the block removes it.
- `show` lists what the block [shows](#shown-values) with its value. It takes at least
  one name; a block that shows nothing has no `show` node.
- `<name>` of `output` is an output of the module, or an outport of the
  instantiated graph. The canonical form leaves out an `output` node on the
  default side, unless a comment belongs to it. Such a node has no meaning,
  and its name is not checked.
- `at` of a label is the end of the wire to it, and `at` of a tag the start of the
  wires from it. With `orient=right` the wire enters the label from the left and leaves
  the tag to the right.
- Labels and tags are flags with the name of the label inside: a rectangle whose end in
  the direction of the signal is a point. `at` is the middle of the straight end of a
  label, and the tip of a tag. The size is never in the file:

  | Size with `orient=right` | Units |
  | - | - |
  | Width, for a name of n characters | 6.5*n + 7, rounded up to a multiple of 10 |
  | Height | 12 |
  | Part of the width that the point takes | 6 |

  A name of 1 character gives a width of 20, 5 give 40, 12 give 90, 30 give 210 and 64
  give 430. For `up` and `down`, width and height are swapped, and the name reads from
  bottom to top. For `left`, it reads from left to right as for `right`.
- `via` nodes are in the order from the source to the input or the label, and valid only
  with `from`. Those of an input that reads a tag start at the tag. The router connects
  them with horizontal and vertical segments. A wire without `via` is routed
  automatically.
- Layout and `note` nodes do not change the netlist.

### Shown values

| Block | Names of `show` |
| - | - |
| Module | Every argument except those of `kind=scheduler`, which the drawing marks by a stripe or a dot |
| Instance | Every inport and every param. A name of both stands for the param |

The block has one line per name, `<name> = <value> <unit>`, below its name and its
module or graph. A block with a symbol has the lines below its name.

| Shown | Line |
| - | - |
| Argument in the file | `<argument> = <value> <unit>` |
| Argument left out | As above with the default, in a weaker color; `none` without a default |
| Input that reads a param | `<input> = <param> = <value> <unit>` |
| Input with a wire, or without a source | No line |
| Param of an instance with a binding | `<param> = <outer> = <value> <unit>` |
| Param of an instance without a binding | `<param> = <value> <unit>` with the value of the `.nfvars` files; without one the default, in a weaker color |

- An input that reads a param and a binding have the line `<input> = <param>` without
  `show` as well.
- The value of a param depends on the instance that holds the block. A graph that is
  drawn by itself shows the value that all its instances have, `several values` when
  they differ, and the default when the project has no instance of it. The
  [editor](../nfgui.md#shown-values) shows those of the instance that the user entered.
- The unit is the symbol that `units.nfunits` gives the quantity. A string, a bool, a
  peripheral and a quantity with a variable such as `x` have none.
- An argument or a param with a [`unit`](descriptions.md#units-of-angular-velocities) has
  its value in this unit: `f_max = 100 Hz` for the value `628.31854`. The value of a param
  has the unit of the declaration of this param, not the one of the input that reads it.
- The lines are in the order of the module description; for an instance, inports come
  before params, both in the order of the graph. The order in the file has no meaning.
  An edit of the list writes the names in this order, and after them those that the
  module or graph does not have.
- A name stays when the input gets a wire, and counts again when the wire is gone.
- Lines without space in the block stand beside it. They do not change its size.

## Compiled lines

`nfbuild` flattens the instances of the top graph. [Output](nfproj.md#output)
places the lines in files.

### Lines

| Item | Line |
| - | - |
| `schedule` of the top graph | `sch <name> <priority>` |
| Param, not bound | `var <name> <type> <value> [<min> <max>]` |
| Block of a module | `mod <name> <module> <argument>...` |

Names are hierarchical names. The arguments of a `mod` line are in the order
of the module description. A wire is written as `<block>.<output>`, where
wires through inports and outports are followed to the output or the param
that drives them; a param is written as `@<name>`, and a bound param by the name
of the one that it is bound to. Instances, inports, outports and labels give no
line.

### Annotations

Annotations are comments directly above a line, words separated by one space:

| Annotation | Above |
| - | - |
| `#@ origin <file> block=<block> [instance=<instance>]` | `mod` |
| `#@ origin <file> param=<param> [instance=<instance>]` | `var` |
| `#@ origin <file> peripheral=<tag>` | `per` |
| `#@ feedback <input> <output>` | `mod`, per input that takes a delay |
| `#@ rate <input> <output> <schedule> <rate> <schedule> <rate>` | `mod`, per rate transition |

- `<block>` and `<param>` are names in `<file>`. `<instance>` is the
  hierarchical name of the instance that contains the item; left out for the
  top graph.
- `<file>` is the project path of a file of the project. For a file of a
  library it is the last component of the library path, then the path in the
  library: `nf-wave/sine_gen.nfgraph` for the library at `lib/nf-wave`.
- `<output>` is the output as on the `mod` line. `rate` gives the schedule of
  the producer and its rate, then those of the consumer; an unknown rate is
  `-`.
- `origin` comes first, then `feedback`, then `rate`, each kind in the order
  of the arguments.
- An annotation or a comment that exceeds a limit of the loader, 509 bytes or
  32 words, is left out.

### Schedules and rates

- Every schedule has one source.
- The rate of a schedule, in Hz, is the [`rate`](descriptions.md#rates) of the
  argument of its source that names it. Without a `rate`, it is the value of the
  `kind=const` argument with `quantity="1/time"` of the source. With no such argument,
  a `sch_decim` has the rate of its `schedule_in` divided by `decimation_factor`, through
  any number of `sch_decim`. Otherwise the rate is unknown, also with several such arguments.
- A block is run by the schedule of its first argument of `kind=scheduler
  dir=in` that is not left out. The outputs of a block without one belong to the schedule that it
  is the source of; without that, to none.
- A rate transition is a wire whose output belongs to another schedule than
  the one that runs the reading block. An output that belongs to none makes
  no transition, and neither does a block that no schedule runs.
- The schedules of a stage are written in this order: repeatedly the first
  one left, in the order of the top graph, that has no wire in this stage
  from the blocks of another one left; if every one has, the first one left.

### Execution order

The blocks of one stage that one schedule runs form a group. The
blocks of a group that are the source of another schedule come last, sorted by
name. The compiler places the others one by one; an input waits while the
block that drives it is one of them and not placed:

1. Of the blocks without waiting input, take one whose module has outputs
   before one whose module has none, then the lowest name.
2. If every block left has a waiting input, one input stops
   waiting: of the waiting inputs whose wire is part of a loop of
   blocks left and wires of waiting inputs, the one whose driving block is furthest from the sources;
   among equals, the one with the lowest block name, then the first in the
   order of the arguments. Continue with step 1.

An input that is driven by a block placed after its own, or by its own block,
takes the delay of one run; the others read the value of the same run.

A block that no schedule runs has no place in this order. If it
[names another block](#arguments), its line comes after all groups of the stage, else before
them, so the named block always comes first.

The lines that name a block have the order of their block names. The channels in the file of a
recorder have this order as well, so a rename can change it: a reader takes a channel by its
name.

The distance of a block from the sources is the least number of wires from
any block that reads no output, over the blocks of all stages and schedules. It
counts the wires of the netlist, so instances, inports, outports and labels add
nothing. A block that no such block reaches is furthest.

### Recorders

A recorder writes samples of 8 bytes and 4 bytes for each value to a disk. The compiler reports
what that takes, as a `[recorder info]` at each recorder, and one for all of them from two
recorders on, when all record at once:

| Number | Meaning |
| - | - |
| Values | Blocks that name the recorder |
| Rate | Rate of its schedule divided by its `decimation`. For a sensor, the nominal rate |
| Speed | Bytes of a sample × rate, in kB/s of 1000 bytes |
| Pause | About the longest time for which the disk can be busy without a lost sample: buffer / speed. Of all recorders, the shortest |
| Memory | Buffer, 12 bytes for each of its `channels` and about 20 KB for its task, in KB of 1024 bytes |

- With a rate that is not known, the recorder has no speed, and the speed of all is a least one.
- A recorder without a value never records. It has no speed and adds its memory only. A project
  with one has an [error](#errors), and the editor shows the recorder all the same.
- The compiler does not know the disk, so a speed that the disk cannot take is no error.
- A catalog without [names of blocks](descriptions.md#names-of-blocks) gives no such info.

### Heartbeats

When a schedule stops, its outputs keep their last values, and a block of another
schedule reads them on. The compiler reports where that can happen, so that the
integrator can judge it:

- Two schedules, of which one reads outputs of the other one, give one
  `[heartbeat info]`, at the first input. It is absent with a monitor on the reading
  schedule whose heartbeat comes from the other one. A module that runs on both
  schedules, as `sch_monitor` of older firmware, counts as a monitor.
- Permits do not count, as they end by themselves. Neither do the reads of a schedule
  that triggers the other one, such as through `sch_decim`: that one stops only with it.
- When the other schedule triggers the reading one, the info says `stops with`. Both
  stop together, so no monitor on the reading schedule can report it.
- A monitor on the schedule of its source, or on one that this schedule triggers, never
  reports a stop. It gives a `[heartbeat warning]`. The project still compiles.

The compiler does not judge whether the output of a monitor is used.

### Ranges

The compiler calculates which values each wire can have, and compares them with the `min`
and `max` of the input that reads it:

- It starts from the `min` and `max` of the params and of the outputs, and follows the
  arithmetic of `add_f`, `sub_f`, `neg_f`, `mul_f`, `div_f`, `min_f`, `max_f`, `clamp_f`,
  `map_f`, `select_f`, `hold_f`, `hold_i`, `int_limit_f` and `int_wrap_f`. An output of any
  other module has the range of its description. So does one of a filter: its output can
  exceed its input.
- Inputs that depend on the same output of a run are related: `a - 0.5 * a` is never below 0
  for an `a` from 0. Each read of a param counts with its whole range, since a param
  can change between two reads. So does each read of an output of another schedule or of the
  previous run, and such an output can also be 0, its value before the first run.
- A value that can exceed a limit of its input gives a `[range warning]`. The range
  can be wider than the values that occur, so a warning is no proof of an error.
- A value without a known limit, where the input has one, gives a `[range info]`.
- No message is no proof either: the ranges do not cover a NaN, and not the overflow of a
  `float`.

A narrower range of a param that the warning names removes the warning, and so does a
`clamp_f` or a `map_f` before the input.

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[schema error]: Expected one of module, graph` | E | `block` has none or both |
| `[schema error]: Expected at most one of from, param` | E | `input` has both |
| `[schema error]: Unexpected side on input <input>` | E | `side` without `from`, also with the default value |
| `[schema error]: Unexpected via on input <input>` | E | `via` without `from` |
| `[schema error]: Unexpected via on label <label>` | E | As above, for a `label` node |
| `[schema error]: Unexpected param on block <block>` | E | `param` in a block without `graph` |
| `[schema error]: Unexpected <property> on bool parameter <param>` | E | `quantity`, `unit`, `min` or `max` on `type=bool` |
| `[schema error]: Unexpected unit on int parameter <param>` | E | `unit` on `type=int` |
| `[schema error]: Unexpected unit beside quantity <quantity> on param <param>, expected angle/time` | E | The quantity has no choice of units, or has a variable; at `unit` |
| `[schema error]: Expected both min and max` | E | `param` has one of them |
| `[graph error]: Invalid <node> <name> in hardware patch` | E | `inport`, `outport`, or `schedule` without `priority`, in the top graph |
| `[graph error]: Invalid hardware block <block> in control loop` | E | A block with a peripheral argument below the top graph; at the name of the block |
| `[graph error]: Invalid schedule source <block> in control loop` | E | A source of a schedule below the top graph; as above |
| `[graph error]: Invalid priority of schedule <schedule> in control loop` | E | `priority` below the top graph |
| `[graph error]: Recursive graph <reference>` | E | The graph contains itself, directly or not; at the `graph` that closes the loop, once per loop |
| `[graph error]: Recursive wire <reference>` | E | A wire through instances only returns to itself; at the `from` of the first input of the loop, by the name of the block |
| `[graph error]: Expected at most 10000 blocks, found <n>` | E | Blocks and instances of a graph with those of its instances; at the format node |
| `[graph error]: Missing source of schedule <schedule>` | E | No block of the top graph is its source |
| `[graph error]: Duplicate source of schedule <schedule>, also <block>` | E | At the `arg` of the later block |
| `[graph error]: Schedule <schedule> follows itself` | E | Its `sch_decim` counts its own runs, directly or through others, so it would never run. Once per circle, at its first schedule |
| `[graph error]: Missing block for <module> <block>, expected <module>, <module>` | E | No block of the graph names the block, which then does nothing, such as a recorder without values; at the name of the block. The list has the modules that can name it. Not reported for a graph with an unknown module or graph, which may be the missing one |
| `[graph error]: Missing source of outport <outport>` | E | The `outport` has no `from`; at its name. Once per graph file |
| `[graph error]: Missing source of input <input> of <block>` | E | The `input` node has neither `from` nor `param`; as above |
| `[graph error]: Missing source of label <label>` | E | The label has no `from`, and an input or an outport reads it; at the name of the label |
| `[graph error]: Invalid source <reference> of label <label>, names label` | E | `from` of a label names a label; at `from` |
| `[graph error]: Duplicate label <label> of <source>, has label <other>` | E | An earlier label of the file has the same `from`; at the name of each later label |
| `[reference error]: Unknown module <module>` | E | Not in the catalog |
| `[reference error]: Unknown graph <reference>` | E | Not in the project, the library, or the libraries that the library lists |
| `[reference error]: Unknown source <reference>` | E | No block with that output, no label with that tag, or no inport of that name. For the source of a label, at its `from` only |
| `[reference error]: Unknown parameter <param>` | E | `param` or `from` names no param of this graph, or a binding no param of the instance |
| `[reference error]: Unknown schedule <schedule>` | E | The graph has no such schedule |
| `[reference error]: Unknown block <block>` | E | An argument that names a block: the graph has no such block. A block of another graph does not count |
| `[reference error]: Unknown peripheral <tag>` | E | Neither in the hardware file nor in the defaults of the board |
| `[reference error]: Unknown quantity <quantity>` | E | The `quantity` of a param or an inport names none of `units.nfunits` |
| `[reference error]: Unknown argument <argument> of <block>` | E | Property of `arg`; also for an argument of `kind=link`. |
| `[reference error]: Unknown input <input> of <block>` | E | As above, for an `input` node |
| `[reference error]: Unknown output <output> of <block>` | E | As above, for an `output` node with another side than the default |
| `[argument error]: Missing argument <argument> of <block>` | E | A required argument or schedule port is left out; at the `block` node. Not reported for a block with an unknown argument or input, which may be the missing one |
| `[argument error]: Missing input <input> of <block>` | E | A required link argument or an inport has no `input` node, or a list with `list=1` has no input; as above |
| `[argument error]: Invalid string <value> for <argument>` | E | The string has no spelling in a netlist |
| `[type error]: Expected <type> for <name>, found <value>` | E | A value of `arg`, or a value of a param, has another type. `<type>` is `name` for a schedule or a peripheral |
| `[type error]: Expected <type> for <input>, found <type> of <source>` | E | The ends of a wire, or a param and its input or binding, differ; at `from` or `param`. An inport has the type of its first reader, by the name of the block |
| `[schedule error]: Invalid vector between schedules, <block>.<input> on <schedule> reads <output> on <schedule>` | E | A [vector](descriptions.md#vectors) goes to a block of another schedule; at the `input` of the block that reads it, once per instance |
| `[type error]: Expected arming for <input>, found bool of <source>, expected arming_gate between` | E | As above. The module `arming_gate` makes a permit from bools |
| `[type error]: Expected bool for <input>, found arming of <source>, expected arming_to_bool between` | E | As above. The module `arming_to_bool` gives the state of a permit |
| `[type error]: Expected heartbeat for <input>, found bool of <source>, expected heartbeat_source_gated between` | E | As above. From a `heartbeat` to a `bool`, it is `heartbeat_monitor` |
| `[type error]: Expected <module> for <argument>, found <module> of <block>` | E | The argument names a block of another module, or an instance, for which `<module>` is `graph` |
| `[type error]: Expected peripheral type <type> for <argument>, found <type> of <tag>` | E | The peripheral has another interface type |
| `[quantity error]: Expected <quantity> for <input>, found <quantity> of <source>` | E | The quantities differ; at `from` or `param`. For an end whose declaration has quantity variables, and for an inport without `quantity`, `<quantity>` is the one that the wires before give. When these leave a variable open, or the quantity has more than 64 factors, the declaration is written with its variables |
| `[quantity error]: Expected <quantity> for <input>, given by <block>.<input>, found <quantity> of <source>, given by <block>.<input>` | E | As above. After an end whose declaration has one quantity variable, `<block>.<input>` is the input that completes its quantity, in the order of the wires. Each clause is left out when the end has no variable or several ones, when the variable is open, and when a `param` of an instance completes the quantity |
| `[quantity error]: Expected <quantity> for <input>, found <quantity> of <source>, given by <block>.<input>` | E | The source is an output with a free quantity, and the wires before give it another quantity than that of the input. `<block>.<input>` is the first input of the output that has the found quantity without the output; it is left out when there is none. Both quantities are the ones that the wires before give |
| `[range error]: Invalid value <value> of <name>, range <min> to <max>` | E | A `const` argument or a `default` outside the range, or an integer without a spelling in a netlist |
| `[range error]: Invalid range <min> to <max> of <name>` | E | `min` above `max`, at `min`; or a bound param whose range is not within the inner one, at `from` of the binding, with range and name of the outer param |
| `[name error]: Duplicate <node> <name>, also <path>` | E | A schedule, param or block of the netlist has the name of a `sch`, `var` or `mod` line of an `/int` file of the catalog that the load reaches |
| `[name error]: Duplicate label <label>, also block` | E | A block has the name of the label; at the name of the label |
| `[name error]: Expected at most 64 bytes, found <n> in <name>` | E | A hierarchical name is too long; at the item that it names |
| `[rate warning]: <block>.<input> reads <output> at <rate> from <rate> without low-pass` | W | Rate transition from a higher to a lower rate, at an input without [`downsample=#true`](descriptions.md#rates) that is no heartbeat |
| `[range warning]: <block>.<input> takes <min> to <max>, <source> spans <min> to <max> by the ranges of <param> and <param>` | W | See [Ranges](#ranges); at the `input`. At most three params, then `and <n> more`; none when only ranges of descriptions count |
| `[module warning]: <block> uses <module>: <warning>` | W | The module has a [`warning`](descriptions.md#class-and-warning); at the name of the block |
| `[name error]: Duplicate show <name>` | E | `show` has a name twice; at the later one |
| `[symbol info]: Unused size of <block>, fixed by symbol of <module>` | I | The block has a [symbol](nfsym.md#in-a-diagram); at the `size` node. Once per block of a graph file, as the module warning |
| `[show info]: Unused <name> in show of <block>` | I | The module or graph has no such argument, param or inport, or it is a schedule; at the name. Once per block of a graph file, as the module warning. None for an unknown module or graph |
| `[label info]: Unused label <label>` | I | No input and no outport reads the label; at its name. Once per graph file, as the module warning |
| `[rate info]: <block>.<input> reads <output> at <rate> from <rate>` | I | Every other rate transition |
| `[range info]: <block>.<input> takes <min> to <max>, range of <source> not known` | I | See [Ranges](#ranges). `inf` stands for a limit that the input does not have |
| `[heartbeat warning]: Invalid monitor <block> of <output>, <schedule> stops with <schedule>` | W | The schedule of the source triggers the one of the monitor; at the `input`. `both on <schedule>` for the same schedule |
| `[recorder info]: Recorder <block> writes <n> values at <rate> Hz, <speed> kB/s, bridges pause of about <time> s, about <size> KB memory` | I | See [Recorders](#recorders); at the name of the block. `rate not known` in place of the rate, the speed and the pause |
| `[recorder info]: <n> recorders write <speed> kB/s, bridge pause of about <time> s, about <size> KB memory` | I | As above, at the format node of the top graph. With an unknown rate `at least <speed> kB/s, <n> of unknown rate` |
| `[heartbeat info]: <block>.<input> on <schedule> reads <output> on <schedule> without monitor, <n> inputs` | I | See [Heartbeats](#heartbeats). `<n>` is the number of inputs between the two schedules, left out for one. `, <schedule> stops with <schedule>` in place of `without monitor` when the other schedule triggers the reading one |
| `[feedback info]: <block>.<input> reads <output> of the previous run` | I | The input takes the delay |

- `<rate>` in a diagnostic is `<n> Hz` or `unknown rate`: the rate of the
  consumer, then the one of the producer.
- `<block>` and `<output>` in a rate or feedback diagnostic are hierarchical, as in the
  netlist. The position is the `input` node of the reading block in its graph
  file.
- A module warning is given once per block of a graph file, with the name of the block
  in the file, however many instances the graph has. A graph of the project
  without an instance has it as well, and so has a graph of a library that the project
  uses. A graph of a library that it does not use has none.
- Rate, range and feedback diagnostics need the execution order: a project with an
  error does not have them.
- No module description identifies a low-pass filter, so a transition from its
  output to a lower rate gives the warning as well. Only the mark `downsample` of
  the input that reads makes it an info.

## Example

`lowpass1.nfgraph`, a control loop:

```kdl
// First-order low-pass from primitives, drawn as a control loop with its feedback below
nodeflight-graph version=1
doc "First-order low-pass: out follows in with the time constant 1 / gain, by Euler steps of the nominal period of loop."

schedule loop {
    doc "Schedule that runs the filter. Its nominal period is the step."
}
param gain type=float quantity="1/time" default=10.0 min=0.0 max=500.0 {
    doc "Gain in 1/s; the cut-off frequency is gain / (2 pi) Hz. Stable below 2 / period."
}
inport in quantity="x" {
    at 0 60
    doc "Value to filter."
}
outport out from="int.out" {
    at 620 60
    doc "Filtered value; 0 before the first run."
}

block err module=sub_f {
    at 100 50
    arg schedule=loop
    input pos from="in"
    // Feedback: err reads int.out of the run before (the compiler places the delay here)
    input neg from="int.out" side=bottom {
        via 580 70
        via 580 130
        via 120 130
    }
}
block int module=int_f {
    at 420 50
    arg schedule=loop
    input in from="rate.out"
}
block rate module=mul_f {
    at 260 50
    arg schedule=loop
    input a from="err.out"
    input b param=gain
}
```

As the instance `lp` on the schedule `fast`, reading `gen.out` of a library
graph on `slow`, it gives:

```
#@ origin nf-wave/lowpass1.nfgraph block=err instance=lp
#@ feedback neg lp/int.out
#@ rate pos gen/add.out slow 100 fast 1000
mod lp/err sub_f fast gen/add.out lp/int.out
#@ origin nf-wave/lowpass1.nfgraph block=rate instance=lp
mod lp/rate mul_f fast lp/err.out @lp/gain
#@ origin nf-wave/lowpass1.nfgraph block=int instance=lp
mod lp/int int_f fast lp/rate.out
```
