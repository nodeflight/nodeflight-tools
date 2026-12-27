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
    {"op": "connect", "in": "system.nfgraph", "block": "half", "input": "in_1", "from": "lp.out"}
]
```

- Every command of a batch applies, or none does. The error of a batch with several
  commands names the index of the one at fault, counted from 0.
- The commands apply in their order. Wires and params are checked at the end of
  the batch, so a wire can come before the block that it starts at.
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
    or binds one of its ports or params, or reads one of its outputs;
  - each variables file for a value without `in`, else the one that `in` names,
    and the graphs that the name of the param leads through;
  - the hardware file for a command about a peripheral.
- Other files that a rename or a subsystem changes need no revision, nor does a
  file that the batch adds.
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
| `from` | Source of a wire: `<block>.<output>`, or the name of an inport |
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
| `remove_block` | Removes a block, the wires that start at it, the values of its params, and its name in `include`. A stage without another block goes as well. Not for a block that an outport reads |
| `move_block` | Sets the place |
| `resize_block` | Sets the size, `[width, height]`; `null` leaves it to the editor |
| `orient_block` | Sets the orientation: `right`, `left`, `up` or `down` |
| `set_block_doc` | Sets the description; `null` removes it |
| `rename_block` | See [Renames](#renames) |

```json
{"op": "add_block", "in": "system.nfgraph", "name": "half", "module": "mul_f", "at": [880, 200],
 "orient": "left", "size": [120, 60], "doc": "Half of the filtered value.",
 "arg": {"schedule": "fast"},
 "input": {"in_1": {"from": "lp.out", "side": "right", "via": [[1100, 90], [1100, 230]]}, "in_2": {"param": "half"}},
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

- `add_block` has exactly one of `module` and `graph`. `param` is valid with
  `graph` only.
- An `input` has exactly one of `from` and `param`. `side` and `via` are valid
  with `from` only.

## Wires

| `op` | Effect |
| - | - |
| `connect` | Wires an input. A present wire or param is replaced. The side stays unless `side` is given; the bends are those of `via` |
| `bind_input` | Lets an input read a param of the graph, in place of a wire |
| `disconnect` | Removes the wire or the param of an input |
| `set_via` | Sets the bends of a wire, from the source on; `[]` for an automatic route |
| `set_input_side` | Sets the side of the port of a wired input: `left`, `right`, `top` or `bottom` |
| `set_output_side` | Sets the side of the port of an output |

```json
{"op": "connect", "in": "system.nfgraph", "block": "filt", "input": "in", "from": "gen.out", "side": "top", "via": [[700, 40]]}
```

```json
{"op": "bind_input", "in": "system.nfgraph", "block": "gen", "input": "in_2", "param": "gen_offset"}
```

```json
{"op": "disconnect", "in": "system.nfgraph", "block": "filt", "input": "in"}
```

```json
{"op": "set_via", "in": "system.nfgraph", "block": "lp_err", "input": "in_2", "via": [[1200, 90], [1200, 150]]}
```

```json
{"op": "set_input_side", "in": "system.nfgraph", "block": "lp_err", "input": "in_2", "side": "bottom"}
```

```json
{"op": "set_output_side", "in": "system.nfgraph", "block": "lp", "output": "out", "side": "bottom"}
```

## Arguments and bindings

| `op` | Effect |
| - | - |
| `set_arg` | Sets an argument that is no wire: a string, a number, `true` or `false`. A name of a schedule or a peripheral is a string |
| `clear_arg` | Removes an argument |
| `bind_param` | Binds the param `param` of an instance to the param `from` of the graph |
| `unbind_param` | Removes a binding |

```json
{"op": "set_arg", "in": "system.nfgraph", "block": "filt", "arg": "every", "value": 20}
```

```json
{"op": "clear_arg", "in": "system.nfgraph", "block": "filt", "arg": "every"}
```

```json
{"op": "bind_param", "in": "system.nfgraph", "block": "gen_2", "param": "amp", "from": "gen_amp"}
```

```json
{"op": "unbind_param", "in": "system.nfgraph", "block": "gen_2", "param": "amp"}
```

## Interface of a graph

`param`, `schedule`, `inport` and `outport` each have `add_`, `change_`,
`remove_` and `rename_`. An item that is used is not removed; the values of a
param and the side of an outport on an instance go with it.

```json
{"op": "add_param", "in": "system.nfgraph", "name": "half", "type": "float", "quantity": "1", "default": 0.5, "min": 0.0, "max": 1.0, "doc": "Factor.", "index": 0}
```

```json
{"op": "change_param", "in": "system.nfgraph", "name": "lp_gain", "default": 20, "max": 1000, "doc": null}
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
  `int`; `bool` has none, and neither `min` nor `max`.
- A schedule with `priority` belongs to the hardware patch, one without is a
  port of a control loop. `change_schedule` cannot turn one into the other.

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

## Renames

A rename changes every use of the name in the own files of the project: wires,
arguments, bindings, instances, `include`, and values. It is refused when the
new name is in use, also by a reference that leads nowhere, or when a block of
an unknown module may use the old name.

When the project compiles, a rename or a new subsystem that changes the netlist
in more than names and order is refused. The compiler breaks a feedback loop
at a block that depends on the names, so a rename can move the delay.

## Files

- Commands change the project file, its graphs, its hardware file and its
  variables files. A file of a library is never changed through a project, also
  when the project directory contains the library.
- A file in the canonical form stays in it. Any other file keeps its layout
  and gets new nodes at their canonical place.
- Undo restores every byte.

## Access of AI clients

The [`ai` node](formats/nfproj.md) gives each file a level, and the user
settings limit it for all files. A batch of an AI client needs the level `edit`
for every file that it changes, including those that a rename or a subsystem
touches without naming them. A new file needs the level `edit` at its path, and
lies below the directory of the project file.

- No batch of an AI client changes the `ai` node or a locked file.
- A file with the level `off` is unknown to an AI client, like one that does not
  exist. A command that would change it, or an error that would quote it, gives
  `Cannot apply command, hidden file involved`.
- While a project has hidden files, an AI client gets the diagnostics that do
  not depend on them, and no compiler output. Whether the project loads is
  not hidden.
- [Queries](queries.md#access-of-ai-clients) leave out what depends on a hidden
  file.
- An AI client undoes and redoes steps of AI clients only.
- An unsaved change of a file that an AI client may not change keeps it from
  saving.

## Errors

A command that does not apply gives `[<code>]: <headline>, command <index>`. In a
batch of one command, the text ends with the headline.

| Error | Condition |
| - | - |
| `[json error]: <reason> at line <line> column <column>` | The JSON text is no batch |
| `[edit error]: Missing command in batch` | The batch is empty |
| `[edit error]: Unknown <kind> <name>` | Nothing has the name; `<kind>` is `graph`, `block`, `param`, `schedule`, `inport`, `outport`, `peripheral`, `module`, `note`, `value` or `variables file` |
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
| `[edit error]: Unexpected param on block <block>` | `bind_param` of a block with a module |
| `[edit error]: Duplicate <kind> <name>` | The name is taken; for `file`, a file exists at the path |
| `[edit error]: Duplicate block <name> in blocks` | `create_subsystem` names a block twice |
| `[edit error]: Missing block in blocks` | `create_subsystem` names none |
| `[edit error]: Missing hardware file`, `Missing variables file` | The project has none |
| `[edit error]: Invalid index <index> of <kind>, range 0 to <count>` | `index` is beyond the end |
| `[edit error]: Invalid number <number>` | The number has no value as `float` |
| `[edit error]: Invalid slot instance` | `instance` is no slot |
| `[edit error]: Invalid path <path>, in catalog directory` | The new graph would be part of the catalog |
| `[edit error]: Cannot resolve <path>` | A symbolic link on the path leads nowhere, or a directory is not readable |
| `[edit error]: Expected suffix nfgraph, found <path>` | The new graph has another suffix |
| `[edit error]: Invalid change of <path>, <reason>` | The file would break a rule of its format |
| `[edit error]: Cannot remove <kind> <name>, used by <item>` | The item is in use, in another file with `in <path>` |
| `[edit error]: Cannot remove block <name>, read by outport <outport>` | See `remove_block` |
| `[edit error]: Cannot rename <kind> <name>, <to> used by <item>` | A reference that leads nowhere has the new name |
| `[edit error]: Uncertain use of <kind> <name>, unknown module <module> of block <block>` | The arguments of the block are unknown |
| `[edit error]: Cannot move block <name>, <reason>` | `hardware block`, `source of schedule` or `unknown module <module>` |
| `[edit error]: Cannot move blocks of several stages` | See [Subsystems](#subsystems) |
| `[edit error]: Cannot rename <kind> <name>, <reason>`, `Cannot create graph <name>, <reason>` | The project would not compile, or `changed delay of feedback loop` |
| `[edit error]: Cannot change <path>, file of library <library>` | See [Files](#files) |
| `[edit error]: Cannot edit project, <path> and <path> name one file` | The project lists one file by two paths |
| `[project error]: Cannot edit project with errors, <headline> in <path>` | A file cannot be read, or a reference between files is wrong. Other errors do not hinder an edit. An AI client gets the text before the comma only when the project can have hidden files |
| `[edit error]: Invalid batch, <reason>` | The project could not be loaded after the batch |
| `[access error]: Cannot access project, access off` | An AI client without consent of the user settings, or a project without `ai` node |
| `[access error]: Cannot access project, access unknown` | An AI client with consent, while the project file has errors or a path of its `ai` node cannot be resolved |
| `[access error]: Cannot change <path>, level read` | An AI client; also `Cannot change <path>, locked` |
| `[access error]: Cannot create <path>, outside of project directory` | An AI client |
| `[access error]: Cannot change ai node of <path>` | An AI client |
| `[access error]: Cannot apply command, hidden file involved` | An AI client |

An undo, a redo, a save or a read has no command index:

| Error | Condition |
| - | - |
| `[history error]: Missing step to undo`, `Missing step to redo` | The history has none |
| `[history error]: Cannot undo step of user`, `Cannot redo step of user` | An AI client |
| `[history error]: Unknown step <step> to undo`, `Unknown step <step> to redo` | The step is not in this part of the history, or an AI client names a step of the user |
| `[history error]: Cannot undo step <step>, other step first`, `Cannot redo step <step>, other step first` | Another step is the next one |
| `[save error]: Cannot save <path>, changed in storage` | The file on disk differs from the one that was read. Nothing is written |
| `[io error]: Cannot write <path>, <reason>` | The files before it are written |
| `[io error]: Missing file <path>`, `Cannot read <path>` | The project file on open or reload, or a file before a save |
| `[access error]: Unknown file <path>` | No input file of the project, or a hidden one; also for a revision of a batch |
| `[access error]: Cannot compile project, hidden file involved` | An AI client |
