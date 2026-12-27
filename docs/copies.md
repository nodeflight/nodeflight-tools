# Copies of graph items

A copy is a text with blocks and notes of a graph. The editor [`nfgui`](nfgui.md)
puts it on the clipboard and reads it from there, so any program can take or give
one. The crate `nf-app` writes and reads the text, and makes the batch of
[edit commands](commands.md) that adds the items to a graph.

## Text

The first line names the origin. The rest is a [graph file](formats/nfgraph.md):

```
nodeflight-copy version=1 project="bench" graph="system.nfgraph"
nodeflight-graph version=1

param gen_offset type=float quantity="1" default=0.0 min=-100.0 max=100.0 {
    doc "Offset of the sine."
}

block gen module=add_f {
    at 520 60
    arg schedule=slow
    input in_1 from="gen_amp_m.out"
    input in_2 param=gen_offset
}
```

| Property | Value |
| - | - |
| `version` | `1`. A reader refuses any other version |
| `project` | Name of the project |
| `graph` | Project path of the graph |

- The nodes of the graph file are `param`, `block` and `note`. The text has at least
  one block or note, and each param that its blocks read.
- A block keeps its wires, also those from a source that is not in the text.
- The reference of a block to a graph is the one that a graph of the project has.
  A copy of a library graph names its library: `graph="wave/sine_gen"`.
- Schedules, inports and outports are no part of a copy. They are the interface of the
  graph, and a new one changes every instance.
- The values of variables files and the comments are no part of a copy.
- A text is UTF-8, with any layout that KDL allows. A text with an error is refused as
  a whole: `[copy error]: Invalid copy, <reason>`.

## Paste

The items keep their distances to each other, with the bends of the wires between
them. All of them are added, or none is.

| Item | Rule |
| - | - |
| Name of a block | Stays when it is free in the graph. Else the block gets the next free number: `lp`, `lp_2`, `lp_3`. The wires between the new blocks follow |
| Wire from another item | Stays when the copy comes from this graph, by the names of the project and the graph, and the graph still has the source under its name. It gets an automatic route. In every other case the input stays open |
| Param with the same declaration in the graph | Shared. The type, the quantity, the default and the limits count, and the description does not |
| Param that the graph does not have | Added, with its description |
| Param with another declaration in the graph | The declaration of the graph stays. The copy gets a param of its own with the next free number |
| Param that the text does not declare | The param of the graph with this name. Without one, the input stays open |
| Schedule | Its name stays. The compiler reports a schedule that the graph does not have |
| Peripheral | Its tag stays, also when another block uses it |
| Module or graph that the project does not have | The paste is refused, with the names of all of them |

- The wires that read the copied blocks do not move to the new ones.
- A block or a param does not take a name that a wire or an input of the graph reads
  without a present source, nor one that a value of a variables file has without a
  present param.
- A new instance has the default values of its params, also after a cut: the values in
  the variables files go with the removed block.
- A new block in the top graph belongs to the first stage.
