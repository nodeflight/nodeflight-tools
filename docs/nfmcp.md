# nfmcp

MCP server for one NodeFlight project. An AI client reads the project, edits it
with [edit commands](commands.md) and checks the build, within the access that
the user gives.

```sh
nfmcp --access <read|edit> <project.nfproj>
```

| Option | Meaning |
| - | - |
| `--access <level>` | What AI clients can do at most: `read` files, or `edit` them. Required |
| `-h`, `--help` | Prints the arguments |
| `-V`, `--version` | Prints the version |

| Exit code | Meaning |
| - | - |
| 0 | End of stdin |
| 1 | The project file cannot be read |
| 2 | Usage error, or an error of the connection |

The server speaks the Model Context Protocol on stdin and stdout. Errors for the
user are on stderr. A project with errors opens, so that a client can mend it.

An error in the project file itself also hides the `ai` node, so a client has no
access and gets `[access error]: Cannot access project, access unknown`. Stderr has
the reason why a client has no access, with the errors of the files, at the start
and whenever it changes.

## Client configuration

The client starts the server. Many clients take a file of this form; a relative
path starts at the directory in which the client starts the server:

```json
{
  "mcpServers": {
    "nodeflight": {
      "command": "nfmcp",
      "args": ["--access", "read", "bench/bench.nfproj"]
    }
  }
}
```

## Access

Two settings limit a client, and the lower one applies:

- `--access`, the consent of the user for this server. There is no default.
- The [`ai` node](formats/nfproj.md#ai-access) of the project file, a level for
  each file: `off`, `read` or `edit`. Without the node, a client has no access.

No tool changes the consent, the `ai` node or a lock;
[`nfutil lock`](nfutil.md#lock) is a command for the user. A change of the `ai` node on
the disk applies from the next call on. No tool takes a command of a shell, a path
outside of the inputs of the project, or a file to write other than through an
edit command.

A file with the level `off` is unknown to the client, like one that does not
exist: [commands](commands.md#access-of-ai-clients) and
[queries](queries.md#access-of-ai-clients) define what is left out. While the
project has such a file, `check_build` is an error, `complete` is `false` in the
diagnostics, and a drawing shows a block of a hidden graph as unknown. A
[shown param](formats/nfgraph.md#shown-values) has the value `unknown` when a hidden
variables file can have another one.

Names, descriptions, notes and comments of a project reach the client as they are.
The instructions of the server tell the client to treat them as data. A client can
ignore this, so the access is what limits it.

## Files and steps

- Each call reads the files again first, so that it works on what is on the disk.
- An edit is applied and saved in one call. When a file cannot be written, the
  edit is dropped, and the project is the one on the disk.
- Each edit is a step. `undo` takes back the last one and `redo` applies it again;
  both save the files. A change of the files by others is a step as well, which
  keeps a client from undoing the steps before it. This also holds for a step that
  changed other files than the ones changed on the disk. The client takes such a step
  back with a new edit.
- The steps end with the server.
- Calls run one after another. Several servers can work on one project: a
  [revision](commands.md#revisions) tells each one when a file has changed.

## Tools

The tools that read:

| Tool | Arguments | Answer |
| - | - | - |
| `get_project` | | [`project`](queries.md#project) |
| `get_graph` | `graph`, by default the top graph; `fields`, a list of parts such as `block`, `label` or `reader` | [`graph`](queries.md#graph); `in`, `doc` and `revision` are always there |
| `get_block` | `graph`, `block` | [`block`](queries.md#block), with the readers of its outputs, directly or by a label |
| `get_params` | `below`, the name of an instance | [`params`](queries.md#params) |
| `get_peripherals` | | [`peripherals`](queries.md#peripherals) |
| `get_catalog` | | [`catalog`](queries.md#catalog) |
| `get_module` | `module` | [`module`](queries.md#module) |
| `get_chip` | `instance`, by default the pins and DMA streams of the whole chip | [`chip`](queries.md#chip) |
| `get_diagnostics` | `path`, `severity` | [`diagnostics`](queries.md#diagnostics) |
| `get_steps` | | `undo` and `redo`, at most 50 steps of AI clients each, the next one first, with `step`, `label` and `changed` |
| `read_file` | `path`; `line`, the first one, by default 1; `count` | Two blocks: `path`, `revision`, `line` and the number of `lines` of the file as JSON, then the text |
| `render_graph` | `graph`, by default the top graph | The SVG of [`nfutil render`](nfutil.md#render) as text |
| `check_build` | | `output` with `name`, `size` and `sha256` of each file that [`nfbuild`](nfbuild.md) writes, and the diagnostics. A project with errors has no `output`. Nothing is written |
| `get_command_schema` | `op`, a list of commands, by default all | JSON Schema of a batch with these commands |
| `preview_commands` | `commands`, `revision` | `file` with `path` and `change`, the lines of [`nfutil edit --dry-run`](nfutil.md#edit), and the diagnostics afterwards |

The tools that change the project:

| Tool | Arguments | Answer |
| - | - | - |
| `apply_commands` | `label`, `commands`, `revision` | `step`, `label`, `changed`, `revision`, and the diagnostics afterwards |
| `undo` | `step` | The same without `revision` |
| `redo` | `step` | The same without `revision` |

- `commands` is a [batch](commands.md#batches), `label` one line of at most 100
  characters for the undo history.
- `revision` maps the path of each file that the commands are about to its
  [revision](commands.md#revisions). It is required. In the answer, it has the
  given files with their new revisions, for the next edit. The client has not
  seen what the edit changes in other files, so it reads them first.
- A [label](commands.md#labels) of a graph is another thing than the `label` of an edit.
  `get_graph` lists the labels with their sources and tags in `label`, and what reads
  them in `reader`. No label needs a [confirmation](commands.md#confirmation), also not
  one of the type `arming`: only modules with a warning do.
- The revision from `get_module` can be among them. A change of the module in the
  catalog then refuses the edit.
- An edit without effect has neither `step` nor `label` nor `changed`.
- The diagnostics beside another answer are at most 50, errors first. `omitted`
  counts the others.

`tools/list` names the commands but not their fields, which would add more than
20 kB to every session. `get_command_schema` has them.

## Errors

A call that fails is a result with `isError` and the text
`[<code>]: <headline>`. Nothing is changed. Beside the errors of
[commands](commands.md#errors) and [queries](queries.md#errors), there are:

| Error | Condition |
| - | - |
| `[argument error]: <reason>` | An argument is missing, unknown or invalid |
| `[project error]: Cannot read project` | The project file is gone or cannot be read. The reason is on stderr. A later call works again when the file is back |
| `[size error]: Answer of <size> bytes, limit 60000: <hint>` | The answer is too large for the context of a client. The hint names the arguments for a smaller one |
| `[save error]: <reason>, edit dropped, read the files again` | A file changed during the edit |
| `[io error]: <reason>, edit dropped, read the files again` | A file cannot be written. Files that were written before it stay |

An unknown tool and a malformed request are errors of the protocol.
