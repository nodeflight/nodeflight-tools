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

| Feature | Netlists (`.nfnet`) | Project files (`.nfproj`, `.nflib`, `.nfgraph`, `.nfhw`, `.nfvars`) | Description files (`.nfmod`, `.nfunits`, `.nfperiph`, `.nfchip`, `.nfboard`, `.nfcat`) |
| - | - | - | - |
| Diagnostics | Load of the netlist, with the catalog | Every project that contains the file | File, and the catalog that contains it |
| Inlay hints | Names of the arguments of `mod` and of the slots of `per` | Quantity of each input that the wires determine, place of each block in the execution order | – |
| Hover | Modules, arguments, outputs, instances, variables, schedules, peripherals, resources | Same, with ranges, quantities and rates of schedules | Items of the catalog |
| Definition, references, highlights | Links, variables, tags, included files, module types | Across the files of a project and its libraries, and into the catalog | Items of the catalog and their uses |
| Completion | Instructions, module types, links, variables, tags, resources, paths | Nodes, properties and their values, names, module types, arguments, resources | Nodes, properties and their values |
| Rename | – | Blocks, params, schedules, inports, outports, peripherals | – |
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

### Rename

A rename changes every use in the graph and in the files of each project that
contains it. The server compiles the result first and refuses a rename that
adds an error. Other reasons for a refusal:

| Reason | Example |
| - | - |
| Name is not an identifier, or is too long | `[rename error]: Invalid name` |
| Name is taken in the same graph | `[rename error]: Duplicate block` |
| Item belongs to the catalog or to a library of the project | `[rename error]: Cannot rename module` |
| File of the project has a syntax error, which can hide a use | `[rename error]: Cannot rename block` |
| Block has an unknown module, one of whose arguments may use the name | `[rename error]: Cannot rename schedule` |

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

The search for description files and projects leaves out:

- directories with the names `build`, `node_modules`, `out` and `target`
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
`string`, `enumMember`, `property`, `type`, `variable` (blocks and instances),
`parameter` (params), `event` (schedules), `interface` (peripherals and
resources) and `namespace` (stages and files), with the modifier `definition`.

A request whose document changes before the answer is complete ends with the
error `ContentModified`. For a rename, a change of any document counts.

## Limits

- Only `file:` URIs. An unsaved document without a path gets no answers.
- No rename in netlists, and no formatting of them.
- No hints for the quantities and the execution order of projects that
  `nfbuild` does not support, such as those with instances of graphs.
- Of `.nfscen` files, only the format node is checked.
- Semantic tokens of whole documents only, without ranges and differences.
