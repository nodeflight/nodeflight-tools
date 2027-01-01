# nflsp

Language server for the files of NodeFlight, for any editor with a client of
the Language Server Protocol.

```sh
nflsp [--stdio]
```

| Option | Meaning |
| - | - |
| `--stdio` | Uses stdin and stdout, as without the option |
| `-h`, `--help` | Prints the arguments |
| `-V`, `--version` | Prints the version |

| Exit code | Meaning |
| - | - |
| 0 | `exit` after `shutdown` |
| 1 | `exit` without `shutdown`, or end of stdin |
| 2 | Unknown argument, or no threads |

The server never writes files. Changes go to the client as edits. The text of
an open document replaces the file on disk everywhere, so unsaved changes in
several files of a project count together.

## Features

| Feature | Netlists (`.nfnet`) | Project files (`.nfproj`, `.nflib`, `.nfgraph`, `.nfhw`, `.nfvars`, `.nfscen`) | Description files (`.nfmod`, `.nfsym`, `.nfunits`, `.nfperiph`, `.nfchip`, `.nfboard`, `.nfcat`) |
| - | - | - | - |
| Diagnostics | Load of the netlist, with the catalog | Every project that contains the file; for a scenario, the scenario with its project | File, and the catalog that contains it |
| Inlay hints | Names of the arguments of `mod` and of the slots of `per` | Quantity of each input and label that the wires determine, place of each block in the execution order; see [Instances](#instances) | – |
| Hover | Modules, arguments, outputs, instances, variables, schedules, peripherals, resources | Same, with ranges, quantities and rates of schedules | Items of the catalog |
| Definition, references, highlights | Links, variables, tags, included files, module types | Across the files of a project and its libraries, and into the catalog | Items of the catalog and their uses |
| Completion | Instructions, module types, links, variables, tags, resources, paths | Nodes, properties and their values, names, module types, arguments, resources | Nodes, properties and their values; in a `.nfmod` file, the symbols of the `.nfsym` file beside it |
| Rename | – | Blocks, labels, tags, params, schedules, inports, outports, peripherals, stages | – |
| Formatting | – | As `nfutil fmt` | As `nfutil fmt` |
| Semantic tokens, document symbols | Yes | Yes | Yes |

### Diagnostics

Codes, severities and headlines are those of
[`nfutil check`](nfutil.md). A range covers the word at the position of the
finding.

A check starts 150 ms after the last change, so none runs during continuous
typing. It covers the open documents and everything that they are a part of,
and also publishes findings of files that are not open. A finding disappears
with the check that no longer reports it. A check that a further change
overtakes publishes nothing.

A [`lock`](formats/nfproj.md#ai-access) is compared with the text of an open
document, saved or not.

### Instances

A name of a graph has its uses in the graph, in the graphs that instantiate it,
and in the project files:

| Name | Uses outside of its graph |
| - | - |
| Block | Hierarchical names in `.nfvars`, such as `gen` in `"gen/amp"`; `include` of a `stage`, for a block of the top graph; `cut`, `param` and signals of a scenario |
| Param | Last part of hierarchical names in `.nfvars` and of a `param` in `.nfscen`; `param` of the instance |
| Schedule port | Property of `arg` of the instance |
| Schedule | `schedule` of a scenario that runs the graph |
| Inport, outport | `input` and `output` of the instance; `from` of the wires that read the outport; signals of a scenario |

Definition, references, rename and completion follow these uses through any
number of levels, also into the graphs of a library. In a hierarchical name, each part leads to its block or param.

A graph with several instances has values per instance: the quantity and the
[range](formats/nfgraph.md#ranges) of an input, the quantity of a label, the place in the
execution order, the value of a param, the rate of a schedule port. An inlay hint shows a value that all instances in all projects
have, and is left out otherwise. A hover lists the values per instance where
they differ, up to 20 of them:

```text
Execution order per instance:

- `left/second`: runs as number 4 of `fast`
- `right`: runs as number 1 of `slow`
```

The hover of an `input` shows its computed quantity and the range of its values. The hover of
a module starts with its `warning`, and so does its description in a completion.

An argument, an output or a param with a chosen
[unit](formats/descriptions.md#units-of-angular-velocities) shows its range, its default and
its values in this unit. The number of the file follows in rad/s. A hover on a constant with a
unit, in a graph or in a `mod` line of a netlist, has the value too:

```text
const float angle/time [rpm], range 0 to 10000 rpm (0 to 1047.1975 rad/s), default 100 rpm (10.471975 rad/s)

**value** `osc.top`

6000 rpm (628.31854 rad/s)
```

Completion inserts the number in rad/s, and has the converted one beside it, such as
`default, 100 rpm`. A `var` line of a netlist has no unit, since it names no quantity.

A [label](formats/nfgraph.md#labels) and its tags have uses in their graph only. In
`"armed.front"`, the first part leads to the label and the second one to the tag. The
hover of both shows the source of the label, its type with the size of a vector, its
quantity and the description:

```text
**label** `armed`

from `gate.out`, arming

Permit of all motors.
```

After `from=` of an input or an outport, a completion has the outputs, the inports and
the tags of the labels with a source; after `from=` of a label, no tags. It does not
compare types, neither for outputs nor for tags. An `input` and an `outport`
[without a source](formats/nfgraph.md#wires) have `from` in the completion, and are uses of
their names like the others: a rename of an inport reaches the inputs of the instances.

Completion offers the values of `.nfvars` by hierarchical name. It leaves out
params that a graph binds, graphs that would contain themselves, and, in a
library, the libraries that its `.nflib` does not list. `level` and `lock` of an `ai` node
take the input files of the project, those of its libraries and its catalog included;
`lock` leaves out the project file.

### Rename

A rename changes every use in the files of each project that contains the item,
and in the scenarios of these projects.
The server compiles each of these projects before and after, and refuses a
rename that adds an error or that leaves a value without its param. Other
reasons for a refusal:

| Reason | Example |
| - | - |
| Name is not an identifier, or is too long | `[rename error]: Invalid name` |
| Name is taken in the same graph; blocks and labels share their names | `[rename error]: Duplicate block` |
| Item belongs to the catalog or to a library of the project | `[rename error]: Cannot rename module` |
| File of the project has a syntax error, which can hide a use | `[rename error]: Cannot rename block` |
| Block has an unknown module or graph, whose interface may use the name | `[rename error]: Cannot rename schedule` |
| A project has a use in a file of a library, or a `lock` of a file with a use | `[rename error]: Cannot rename param` |

A library that a project of the workspace uses cannot change through a rename:
other projects may depend on its names. Without such a project, the names of a
library change in the files that its `.nflib` lists, without the comparison of
a compiled project.

The name of a label or a tag has no use in another file, so an error there does not
prevent its rename.

A name in `show` of an instance stands for a param before an inport, and is there once.
When a param or an inport gets a name that the `show` node already has, the old name
leaves the node. So does the name of an inport that gets the name of a param. A `show`
node without names goes with its line.

A rename does not move nodes. The canonical form sorts blocks and other nodes by
name, so `nfutil fmt --check` can report a file after a rename until it is
formatted.

The execution order of blocks that do not depend on each other follows their
names, so a rename of a block can change it. The rename then takes place, and the
server shows a message per schedule:
`[rename warning]: Changed execution order of schedule fast in bench.nfproj`.

A scenario with a syntax error does not prevent a rename, and none of its text changes.
The server shows a message per scenario that contains the name as a word and whose
`project` is a project of the item or cannot be read:
`[rename warning]: Syntax error in scenario scenarios/loop.nfscen, not renamed`. The path
is relative to the directory of the project; without a known project it is the file name.

### Formatting

The edits cover only the lines that differ. A file with errors gets no edits,
and neither does a manifest (`.nfman`).

## Settings

The settings are in the section `nodeflight`:

| Setting | Meaning |
| - | - |
| `nodeflight.catalog` | Directory of an exported catalog, directory with description files, or description file. A relative path counts from the first workspace folder |
| `nodeflight.target` | Chip for description files, such as `stm32f722xe`, when no `board.nfboard` names it |

An empty text is the same as no setting. The server reads the settings from:

- `initializationOptions` of `initialize`
- `workspace/configuration`, when the client supports it
- `workspace/didChangeConfiguration`, when the client does not support
  `workspace/configuration`

Each source replaces all settings of an earlier one.

The object of `initializationOptions` holds the settings with or without the
section:

```json
{ "nodeflight": { "catalog": "../catalog", "target": "stm32f722xe" } }
```

## Catalog of a file

The server takes the first of:

1. the exported catalog that contains the file, found by its `catalog.nfcat`
2. the catalog of the project that contains the file, or for a netlist, of the
   project file in a directory above it
3. the setting `nodeflight.catalog`
4. the description files of the repository that contains the file, or of its
   workspace folder

A netlist in the output of a project thus gets the catalog of the project, and
a `boot.nfnet` in the source tree of the firmware gets the descriptions beside
it.

A project contains the files that it names, directly or through libraries. Of
several projects that contain a file, the nearest one gives the catalog.

A scenario, and a graph that only a scenario lists, take the catalog that the
scenario names.

The projects of a file are searched in the directories above it, in its
repository and in the repositories around that one, in the workspace folders,
and in the repositories of the open documents. A library in a submodule or in a
repository beside the project thus gets the findings and the values of its
projects. A graph of a library without a project gets names and completion from
the files that the `.nflib` lists, and the findings of the file alone.

The search for description files and projects leaves out:

- directories with the names `build`, `node_modules` and `out`
- directories with the file `CACHEDIR.TAG`, such as the output of cargo
- hidden directories
- directories that a `.gitignore` names; patterns with wildcards do not count
- symbolic links to directories
- other repositories inside the folder
- exported catalogs

Of files with the same name and content, one counts. The search ends after
20 000 directories.

The target for description files is the one of the nearest `board.nfboard` in
the directory of the file or above it, then the setting `nodeflight.target`,
then the only target of the descriptions.

## Load of a netlist

The findings of a netlist depend on the files that the device loads before it.
The directories decide where `/int` and `/ext` are:

| Place of the netlist | `/int` | `/ext` |
| - | - | - |
| Below a directory `int` or `ext`: copy of a device or a card | Directory `int`, else the one of the catalog | Directory `ext` |
| Beside a `boot.nfnet`: deployment | Directory of the netlist | – |
| Below the directory of a project file: output of a build | The one of the catalog | Directory of the netlist, as the `output` of the project |

A load starts with `/int/boot.nfnet`, else with the `main.nfnet` beside the
netlist, when that load contains the netlist. Otherwise it starts with the
netlist itself.

## Connecting a client

Start `nflsp` without arguments, one process per workspace, and send it the
documents with the suffixes above. The suffix of the URI selects the format;
the server ignores the language identifier.

| Ability of the client | Use |
| - | - |
| `workspace.workspaceFolders` | Folders for the search. `rootUri` serves clients without it |
| `workspace.configuration` | Settings |
| `workspace.didChangeWatchedFiles.dynamicRegistration` | Changes on disk. Without it, the server reads the files again after each `textDocument/didSave` |
| `workspace.workspaceEdit.documentChanges` | Edits of a rename carry the versions of open documents |
| `workspace.inlayHint.refreshSupport`, `workspace.semanticTokens.refreshSupport` | New hints and colours after a change in another file |

Positions count UTF-16 code units. Changes arrive as ranges or as the whole
text.

Semantic tokens have the standard types `comment`, `keyword`, `number`,
`string`, `enumMember`, `property`, `type`, `variable` (blocks, labels and instances),
`parameter` (params), `event` (schedules), `interface` (peripherals and
resources) and `namespace` (stages and files), with the modifier `definition`.

A request whose document changes before the answer is complete ends with the
error `ContentModified`. For a rename, a change of any document counts.

## Limits

- Only `file:` URIs. An unsaved document without a path gets no answers.
- No rename in netlists, and no formatting of them.
- The `catalog` of a scenario and the path of a `playback` have no definition to
  go to.
- A rename does not change a scenario that has a syntax error. A message names the
  scenario, unless the graph of the item is in no project and the error hides the
  `graph` node that lists it.
- A rename in a library does not find uses in projects and libraries that are
  outside of the search.
- Semantic tokens of whole documents only, without ranges and differences.
