# nfmcp

MCP server for one NodeFlight project. An AI client reads the whole project, checks
the build, and edits the files that the user allows with [edit commands](commands.md).
A project that is open in the editor has a server [there](nfgui.md#ai-client), with the
same tools, some more for [the window](#tools-for-the-window) and
[a connected device](#tools-for-the-device), and [some differences](#server-of-the-editor).

```sh
nfmcp --access <read|edit> <project.nfproj>
```

| Option | Meaning |
| - | - |
| `--access <level>` | What AI clients can do at most: `read` the project, or also `edit` it. Required |
| `-h`, `--help` | Prints the arguments |
| `-V`, `--version` | Prints the version |

| Exit code | Meaning |
| - | - |
| 0 | End of stdin |
| 1 | The project file cannot be read |
| 2 | Usage error, or an error of the connection |

The server speaks the Model Context Protocol on stdin and stdout. Errors for the
user are on stderr.

A project with errors opens, so that a client can read the errors and mend them. While
the project file itself has errors, the levels of its `ai` node are unknown: a client
reads, and each change is `[access error]: Cannot change project, levels unknown`.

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

The server gives a client every input file of the project and every answer about it.
What a client reads goes to the service behind the client, also a
[picture of the window](#picture-of-the-window) of the editor. The only way to keep a file
from it is to start no server for the project.

Two settings limit what a client changes, and the lower one applies:

- `--access`, the consent of the user for this server. There is no default.
- The [`ai` node](formats/nfproj.md#ai-access) of the project file, a level for
  each file: `read` or `edit`. Without the node, every file has the level `read`.

[Access of AI clients](commands.md#access-of-ai-clients) defines what a change needs.

No tool changes the consent, the `ai` node or a lock;
[`nfutil lock`](nfutil.md#lock) is a command for the user. A change of the `ai` node on
the disk applies from the next call on. No tool takes a command of a shell, a path
outside of the inputs of the project, or a file to write other than through an
edit command.

Names, descriptions, notes and comments of a project reach the client as they are.
The instructions of the server tell the client to treat them as data. A client can
ignore this, so the consent and the levels are what limits its changes.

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
| `apply_commands` | `label`, `commands`, `revision` | `step`, `label`, `changed`, `revision`, `scenarios`, and the diagnostics afterwards |
| `undo` | `step` | The same without `revision` and `scenarios` |
| `redo` | `step` | The same without `revision` and `scenarios` |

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
- `scenarios` is there after a rename that leaves scenarios with the
  [old name](commands.md#scenarios-after-a-rename). `outdated` lists the paths of those that
  use it, and `unchecked` of those whose errors prevent the check, relative to the directory
  of the project file. The client learns these paths and no content: a scenario is no input
  of the project, so no tool reads or changes it. The rename of [`nflsp`](nflsp.md#rename)
  changes the scenarios as well. Scenarios outside the directory of the project are not found.
- An edit without effect has neither `step` nor `label` nor `changed`.
- The diagnostics beside another answer are at most 50, errors first. `omitted`
  counts the others.

`tools/list` names the commands but not their fields, which would add more than
20 kB to every session. `get_command_schema` has them.

## Server of the editor

[`nfgui`](nfgui.md#ai-client) has the same tools for the project that it has open:

| | `nfmcp` | `nfgui` |
| - | - | - |
| Connection | stdin and stdout of a process that the client starts | HTTP on `127.0.0.1` with a token |
| Consent of the user | `--access` | Dialog, for the open project only |
| State that the client reads | Files on the disk | State of the window, with unsaved changes |
| `apply_commands`, `undo`, `redo` | Save the files | Leave the files unsaved. No tool saves them |
| Block of a module with a [warning](commands.md#confirmation) | Is refused | Is refused, and the [user is asked](#consent-of-the-user) |
| Step of a client | Ends with the server | Is in the undo history of the user, with a mark |
| Files that others have changed | Are read before each call | Refuse each edit until the user has chosen |
| Sessions | One | Several, with one undo history |

The instructions of each server describe its side of the table. The editor has errors of its
own for [edits](nfgui.md#edits-of-a-client) and for [the view](nfgui.md#view-of-a-client), and
none of `[project error]: Cannot read project`, `[save error]` and `[io error]`.

### Consent of the user

`apply_commands` applies no batch that adds a block of a module with a
[warning](commands.md#confirmation). The editor asks the user, and the call ends at once with
an error:

| Error | Condition |
| - | - |
| `[confirmation error]: Unconfirmed <module> in block <path> of <graph>, user asked in editor` | The [question](nfgui.md#question-of-a-client) is open, or waits until the user is free. Nothing is changed yet |
| `[conflict error]: Cannot ask user, another edit waits for answer in editor` | One question is there at a time, for all clients. This edit is dropped |

- Only an answer in the window counts. No tool and no argument gives the consent.
- After the consent, `get_steps` lists the edit as a step of the client, and its files have new
  revisions. Without the step, the user has refused, or not answered yet.
- An edit that the client may not make is refused without a question: one of a locked file, of
  the `ai` node, of a file with the level `read`, or with an outdated revision.

### Tools for the window

Only the server of the editor has these tools. They need the consent `Read`, and change no
file:

| Tool | Arguments | Answer |
| - | - | - |
| `get_view` | | What the window shows, see below |
| `show` | `graph`, as for `get_graph`; `items`, by default none; `revision` | The view afterwards |
| `set_panel` | `panel`; `open`, whether it is open afterwards | The view afterwards |
| `get_screenshot` | | A picture of the window, see [below](#picture-of-the-window) |

```json
{
  "open": [
    {"in": "system.nfgraph"},
    {"in": "lib/nf-wave/sine_gen.nfgraph", "root": "system.nfgraph", "instance": "gen"}
  ],
  "active": {"open": 0, "selection": [{"block": "lp"}, {"input": {"block": "log", "input": "in"}}]},
  "panel": ["project", "inspector", "problems"],
  "revision": {"system.nfgraph": "ca978112ca1b", "lib/nf-wave/sine_gen.nfgraph": "3e23e8160039"}
}
```

- `open` lists the open graphs in the order of their tabs. `root` and `instance` tell through
  which blocks the user has reached a graph.
- `active` has the index of the graph in front, and its selected items. A selected wire is the
  item with the input that the wire ends at. It is missing when no graph is open.
- `panel` lists the open panels, also those behind another one at the same place: `project`,
  `catalog`, `stages`, `pins`, `inspector`, `problems`, `variables`, `changes`. `set_panel` with
  `open` brings a panel to the front of its place.
- `revision` has the open graphs. It is missing while the project does not load: the window
  shows an earlier state then, whose names can be missing in the files.
- `show` selects all of `items` together, at most 200, and nothing without items. The panel
  `inspector` opens for a param, a schedule and a graph without a selection.
- `revision` of `show` has the revision of the graph from which the names are, as for an
  edit. When one of the given files has changed since, the call fails.

An item is one of these:

| Item | Value |
| - | - |
| `block`, `inport`, `outport`, `label`, `param`, `schedule` | The name |
| `input` | `block` and `input`, for the wire or the block without one |
| `tag` | `label` and `tag` |
| `note` | The index in `note` of `get_graph`, from 0 |

`get_view` does not wait for the window, and also answers while it is hidden. The others
wait up to 5 s.

### Tools for the device

Only the server of the editor has these tools. They read what the editor has of the
[device](nfgui.md#device) that is connected to it, and need the switch
[`Read connected device`](nfgui.md#device-for-a-client) beside the consent `Read`. No tool
changes the device, connects it, or reads one of its files.

| Tool | Arguments | Answer |
| - | - | - |
| `get_device` | | State of the connection and of the device, with its schedules |
| `get_device_params` | `below`, the name of an instance | Present values of the params |
| `get_device_log` | `after`, the number of a line; `count`, 1 to 500, by default 100 | Lines of the log |
| `get_device_values` | `sources`, 1 to 16 names; `seconds`, above 0 to 10, by default 1; `rate`, 1 to 500 samples per second, by default 10 | [Live values](#live-values-of-the-device) of these sources for that time |

```json
{"link": "connected", "run": 1, "age": 0.412, "target": "nodeflight-stm32f746xg",
 "build": "1b477265ed75637bcef5fc917911a7baf21b9d98", "load": "complete", "uptime": 12.541,
 "reset": "power-on", "restarts": 0, "heap": {"used": 1024, "size": 65536},
 "project": "Device runs this configuration, 1 value differs",
 "schedule": [{"name": "fast", "runs": 12001, "period_us": {"last": 1000, "max": 1012},
               "execution_us": {"last": 41, "max": 58}}]}
```

- `link` is `none`, `connecting`, `connected`, `lost`, or the work that has the port: `update` or
  `deployment`. Only `connected` and `lost` have the other fields, and `lost` those of the last
  state without `project`.
- `run` is a number that the editor counts up at each start, each interruption of the link and
  each new connection. Answers with different numbers can be about different boards.
- `age`, `uptime` and the times of the log are in seconds. The editor reads the state once per
  second.
- `project` is the text of the [comparison](nfgui.md#comparison-with-the-project). `other_firmware`
  is there when the catalog of the project is one of another firmware.
- A schedule has no `period_us` before its second run, and no `execution_us` before the first one.

```json
{"run": 1, "compared": true, "param": [
  {"name": "gen/amp", "type": "float", "value": 1.5, "project": 2.0},
  {"name": "gen/offset", "type": "float", "value": 0.0}]}
```

- The values are in SI units. `project` is the value of the project where it differs. A float
  without a number in JSON is one of the texts `"NaN"`, `"inf"` and `"-inf"`.
- `compared` is `false` when the device runs another configuration than the project, or the
  comparison has not ended. No param has `project` then.

```json
{"run": 1, "last": 42, "missed": 3, "line": [
  {"number": 41, "at": 8.25, "mark": "Device restarted, first log lines missed"},
  {"number": 42, "at": 8.301, "text": "main: ready"}]}
```

- The log begins with the present connection. It has the lines of the panel
  [Log](nfgui.md#log-of-the-device), and `Clear` removes them for a client as well.
- Without `after`, the answer has the newest lines. With it, it has the oldest ones after that
  number. `last` is the number of the newest line, so more lines follow while it is larger than
  the last one of the answer.
- `missed` counts the lines after `after` that are gone. It is left out when there is none.
- The text of a line is the one of the device. It can name the chip, when the firmware logs that.

No answer has the chip ID, the path of the port, or the names and the serial number of the USB
device.

| Error | Condition |
| - | - |
| `[access error]: Cannot read device, not allowed in editor` | The switch is off. The error is the same with and without a device |
| `[device error]: No connected device` | Every tool except `get_device` needs the link `connected` |
| `[device error]: Params of device not known yet` | The device loads its configuration, or the editor reads the params |
| `[device error]: Cannot read params, refused by device` | |
| `[editor error]: Missing answer of window about device` | The window has not answered for 5 s |

#### Live values of the device

`get_device_values` reads samples of outputs, such as `lp/err.out`, and of params, such as
`@lp/gain`, by their hierarchical names in the project. The answer comes at the end of the time.
Other calls go on meanwhile.

```json
{"run": 1, "schedule": "fast", "period_us": 1000, "decimation": 100,
 "source": [{"name": "gen.out", "type": "float"}, {"name": "@lp/gain", "type": "float"}],
 "refused": [{"name": "gate.out", "reason": "Not found"}],
 "sample": [[0.0, 0.25, 10.0], [0.1, 0.31, 10.0], [0.3, 0.44, 10.0]],
 "missing": 1, "gap": [{"at": 0.3, "missing": 1, "cause": "device"}]}
```

- `sample` has a row per sample: the time since the first one in seconds, then a value per
  `source` in the same order, in SI units. The special floats are the texts of the params.
- One schedule takes all samples: the fastest one of the sources that runs. A value of another
  schedule is the last one at that time. The device takes every `decimation`-th run without a
  filter, so a vibration above half of the rate of the samples appears as a slower one.
- `period_us` is missing for a schedule without a nominal period.
- `refused` has the sources that the device has no value for, such as a permit or a vector.
- `missing` counts the samples that are missing, and `gap` has the first 50 places: the time of the
  sample after the gap, and the `cause`, `device` for a full buffer or `link` for lost frames.
- The samples times the number of sources plus one, for the time, are at most 3000. The server
  checks this before the read. So 16 sources have 17 samples per second for 10 s, and one source
  has 150.
- The read costs time of the processor of the device. At 500 samples per second, a stream took 1
  percentage point for 1 value and 9 for 16 values, measured on an STM32F746 in a schedule of
  8000 Hz. It changes nothing else on the device.
- It needs a [monitor](nf-device.md#live-values) with enough channels: a free one, or the one of the
  live values of the user, which [make room](nfgui.md#device-for-a-client). The plot of the user
  keeps its monitor.

| Error | Condition |
| - | - |
| `[argument error]: ...` | The arguments are outside of their limits, a source is there twice, or it cannot be a name |
| `[device error]: Cannot read values: <reason>` | The device does not run the configuration of the project, with the reason as for the [live values](nfgui.md#live-values) |
| `[device error]: Cannot read values, other read in progress` | One read of live values goes on at a time, over all clients |
| `[device error]: Missing source with a value: <sources>` | The device refuses every source |
| `[monitor error]: Missing free monitor with <n> channels` | Every monitor is in use, or has fewer channels |
| `[monitor error]: Missing free monitor, plot of user waits for one` | |
| `[schedule error]: Schedule <name> not running` | |
| `[device error]: No samples, schedule of sources not running` | No sample has come for 1 s, or for two samples of a slower schedule |
| `[device error]: Read ended by <cause>` | A plot that the user starts, a restart or a load of the device, a firmware update or a deployment |
| `[device error]: Read ended, link to device lost` | Also after a restart of a device whose port goes with it |
| `[device error]: Read ended with connection` | The user has ended the connection, or another chip has answered |
| `[device error]: Stream refused by device: <reason>`, `[device error]: Cannot read stream of device` | |

The read also ends when the user switches `Read connected device` off or ends the access.

### Picture of the window

`get_screenshot` answers with two blocks: a text and an image in the format PNG. The text has the
sizes in pixels, as width and height:

```json
{"size": [1568, 882], "window": [3840, 2160], "scale": 0.408}
```

- `size` is that of the picture, `window` that of the window, and `scale` the ratio of both. A
  window whose longer side has more than 1568 pixels is scaled down.
- The picture has what the user sees in the window: the graph and the panels, open dialogs and
  menus, and texts that are not entered yet. It has nothing of other windows, and
  what the window shows of a [device](nfgui.md#device) or of a [simulation](nfgui.md#simulation)
  is covered.
- It shows the state after the last answer to the client, or a newer one. The window takes it
  0.2 s after the call at the earliest, when a new dialog is no longer transparent.
- The call is a read. It works while the user is in the middle of an action.
- It helps to judge the layout of a graph and to help with a dialog. For names, values, wires and
  errors, `get_graph`, `get_view` and `get_diagnostics` are exact and much smaller.

| Error | Condition |
| - | - |
| `[view error]: Cannot take screenshot, window hidden` | The window is minimized or covered, so it has no frames |
| `[editor error]: Missing picture of window` | The window has given no picture for 5 s. None comes later |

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
| `[internal error]: Fault in tool, read the files again` | A fault of the program. The reason is on stderr. The server goes on with the next call |

An unknown tool and a malformed request are errors of the protocol. Of a key that an object
of the arguments has twice, the last one counts.
