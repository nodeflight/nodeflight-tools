# Copies of graph items

A copy is a text with blocks, labels and notes of a graph. The editor [`nfgui`](nfgui.md)
puts it on the clipboard and reads it from there, so any program can take or give
one. The crate `nf-app` writes and reads the text, and makes the batch of
[edit commands](commands.md) that adds the items to a graph.

## Text

The first node names the origin and has the tuned values. The rest is a
[graph file](formats/nfgraph.md):

```
nodeflight-copy version=1 project="bench" graph="system.nfgraph" {
    value "gen_offset" 0.0
}
nodeflight-graph version=1

param gen_offset type=float quantity="1" default=0.0 min=-100.0 max=100.0 {
    doc "Offset of the sine."
}

block gen module=add_f {
    at 520 60
    arg schedule=slow
    input a from="gen_amp_m.out"
    input b param=gen_offset
}
```

| Property | Value |
| - | - |
| `version` | `1`. A reader refuses any other version |
| `project` | Name of the project |
| `graph` | Project path of the graph |
| `cut` | Only in the text of a [cut](#wires-of-a-cut). Revision of the graph file before the cut |

- The nodes of the graph file are `param`, `label`, `block` and `note`. The text has at
  least one block, label, tag or note, and each param that its blocks read.
- A block and a label keep their wires, also those from a source that is not in the
  text.
- The reference of a block to a graph is the one that a graph of the project has.
  A copy of a library graph names its library: `graph="wave/sine_gen"`.
- Schedules, inports and outports are no part of a copy. They are the interface of the
  graph, and a new one changes every instance.
- The comments are no part of a copy.
- A text is UTF-8, with any layout that KDL allows. A text with an error is refused as
  a whole: `[copy error]: Invalid copy, <reason>`.

### Labels

A [label](formats/nfgraph.md#labels) of the text has the tags that were copied with it. A
tag that was copied without its label has a node `tag` in the first node, with the name of
the label:

```
nodeflight-copy version=1 project="bench" graph="system.nfgraph" {
    tag "filtered.t1" { at 900 200 orient=up; }
}
nodeflight-graph version=1

block lp module=int_f {
    at 1040 67
    input in from="filtered.t1"
}
```

The content of the node is the one of a `tag` in a graph file. A second node for a tag, and
one for a label that the text has, make the text invalid.

### Values

A node `value` has the value that the [variables files](formats/nfvars.md) give to a
param. Of several files, the one that applies counts. A param without a node has its
default.

```
nodeflight-copy version=1 project="bench_lib" graph="system.nfgraph" {
    value "ctrl/i/k" 0.5 type=float quantity="1"
    value "lp/gain" 25.0 type=float quantity="1/time"
}
```

| Name | Param | Properties |
| - | - | - |
| `gen_offset` | Param that the text declares | None |
| `lp/gain`, `ctrl/i/k` | Param of a copied instance, or of an instance in it | `type`, and `quantity` for `float` and `int`, as the param declares them |

- A value without `type` belongs to a param that the project of the copy does not have.
- A graph with several instances has one value per instance. The copy has a value that is
  effectively the same in all of them. The others are left out, and the editor names
  them.
- An unknown node, a value for a block or a param that is not in the text, and a second
  value for a name make the text invalid.

### Wires of a cut

The text of a cut has the property `cut`. A cut also takes the wires from its blocks, labels
and tags to the blocks, labels and outports that stay. A cut label takes all its tags along. The text
has a node `wire` for each wire:

```
nodeflight-copy version=1 project="bench" graph="system.nfgraph" cut="5b0c0f3e9a12" {
    wire from="gen.out" to="lp.in" quantity="x"
    wire from="gen.out" to="sine.in" type=float quantity="x"
    wire from="nc.coef" to="n.coef" type=float size=4 quantity="notch_coef"
    wire from="gen.out" to="filtered"
    wire from="gen.out" outport="sine"
}
```

| Property | Value |
| - | - |
| `from` | Output of a block of the text, or a tag of the text as `<label>.<tag>` |
| `to` | Input of a block that is not in the text, or name of such a label |
| `outport` | Name of an outport, in place of `to` |
| `type`, `size`, `quantity` | Declaration of the input. `type` is `float`, `int`, `bool` or [`arming`](formats/descriptions.md#type-arming). `size` is the one of a [vector](formats/descriptions.md#vectors), beside `type=float` only. An inport has no `type`, and `quantity` only when it declares one. A label and an outport have neither |

- The nodes are a list of names for [the paste](#restored-wires), and no order to
  connect them. A program that writes a text cannot make a paste connect an input.
- A text without `cut` is a copy. A paste of it connects no other block.
- The text names no stage. The undo history has the [stages](#restored-stages) of the
  blocks.
- A version of the program that does not know `cut` refuses the text.

## Paste

The items keep their distances to each other, with the bends of the wires between
them. All of them are added, or none is.

| Item | Rule |
| - | - |
| Name of a block | Stays when it is free in the graph. Else the block gets the next free number: `lp`, `lp_2`, `lp_3`. The wires between the new blocks and the arguments that [name one of them](formats/nfgraph.md#arguments) follow |
| Name of a label | As for a block. Blocks and labels share their names. The wires that read its tags follow, and the tags keep their names |
| Label whose source has a label in the graph | Not added: the source keeps its label. The tags of the copied one become tags of that label. A tag keeps its name when that is free there, and else gets the next free name `t1`, `t2` and so on. The new blocks and, after a cut, the present ones that read them follow. A copied label without tags becomes one tag at its place. The paste names both labels |
| Tag without its label | In the graph of the copy, one more tag of the label. It keeps its name when that is free, and else gets the next free name `t1`, `t2` and so on. The new blocks that read it follow. In every other graph, also in one with a label of the same name, the tag is left out and its inputs stay without a source |
| Wire from another item | Stays when the copy comes from this graph, by the names of the project and the graph, and the graph still has the source under its name. It gets an automatic route. In every other case the input or the label stays without a source, which is an [error of the graph](formats/nfgraph.md#wires). This applies to optional inputs and to those of a list as well |
| Param with the same declaration in the graph | Shared. The type, the quantity, the default and the limits count, and the unit and the description do not |
| Param that the graph does not have | Added, with its unit and its description |
| Param with another declaration in the graph | The declaration of the graph stays. The copy gets a param of its own with the next free number |
| Param that the text does not declare | The param of the graph with this name. Without one, the input stays without a source |
| Schedule | Its name stays. The compiler reports a schedule that the graph does not have |
| Peripheral | Its tag stays, also when another block uses it |
| Module or graph that the project does not have | The paste is refused, with the names of all of them |
| Graph that contains the graph of the paste, at any depth | The paste is refused, with the names of all of them |
| [Hardware block](formats/nfgraph.md#levels) or source of a schedule, in a graph below the top graph | The paste is refused, with the modules of all of them |
| Graph that has such a block, at any depth | The paste is refused in every graph, with the module and the graph |

- The rule for hardware blocks and sources of schedules is the one of the compiler. The
  message names the modules: `Cannot paste blocks, top graph only: hardware block servo`.
- The wires that read the copied blocks and tags do not move to the new ones. The paste
  of a cut is the exception.
- A block or a param does not take a name that a wire or an input of the graph reads
  without a present source, nor one that a value of a variables file has without a
  present param.
- A text with nothing but tags that are left out is refused: `Cannot paste tags, other
  graph`, or `Cannot paste tags, unknown label <name>` when the graph has lost the label.
- A new block in the top graph belongs to the [first stage](formats/nfproj.md#stages).
  The paste of a cut is the exception.

### Restored wires

The paste of a cut leads the wires to the other blocks, labels and outports from the new items again,
under their new names and in the same batch. The undo history is the source of the wires, not
the text. It tells that an input is the one of the cut: a name does not, since another
block can have it by now.

A wire comes back when all of these apply:

- The paste goes to the graph of the cut.
- The cut is among the steps that can be undone, so it was not taken back. It is the last
  step that began with the graph of the text and removed its blocks.
- In every state since the cut, the block has existed under its name, with the same
  module or graph, and the input had no source.
- No batch since has given the name of the block to a new or a renamed one. After a
  reload or a restore, the block is equal to the one before.
- The input has the type and the quantity that it had. For an instance, the inport of the
  graph is still the same one, by the same rules.

The same rules apply to a wire to a label or an outport: it is still the one of the cut, and
had no source since. Neither has a type of its own.

The input keeps its side. The bends come back when the paste puts the block at the place
that it had, and the other block or label has not moved, turned or changed its size. In every
other case the wire gets an automatic route.

An input, a label or an outport is never taken from another source. The paste names each wire that it
leaves out, with the reason:

| Reason | Condition |
| - | - |
| `other graph` | The paste goes to another graph or project |
| `input in use` | The input has a wire or a param, as after a first paste of the cut or an undo of the cut |
| `label in use` | The label has a source |
| `signal has label` | The output has another label among the new items |
| `outport in use` | The outport has a source |
| `unknown input` | The graph has no block of this name, or the block no such input |
| `unknown label` | The graph has no label of this name |
| `unknown outport` | The graph has no outport of this name |
| `unknown output` | The new block has no such output, or the graph has lost the label of the tag |
| `input changed since cut` | The block or the input can be another one, or the input had a source in between |
| `label changed since cut` | The label can be another one, or had a source in between |
| `outport changed since cut` | The outport can be another one, or had a source in between |
| `cut not in history` | The cut was taken back, the project was opened after it, or the text comes from another program |

### Restored stages

The paste of a cut in the top graph puts each block into the stage that it had before the
cut, in the same batch. The undo history is the source of the stages, and the cut has to be
among its steps as for the wires. A stage is the same one under these rules:

- A rename keeps it, so the block goes to the stage under its present name.
- A stage that was removed, or that lost its last block, is gone. A later one of the same
  name is another stage. This includes a stage that loses its last block with the cut.
- After a reload or a restore that changes the project file, the stage is there under its
  name and lists the same blocks as before.
- A step that was taken back has no effect.

When a stage is gone, its blocks go to the first stage. The paste does not add the stage
again, and names it once with the reason:

| Reason | Condition |
| - | - |
| `removed since cut` | The project has no stage of this name |
| `changed since cut` | The stage of this name can be another one |
| `cut not in history` | As for the wires. No stage has a name then. Only for a project with several stages |

A stage takes any number of blocks, so every paste of the same cut goes to it. A copy, a
duplicate, a cut from a graph below the top graph and a cut from another project go to the
first stage without a message.

### Values

The values of the new blocks and params are part of the same batch, so one undo takes
them back. They go to the file that [`set_value`](commands.md#values) takes: the last
variables file, for a name without a value.

| Value | Rule |
| - | - |
| Param of a new instance | Set under the new name of the block |
| Param that the paste adds | Set under the new name of the param |
| Param that the graph has already | Stays. The paste names the param when its effective value differs from the one in the copy, which is the default for a param without a node |
| Graph with several instances | Set for each instance |

A param keeps its default in the cases below. The paste adds the items and names each of
these values with the reason:

| Reason | Condition |
| - | - |
| `unknown param` | The graph of the instance does not have the param |
| `bound param` | The param follows a param of the graph that holds the instance |
| `other type or quantity` | The project declares the param with another `type` or `quantity`, or the text does not tell them |
| `outside limits` | The value is below `min` or above `max` |
| `name too long` | The hierarchical name exceeds its limit |
| `graph without instance` | No instance of the graph exists, so its params have no values |
| `no variables file` | The project file lists none |

- A value is never changed to fit.
- A paste is refused as a whole when the origin may not change the variables file, or
  when a variables file has changed since the state that the paste was made for.
- A cut removes the values with the blocks. A paste in the same graph gives them back.
