# Edit commands

An edit command changes the files of an open project. The crate `nf-app`
applies the commands; this file defines their JSON form.
[`nfutil edit`](nfutil.md#edit) applies a batch from a file or from stdin,
[`nfmcp`](nfmcp.md) one from an AI client.
[Queries](queries.md) describe a project with the same names.

## Batches

A batch is a JSON array of commands:

```json
[
    {"op": "add_block", "in": "system.nfgraph", "name": "half", "module": "mul_f", "at": [880, 200], "arg": {"schedule": "fast"}},
    {"op": "connect", "in": "system.nfgraph", "block": "half", "input": "a", "from": "lp.out"}
]
```

- Every command of a batch applies, or none does. The error of a batch with several
  commands names the index of the one at fault, counted from 0.
- The commands apply in their order. Wires and params are checked at the end of
  the batch, so a wire can come before the block that it starts at.
- A batch that adds a block of a module with a
  [`warning`](formats/descriptions.md#class-and-warning) is refused; see
  [Confirmation](#confirmation).
- A batch is one step of the undo history. A batch without effect is no step.

## Revisions

A command finds its item by a name or a place. When a file has changed since the
maker of a batch read it, the name can belong to another item. A batch therefore
goes with the revisions of the files that it was made from, as a map beside the
array, such as `{"system.nfgraph": "3b0c4d0a51f2"}`.

- A revision stands for the bytes of a file: 12 hexadecimal digits of their
  SHA-256 digest. The answers of [queries](queries.md#common-rules) have it in
  the field `revision`.
- When a file has another revision, no command applies. The error names the
  file. The revisions of all given files are checked, also of those that no
  command addresses.
- An AI client gives the revision of each file that its commands address:
  - the graph that `in` names;
  - for a block of a graph, this graph, when the command adds the block, wires
    or binds one of its ports or params, reads one of its outputs, or puts a label or
    a tag beside one of its ports;
  - each variables file for a value without `in`, else the one that `in` names,
    and the graphs that the name of the param leads through;
  - the hardware file for a command about a peripheral;
  - the project file for a command about a stage, and the top graph when the
    command names blocks or has `into`.
- Other files that a rename or a subsystem changes need no revision, nor does a
  file that the batch adds, or the project file that lists a new graph.
- The revision of a module file, from the answer about a
  [module](queries.md#module), is optional. With it, a batch does not apply after a
  change of the description that it relies on, such as the order of the arguments.
- The name of a peripheral as an argument of a block needs no revision of the
  hardware file. A name that does not exist is an error of the build, in the
  diagnostics after the edit.
- For [`nfutil edit`](nfutil.md#edit), each revision is optional.

A step of the undo history has an identifier of the same form. An AI client names
the step that it undoes or applies again, and gets an error when it is not the
next one.

## Common fields

| Field | Value |
| - | - |
| `op` | Name of the command |
| `in` | Graph: the project path of its file, or its name in the project file. A path wins over an equal name. The top graph has a path only. For a value, a variables file |
| `name` | Name of the item that the command is about |
| `at` | Top left corner, `[x, y]` in diagram units |
| `from` | Source of a wire: `<block>.<output>`, the tag `<label>.<tag>` of a [label](#labels), or the name of an inport |
| `index` | Place among the items of the kind in the file, counted from 0. An added item without `index` is the last one |

- The other field names are the names of the properties and nodes of the
  [file formats](formats/README.md), with the same values and defaults.
- An unknown field, a repeated one, and `null` where this file does not allow it
  are errors.
- A command that adds an item takes the default for a field that is left out.
  A `change_` command keeps the present value, and `null` removes it.
- A number is a JSON number. One that is a whole number in the range of `int` is
  written to the file as an integer.

## Blocks

| `op` | Effect |
| - | - |
| `add_block` | Adds a block of a `module` or a `graph` |
| `remove_block` | Removes a block, the values of its params, and its name in `include`. A stage without another block goes as well. What reads the block [stays without a source](#readers-of-a-removed-item) |
| `move_block` | Sets the place |
| `resize_block` | Sets the size, `[width, height]`; `null` leaves it to the editor. A block with a [symbol](formats/nfsym.md#in-a-diagram) accepts `null` only |
| `orient_block` | Sets the orientation: `right`, `left`, `up` or `down` |
| `set_block_doc` | Sets the description; `null` removes it |
| `rename_block` | See [Renames](#renames) |

```json
{"op": "add_block", "in": "system.nfgraph", "name": "half", "module": "mul_f", "at": [880, 200],
 "orient": "left", "doc": "Half of the filtered value.",
 "arg": {"schedule": "fast"}, "show": ["b"],
 "input": {"a": {"from": "lp.out", "side": "right", "via": [[1100, 90], [1100, 230]]}, "b": {"param": "half"}},
 "output": {"out": {"side": "bottom"}}}
```

```json
{"op": "add_block", "in": "system.nfgraph", "name": "gen_2", "graph": "wave/sine_gen", "at": [40, 500],
 "arg": {"loop": "slow"}, "param": {"amp": {"from": "gen_amp"}}}
```

```json
{"op": "remove_block", "in": "system.nfgraph", "name": "sine"}
```

```json
{"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [1060, 70]}
```

```json
{"op": "resize_block", "in": "system.nfgraph", "name": "lp", "size": [160, 60]}
```

```json
{"op": "orient_block", "in": "system.nfgraph", "name": "lp", "orient": "left"}
```

```json
{"op": "set_block_doc", "in": "system.nfgraph", "name": "lp", "doc": "State of the low-pass."}
```

```json
{"op": "rename_block", "in": "system.nfgraph", "name": "lp", "to": "filter"}
```

- `add_block` accepts a graph that contains the graph of the block. The compiler then
  reports `[graph error]: Recursive graph <reference>`.
- `add_block` has exactly one of `module` and `graph`. `param` is valid with
  `graph` only.
- An `input` has at most one of `from` and `param`. `side` and `via` are valid
  with `from` only. `{}` is an input [without a source](formats/nfgraph.md#wires).
- `add_block` puts the inputs of a [list](formats/descriptions.md#lists-of-inputs) in the
  order of their names. `connect` and `bind_input` add an input after the present ones.
- `show` lists names in any order, each once. The file has them in the order of the
  module or graph.
- The size of a block with a [symbol](formats/nfsym.md#in-a-diagram) is fixed.
  `add_block` leaves out its `size`, and every command for such a block, `connect` and
  `bind_input` included, removes a `size` from the file.

## Wires

| `op` | Effect |
| - | - |
| `connect` | Wires an input. A present wire or param is replaced. The side stays unless `side` is given, and is `left` for an input without a wire, whatever the symbol of the module says; the bends are those of `via` |
| `bind_input` | Lets an input read a param of the graph, in place of a wire |
| `open_input` | Leaves an input in its place [without a source](formats/nfgraph.md#wires), which is an error of the graph. An input that the block does not have yet is added |
| `disconnect` | Removes an input with its wire or param. A needed input is then missing, any other one is left out |
| `set_via` | Sets the bends of a wire, from the source on; `[]` for an automatic route |
| `set_input_side` | Sets the side of the port of a wired input: `left`, `right`, `top` or `bottom` |
| `set_output_side` | Sets the side of the port of an output |

```json
{"op": "connect", "in": "system.nfgraph", "block": "filt", "input": "in", "from": "gen.out", "side": "top", "via": [[700, 40]]}
```

```json
{"op": "bind_input", "in": "system.nfgraph", "block": "gen", "input": "b", "param": "gen_offset"}
```

```json
{"op": "open_input", "in": "system.nfgraph", "block": "filt", "input": "in"}
```

```json
{"op": "disconnect", "in": "system.nfgraph", "block": "filt", "input": "in"}
```

```json
{"op": "set_via", "in": "system.nfgraph", "block": "lp_err", "input": "neg", "via": [[1200, 90], [1200, 150]]}
```

```json
{"op": "set_input_side", "in": "system.nfgraph", "block": "lp_err", "input": "neg", "side": "bottom"}
```

```json
{"op": "set_output_side", "in": "system.nfgraph", "block": "lp", "output": "out", "side": "bottom"}
```

## Arguments and bindings

| `op` | Effect |
| - | - |
| `set_arg` | Sets an argument that is no wire: a string, a number, `true` or `false`. A name of a schedule or a peripheral is a string |
| `clear_arg` | Removes an argument |
| `set_shown` | Marks an argument, inport or param whose value the block [shows](formats/nfgraph.md#shown-values), with `shown` as `true`; `false` removes the mark |
| `bind_param` | Binds the param `param` of an instance to the param `from` of the graph |
| `unbind_param` | Removes a binding. The effective value of the param can change, see below |

```json
{"op": "set_arg", "in": "system.nfgraph", "block": "filt", "arg": "every", "value": 20}
```

```json
{"op": "clear_arg", "in": "system.nfgraph", "block": "filt", "arg": "every"}
```

```json
{"op": "set_shown", "in": "system.nfgraph", "block": "filt", "name": "every", "shown": true}
```

```json
{"op": "bind_param", "in": "system.nfgraph", "block": "gen_2", "param": "amp", "from": "gen_amp"}
```

```json
{"op": "unbind_param", "in": "system.nfgraph", "block": "gen_2", "param": "amp"}
```

`set_shown` writes the names in the order of the module or graph, and changes nothing
when the block has the state already. It accepts no schedule. With `shown` as `false`,
it also removes a name that the module or graph does not have.

A bound param has the value of the param that it follows. `unbind_param` does not copy
this value: the param `gen_2/amp` then has the value that a variables file gives to this
name, else its own default. No message tells the difference. To keep the value, read it
before with the query [`params`](queries.md#params) under the name of the param that the
binding leads to, and set it in the same batch, for each instance of the graph:

```json
[
    {"op": "unbind_param", "in": "system.nfgraph", "block": "gen_2", "param": "amp"},
    {"op": "set_value", "name": "gen_2/amp", "value": 0.8}
]
```

## Interface of a graph

`param`, `schedule`, `inport` and `outport` each have `add_`, `change_`,
`remove_` and `rename_`. An item that is used is not removed; the values of a
param and the side of an outport on an instance go with it. The wires from an inport in its
own graph are no use: what reads it
[stays without a source](#readers-of-a-removed-item). An instance that has the input uses the
inport, also when the input has no source. `add_outport` without `from`, and
`change_outport` with `from` as `null`, leave the outport without a source.

A name in the `show` of an instance is no use:

- A removal takes the name out of `show`. While the graph still has an inport or a param
  of that name, the name stays and stands for that one.
- A rename changes the name in `show`, which then has each name once and in the order
  of the graph. The new name can stand in `show` before without a meaning.
- The name of an inport and a param stands for the param, so a rename of the inport
  leaves it.

```json
{"op": "add_param", "in": "system.nfgraph", "name": "half", "type": "float", "quantity": "1", "default": 0.5, "min": 0.0, "max": 1.0, "doc": "Factor.", "index": 0}
```

```json
{"op": "change_param", "in": "system.nfgraph", "name": "lp_gain", "default": 20, "max": 1000, "doc": null}
```

```json
{"op": "add_param", "in": "system.nfgraph", "name": "cutoff", "type": "float", "quantity": "angle/time", "unit": "Hz", "default": 628.31854}
```

```json
{"op": "change_param", "in": "system.nfgraph", "name": "cutoff", "unit": "rpm"}
```

```json
{"op": "remove_param", "in": "system.nfgraph", "name": "half"}
```

```json
{"op": "rename_param", "in": "system.nfgraph", "name": "lp_gain", "to": "gain"}
```

```json
{"op": "add_schedule", "in": "system.nfgraph", "name": "idle", "priority": 1, "doc": "Slow work."}
```

```json
{"op": "change_schedule", "in": "system.nfgraph", "name": "slow", "priority": 3}
```

```json
{"op": "remove_schedule", "in": "system.nfgraph", "name": "idle"}
```

```json
{"op": "rename_schedule", "in": "system.nfgraph", "name": "slow", "to": "log"}
```

```json
{"op": "add_inport", "in": "pi", "name": "error", "quantity": "x", "at": [40, 40], "doc": "Set point minus value."}
```

```json
{"op": "change_inport", "in": "pi", "name": "error", "quantity": null, "at": [40, 60], "index": 0}
```

```json
{"op": "remove_inport", "in": "pi", "name": "error"}
```

```json
{"op": "rename_inport", "in": "pi", "name": "error", "to": "deviation"}
```

```json
{"op": "add_outport", "in": "pi", "name": "out", "from": "sum.out", "at": [600, 40]}
```

```json
{"op": "change_outport", "in": "pi", "name": "out", "from": "limit.out"}
```

```json
{"op": "remove_outport", "in": "pi", "name": "out"}
```

```json
{"op": "rename_outport", "in": "pi", "name": "out", "to": "control"}
```

- `type` is `float`, `int` or `bool`. `quantity` is required for `float` and
  `int`; `bool` has none, and neither `unit`, `min` nor `max`.
- `unit` is `Hz` or `rpm`, for a `float` with the quantity `angle/time`. It is the
  [unit](formats/descriptions.md#units-of-angular-velocities) in which tools show the
  values. The numbers of a command stay in rad/s, here and in `set_value` and `set_arg`.
  `null` in `change_param` removes it, which a change to another type or quantity needs.
- A schedule with `priority` belongs to the hardware patch, one without is a
  port of a control loop. `change_schedule` cannot turn one into the other.

## Labels

A [label](formats/nfgraph.md#labels) names a source. Inputs and outports read it by its
tags: `<label>.<tag>` is a valid `from` of every command that wires an input or an
outport, and stands for the source of the label. Labels and blocks share their names.

| `op` | Effect |
| - | - |
| `add_label` | Adds a label with the source `from`, its bends `via`, and its tags `tag`. Without `from`, the label has no source yet |
| `change_label` | Sets the source, the bends, the place, the direction or the description. `from` as `null` removes the source |
| `rename_label` | Gives a label the name `to`, also in the wires that read it |
| `remove_label` | Removes a label with its tags. What reads them [stays without a source](#readers-of-a-removed-item) |
| `add_tag` | Adds a tag to the label `label`, and wires every input and outport of `reader` to it |
| `change_tag` | Sets the place or the direction of a tag |
| `remove_tag` | Removes a tag. What reads it [stays without a source](#readers-of-a-removed-item) |
| `wires_to_label` | Replaces the wires from `from` by the new label `name`, with a tag for each reader |
| `label_to_wires` | Replaces a label by direct wires from its source |

```json
{"op": "add_label", "in": "system.nfgraph", "name": "filtered", "from": "lp.out", "via": [[900, 90]], "at": [920, 40],
 "orient": "up", "doc": "Low-pass of the sine.", "tag": {"log": {"at": [1200, 300]}, "view": {"at": [1200, 400], "orient": "left"}}}
```

```json
{"op": "change_label", "in": "system.nfgraph", "name": "filtered", "from": "gen.out", "at": [920, 60], "doc": null}
```

```json
{"op": "rename_label", "in": "system.nfgraph", "name": "filtered", "to": "sine"}
```

```json
{"op": "remove_label", "in": "system.nfgraph", "name": "sine"}
```

```json
{"op": "add_tag", "in": "system.nfgraph", "label": "filtered", "reader": ["lp_err.neg"]}
```

```json
{"op": "change_tag", "in": "system.nfgraph", "label": "filtered", "name": "log", "at": [1200, 320], "orient": "right"}
```

```json
{"op": "remove_tag", "in": "system.nfgraph", "label": "filtered", "name": "log"}
```

```json
{"op": "wires_to_label", "in": "system.nfgraph", "from": "lp.out", "name": "filtered", "reader": ["lp_err.neg"]}
```

```json
{"op": "label_to_wires", "in": "system.nfgraph", "name": "filtered"}
```

- `at` of a label is the end of the wire to it, and `at` of a tag the start of the wires
  from it. `orient` is the direction of the signal flow: `right`, `left`, `up` or `down`.
- `reader` lists inputs as `<block>.<input>`, and outports by their names, each once.
- `add_tag` without `name` takes the first free name of `t1`, `t2` and so on. A name that
  a wire reads although the label has no such tag is not free.
- `add_tag` without `at` puts the tag beside the port of its first reader, with the
  direction into it. Without a reader, `at` is required.
- A wire that `add_tag` replaces loses its bends and keeps its side, as with `connect`.
- `wires_to_label` replaces the wires of every reader of the source, or of those in
  `reader`. The label is beside the source unless `at` is given, and each tag beside its
  reader. The tags are `t1`, `t2` and so on in the order of the blocks in the file, then of
  the outports. It is refused for a source that has a label: `add_tag` with `reader` leads
  the wires to a tag of that label.
- `wires_to_label` and `label_to_wires` leave the netlist as it is. The wires lose their
  bends and keep their sides.
- `change_label` with `from` and without `via` removes the bends, which led to the old
  source. `via` alone sets the bends of the present source.
- A label feeds no label: its `from` is no tag.
- A source has one label. `add_label`, `change_label` and `wires_to_label` that would give it
  a second one are refused. The state at the end of the batch counts for the first two, so
  a batch can take the source from one label and give it to another.
- `change_label` with `from` as `null` leaves the readers at their tags. The label is the
  one error of the graph.

## Readers of a removed item

`remove_block`, `remove_inport`, `remove_label` and `remove_tag` are not refused because of
a wire in the same graph. Neither is `remove_stage` with `delete`.

- Each input, outport and label that read the item stays in its place, without a source, a
  side and bends. An input of a list keeps its name and its place among the others.
- Each of them is one [error of the graph](formats/nfgraph.md#wires), so there is no build
  until it has a source again or is removed. `connect`, `bind_input`, `change_outport` and
  `change_label` give it a source, and `disconnect` removes an input.
- A label without a source keeps its readers, and is the one error for all of them.
- A [query](queries.md#graph) lists the readers of an item before, and the items without a
  source after.

## Notes and description

`note` is the place of a note among the notes of the graph, counted from 0, and
`expect` is its present text. With another text there, the command does not
apply. Both are those after the commands before it in the batch.
`doc` of `set_graph_doc` is `null` to remove the description.

```json
{"op": "add_note", "in": "system.nfgraph", "text": "Low-pass", "at": [720, 300]}
```

```json
{"op": "change_note", "in": "system.nfgraph", "note": 0, "expect": "Low-pass", "text": "Low-pass of the sine", "at": [720, 280]}
```

```json
{"op": "remove_note", "in": "system.nfgraph", "note": 0, "expect": "Low-pass"}
```

```json
{"op": "set_graph_doc", "in": "system.nfgraph", "doc": "Sine into a low-pass."}
```

## Values

`name` is the hierarchical name of a param, `<instance>/<param>`. Without `in`,
the command goes to the last variables file that has a value of the param, which
is the one that applies. `set_value` then falls back to the last file.

```json
{"op": "set_value", "in": "variables.nfvars", "name": "lp/gain", "value": 12.5}
```

```json
{"op": "remove_value", "name": "lp/gain"}
```

## Peripherals

The commands change the hardware file of the project. `slot` maps slots to
resources; in `change_peripheral`, slots that are left out stay, and `null`
removes one. A peripheral that a block uses is not removed.

```json
{"op": "add_peripheral", "name": "console", "instance": "uart3", "slot": {"pin_tx": "pin_d08", "pin_rx": "pin_d09"}}
```

```json
{"op": "change_peripheral", "name": "console", "instance": "uart2", "slot": {"pin_rx": null}}
```

```json
{"op": "remove_peripheral", "name": "console"}
```

```json
{"op": "rename_peripheral", "name": "bench_tim", "to": "loop_tim"}
```

## Stages

The commands change the [stages](formats/nfproj.md#stages) of the netlist in the
project file. A project without `stage` nodes has one stage with the name of the
project, and the commands treat it like any other. `blocks` are blocks of the top
graph.

| `op` | Effect |
| - | - |
| `add_stage` | Adds a stage and moves `blocks` to it, by default none. It loads directly before the stage `before`, by default last |
| `remove_stage` | Removes a stage. One with blocks needs one of `into`, the stage that takes them, and `delete`, the list of all of them, which removes them |
| `move_stage` | Puts a stage directly before the stage `before`; `null` puts it last. Every block keeps its stage |
| `rename_stage` | Gives a stage the name `to` |
| `set_block_stage` | Moves `blocks` to the stage `stage`, each out of the one that it had |

```json
{"op": "add_stage", "name": "view", "blocks": ["servo_2"], "before": "wave"}
```

```json
{"op": "remove_stage", "name": "view", "into": "sensors"}
```

```json
{"op": "remove_stage", "name": "view", "delete": ["servo_2"]}
```

```json
{"op": "remove_stage", "name": "empty"}
```

```json
{"op": "move_stage", "name": "view", "before": null}
```

```json
{"op": "rename_stage", "name": "view", "to": "display"}
```

```json
{"op": "set_block_stage", "blocks": ["gen", "servo_1"], "stage": "wave"}
```

- A command changes the stage of the blocks that it names, and `into` that of the
  blocks of the removed stage. All others keep theirs. When another stage becomes the
  first one, the former first gets an `include` with its present blocks, and the new
  one loses its `include`, whose comments move to the stage.
- A block that is added later belongs to the stage that is the first one then.
- A stage other than the first that loses its last block goes, as with
  `remove_block`. A first stage without blocks stays, but no other stage can come
  before it.
- `add_stage` needs a block, except for a new first stage.
- `into` accepts every other stage. A merge into the stage directly before or after
  the removed one creates no read of a later stage: a block that read an earlier
  stage or its own still does. A merge into a stage further away can create one with
  the stages in between.
- `delete` removes each block as `remove_block` does, with its values. The list has
  exactly the blocks of the stage, so that a block that was added since is not removed
  unseen. A name in `include` that no block has is not listed.
- For a stage without blocks, `into` and an empty `delete` have no further effect.
- A single `stage` node stays in the file, also with the name of the project, which
  means the same as no node. `remove_stage` of the single node leaves the stage with
  the name of the project, so `into` accepts this name only. It is not needed when the
  node has the name as well, since the blocks keep their stage. Without a node, the
  stage cannot be removed.
- `rename_stage` of the stage without node adds a node. The name of the project
  stays.
- A command that breaks a rule of the file, such as the limit of 13 stages, is
  refused. A project whose stages have an error already can be edited, so that the
  commands can mend it.
- A stage of the board can have the name as well, which the compiler reports. A
  [rename](#renames) to such a name is refused.
- A read of an output or a schedule of a later stage is an error of the compiler,
  not of the command. So is a block in a schedule of an
  [earlier stage](formats/nfproj.md#schedules-of-earlier-stages).
- The netlist file has the name of the stage. After a rename or a removal, the old
  file stays on the device, where no `inc` line of the new build loads it.
  [`nfdevice deploy`](nfdevice.md#other-files) reports it as unused.

## Graphs

`add_graph` adds the graph `name` to the project, with a new file that has only its
header. `path` is the file, by default `<name>.nfgraph` beside the project file. The
rules for the name and the path are those of [`create_subsystem`](#subsystems).

```json
{"op": "add_graph", "name": "pi", "path": "graphs/pi.nfgraph"}
```

- Later commands of the batch can fill the graph and add instances of it.
- No command removes or renames a graph. An undo of the step removes the graph, and
  the next save deletes a file that a save has written.

## Subsystems

`create_subsystem` moves `blocks` into the new graph `graph` of the project and
puts an instance with the name `name` in their place. `path` is the file of the
graph, by default `<graph>.nfgraph` beside the project file; `at` is the place
of the instance, by default the top left corner of the blocks.

```json
{"op": "create_subsystem", "in": "system.nfgraph", "blocks": ["lp", "lp_err", "lp_rate"], "name": "lowpass", "graph": "lowpass", "path": "graphs/lowpass.nfgraph", "at": [720, 60]}
```

- The graph gets a schedule port per schedule and a param per param that the
  blocks use, with their names. The instance binds the params, so the params of
  the project and their values stay.
- It gets an inport per outside source, and an outport per output that is read
  outside. A port has the name of the inport or block that it comes from,
  `<block>_<output>` when several outputs of the block have a port, and a
  number when the name is taken.
- Values of params of moved instances get the longer hierarchical name.
- All blocks are of one stage. Hardware blocks and sources of schedules stay
  in the hardware patch.
- A wire that crosses the border loses its bends.
- A [label](#labels) goes to each side that reads it. One whose source and readers
  move goes with them, also without readers. A label with an end on the other side
  is in both graphs when both read it, with the tags that are read there, and the
  one port of its source has its name:
  - With the source inside, the outer label reads the instance.
  - With the source outside, or without a source, the inner label reads the inport
    and lies beside it. The instance reads the outer label, which keeps one tag
    for it.
- `name` can be the name of a label that leaves the graph.

## Renames

A rename changes every use of the name in the own files of the project: wires,
arguments, bindings, instances, `include`, and values. It is refused when the
new name is in use, also by a reference that leads nowhere, or when a block of
an unknown module may use the old name.

When the project compiles, a rename or a new subsystem that changes the netlist
in more than names and order is refused. The compiler breaks a feedback loop
at a block that depends on the names, so a rename can move the delay.

### Scenarios after a rename

A [scenario](formats/nfscen.md) names its project, and the project does not list it. A
batch changes no scenario. When it renames a block, a param, a schedule, an inport or an
outport, the answer names the scenarios of the project that have the old name:

| State | Condition |
| - | - |
| Outdated | The scenario has an error after the batch that it does not have before |
| Unchecked | The scenario, or a graph that only it lists, has the old name as a word, and only errors that it has before the batch as well, such as a syntax error or a missing catalog |

- A scenario that has the name for something else, such as a block of another graph, is not
  named.
- The comparison uses the present texts of the project, with unsaved changes. An undo, a
  redo and a reload name no scenario.
- The search covers the directory of the project file and those below it. Scenarios
  elsewhere are not found.
- The search leaves out hidden directories, `build`, `node_modules` and `out`, directories
  with the file `CACHEDIR.TAG`, such as the output of cargo, symbolic links to directories,
  other repositories, exported catalogs, and directories that a `.gitignore` of the
  repository names without a pattern. It ends after 20000 directories, and skips a directory
  that cannot be read.
- The comparison compiles the scenario with the graphs that only it lists. The scenario is
  named also when only such a graph has the old name, as for an input or an argument of an
  instance.
- A scenario whose names have another meaning without an error, as after two blocks exchange
  their names, is not named.
- The rename of the [language server](nflsp.md#rename) changes the scenarios as well.

## Files

- Commands change the project file, its graphs, its hardware file and its
  variables files. A file of a library is never changed through a project, also
  when the project directory contains the library.
- A file in the canonical form stays in it. Any other file keeps its layout
  and gets new nodes at their canonical place.
- Undo restores every byte.

## Access of AI clients

An AI client has access with the consent of the user, `read` or `edit`. With both, it
reads every input file of the project. What it changes is limited by the consent and by
the level that the [`ai` node](formats/nfproj.md#ai-access) gives each file; the lower
one applies. Without the node, the level is `read` for every file.

- A batch needs the level `edit` for every file that it changes, including those that a
  rename or a subsystem touches without naming them. A new file needs the level `edit`
  at its path, and lies below the directory of the project file.
- No batch of an AI client changes the `ai` node or a locked file.
- While the project file has errors, or a path of its `ai` node cannot be resolved, the
  levels are unknown, and an AI client changes nothing.
- A path that names a file in another case or through a symbolic link never gives a
  higher level than the strictest one of the file.
- An AI client undoes and redoes steps of AI clients only, with the level `edit` for
  every file of the step.
- An unsaved change of a file that an AI client may not change keeps it from
  saving.

## Confirmation

A batch that adds a block of a module with a
[`warning`](formats/descriptions.md#class-and-warning) is refused until the user confirms
the list of these blocks in the editor. `nfutil edit` and an AI client cannot confirm. For an
edit of a client in the open project, the editor [asks the user](nfgui.md#question-of-a-client).

- The project after the batch is compared with the one before. A block counts in the
  graph of the project that has it, with or without an instance of the graph, and in every
  block that instantiates a graph with it, at any depth. A graph of a library counts where
  the project instantiates it.
- To move, change, wire or remove a present block adds nothing.
- `rename_block` keeps the identity of a block. `create_subsystem` keeps those of the
  blocks that it moves. A block that is removed and added again in a batch is an addition.
- An undo, a redo and changed files that are read again need no confirmation.

## Errors

A command that does not apply gives `[<code>]: <headline>, command <index>`. In a
batch of one command, the text ends with the headline.

| Error | Condition |
| - | - |
| `[json error]: <reason> at line <line> column <column>` | The JSON text is no batch |
| `[edit error]: Missing command in batch` | The batch is empty |
| `[confirmation error]: Unconfirmed <module> in block <path> of <graph>, confirm in editor` | The batch adds blocks of modules with a warning; see [Confirmation](#confirmation). `<path>` is `<instance>/<block>` for one in an instance. With several, `and <n> more` comes before the comma. In the server of the editor, `apply_commands` ends the text with `user asked in editor`. No command index |
| `[edit error]: Unknown <kind> <name>` | Nothing has the name; `<kind>` is `graph`, `block`, `label`, `param`, `schedule`, `inport`, `outport`, `peripheral`, `stage`, `module`, `note`, `value` or `variables file` |
| `[conflict error]: Changed file <path>, read it again` | The file has another [revision](#revisions) than the one given. No command index |
| `[edit error]: Missing revision of <path>` | An AI client; see [Revisions](#revisions) |
| `[edit error]: Unexpected text of note <note>` | The text is not `expect` |
| `[edit error]: Unknown source <reference>` | The wire starts nowhere at the end of the batch |
| `[edit error]: Unknown <kind> <name> of <target>` | The module or graph has no such `argument`, `input`, `output` or `param` |
| `[edit error]: Unknown argument <name> in block <block>` | `clear_arg` of an argument that the block does not set |
| `[edit error]: Unknown slot <slot> of peripheral <name>` | `null` for a slot that is not set |
| `[edit error]: Unconnected input <input> of block <block>` | The command needs a source of the input |
| `[edit error]: Unbound param <param> in block <block>` | `unbind_param` without a binding |
| `[edit error]: Unexpected <field> on input <input>, reads param` | `via` or `side` of an input that reads a param |
| `[edit error]: Cannot show schedule <name>` | `set_shown` or `show` with a schedule |
| `[edit error]: Cannot resize block <name>, size fixed by symbol` | `resize_block` with a size for a block with a symbol |
| `[edit error]: Unexpected param on block <block>` | `bind_param` of a block with a module |
| `[edit error]: Duplicate <kind> <name>` | The name is taken, `<kind>` neither `block` nor `label`; for `stage` also in another case; for `file`, a file exists at the path |
| `[edit error]: Duplicate <kind> <name>, used by <item> <name>` | A block or a [label](formats/nfgraph.md#labels) of the graph has the name. `<kind>` and `<item>` are `block` or `label` |
| `[edit error]: Duplicate tag <tag> of label <label>` | The label has a tag of the name |
| `[edit error]: Unknown tag <tag> of label <label>` | The label has no such tag |
| `[edit error]: Invalid source <reference> of label <label>, names label` | The source of a label is a tag |
| `[edit error]: Duplicate label <label> of <source>, has label <other>` | The source has another label |
| `[edit error]: Unexpected via on label <label>, missing source` | `via` without `from` for a label without a source |
| `[edit error]: Missing place of tag in label <label>` | `add_tag` has neither `at` nor `reader` |
| `[edit error]: Duplicate reader <reader>` | `reader` lists an input or an outport twice |
| `[edit error]: Unexpected reader <reader>, not wired to <reference>` | `reader` of `wires_to_label` lists an input or an outport with another source |
| `[edit error]: Missing wire of <reference>` | `wires_to_label` of a source that nothing reads directly |
| `[edit error]: Cannot replace label <label> by wires, missing source` | `label_to_wires` of a label without a source |
| `[edit error]: Duplicate block <name> in blocks`, `Duplicate block <name> in delete` | The command names a block twice |
| `[edit error]: Missing block in blocks` | `create_subsystem` or `set_block_stage` names none |
| `[edit error]: Missing block in stage <name>` | The stage would not be the first one and have no block. See [Stages](#stages) |
| `[edit error]: Missing target for blocks of stage <name>` | `remove_stage` of a stage with blocks has neither `into` nor `delete` |
| `[edit error]: Missing block <block> in delete, in stage <name>` | The stage has a block that the list does not have |
| `[edit error]: Unexpected block <block> in delete, not in stage <name>` | The block is in another stage |
| `[edit error]: Cannot merge stage <name> into itself` | `into` is the removed stage |
| `[edit error]: Cannot remove stage <name>, only stage` | The project has no `stage` node |
| `[edit error]: Missing hardware file`, `Missing variables file` | The project has none |
| `[edit error]: Invalid index <index> of <kind>, range 0 to <count>` | `index` is beyond the end |
| `[edit error]: Invalid number <number>` | The number has no value as `float` |
| `[edit error]: Invalid slot instance` | `instance` is no slot |
| `[edit error]: Invalid path <path>, in catalog directory` | The new graph would be part of the catalog |
| `[edit error]: Cannot resolve <path>` | A symbolic link on the path leads nowhere, or a directory is not readable |
| `[edit error]: Expected suffix nfgraph, found <path>` | The new graph has another suffix |
| `[edit error]: Invalid change of <path>, <reason>` | The file would break a rule of its format |
| `[edit error]: Cannot remove <kind> <name>, used by <item>` | The item is in use, in another file with `in <path>` |
| `[edit error]: Cannot rename <kind> <name>, <to> used by <item>` | A reference that leads nowhere has the new name |
| `[edit error]: Uncertain use of <kind> <name>, unknown module <module> of block <block>` | The arguments of the block are unknown |
| `[edit error]: Cannot move block <name>, <reason>` | `hardware block`, `source of schedule` or `unknown module <module>` |
| `[edit error]: Cannot move blocks of several stages` | See [Subsystems](#subsystems) |
| `[edit error]: Cannot rename <kind> <name>, <reason>`, `Cannot create graph <name>, <reason>` | The project would not compile, or `changed delay of feedback loop` |
| `[edit error]: Cannot change <path>, file of library <library>` | See [Files](#files) |
| `[edit error]: Cannot edit project, <path> and <path> name one file` | The project lists one file by two paths |
| `[project error]: Cannot edit project with errors, <headline> in <path>` | A file cannot be read, or a reference between files is wrong. Other errors do not hinder an edit |
| `[edit error]: Invalid batch, <reason>` | The project could not be loaded after the batch |
| `[access error]: Cannot access project, access off` | An AI client without the consent of the user |
| `[access error]: Cannot change project, levels unknown` | An AI client with consent, while the project file has errors or a path of its `ai` node cannot be resolved |
| `[access error]: Cannot change <path>, level read` | An AI client; also `Cannot change <path>, locked`, and `Cannot change <path>, path unresolved` for a path that the storage cannot resolve |
| `[access error]: Cannot create <path>, outside of project directory` | An AI client |
| `[access error]: Cannot change ai node of <path>` | An AI client |

An undo, a redo, a save or a read has no command index:

| Error | Condition |
| - | - |
| `[history error]: Missing step to undo`, `Missing step to redo` | The history has none |
| `[history error]: Cannot undo step of user`, `Cannot redo step of user` | An AI client |
| `[history error]: Unknown step <step> to undo`, `Unknown step <step> to redo` | The step is not in this part of the history, or an AI client names a step of the user |
| `[history error]: Cannot undo step <step>, other step first`, `Cannot redo step <step>, other step first` | Another step is the next one |
| `[save error]: Cannot save <path>, changed in storage` | The file on disk differs from the one that was read. Nothing is written, or only the files before it when the change comes during the save |
| `[io error]: Cannot write <path>, <reason>` | The file keeps its old content, and the files before it are written. A read-only file is not written |
| `[io error]: Missing file <path>`, `Cannot read <path>` | The project file on open or reload, or a file before a save |
| `[access error]: Unknown file <path>` | No input file of the project; also for a revision of a batch |
