# nfgui

Graphical editor for the graphs of a NodeFlight project. It shows graphs as
[`nfutil render`](nfutil.md) draws them, and edits their wires, blocks, ports,
notes, labels, schedules and params, the stages of the netlist, and the pins of hardware blocks.
Every change is a batch of [edit commands](commands.md), and one step of the undo history.

```sh
nfgui [--graph <file> [--instance <instance>] [--block <block>]] [project.nfproj]
```

| Option | Meaning |
| - | - |
| `--graph <file>` | Shows a [graph](#start-at-a-graph) in place of the top graph |
| `--instance <instance>` | Shows the graph as this instance. Needs `--graph` |
| `--block <block>` | Selects a block of the graph and brings it into view. Needs `--graph` |
| `-h`, `--help` | Prints the arguments |
| `-V`, `--version` | Prints the version |

| Exit code | Meaning |
| - | - |
| 0 | The user has closed the window, or [another editor](#one-editor-per-project) has the project open and has got the request to show it |
| 1 | The window cannot open, or another editor has the project open and does not answer |
| 2 | Usage error, such as `--block` without `--graph` or a name that no project can have. No window opens |

Without a project, the window offers the dialog for a project file, the one for
a [new project](#new-projects) and the recent projects. The editor has one
project open at a time, and a project is open in [one
editor](#one-editor-per-project) at a time.

An option takes its value as the next argument or after `=`. A value that begins with `-`
needs `=`. An argument after `--` is a path, also when it starts with `-`.

### Start at a graph

The values of the options are the words of an annotation
[`#@ origin`](formats/nfgraph.md#annotations) of a netlist:

```sh
# #@ origin nf-wave/lowpass1.nfgraph block=err instance=lp
nfgui bench-lib.nfproj --graph nf-wave/lowpass1.nfgraph --instance lp --block err
# A block of a graph file
nfgui bench-lib.nfproj --graph lib/nf-wave/lowpass1.nfgraph --block err
```

- `<file>` is the [project path](formats/common.md#paths) of a graph, which is relative to
  the directory of the project file and not to the current directory. A graph of a library
  also has the path that annotations give it: the last component of the library path, then
  the path in the library. When a path means two graphs, the project path comes first.
- `<instance>` is the hierarchical name of a block that instantiates the graph, from the
  top graph on, such as `m/twice`. The names above the graph lead back to the top graph, and
  the values of the params are those of the instance. Without `--instance`, a tab begins with
  the graph itself.
- The graph opens in a new tab, or the tab that shows it already comes to the front.
- The project opens also when it lacks something. The window shows what it has of the request,
  and a message for the rest:

| Message | Shown |
| - | - |
| `[view error]: Unknown graph <file>` | Nothing of the request |
| `[view error]: Unknown instance <instance> of <file>` | The graph without instance, with the block |
| `[view error]: Unknown block <block> in <file>` | The graph |
| `[view error]: Cannot show <file>, project has errors` | Nothing of the request, as no state of the project has loaded |

An open question, such as the one about [unsaved changes](#recovery) of an earlier run, comes
first. The request waits for the answer. It changes no file and is no step of the undo history.

## Window

![Window with a project, the light theme and a selected instance](images/window.png)

| Part | Content |
| - | - |
| Button bar | Menu with every action, and buttons for the frequent ones. In a low window the menu scrolls. Its submenu `Device` has the actions for a [device](#device), and its submenu `Panels` has the panels, with a mark at the open ones, and the steps between them. A disabled button gives the reason under the pointer |
| Panel Project | Graphs, other files and libraries of the project. A click on a graph opens it in a tab, and `New graph` adds one. `*` marks a file with unsaved changes |
| Panel Catalog | Modules, graphs of the project and graphs of its libraries, for new blocks. The search looks for every word in names and descriptions. A graph that contains the open graph, at any depth, is dimmed with the reason: a graph cannot contain itself. So is what [only the top graph](#parts-for-the-top-graph) can have. Two buttons at the search field choose the [view](#views-of-the-catalog). The panel is a tab behind the panel Project at first |
| Panel Stages | [Stages](#stages) of the netlist in the order of loading, with their blocks. The panel is a tab behind the panel Project at first |
| Panel Pins | [Pins](#pins) and DMA streams in use, and unused peripherals. The panel is a tab behind the panel Project at first |
| Graph area | Open graphs. A double click on a block with a graph opens that graph; the names above the graph lead back |
| Panel Inspector | Fields of the selection, or of the graph when nothing is selected |
| Panel Device | Connected [device](#device), its state, how it compares with the project, and its [files](#files-of-the-device). The panel is a tab behind the panel Inspector at first |
| Panel Problems | [Diagnostics](#problems) of the project, as in `nfutil check`, and the number of each kind. A click on one shows the item that it is about |
| Panel Variables | [Values of all params](#variables). The panel is a tab behind the panel Problems at first |
| Panel Changes | [Unsaved changes](#unsaved-changes) with their items. The panel is a tab behind the panel Problems at first |
| Panel Log | [Lines](#log-of-the-device) that the connected device logs. The panel is a tab behind the panel Problems at first |
| Panel Plot | [Signals over time](#plot) that the user has chosen at the wires. The panel is a tab behind the panel Problems at first |
| Panel Simulation | [Scenarios](#simulation) of the project, and the results of a run. The panel is a tab behind the panel Inspector at first |
| Status bar | Unsaved changes, read-only graphs, changed files, the access of an [AI client](#ai-client) while it is on, the [device](#device), and the [state of the check](#problems). A narrow bar has icons without their texts, which are then under the pointer |

A drag of its tab moves a panel. A drop as a tab of the graph area, or of a whole row or
column of panels has no effect. An entry of the submenu `Panels` opens a panel, or closes an
open one. A closed panel opens at its default place. The editor [stores](#settings) the
arrangement.

The compiler runs in the background after each change. Until it has a result, the
marks and quantities on the wires are those of the state before.

A wire has its quantity as a text. The text is left out for the quantity `1`, for a
bool or a permit, for a quantity that the compiler does not report, and where the instances of the
graph differ in it. The tooltip of the wire and the inspector tell which one it is:

| Text | Meaning |
| - | - |
| `1`, `length/time` | Quantity as the graph format writes it |
| `different between instances: length, time` | The instances of the graph have these |
| `none, bool` | A bool has no quantity |
| `none, arming` | A permit has no quantity |
| `none, heartbeat` | A heartbeat has no quantity |
| `unknown` | The compiler reports none, as in a graph without an instance |

For a [vector](formats/descriptions.md#vectors), the tooltip adds the type, as in
`quantity notch_coef, float size 4`, and the inspector has it as `Type`.

Where the compiler knows the [range](formats/nfgraph.md#ranges) of the values, the tooltip ends
with it, as in `values -1 to 1`, and the inspector has it as `Values`. In a graph with several
instances, it covers all of them, and it is absent when it is not known in one of them.

The tooltip and the inspector also name the [label](#labels) of the signal, for a wire from
a tap and for a direct one.

A wire to an outport or to a [label](#labels) has no text. The quantity of a wire to an
outport is the one of its source, also when no other wire reads that source. The one of a
wire to a label is that of another wire from the same source, and `unknown` without such a
wire.

### Parts for the top graph

Only the top graph can have [hardware blocks and sources of schedules](formats/nfgraph.md#levels).
The catalog dims a module or a graph that the compiler refuses in the open graph. It cannot
be dragged or added:

| Reason after `Not available:` | Condition |
| - | - |
| `hardware block, top graph only` | The open graph is below the top graph, and the module has an argument for a peripheral |
| `schedule source, top graph only` | As above, and the module runs a schedule. A module with both has `hardware block and schedule source` |
| `hardware block, top graph has instances` | The open graph is the top graph, a library lists its file as well, and a graph of the project has an instance of it. No command changes the file of a library |
| `contains hardware block <module>, top graph only` | The graph has such a block, at any depth. No graph can take an instance of it, the top graph neither |

A drop, a paste and `Duplicate` are refused for the same reasons, with a message at the
place. The command [`add_block`](commands.md) adds such a block, and the compiler reports it.

### Views of the catalog

![Panel Catalog with the view Blocks](images/catalog.png)

| Button | View |
| - | - |
| `List`, the default | A line per module or graph with its name and the begin of its description. The reason of a dimmed graph is below its name, and that of a dimmed module appears under the pointer |
| `Blocks` | Each module or graph as a new block shows it in the graph area, with its symbol or rectangle, its ports and the sign of a dangerous block. The description, or the reason of a dimmed module or graph, appears under the pointer |

Search, drag and double click work the same in both. A block in the view `Blocks` has the
name of the module or graph once: below a symbol, and in a rectangle where the graph area
has the name of a block, which is below it when there is no room inside. It has no
schedule. The blocks have 85 % of their size at the zoom 100 %, and one that is wider than
the panel is scaled down to its width.

The window with the [settings](#settings) has the same choice. The editor keeps it for the
next run, for all projects.

### Settings

`Settings` in the menu of the window opens a window with the settings. It can stay open during
the work. Each choice applies at once and for all projects:

| Setting | Choices |
| - | - |
| `Theme` | `System`, the default, `Light` or `Dark`. On Linux the window system does not report a theme to the editor, and `System` is dark there. The window says so |
| `Catalog view` | `List`, the default, or `Blocks`, as the buttons in the [panel Catalog](#views-of-the-catalog) |
| `Native firmware for simulations` | Program that runs the scenarios in the [panel Simulation](#simulation). `Choose native firmware...` shows a dialog of the system. None is chosen at first |
| `Firmware builds` | Directory with the firmware builds of the computer, such as `out` of `nodeflight-fw`. The editor looks there for a [newer build](#newer-firmware-build). `Choose firmware builds...` shows a dialog of the system. None is chosen at first |
| `Panels` | `Restore default places` opens every panel at its default place |

The editor stores the open panels, their places, their sizes and the active tabs after each
change, whether it comes from a drag or from another action in the window. A drag counts once,
at its end. The sizes are shares of the window, so another size of the window is no change. A
panel that an [AI client](#ai-client) opens or closes is stored as well. A client changes no
other setting.

The settings are in the file `settings.json` of the [state directory](#recovery):

| Field | Value |
| - | - |
| `theme` | `system`, `light` or `dark` |
| `catalog` | `list` or `blocks` |
| `panels` | Arrangement of the panels |
| `firmware` | Path of the native firmware for [simulations](#simulation) |
| `firmware_builds` | Directory with the [firmware builds](#newer-firmware-build) |
| `client_port` | Port for an [AI client](#ai-client), from its dialog |
| `backups` | Directory for backups, from the window for a [firmware update](#firmware-update). Written when it differs from the last one |

A setting without a field, or with an invalid value, has its default, and the others stay
valid. In a file that is no JSON, every setting has its default. An arrangement is invalid
without the graph area, or with a panel that is there twice.

Several editors share the file. Each one reads it at the start and writes a setting when the
user changes it. A change appears in the other editors after their next start, and the last
change of a setting counts.

## Actions

| Action | Key or pointer |
| - | - |
| Create a [project](#new-projects) | `New project` in the menu of the window, or `New project...` in a window without a project |
| Open project | `Ctrl+O` |
| Save | `Ctrl+S` |
| [Build](#build) into a directory | `Build` in the button bar or in the menu of the window |
| [Deploy](#deployment-and-restart) the project to the device | `Deploy to device` in the button bar or in the submenu `Device`, or `Deploy...` in the panel Device |
| [Restart](#deployment-and-restart) the device | `Restart connected device` in the button bar or in the submenu `Device`, or `Restart device...` in the panel Device |
| List the [unsaved changes](#unsaved-changes) | `Show changes` in the menu of the window, or the panel Changes |
| Connect a [device](#device) | `Connect device` in the submenu `Device`, or `Connect...` in the panel Device |
| Show the [present values](#live-values) of the device at the wires | `Live values` in the submenu `Device` or in the panel Device |
| Read the [log](#log-of-the-device) of the device | The panel Log |
| Choose a signal for the [plot](#plot) | `Plot signal` in the context menu of a wire, an output or an inport |
| [Simulate](#draft-of-a-scenario) blocks without a scenario file | `Simulate` in the context menu of a block, or `New scenario` in the panel Simulation |
| Show a [file of the device](#files-of-the-device), save a copy | `Files` in the panel Device |
| [Update the firmware](#firmware-update) of a board, restore a backup | `Update firmware...` in the panel Device |
| Let an [AI client](#ai-client) read or edit the project | `AI client` in the menu of the window |
| Undo, redo | `Ctrl+Z`, `Ctrl+Shift+Z` or `Ctrl+Y` |
| Graph above | `Alt+Up` |
| Fit graph | `Home` |
| Select several blocks | Click with `Shift`, or a drag of a frame |
| Select nothing | `Ctrl+Shift+A` |
| Move the selected blocks | Drag, or the arrow keys |
| Delete the selection | `Delete` or `Backspace` |
| Rename a block, a port or a label, edit a note | `F2`, or a double click on a port, a label or a note. `Enter` or a click elsewhere ends the change, `Escape` cancels it. In a note, `Enter` starts a line |
| Resize a block | Drag of a corner of the selected block. Not for a block with a symbol |
| Turn the selected blocks | `R` rotates, `F` flips |
| Select all blocks, ports, notes, labels and taps of the graph | `Ctrl+A` |
| Copy, cut, paste | `Ctrl+C`, `Ctrl+X`, `Ctrl+V` |
| Duplicate the selection | `Ctrl+D` |
| Create a subsystem | Context menu, or the menu of the window |
| Align, distribute | `Arrange` in the context menu, or in the menu of the window |
| Add a graph to the project | `New graph` in the menu of the window or in the panel Project |
| Add, move, rename, remove a stage | Buttons in the panel Stages |
| Show a value in its block | Box at the argument, the input or the param in the panel Inspector |
| Move blocks to another stage | `Stage` in the panel Inspector |
| Give a hardware block other pins | Fields below its argument in the panel Inspector |
| Find the block of a pin | Click on the pin in the panel Pins |
| Find a param and its fields | Click on its name in the panel [Variables](#variables) |
| Remove an unused peripheral | Button in the panel Pins |
| Connect | Drag from one port to another, or the choice of the input in the panel Inspector |
| Move an end of a wire | Drag of the end to another port |
| Disconnect | Drag of the end to an empty place, or `none` in the choice of the input |
| Draw the route of a wire | Drag of a segment |
| Add a block | Drag from the catalog, or a double click or `Enter` there |
| Go from a tap to its [label](#labels) | Double click on the tap |
| Add a label, replace a wire by a label | Context menu of an empty place, an output or a wire |
| Connect an input to a label | Context menu of the input, or drag from a tap of the label |
| Add a note | Context menu of an empty place, or the panel Inspector |
| Context menu | Right click on a block, a wire, a port or an empty place, or `Shift+F10` or the menu key for the selection |
| Fields of the selection | `Enter` in the graph goes to the panel Inspector |
| Go to the next or the previous panel | `F6`, `Shift+F6` |
| Open or close a panel | `Panels` in the menu of the window |
| Change the [settings](#settings) | `Settings` in the menu of the window |
| List the shortcuts | `F1`, or `Keyboard shortcuts` in the menu of the window |

The window with the shortcuts can stay open during the work. `Escape` closes it, unless a
dialog is open or a text field has the focus. The same holds for the window with the settings.
With both open, `Escape` closes the one in front. A drag, a movement with the arrow keys, an open
menu and an open field in the graph take the key first.

macOS has the command key in place of `Ctrl`. The keys for the graph work while it has the
[focus](#use-by-keyboard), wherever the pointer is. Without a focus in the window, they work
while the pointer is over the graph. No key of the graph acts while a menu is open.

The context menu also opens the graph of a block, gives a block the size of its
ports, puts a port on a side of its block, and gives a wire its automatic route.

A block of a module with a [symbol](formats/nfsym.md#in-a-diagram) is drawn as the symbol
and has its size. An input that reads a param, or stops to, can change the symbol. The
first wire to an input keeps the port on the side where the symbol has it. The name of
a port that shows a sign or nothing appears under the pointer.

A port name that is longer than its block is smaller. One that is still too long ends with
an ellipsis, and the whole name appears under the pointer on the port.

Blocks move on a grid of 10 and align with their neighbours. A note aligns only
where its corner stays on the grid. A [label](#labels) or a tap
moves by the end of its wires instead of its corner: this end aligns with the ports of other
items, and otherwise is on the grid. In a selection, the item under the pointer decides.
`Alt` during the drag turns this off. Bends that a move
makes obsolete go in the same step. An edit of a graph that has changed since the
window showed it fails and changes nothing, and a drag ends when the graph below
it changes. An open menu, an open field for a name and a drag from the catalog belong
to the graph as it was when they began.

A rename changes no [scenario](formats/nfscen.md). A message names the scenarios that have
the old name of a block, a param, a schedule, an inport or an outport:

```text
Rename lp to low
Scenarios with old name, not changed: scenarios/lowpass.nfscen
Scenarios not checked, errors in file: scenarios/draft.nfscen
```

The search runs beside the window, so in a directory with many others the message comes
later than the new name, and not at all when the rename is undone by then. It stays until it
is dismissed or the rename is undone. Scenarios outside the directory of
the project are [not found](commands.md#scenarios-after-a-rename). The rename of the
[language server](nflsp.md#rename) changes the scenarios as well. A rename by an AI client
shows no message: the client gets the paths.

A message at the place of the action gives the reason when an edit is refused. The
graphs of libraries are read-only and refuse every change.

### View of the graph

| Input over the graph | Effect |
| - | - |
| Mouse wheel, `Ctrl` + wheel, pinch | Zooms at the pointer |
| `Shift` + wheel | Moves the view sideways |
| Middle button + drag, `Space` + drag | Moves the view |
| Two fingers on a touchpad | Move the view on Wayland and macOS. On X11 and Windows, a touchpad counts as a wheel: up and down zooms, sideways moves the view |

In the panels, the lists and the menus, the wheel scrolls.

### Use by keyboard

A click on the graph gives it the focus, and so does `F6` in a window without a focus. The graph
has a frame while it has the focus.

| Key | Effect |
| - | - |
| `Tab`, `Shift+Tab` in the graph | Selects the next or the previous item. After the last one, the focus leaves the graph |
| Arrows in the graph | Move the selected items by a step of the grid. A held key moves on, and its release makes one step of the undo history. `Escape` before it takes the movement back |
| `Enter` in the graph | Goes to the panel Inspector, which opens when it is closed or behind another tab |
| `Shift+F10`, menu key in the graph | Opens the context menu of the selection. The arrows go through its entries, `Enter` chooses one, `Escape` closes it |
| `F6`, `Shift+F6` | Goes to the next or the previous panel |
| `Tab`, `Shift+Tab` elsewhere | Goes to the next or the previous widget |
| `Enter` on an entry of the catalog | Adds the block near the middle of the view |

`F6` goes from the button bar through the visible panels, from left to right and from top to
bottom, to the graph and the open windows with the settings and the shortcuts, and then to the
button bar again. A panel behind another tab does not take part. The part has a frame, and the
next `Tab` goes to its first widget. The text of a field is applied as with `Tab`. An open menu
closes. The keys have no effect while a dialog is open.

`Shift+Tab` from a panel leads to the tabs above it, where `Enter` shows another panel.

The window with the settings or the shortcuts takes the focus when it opens. The focus goes back
to its last place when this window, a dialog, a menu, a list or a field in the graph closes.
`Page Up` and `Page Down` scroll the window with the shortcuts.

A wire is drawn with the pointer only. By keyboard, the choice of an input in the panel
[Inspector](#inspector) connects it. These actions need the pointer as well:

- A selection of several items that is not the whole graph
- A selection of a wire, and the context menu of a wire or a port
- The size of a block
- The places and the sizes of the panels
- Texts under the pointer

### Blocks with a warning

Some modules have a [`warning`](formats/descriptions.md#class-and-warning), such as one that
lets motors start without an arming sequence. An edit that adds a block of such a module,
or an instance of a graph with one at any depth, opens a question first. This covers the
catalog, `Paste` and `Duplicate`.

The question lists each module with its warning, and below it the new blocks, as
`<instance>/<block>` for one in an instance.

| Choice | Effect |
| - | - |
| `Add` | Applies the edit as it was asked for, as one step |
| `Cancel` | None. `Enter` and `Escape` do the same |

- An edit whose files have changed since the question opened is refused. When it adds other
  blocks by now, the question appears again with the present ones.
- To move, change, rename or connect a block that is there needs no confirmation, nor do
  `Create subsystem`, an undo and a redo. [Confirmation](commands.md#confirmation) has the
  rule.

A triangle with an exclamation mark is the sign of the class `dangerous`:

| Place | Sign |
| - | - |
| Panel Catalog | Beside the name or the block of a dangerous module, and of a graph that contains one at any depth |
| Graph area | At a corner of the block or the instance, with a least size at a small zoom |
| Panel Inspector | Before the warning at the top |

The text under the pointer begins with the warning, for an instance with the names of the
blocks inside. The panel Inspector has the same text. A module with a warning and without
the class has the text and no sign.

### Wires

![Low-pass with its feedback wire: z⁻¹ marks an input that reads the previous run, and a diamond a wire between two rates](images/graph.png)

A wire goes from any output, inport or tap to any input, outport or label. An input has one
wire, and a new one replaces it. During the drag, the ports that the wire can go to are
marked:

| Port | Mark | A drop there |
| - | - | - |
| The wire adds no error, by the rules of the compiler | In the colour of the selection | Draws the wire |
| The wire adds an error: a type or a quantity that does not fit the present wires, a value of a later stage, a [vector](formats/descriptions.md#vectors) of another schedule, or a way that returns to itself without a module | Red, with the reason under the pointer once the wire is at the port | Draws the wire. The project does not build until the error is gone |
| The label has another name for a signal that has a [label](#labels) | Red, with the reason `Signal has label <name>` | Changes nothing. A message has the reason and the button `Show label <name>` |
| The file format has no such wire: from an output to an output, from an input to an input, from a tap to a label | None | Changes nothing |

Near several ports, the wire takes the nearest one that fits, unless the pointer is on
another one.

A wire with an error is red once the compiler has reported it. The text under the pointer
and the panel Inspector have the error. A wire has the errors of the input, the outport or
the label that it leads to. The wire to an outport has the ones too that the value of the
outport gives in another graph, with the file of that graph. A click on the error in the
panel [Problems](#problems) leads to the wire there.

The first reader of an inport in the file gives the inport its type. A later reader of
another type has the error, also when its wire was there before the one of the first reader.

A wire of the type `arming`, a permit for motors, is magenta, wider than the others and
dashed. With an error it is red and keeps its dashes. A bool is no permit: the module
`arming_gate` makes one from switches.

An automatic wire goes around the blocks, and around the names and values beside them where
a way of similar length and shape exists. It has the same route as in the drawing of
`nfutil render`, unless the graph is shown as an instance with other values. Names of
stages and marks of errors do not change a route.

The route of a wire to an outport is always automatic.

A port without a wire has a small arrow. The arrow is red and has a short dotted red line
where the missing wire is an error: at an outport, at an input that the block needs or that
the file has without a source, and at a label that something reads. It is there at once and
does not wait for the check. The arrow of a port that can stay free is grey. The free input
of a list has no arrow until the pointer is over its block.

A reader of an item in the same graph never keeps the item from being deleted or cut. An
input, an outport or a label that read it stays in its place without a source, also an input
of a list, and also when the wire between them is selected. It is an error until it gets a
wire or goes itself.

Removing the wire to an outport leaves the outport without a source. Removing the wire to an
input takes the input out of the file: a needed input is missing then, and an optional one
or one of a list is gone without an error. `Remove input` in the menu of an input without a
source does the same.

### Labels

A [label](formats/nfgraph.md#labels) gives a signal a name, and its taps give the signal
to inputs elsewhere in the graph without a wire across it. A tap is a `tag` in the file, in
the [commands](commands.md) and in the panel Changes. Label and tap are flags with the
name, which point in the direction of the signal and have the colour of its type. Flags of
the type `arming` have the dashed line of the arming wires. Flags are selected, moved,
rotated, flipped, copied and deleted like blocks. A rotation goes round the end of the
wires. All flags with the name of a selected one
have a wide line around them.

| Menu of | Entry | Effect |
| - | - | - |
| Empty place | `Add label` | Adds a label without a source |
| Empty place | `Add tap` | Lists the labels of the graph. `Tap label <name>` adds a tap of the label at the place |
| Output, inport without a label | `Add label` | Adds a label that names the signal |
| Output, inport with a label | `Go to label`, `Add tap`, `Rename label` | As for a tap. The new tap is near the output, at a free place |
| Output, inport | `Replace wires by label` | Puts a tap of the label in place of each direct wire to an input or an outport. A signal without a label gets one first |
| Wire | `Replace by label` | The same for one wire |
| Input, outport | `Connect to label` | Lists the labels whose type and quantity fit. The chosen one gets a tap beside the input, which takes the place of the present wire |
| Label | `Readers` | Lists the inputs that read the label. A choice goes to the tap |
| Label | `Replace by wires` | Removes the label and connects its readers to its source |
| Label, tap | `Add tap` | Adds a tap of the label near the item, at a free place |
| Label, tap | `Rename`, `Rename label` | Renames the label for all its readers |
| Tap | `Go to label` | Selects the label and brings it into view |

- A label is the name of a signal, which is a block output or an inport. The flag at the
  source and each tap show this name. A signal has one label in a graph: a second one is
  refused. In a file that has two, the later one is an error, and the project does not build
  until one of them is removed or gets another source.
- A dialog asks for the name of a new label. It suggests the name of the inport or of the
  output, such as `permit`. For an output `out`, `output` or `value`, the name of the block
  comes before it: `gate_out`. A name that is taken gets a number. The suggestion is
  selected, so typing replaces it. A wire of a signal that has a label opens no dialog. The blocks and labels of one graph share their
  names; the same name in another graph does not matter. A refused name stays in the dialog
  with the reason, which names the item that has it: `used by block armed`. `Show block armed`
  closes the dialog and selects the item. A refused rename in the graph or in the panel
  Inspector has the same button.
- A new flag beside a port is in line with it, so that the wire is straight. On another item,
  it moves to the nearest free place on the grid. A new tap beside an input also moves off a
  wire that passes there, when a free place is near. A flag that is beside the grid in the file
  stays there until it is moved.
- A tap without readers is no error. Wires are drawn from it as from an output.
- The text under the pointer on a label has its source and the numbers of its taps and
  readers.
- An entry that cannot be used is dimmed, and the text under the pointer has the reason:
  `Replace by wires` for a label without a source, `Connect to label` without a fitting
  label, `Add tap` in a graph without a label.
- A wire that is drawn to a label becomes its source, and a wire from a tap gives the
  signal to one more input. A label is marked as a target that fits when the output fits
  every reader and has no other label.
- A deleted label takes its taps along. When inputs or outports lose their source by the
  removal of a tap or a label, a question lists them. `Cancel` and `Escape` change nothing.
  When the project has changed since the question opened, only `Cancel` is possible.
- A label stays without a source when its source block is deleted. That opens no question.

### New blocks

A new block has a free name, made from the name of its module or graph, and a free
place near the pointer, clear of blocks, notes and labels. When the graph has one
schedule, the block takes it for each argument that needs one. The other arguments and
the inputs are empty. The project stays editable with such a block and can be saved, and
the panel Problems names what is missing.

A deletion takes the wires of the deleted items along.

### Copy and paste

The clipboard has blocks, notes, labels and taps as a [text](copies.md). It goes to
another graph, to another project in another window, and to any program that takes a
text. A later change of the graph does not change the copy.

- `Copy` and `Cut` take the selected blocks, notes, labels and taps. Ports are part of
  the interface of the graph and stay out. A message tells their number. A cut leaves
  them in place.
- `Paste` puts the items at the pointer. `Paste` of the menu of the window, and
  `Duplicate`, put them beside other items, at a free place.
- The new items are selected. [Copies](copies.md#paste) has the rules for their names,
  wires and params. A message names new params and inputs without a source.
- A pasted label gets a free name, and the taps that were copied with it follow. When its
  signal has a label in the graph, the taps become taps of that label, a label without taps
  becomes a tap, and a message names both labels. A tap
  without its label is one more tap of the label in the same graph. In another graph it is
  left out, its inputs stay without a source, and a message names the label.
- A label that is cut and pasted in the same graph keeps its name and its readers.
- A paste of a cut in the same graph also reconnects the blocks that read the cut ones,
  and the outports, as far as they are still
  [the same and without a source](copies.md#restored-wires). A
  message names each wire that stays away, with the reason. A paste of a copy reconnects
  nothing, and neither does `Duplicate`.
- A paste of a cut in the top graph also keeps the [stage](copies.md#restored-stages) of
  each block. When a stage is gone, its blocks go to the first stage, and a message names
  the stage. A copy goes to the first stage.
- Tuned values follow the blocks. A message names each value that the copy or the new
  items do not have, and each param of the graph with another value than in the copy.
  It stays until it is dismissed. The message of a paste also goes away with an undo of
  the paste.
- A paste is refused as a whole when the project does not have a module or a graph of
  it. The message names what is missing. It is also refused when the graph cannot have one
  of the blocks, such as a [hardware block](#parts-for-the-top-graph) below the top graph.
- `Copy` works in read-only graphs too.

### Alignment

`Align` puts the edges or the centres of at least two blocks, notes or ports on one line,
and `Distribute` makes the gaps between at least three of them equal. Labels and taps take
part with an area that is 20 across the signal, and the end of their wires goes to the
nearest place on the grid.

### New graphs

`New graph` adds an empty graph to the project, as the command
[`add_graph`](commands.md#graphs) does, and opens it in a tab. A dialog asks for the
name. The file is `<name>.nfgraph` beside the project file, and the next save writes it.
A refused name stays in the dialog with the reason. When a file of the project has
changed since the dialog opened, the action is refused.

An undo takes the graph away and closes its tab.

### Subsystems

`Create subsystem` moves the selected blocks into a new graph of the project and puts
an instance in their place, as the command
[`create_subsystem`](commands.md#subsystems) does. A dialog asks for the name, which the graph
and the instance get. A refused name stays in the dialog with the reason. When the graph
has changed since the dialog opened, the action is refused. The instance is selected
afterwards. A [label](#labels) with flags or readers on both sides becomes a port with its
name, and stays on each side where it has readers. Hardware blocks and sources of schedules
stay in the top graph: the dialog names the first one, and moves nothing.

### Stages

The panel Stages lists the [stages](formats/nfproj.md#stages) of the project, the most
critical one first. A project without a `stage` node has one with the name of the project.
Every action is one step of the undo history.

| Action | Effect |
| - | - |
| `Add stage` | Asks for the name of a stage that takes the selected blocks of the top graph. It loads last |
| Arrows | Move the stage by one place. Every block keeps its stage |
| Pencil | Asks for another name |
| Bin | Removes the stage. One with blocks opens a question |
| Pointer over a stage | Puts a frame around its blocks in the top graph. A click on the name keeps the frame while the panel is visible |

With more than one stage, each block of the top graph has the name of its stage above it.

`Stage` in the panel Inspector shows the stage of the selected blocks of the top graph and
moves them to another one. A block below the top graph has the stage of the instance that
holds it, which is a text there.

A stage other than the first goes with its last block. The question for a new stage and the
field in the inspector name such a stage before the change. After the change, a message
names it, also when the last block is deleted in the graph. It stays until it is dismissed
or the change is undone.
The first stage stays without blocks, and no other stage can come before it then.

The question about a stage with blocks names them and has these choices:

| Choice | Effect | Not available |
| - | - | - |
| `Merge into previous stage <name>` | That stage takes the blocks | For the first stage |
| `Merge into next stage <name>` | That stage takes the blocks | For the last stage |
| `Delete <n> blocks` | Removes the blocks with their wires and values. The text has the numbers, and the inputs of other blocks and the outports that lose their source | |
| `Cancel` | None. `Enter` and `Escape` do the same | |

A choice that is not available is dimmed and has the reason below it. A dimmed button of the
panel has it under the pointer, and `Add stage` below it. The only stage has every block and
cannot be removed. A project has at most 13 stages.

The question belongs to the project as it was when it opened. When the project changes
meanwhile, the question keeps its text, and `Cancel` is the only choice. A button and a
question for a name are refused then. A change of the files on disk waits, as for every
edit, for the [choice](#files) that follows.

A read of an output or a schedule of a later stage is an error of the compiler, not of the
action. So is a block in a schedule of an earlier stage, with a firmware that
[refuses it](formats/nfproj.md#schedules-of-earlier-stages). When a change of the stages causes one, a message tells the number, and the panel
Problems opens with the errors. The message stays until it is dismissed or the order is right
again, and its number follows the errors that are left.

The buttons of a stage that has moved are dimmed for 0.5 s, since those of another stage were at
their place. [Values of the device](#values-of-the-device) has the rule. A key moves the stage on
without a wait: the focus stays on its arrow.

The panel is read-only while the files have errors. While another graph than the top graph is
open, only `Add stage` is not available. Errors in the stages, such as a wrong name, leave
the project editable.

### Pins

![Panel Pins with the pins, the DMA streams and the peripherals without pins](images/pins.png)

A hardware block is a block of the top graph with an argument for a peripheral. The
[hardware file](formats/nfhw.md) says which instance of the chip the peripheral is, and
which pins and DMA streams it has. The inspector shows these fields below the argument:

| Field | Choices |
| - | - |
| The argument | Peripherals of the hardware file and of the board that the module accepts, by their tag |
| `name` | Text field with the tag of the peripheral. Another one replaces it in the hardware file and in every block that names it. Not for a peripheral of the board |
| `instance` | Instances of the chip that the module accepts, with their pins |
| A field for each slot | Pins or DMA streams that the instance accepts, and `none` where the slot can be empty |

- What is free comes first. What another peripheral in use has is dimmed, with the tag and
  the block of the user. This covers the peripherals of the device itself, such as those of
  the SD card. A list with more than 10 lines has a filter, which finds the pins of an
  instance as well. The height of the list follows the lines that match.
- An instance whose timer has another rate or mode for a block in use is dimmed too, with
  the rate and the user: `timer at 50 Hz for pwm2 of servo_2`. So is a pin whose edge
  interrupt another one has. A peripheral with such an instance has the same text, and can be
  chosen, since its instance can change afterwards.
- With `none` as the argument, the choice of an instance makes a new peripheral with the name
  of the block, and gives it to the block in the same step. A block with several peripherals
  has the name of the argument in it: `motion_cs`.
- A new instance keeps the pins that it accepts. Of the other slots, one that needs a
  resource gets it when there is only one, such as the pin of a `gpio` instance. The rest
  are empty, and a message names what they had. When a slot is empty now, the
  message stays until it is dismissed or the change is undone.
- A peripheral of the board has no node in the hardware file. A change of its instance or its
  slots adds one with the same tag, which replaces the one of the board.
- An instance has one user. One that another peripheral in use has is an error at the later
  of the two, and its pins are not reported beside it. The edit that leads there is not
  refused: the error is in Problems, and below the field `instance`.
- `No pin assigned` tells that no slot for a pin has one. It is no warning, since the catalog
  does not say whether the module needs a pin: a servo does, and the timer of a schedule
  does not.
- A peripheral that a block no longer names stays in the hardware file. A resource of an
  unused peripheral can be chosen.
- Without a hardware file, the argument has the peripherals of the board only, and the other
  fields are not available.
- The text under the pointer on a hardware block has a line for each argument that names a
  peripheral, with its tag and its pins, such as `pwm_out: pwm1, pin_a05`. Several pins have
  the names of their slots, as in `spi: motion_spi, sck pin_e02, mosi pin_e06, miso pin_e05`.

The panel Pins has a line for each pin and DMA stream in use, in the order of their names,
with the tag, the slot and the block:

| Part | Content |
| - | - |
| Lines at the top | Conflicts: a pin or a DMA stream that peripherals of different instances have, a peripheral that two blocks use, an instance under two tags, and channels of a timer or edge interrupts that [cannot be shared](formats/nfhw.md#shared-hardware). The lines of these pins and peripherals are red, with a mark that stays when the line is selected |
| Unused peripherals | Nodes of the hardware file that no block uses, each with a button that removes it |
| Pins, DMA streams | What is in use. `device` stands for a module in the files of the catalog. A click on another line opens the top graph, selects the block and brings it into view. The pins of the selected blocks are marked |
| Without pins | Peripherals in use that need no pin, and those with an error in the hardware file |
| Free pins | After a click on `Free pins`, the pins that nothing uses, with the instances of the chip that accept each one |

The filter keeps the lines that have every word of it, in the name of the pin, the tag, the
block or the instance: `tim3` with `Free pins` lists the free pins of this timer.

The button that removes a peripheral is dimmed for 0.5 s after its row has moved, since that of
another peripheral was at its place. [Values of the device](#values-of-the-device) has the rule.

The editor does not know every limit of the chip. It knows what the
[descriptions](formats/nfhw.md#shared-hardware) of the catalog tell about shared timers and
edge interrupts, and not whether a timer can have a rate at all.

### Variables

![Panel Variables with a value, a default and a range per param](images/variables.png)

The panel Variables has a row for each param of the netlist, by its hierarchical name:
`gen_omega` for a param of the top graph, `lp/cutoff` for one of the instance `lp`. A param
that follows a param of the graph above has no value of its own and no row.

| Column | Content |
| - | - |
| Name | A click opens the param in the panel Inspector: one of the top graph among the params of the graph, any other one at its instance. A [problem](#problems) of its value leads to the same place |
| Value | Field with the value in the [unit](#units) of the param, and the unit behind it |
| Device | Field with the [value on the device](#values-of-the-device), and the buttons `Keep in project` and `Revert device` as icons. Only while a device runs the configuration of the project |
| Default | Default of the declaration, in the same unit |
| Type, range | Such as `float, 0 to 500` |
| File | Variables file with the value, or `default` |

A field takes the entries of the value field in the panel Inspector, with the same errors,
steps of the undo history and [ends of an entry](#changes-of-a-field). The button at the end
of a row takes the value out of its file, as `Use default` does there. A new value goes to the
file that has one already, or else to the last variables file. Without a variables file, and
while the files have errors, the values are read-only.

- The search keeps the rows that have every word of it in the name or the description of the
  param. `Changed only` keeps those with a value in a file.
- A click on a title sorts by the column, a second one reverses the order, and a third one
  brings back the order of the graph: the params in their order, then those of the instances
  by the name of the block. Names have the order of their numbers, `p2` before `p10`. Values
  and defaults have the order of the shown numbers, whatever their units.
- Rows that are equal in the column keep the order of the graph.
- The [reason of a refused entry](#changes-of-a-field) is over the graph, so the rows keep
  their places. The pointer over a row shows its texts as a whole.
- An entry belongs to its param when the order changes. When the row leaves the view, by a
  scroll or a change of the project, the text is applied to that param, or a message tells why
  not.
- The button of a row that has moved is dimmed for 0.5 s, since that of another row was at its
  place. [Values of the device](#values-of-the-device) has the rule.

A value in a file that no param takes has a row in the warning color, before the params in
every order. The project loads with such a value, and the netlist does not have it:

| Text | Meaning | Button |
| - | - | - |
| `no param` | No param has the name | Removes the value |
| `follows <param>` | The param has the value of another one | Removes the value |
| `graph not known` | The graph of an instance in the name is missing, so the param can exist | None |

The compiler reports the first two as `[variables warning]: Unknown parameter <name>`.

### Problems

The panel Problems lists the errors, then the warnings, then the infos, each with its file
and position. A click on a line shows the item that it is about, and so does `Enter` or
`Space` on a line with the focus. The text under the pointer names the item:

| Problem | Shown |
| - | - |
| Block, port, label or tap | The graph in its tab, with the item selected and in view |
| Input of a block | The same with its wire, or with the block when the graph shows no wire there |
| Schedule or param of a graph | The panel Inspector with the fields of the item open |
| Graph as a whole | The graph, and its fields in the panel Inspector |
| Peripheral in the hardware file | The first block that uses it, or its marked line in the panel Pins |
| Value in a variables file | The param, as by a click on its name in the panel [Variables](#variables): one of the top graph among the params of the graph, any other one at its instance |

A graph opens in a tab of its own, unless the active tab shows it already.

A line whose item the window does not have is no button, and the text under the pointer has
the reason:

| Text | Meaning |
| - | - |
| `The window shows no state with this text of the file` | The project does not load with the present text of the file, so the position can be the one of another item in the shown state |
| `No item of a graph or a panel is at this place of the file` | The problem is in the project file, in a file of the catalog, or in a part of a file without an item |
| `The project does not have the param` | A variables file has a value for an unknown name |
| `The check of the last change is not done` | The list is the one of an earlier state |

`[conflict error]: Changed project, item not shown` tells that the project has changed
since the click.

A block or an outport with an error has a red disc with a cross at a corner, and a block
with a warning but no error an orange disc with an exclamation mark. An instance has the mark for a problem inside
its graph as well, at any depth. The mark has a least size at a small zoom. The text under
the pointer, on the mark or the item, lists the problems, with the file for one inside. An
info gives no mark, and neither does the [warning](#blocks-with-a-warning) of a module, which
lasts as long as the block. A problem of a peripheral marks the blocks that use it, and one of a
value the instance in the top graph.

The status bar tells the state of the check at its right end. A click on it opens the panel
Problems:

| Text | State |
| - | - |
| `No problems` | The project builds |
| `0 errors, 1 warning` | The project builds, with warnings |
| `Does not build: 2 errors, 1 warning` | The project has errors, or its files do not load. The text is red, is never cut, and stays while the next check runs |
| `Checking` | The first check runs, or the one after a state without an error |

After an edit, the marks of blocks, outports and wires are those of the last check until the
next one is done. While the files have errors, they are those of the last state that loaded.
`nfutil render` draws no marks.

#### Newer firmware build

The first info of the panel tells that the catalog of the project is older than a firmware build
on the computer, and that the build has other descriptions of modules, symbols, hardware or
quantities:

`[catalog info]: Newer descriptions in firmware build of 2026-12-31, catalog of 2026-12-29`

The lines below it name the files that differ and the
[command](nfutil.md#catalog-import) that imports the catalog of the build. The line is an info:
it changes neither the build nor a deployment. It is only in the editor, since the results of
`nfutil check` and `nfbuild` do not depend on the computer.

The editor compares the catalog with `<directory>/<deployment>/catalog`. The directory is the
[setting](#settings) `Firmware builds`, and the deployment is the one that the
[catalog](formats/nfcat.md) of the project names. The editor compares when the project opens,
when files of the project change on the disk, when the window gets the focus, and after a choice
of the directory.

- The dates are those of the firmware commits in UTC, so a later commit of another branch counts
  as newer. For two commits of one day, the line has their times as well.
- A catalog without a date counts as older than a build with one:
  `firmware build of 2026-12-31, catalog without date`. A build without a date gives no line.
- A build of the same commit, or one with the same descriptions, gives no line.

## Inspector

| Selection | Content |
| - | - |
| Nothing | Description of the graph. Schedules, params, inports and outports in their order, each with its fields, and buttons that move and remove it. Buttons that add a schedule, a param, an inport, an outport or a note. The top graph has no ports, so `Add inport` and `Add outport` are dimmed there with the reason below them. Ports that its file has all the same are listed, and can be removed. The top graph ends with a table of the [recorders](#recorders) of the project, if it has any |
| Block | Module or graph with its [warning](#blocks-with-a-warning) and its description, name, description and stage of the block, arguments, inputs with their wire or param and the range of its values, outputs, params of an instance, and the place in the run of each schedule |
| Inport, note | Its fields |
| Outport | Name, description, and the type, the quantity and the range of its source, which cannot be changed. A type that no known module gives is `unknown`. A wire that is drawn to the outport changes the source |
| Label | Name, source, quantity, description, and the inputs that read it. The choice of the source has the outputs and inports that fit all readers and have no other label, and `none` |
| Tap | Name and source of its label, and the inputs that read the tap |
| Wire | Source, target, label of the signal, [errors](#wires), quantity, the [range](formats/nfgraph.md#ranges) of its values as `Values`, the delay of a feedback, and the change of the rate, also one with a [rate warning inside of an instance](nfutil.md#drawing) that the wire enters |
| Several items | Their number, the arguments that have the same value in all blocks, the stage of the blocks, and the [values that they show](#shown-values) |

The row of a schedule, a param or a port has its name first. A summary of the type or the
source takes the rest of the row, and is cut where it is too long. The whole text is then
under the pointer.

The name of an argument, a param or a slot that is too long for its place beside the field is
above the field.

A field shows the type, the unit and the range of its value, and the description under
the pointer. The choice for a schedule has the schedules of the graph. The choice for a
peripheral is part of its [pins](#pins). A marked field misses a value that the compiler
needs. An empty argument is left out of the file.

The choice of an input has its present wire, the params, outputs and inports that fit, and
`none`. The chosen one takes the place of the present source. A new wire gets its automatic
route. A wire from a tap is shown as `wire label <name>`. An input of the type `arming` and an
input of a vector take no param.

A block of a module with a [list of inputs](formats/descriptions.md#lists-of-inputs) has one
more input after the present ones, in the diagram and in the panel Inspector. A source for
it makes it an input of the list, and the next free one follows. Its arrow is red while the
list needs an input and has none. Otherwise the free input has an arrow only while the
pointer is over the block, and a ring while a wire is dragged that can end at it.

A param shows its value in the project and the variables file that gives it, or that it
is the default. A new value goes to the file that has one already, or else to the last
variables file; `Use default` removes it. The [value on a connected
device](#values-of-the-device) has a field below it. In a graph with several instances, the value
belongs to one of them. The panel shows all values of an instance that was opened from
the top graph, and those of the first 8 instances otherwise.

A param of an instance has an `own value` or follows a param of the graph. When it stops
following, it keeps the value that it had: the same step writes this value to the
variables file, for each instance of the graph. A message names each value that cannot be
kept, with the [reason](copies.md#values-1), and stays until it is dismissed or the change
is undone.

A param cannot take the name of a value that exists without a param. `Add param of
value` adds the param for such a value.

A change of the type of a param keeps its numbers where the new type has them. The type
bool has no quantity and no range.

### Recorders

The table below the notes of the top graph has the numbers of the
[compiler](formats/nfgraph.md#recorders), also for a project with errors:

| Column | Content |
| - | - |
| Recorder | Full name of the block. `All` is the sum of two or more, recording at once |
| Values | Number of values of a sample |
| Rate | Samples per second, `not known`, or `never records` for a recorder without a value |
| Speed | What the recorder writes. `at least` in the row `All` when a rate is not known |
| Bridges | About the time without the card before samples are lost. In the row `All` the shortest one |

The pointer on a row shows its buffer and memory. The table tells nothing about the card.

### Units

The files have every value of the quantity `angle/time` in rad/s. A field shows the number in
the unit that the description of the argument or the declaration of the param
[chooses](formats/descriptions.md#units-of-angular-velocities), and rad/s without a choice. The
unit stands behind the field. The quantity, the range and the default below the field have the
same unit, such as `float, angle/time (Hz), 1 to 1000, default 100`.

| Entry in a field in Hz | Value in the file |
| - | - |
| `100` | `628.31854` |
| `6000 rpm` | `628.31854` |
| `628.31854 rad/s` | `628.31854` |

- A field takes the [entries](formats/descriptions.md#entries) of such a value, and shows
  their errors.
- An entry of the present value changes no file, also when it is written in another unit.
- A range is `<min> to <max>`. A unit behind `<max>` alone belongs to both numbers:
  `60 to 6000 rpm`. A limit that stays keeps its spelling in the file.
- `Unit` of a param of the type float with the quantity `angle/time` has the choices `rad/s`,
  `Hz` and `rpm`. The numbers in the files stay.
- A change of the type or the quantity of a param takes the unit away in the same step when
  the new declaration cannot have it.
- An entry has the unit that the field shows at the first change of its text. The file with the
  declaration of the param or the description of the module is one of those that an
  [entry belongs to](#changes-of-a-field), so an entry in another unit is refused.
- A param that a paste adds keeps its unit.
- For several selected blocks whose modules choose different units, a common value is in
  rad/s.

### Shown values

The box between a name and its field shows the value in the block, as
[`show`](formats/nfgraph.md#shown-values) in the file. A new block shows none.

| Row | Box |
| - | - |
| Argument, param of an instance | Yes |
| Schedule | No, the block has a stripe or a dot for it |
| Input | While it reads a param. An input with the name of a param of the graph has none |

A default has a weaker color in the block than a value of the file. A value without space
in the block stands beside it.

Several selected blocks have one list with the values that any of them can show. A line in
a box tells that the blocks differ. A click sets all blocks that have the value in one
step, and shows it when they differ.

A block can have a name in `show` that its module or graph does not have. The section
`Shown values` lists it with a button that removes it.

The value of a param is the one that the panel has for it. In a graph that was entered
from the top graph, it is the one of this instance. In another graph, it is the one that
all instances have, `several values` when they differ, and the default without an instance.

### Changes of a field

| End of an entry | Effect |
| - | - |
| `Enter`, `Tab`, a press elsewhere | Applies the text as one step of the undo history. `Enter` starts a line in a description and in a note |
| Another selection, another graph, a closed panel | Applies the text to the item that it was typed for |
| Save, build, another project, a closed window | Applies the text first. A refused text stops the action |
| `Escape` | Drops the text |

An entry belongs to the files as they were at its first change, a list to those at its
opening, and a button to those at the press. When one of these files has changed since,
or the item is gone, the change is refused. It never goes to another item.

A refused text stays in its field, which has a red border. A box over the graph, as near to
the field as possible, has the reason. It covers the legend, the buttons of the view and
other messages only when the graph has no other place. Without room over the graph, it is
beside the field. No widget moves for it, and it goes away with the border: at the next
change of the text, or with `Escape`. After `Enter`, the field keeps the focus, so the next
key changes the text. The next change of the text applies to the present files.

A message names a refused change whose field is gone. Messages are at the bottom of the
graph, above the legend and the buttons of the view, or at the bottom of a window whose graph
has no room. A message never covers a dialog, a menu or an open list: it moves beside it, or
waits until it closes when the window has no room.

The fields of a library graph and of a project with errors in its files are read-only.

## Files

The editor writes a file of the project only when the user saves. A save changes
the lines of the edited items and leaves the others as they are.

The editor compares the files on disk with those that it has read: after a signal
of the file system, when the window gets the focus, and before a save. When others
have changed files:

- Without unsaved changes, a message over the top of the graph offers to reload them. The
  graph stays in its place.
- With unsaved changes, a dialog names the files and offers three choices. The
  project cannot be saved before one of the first two:
  - `Reload` loads the files. An undo brings the own changes back.
  - `Keep mine` leaves the files as they are until the next save overwrites them.
    A further change by others asks again.
  - `Decide later` closes the dialog. The status bar and the next save open it.

A reload of project files is one step of the undo history.

A project file with a text error does not load. The window then shows the last
state without the error, read-only, and the error in the panel [Problems](#problems).
Editing goes on after a reload of the repaired file.

### Unsaved changes

The panel Changes lists the differences between the saved files and the present state.
`Show changes` in the menu opens it, and is dimmed without unsaved changes. The list
follows each change, undo and save.

Each file has a line with its role and its path, and below it the lines that
[`nfutil diff`](nfutil.md#diff) prints for the file, with those of `--layout`:

| Line | Click |
| - | - |
| Something in a graph, value of a param, peripheral | Shows the item, as by a click on a [problem](#problems) of it |
| Note | Selects the note in its graph |
| Stage | Opens the panel Stages |
| Something that is removed, dimmed | None. The present state does not have it, and the tooltip says so |
| Other line of the project file | None |

`Text changed, no item` stands for a file with another text and the same items, such as one
with another comment. `Text changed, errors in file` stands for a file that cannot be read
as its format.

## New projects

`New project` creates a project without blocks, with the files and the checks of
[`nfutil new`](nfutil.md#new), and opens it. A dialog asks for the entries:

| Entry | Content |
| - | - |
| `Name of the project` | Name of the project file and of the [stage](#stages), with the rules of [`nfutil import`](nfutil.md#names) |
| `Directory of the project` | Empty directory, or a new one in an existing directory. It becomes the directory of the project and gets all of its files |
| `Directory of the catalog` | [Catalog](formats/nfcat.md) of a firmware build. The project gets a copy |

A field takes an absolute path, and `Choose...` beside it opens the dialog of the system.
`Create` is dimmed until every entry is there, with the missing one under the pointer. `Enter`
in a field does the same as `Create`, or goes to the missing entry. `Escape` and `Cancel`
create nothing.

After an error, nothing is written. The entries stay in the dialog with the reason, until one
of them changes.

| Error | Condition |
| - | - |
| `[name error]: Invalid project name <name>, expected <rule>` | The name breaks the rules |
| `[path error]: Invalid project directory <path>, expected absolute path` | The path is relative. The same error exists for the `catalog directory` |
| `[path error]: Invalid UTF-8 in <path>` | The dialog of the system has returned a path that is no text |
| `[output error]: Expected empty directory, found files in <directory>` | The directory of the project has files |
| `[catalog error]: Invalid catalog, <reason> in <file>` | The catalog has errors. The first one follows |
| `[project error]: Cannot use catalog for project, <reason>` | The catalog conflicts with the project, such as by a stage with its name |
| `[io error]` | A directory or a file cannot be read or written |

The new project opens as any other one, so the question about
[unsaved changes](#unsaved-changes) of the open project comes first. The new project is on the
disk by then and stays there, also after `Cancel`. A message has its path until it is
dismissed.

## Build

`Build` writes the netlists and the manifest of the project into a directory, with the
compiler of [`nfbuild`](nfbuild.md) and the same bytes. It is dimmed while the project has
errors and while another build runs. The window stays usable during a build.

A build takes the saved files:

- With unsaved changes, a dialog offers `Save and build` and `Cancel`.
- When others have changed files on disk, the question of [Files](#files) comes first, and
  nothing is built.
- A file that changes after the start of the build, and before the compiler has read it, stops
  the build. So does a file of a library or of the catalog that differs from
  the one that the window has read, also after `Keep mine`.

A dialog shows the directory, and `Other directory...` chooses another one. The first
proposal is the directory of the last build of the project. Without one it is `build` beside
the project file, or `build-<name>` when the directory has several project files.

| Content of the directory | Offer |
| - | - |
| None, or the directory is missing and its parent exists | `Build here` |
| Output of an earlier build and nothing else | `Replace`, after a list of the files that go |
| Anything else | None. The dialog gives the reason, and the directory stays as it is |

An earlier output is a manifest, the netlists that it lists, and what an interrupted
replacement of them has left. Any other file, also a netlist that the manifest does not list,
makes the directory one that no build touches. The editor reads the directory again at the
press and asks again when it has changed.

The new files are complete under names with the suffix `.new` before the first old one goes.
The manifest gets its name last, so a directory whose files are of two builds has no
`main.nfman`. After an interruption, the next build into the directory replaces what is left.

At the end, a message has the directory, the number of files with the manifest, and the
config digest in the form of [`nfutil digest`](nfutil.md#digest). `Copy digest` puts it on
the clipboard. The message says when the project has changed since the build began, and stays
until it is dismissed or another build ends.

| Error | Condition |
| - | - |
| `[build error]: Cannot build, files changed on disk` | Others have changed files, and the user has not answered |
| `[build error]: Cannot build <project>, <n> errors` | The saved files have errors. The first one follows, and the panel Problems opens |
| `[build error]: Cannot build <project>, changed file on disk <file>` | The file is not the one that the window has read |
| `[output error]: Changed files in <directory>, not replaced` | The earlier output has changed since the question |
| `[output error]`, `[io error]` | The directory or a file cannot be written, see [nfbuild](nfbuild.md#diagnostics) |

A build does not send anything to a device. A [deployment](#deployment-and-restart) does.

## Device

The editor connects to a device over a serial port, shows its state, its log, its files and the
[values at the wires](#live-values), and compares it with the open project. It writes three things
to the device: the [value of a param](#values-of-the-device) that the user enters or sends with a
button, the files of the [project](#deployment-and-restart) after a click in the question, and the
[firmware](#firmware-update) after a click on the button that names the board. A window has one
device at a time, with or without a project, and keeps it when another project opens.

The panel begins with `Connect...` or `Disconnect`, `Update firmware...`, `Deploy...`,
`Restart device...` and `Live values`. They have the same place in every state of the connection,
and a scroll leaves them there, except in a low panel. The progress of a firmware update, a board
that needs repair, and a failed deployment whose device is still asked are shown directly below
them. The section [Files](#files-of-the-device) follows, and then the comparison, the state and the
params, whose length changes without the user.

### Connect

`Connect device` in the submenu `Device`, or `Connect...` in the panel Device, opens a
dialog with the serial ports of the computer by path, manufacturer, product and serial number.
Those of USB devices come first. The ports of a device with several ones, such as a second one
for its log, also have the number of their USB interface. `List again` reads the list anew.

The editor opens no port before the press of `Connect` in the dialog. The device that was
connected last while the project was open is selected and marked with `last used with this
project`. The editor knows it by its USB serial number and the number of its USB interface, also
at another path, and a port without a serial number by the path. The device belongs to the
project that is open when it answers for the first time. Without a project, nothing is remembered.

A port has one user. While the editor is connected, `nfdevice` cannot use the port, and a port
that another program has open gives an error in the panel.

`Disconnect` ends the connection at once, also while the device is silent. So does the end of
the program, which waits less than a second for the device to end its session. Neither is possible
while a [firmware update](#firmware-update) changes the flash, or while a
[deployment](#deployment-and-restart) replaces files.

### State of the device

The editor reads the state once per second. The panel has the values of
[`nfdevice info`](nfdevice.md#info) with the same units:

| Line | Content |
| - | - |
| `Target` | Target of the firmware |
| `Chip ID` | Unique ID of the chip, in the form of the USB serial number; `none` for a target without one |
| `Port` | Path, and the names of the USB device. Its serial number is left out when it is the chip ID |
| `Version` | Version of the firmware, which the `begin` line of a netlist has to match |
| `Build` | Build ID of the firmware |
| `Load` | `complete`, `loading`, or `stopped at` with the place and the reason |
| `Stages` | Number of configuration stages that started, without one that failed. After a stop, the started stages go on |
| `Uptime`, `Reset`, `Heap` | Time since the start, cause of the last reset, use of the heap |
| `Restarts` | Number of restarts since the connection, when there was one |
| Table | Schedules with the number of runs, the last and the longest period and execution time in microseconds |

`State is <n> s old` appears beside `Disconnect` when the last state is older than 3 s.

| Event | Effect |
| - | - |
| The device is silent, or the port is gone | The panel shows `Link to device lost` with the reason and the last state. The editor looks for the device each second until `Disconnect` |
| The device comes back | The connection goes on, also at another path. A restart counts in `Restarts` |
| Another chip answers at the port, such as another board at the same debug probe | `[device error]: Connection ended, other chip at <port>: expected ID <id>, found <id>`. The editor asks the other device for nothing but the ID |
| The port does not open, or nothing answers at the first attempt | The connection ends, and the panel has the reason. A firmware with another version of the protocol can be silent as well: use the editor of its release. Below a silent port, the panel names the other ports of the same USB device |

A USB device that restarts can get another path. The editor therefore looks for a lost device at
the port with its USB serial number and interface number, and opens no port of another device.
Where the system does not give the interface, it tries the ports with the serial number, the last
path first. A port without a serial number is tried at its path only.

### Comparison with the project

The panel and the status bar tell how the device compares with the project as the window shows
it. With unsaved changes, the panel adds `Compared with the unsaved changes of the project`.
The comparison begins with the digests in [`nfdevice info`](nfdevice.md#info), and continues with
the values as [`nfdevice pull`](nfdevice.md#pull) does:

| Panel | Status bar, after the target | Condition |
| - | - | - |
| `Device runs this project` | `runs the project` | Both digests are equal |
| `Device runs this configuration, <n> values differ` | `<n> values differ` | The configurations are equal apart from the values of params |
| `Device runs this configuration with the values of the project` | `same values` | The same, and each value is equal. The device has started with others, or a param of its firmware has changed |
| `Reading the configuration of the device, comparison follows` | `comparing` | The digests of the netlists differ, and the reason is not known yet |
| `Device runs another configuration: blocks, wires or start values differ` | `other configuration` | More than the values differs, or the files on the device are not those that it runs |
| `Device runs this configuration with other values` | `other values` | The netlists are equal, the digests of the values differ, and the device does not give the values |
| `Device runs this configuration, its values are not known` | `values not known` | The netlists are equal, and the device gives neither the values nor their digest |
| `Project has errors, so it cannot be compared` | `project has errors` | |
| `Checking the project, comparison follows` | `comparing` | The compiler runs |
| `Load still runs, comparison follows` | `loading` | |
| `Load stopped, device runs no complete configuration` | `load stopped` | |
| `No open project to compare with` | `connected` | |

The digest of the netlists covers the values that params have at the start. When a value is
edited in the project, the editor therefore reads the netlist from the device to tell another
value from another configuration. It reads the files in parts, between which the state and the
log go on.

The line `Other firmware than the catalog of the project` appears beside each of them when the
build IDs differ.

### Values of the device

The project and the device have separate values of the params. While the device runs the
configuration of the project apart from the values, each param has a second field with the value
on the device:

| Place | Content |
| - | - |
| Panel [Inspector](#inspector), `Device` below a value | Value on the device, for each shown instance |
| Panel [Variables](#variables), column `Device` | The same, for every param |
| Panel Device, `Params` | List of the values that differ: that of the project, that of the device, and that from its start when it has changed since |
| Graph area, blue mark with `≠` at a block | A value of the block, of its instance or of a param that it reads differs. The mark names the param and no value |

A frame in the warning color is around the field of a value that differs. The values have the
[unit](#units) of the project, and equal values in other units are equal.

| Action | Effect |
| - | - |
| Entry in the field of the device | Writes the value to the device. No file changes. `Enter`, `Tab` or a press elsewhere sends it, `Escape` drops it |
| `Keep in project` | Takes the value of the device into the variables file, as one step of the undo history |
| `Revert device` | Writes the value of the project to the device |
| `Keep all in project`, `Revert all on device` | The same for each value that differs. `Keep all in project` is one step |

- A change of a value in the project, an undo and a redo never change the device. A value on the
  device lasts until its restart.
- Before each action, the device tells its chip ID and its present value. When one of them is
  not what the window showed, nothing changes, and the reason is `[device error]: Value on
  device changed since display`. `Keep all in project` takes all values or none.
  `Revert all on device` writes each value for itself, and names those that it has not written.
- After a restart or a lost link, an action that the user began before is refused.
- `Keep in project` is refused when a file has changed in the meantime.
- A save sends no text that is in a field of the device. When the field goes, such as with
  another selection, a restart or a lost link, its text is dropped with a message.
- A text belongs to the value that the field showed at the first change. When it is refused and
  the device has another value, or has restarted, the field shows the value of the device again.
- A refused text that stays in the field, such as one outside of the range, is sent again only
  after a change or with `Enter`. A click into the field and out again sends nothing.
- An entry has the unit behind the field at its first change. It is refused when the declaration
  of the param has changed since.
- After `Device can have the new value`, the write was sent and its answer is missing. The field
  shows what the device has once it answers.
- A button of the table acts when it has been at its place in the window for 0.5 s, with the same
  values of the device and the project. Until then it is dimmed. This holds for every change: a
  value, the end of a check, a line above it that comes or goes, a scroll, another size of the
  panel, and the user's own action before. An entry in a field goes on.
- A button that is down when it moves or its values change has no effect.
- The reason why a button has had no effect is in the panel Device. Messages name no value of
  the device.

The editor reads the values again when the digest of the device tells of a change, such as one by
another program over another port. That takes about a second.

Without a match, the panel Device lists the params of the device alone, in SI units and read-only,
and tells the reason:

| Text | Condition |
| - | - |
| `Project has errors, so it cannot be compared` | The project does not compile, for example with an open input. The values of its last build are not used |
| `[compatibility error]: ...` | The configurations differ in more than the values |
| `[compatibility error]: Device runs configuration <digest>, other than files of device, comparison needs deployed build` | The files on the card have changed since the start |
| `Load stopped, device runs no complete configuration` | |
| `No open project to compare with` | |

### Live values

`Live values` in the panel Device or in the submenu `Device` shows the present value of each
wire in the graph area. It is off at the start of the editor, and no file keeps it. While it is
off, the editor asks the device for no value of a wire.

A value stands above the start of its wire, once for all wires of an output, an inport or a tap.
It keeps clear of blocks, names, marks and other values, and stands behind the next corner, on
the side or below the wire where there is no room above. In a graph without any room it covers
the thing that it hides least. A graph inside an instance shows the values of that instance.

| Type | Text |
| - | - |
| float | Up to five characters and the sign, with three decimals at most: `1.234`, `-12.34`, `31535`. An exponent for more than 99999 and for less than 0.001: `1.2e-4`. `NaN`, `inf` and `-inf` as such |
| int | All digits up to 999999, an exponent for more |
| bool | `true` or `false` |

The [unit](#units) behind a number is the one of the project: that of the description or of the
declaration, or the unit of the quantity that the compiler has found. The room of a value has
the same width for each sample. A wire with a permit, a heartbeat or a vector has no value.

A value with a unit replaces the quantity at its wire, also while the device has sent no fresh
one. A wire without a value or with one without a unit keeps its quantity.

Below a zoom of 67 %, the values are too small to read. The graph has none, and all quantities
are back. The tooltip of a wire has the fresh value at every zoom, as in `value 1.234 rad/s`
below the quantity.

The device takes the values with a [monitor](nf-device.md#live-values) of its configuration, at
most five times per second. With more sources than channels, the sources take turns. An entry for
the device and the state go first. A value goes when it is older than 2 s, and all of them go with
a restart, another load, a lost link and the end of the connection.

Only the wires of the configuration that the device runs have values. At each change of the
project, the values are away until the compiler is done, and come back when the configurations
are equal apart from the values of params. The corner of the graph area and the panel Device
tell why there are no values:

| Text | Condition |
| - | - |
| `No connected device`, `Connecting to the device`, `Link to the device lost` | |
| `The device loads its configuration`, `The device runs no configuration` | The load runs, or has stopped |
| `No open project`, `No open graph` | |
| `The project has errors`, `Checking the project, values follow` | |
| `Reading the configuration of the device` | The comparison of the values has not ended |
| `The device has another configuration than the project` | See [Comparison with the project](#comparison-with-the-project) |
| `No instance of the graph in the project` | The top graph does not use the graph |
| `Several instances of the graph: open one from the graph above` | The tab began with a graph that has several instances |
| `No wire of the graph has a value to show` | |
| `Waiting for the first values` | |
| `No fresh values from the device` | All values are older than 2 s, and the link does not count as lost yet |
| `No values: a schedule of the device does not run` | |
| `No values: every monitor of the device is in use` | |
| `AI client reads <n> values, <s> s` | A [client](#device-for-a-client) reads live values. Those at the wires can go on |
| `[monitor error]: Missing monitor in configuration` | The project has no block of a monitor module |
| `[schedule error]: Missing running schedule` | No schedule has run twice |

In the panel Device, the text stands beside the switch, cut to the width of the panel. The tooltip
has the full text. When the device refuses sources, the number of them stands there, as in
`2 sources without a value`, and the tooltip names up to 12 of them with their reasons.

### Stopped load

When the load of the device has stopped at a line of a netlist, the panel names the item of the
project that the line comes from, as in `Show block filt in system.nfgraph`. A click shows it
as in the panel [Problems](#problems), and its block has the mark of an error with the reason.

The line belongs to an item only when the file on the device has the content that the project
compiles to. The editor reads the file from the device for that. Otherwise the panel tells why
there is no item:

| Text | Condition |
| - | - |
| `File <file> of the device differs from the one of the project, so the item of the line is not known` | The project has changed since, or is another one |
| `Project has no file <file>` | The file is one of the firmware or of another project |
| `Cannot compare <file> with the project: <error>` | The device does not give the file |
| `Line comes from no item of the project` | The compiler has written the line by itself |
| `Project has errors, so the item of the line is not known` | |

The mark goes with a change of the project that changes the file, with the connection, and with
a load that does not stop there. A move of a block changes no file. A stop at the links or at
the schedules has a reason and no line.

### Log of the device

The panel Log has the lines that the device logs, the oldest first, also those that arrive
during a request. The device keeps no log for later: the lines from before the connection are
not there.

The time in front of a line is the time of its arrival at the computer, in seconds since the
press of `Connect`. The device sends no time with a line. The lines of one transfer have
nearly the same time.

| Mark | Condition |
| - | - |
| `-- Connected --` | A connection begins |
| `-- Link lost --` | The device is silent, or the port is gone |
| `-- Connected again, log lines missed --` | The device answers again. Its lines from between are lost |
| `-- Firmware update --`, `-- Deployment --` | The work takes the port. The lines during it can be missing |
| `-- Device restarted, first log lines missed --` | The device has restarted. Its lines from before the new session are lost |

Lines that arrive before the device has given its ID and its state wait for them, so the mark
is in front of its lines. The lines of another chip do not appear. When the link is lost again
before the device has given both, these lines are dropped.

| Element | Effect |
| - | - |
| Search | Only the lines with the text are in the list, without regard to upper and lower case, and the matches are marked. `<n> of <m>` counts them. The search does not look at the times |
| `Follow` | The list scrolls with the new lines. A scroll upwards turns it off, and one to the end turns it on. While it is off, the lines in view stay at their places |
| `Clear` | Removes every line |
| `Copy` | Copies the lines of the list with their times, with a search only the matching ones |

- The text of the lines can be selected.
- The panel holds 10000 lines and marks. The oldest ones go first, and `<n> older lines gone`
  counts them.
- The lines stay after the end of the connection, until `Clear` or the end of the program. A
  new connection adds its lines below.
- Control characters appear as an escape, such as `\u{1b}`.

### Plot

The entry `Plot signal` in the menu of a wire, an output or an inport adds its signal to the
panel Plot and shows the panel. A connected device that runs the project sends samples of the
signals from then on.

A plot shows up to 16 signals of a device, a [record](formats/README.md) or a
[simulation](#simulation-in-the-plot) over time. Signals
with the same unit share a row with one axis, up to 8 in a row. Values of the type bool have rows
of their own. The colour belongs to the place in the row, so the other signals keep theirs when
one goes. The axis of a row fits the values in view.

| Element | Effect |
| - | - |
| `500 samples/s` | Largest rate of the samples, up to 8000 per second. Another project and the next start of the editor begin with 500 again. With more signals, the largest rate is lower |
| `limited from <rate>` | The number of signals permits only the shown rate. The chosen one returns with fewer signals |
| `<n> signals without a value` | The device has no value for these signals. The tooltip has the reasons. The others go on |
| `Pause`, `Resume` | Holds the samples and the view. The samples of the device still arrive, and `Resume` shows the last ones with the width from before |
| `1 s` to `60 s` | Width of the view |
| `Fit`, double click on a row | Shows every sample. A plot that is not paused goes on with the new ones |
| Wheel over a row | Changes the width around the pointer. The right edge stays when the plot is not paused |
| Drag in a row | Moves the view in time, and pauses the plot |
| Pointer over a row | A line at the nearest sample in every row. The lists have the values of that sample, and otherwise those of the last one in view |
| `✕` in a list | Removes the signal from the plot |
| `Save...` | Saves the visible samples as a record, with every channel of the stream |
| `Open record...` | Shows a [record](#records-in-the-plot) in place of the samples of the device |

The rate at the right of the line above the rows is that of the samples. `500 of 8000 Hz` stands
for a schedule with 8000 Hz of which the device sends every 16th sample. The device uses no
filter: a vibration above half of the rate of the samples, here 250 Hz, appears as a slower one.

The samples need a monitor in the configuration of the device, with a channel per signal:

- The plot takes a free monitor. Without one, it takes the monitor of the
  [live values](#live-values), which return when the plot ends.
- The fastest running schedule among those of the signals takes the samples. A signal of a slower
  schedule has the same value in several samples.
- The device sends samples once the panel was on the screen, and also while another tab covers it.
  Closing the panel or removing the last signal ends them.
- A deployment, an update and a restart end the samples. They come back as a new run when the
  device runs the project again.
- Every sample takes time of the processor of the device, and more with more signals. The number
  of signals times the rate is therefore at most 8000 per second:

  | Signals | Largest rate |
  | - | - |
  | 1 | 8000 |
  | 2 | 4000 |
  | 3 or 4 | 2000 |
  | 5 to 8 | 1000 |
  | 9 to 16 | 500 |

  On an STM32F746, 1 signal at 8000 samples per second took 14 percentage points of the processor,
  and 16 signals at 500 took 9.

Without samples, the line above the rows has the reason:

| Text | Condition |
| - | - |
| `No connected device`, `Link to the device lost` | The samples from before stay |
| `The device has another configuration than the project` | A deployment of the project is due |
| `Waiting for the first samples` | The device starts the stream |
| `No samples: the schedule of the signals does not run` | The stream has started, and no sample arrives |
| `[monitor error]: <reason>` | No monitor is free, or none has enough channels |
| `[schedule error]: <reason>` | The schedules of the signals do not run |

A shade marks a time without samples, and a line with a head one below the width of a pixel. A
value there is `–`, and the line above the rows has the cause and the number of missing
samples.

| Word | Condition |
| - | - |
| `device` | The buffer of the device was full |
| `link` | Frames were lost on the link |
| `gap` | Samples of a record are missing. It has no cause |
| `new run` | A stream has ended and another one has begun, which can have other signals |
| `gaps` | Several of these are too close to each other to appear apart |

- A plot of many samples has the lowest and the highest value of each pixel column, so a single
  spike stays visible.
- With many samples in view, new ones appear less often: computing the lines takes at most a
  fifth of the time of the editor, besides drawing them.
- A record has one run. When the view has several, `<n> runs in <n> files` is beside `Save...`,
  and the files are `<name>-1.nfrec`, `<name>-2.nfrec` and so on.

The editor keeps the signals of each project in its [state directory](#recovery), and no
samples. A signal that the project has no longer stays in the plot until the project closes.

- A graph with one instance has the signals of it. With several, the graph has to be open from the
  graph above, by a double click on the instance.
- A vector, a permit and a heartbeat have no single value, so their entry is dimmed.
- A name that is too long for the list has `…` in place of its beginning. The tooltip has all of
  it.
- Pictures for an [AI client](#ai-client) cover the panel while it has samples or a simulation,
  the window has a device, or a record is open, is read or could not be read.

| Text | Condition |
| - | - |
| `[plot error]: Cannot plot <output>` | The next line has the reason, such as a wire without a source or a project with errors |
| `[limit error]: Too many signals, limit 16` | The plot takes no further signal |
| `[plot error]: Missing signal <name> in open record` | `Plot signal` looks for the signal in the open record |
| `[plot error]: Missing signal <name> in records of simulation` | The scenario of the shown simulation does not record the signal. A `record` line in it does |
| `[file error]: Cannot write record, file -<n> exists` | One of several files exists. None is written |
| `[io error]: Cannot write record, <reason>` | No new file is left, and an existing one stays as it was |

#### Records in the plot

`Open record...` shows a file `.nfrec`: from `Save...`, from [`nfdevice record`](nfdevice.md),
from [`nfsim`](nfsim.md) or from a card. The samples of the device end while the record is open,
and `Record <file> in place of device` stands above the rows. The time counts from the first
sample of the record.

| Element | Effect |
| - | - |
| `Signals` | List of the channels of the record. A tick shows a channel in the plot, up to 16 |
| `Open record...` | Shows another record. The present one stays until the new one is read |
| `Close record` | Returns to the samples of the device from before, and a connected device sends new ones |

- The plot shows the signals of the project that the record has, or else its first 16 channels.
  The choice belongs to the open record. The signals of the project stay as they are.
- `Plot signal` at a wire shows the signal in the record.
- Values have units while the record is of the configuration that the open project has. For any
  other record, `No units, other configuration` stands above the rows. A record of `nfsim` has the
  configuration of its scenario, so it has no units when it is opened from a file.
- `1 s` to `60 s`, `Fit`, the wheel, a drag and `Save...` work as for a device. There is no
  `Pause`.

A file with a fault shows the samples before it:

| Text | Condition |
| - | - |
| `Only first 300000 samples` | The record has more samples than the plot holds |
| `[format error]: Truncated last sample` | The file ends within a sample, as after a loss of power |
| `[format error]: <reason>, byte <offset>`, `[io error]: Cannot read record: <reason>` | The file is damaged or cannot be read further. With `file <name>` behind it, no part of the file could be shown, and `✕` hides the text |

#### Simulation in the plot

`Show in plot` at the result of a [scenario](#simulation) opens the panel Plot with the signals that
the scenario checks and records, in place of the device or a record. `Simulation <scenario>` stands
above the rows. The samples of the device end while the simulation is shown.

The signals of all schedules share the time axis, whose 0 is the start of the simulation. The
value of a signal at the pointer is that of the nearest run of its own schedule. The rates at the
right are those of the shown schedules.

Later runs of any scenario replace the simulation in the plot. A run neither opens the panel nor
brings it to the front, and it leaves samples of the device and an open record in the plot.

| Element | Effect |
| - | - |
| `Signals` | List of the recorded signals by schedule. A tick shows a signal in the plot, up to 16 |
| `Run before` | Shows or hides the last completed run of the same scenario before this one, as faint lines in the colours of the signals |
| `Close simulation` | Returns to the samples of the device from before. `Show in plot` shows the simulation again |
| `Open record...` | Shows a [record](#records-in-the-plot) in place of the simulation |

- The signals have the names of the scenario and the units of the project.
- The plot begins with the signals of the project that the scenario records, then has the checked
  ones and the other recorded ones, as many as fit. A channel of a block of the graph, such as
  `sim_out_f`, that repeats one of them is in the list `Signals` only.
- `Plot signal` at a wire adds the signal. In a scenario with a graph of its own, such as a copy of
  the top graph with probes, a wire has a signal when the block of this name in the top graph is the
  same in both graphs: of the same module or graph file, with the same inputs. Arguments and values
  do not count. Any other block of the scenario is in the list `Signals` only. The signal comes from
  the graph of the scenario, where other blocks can feed the block. Example: `loop.nfscen` of the
  example `loop-sim` runs the controller `ctrl` of the project with a plant of its own. The wire of
  `ctrl` has the signal. The wire of `err` has none, since `err` reads other signals there.
- The next run of the same scenario keeps the signals and the visible times.
- The list has the value of the run before below each signal, at the same time. A signal that the
  run before does not have, or has in another unit, has no faint line. `Fit` shows the times of
  the present run.
- `Outdated` stands beside the scenario once the project or the scenario has changed, and during
  another run. A run that ends with an error or by `Stop` closes the simulation in the plot.
  The last completed run stays for the comparison with the next one.
- `Save...` saves the visible samples of the present run, one file per schedule. `in <n> files` is
  beside it when there are several, with the names `<name>-1.nfrec`, `<name>-2.nfrec` and so on.
  The editor keeps no other file of the run.
- A record with a [fault](#records-in-the-plot) has the name of its schedule behind the text, as in
  `Only first 300000 samples, schedule <name>`.

### Files of the device

The section `Files` of the panel Device shows the files of the connected device as a tree with
the name, the size in bytes and `read-only`. The section is closed at first. The editor reads a
directory when it opens, and again with the button beside its name; it reads none by itself.

| Entry | Meaning |
| - | - |
| Name with `...` at the end | The device has cut the name. The entry cannot be opened |
| Name with `…` at the end | The panel has no space for the rest of the name. The tooltip has all of it |
| `[device error]: ...` below a directory | The device does not give its entries. The other directories stay |

A click on a file opens the window `File of the device`, which has one file at a time. During
the read, it shows the number of bytes, and `Cancel` ends the read. So does closing the window.

| Content | View |
| - | - |
| UTF-8 without control characters, except tabs and ends of lines | Text with line numbers. A line shows its first 2000 characters |
| Any other | Bytes in hexadecimal and as ASCII, of the first 64 KiB |

`Save copy...` writes the whole file to a path that a dialog of the system asks for. The dialog
asks before it replaces a file.

| Text | Condition |
| - | - |
| `[file error]: File too large, <n> bytes, limit 16 MiB` | The editor reads no larger file. `nfdevice get` copies it |
| `[file error]: Read cancelled by user` | `Cancel` |
| `Read before the last restart, load or loss of the link` | The content can be out of date. A click on the file reads it again |
| `[io error]: Cannot write copy, <reason>` | The copy is not written |

- A restart, another load and a lost link close the tree, as its entries can be others. They end
  a read with an error.
- A device has one open file. The read for a [stopped load](#stopped-load) therefore waits for
  the end of the read of the user, and so does the one for the comparison. Directories, the state,
  the log and the values of params go on during a read.
- The log and the state can be a little later during a read, since a device answers one request
  at a time.

### Deployment and restart

`Deploy...` in the panel Device writes the build of the open project to the device and restarts it,
as [`nfdevice deploy`](nfdevice.md#deploy) does. `Restart device...` starts the device again with
the files that it has. Both first read the device and show a question. The button bar and the submenu
`Device` have the same actions as `Deploy to device` and `Restart connected device`. No shortcut
exists. A button that is dimmed has its reason in its tooltip.

A deployment uses the present state of the project, without errors, and the catalog of the project
file. Unsaved changes are saved first, after the question
`Save changes of <project> to deploy?`. A restart needs no project.

| Part of the question | Meaning |
| - | - |
| Board | Name, chip ID, port and firmware of the connected device |
| Files | Those that are new or changed, with their sizes, and those that stay. Files in the directory of the project that it does not use stay on the device. Only for a deployment |
| Values | Each param that was set since the start of the device, with its value on the device, at the start and in the project |
| `Keep in project` | Writes the value of the device into the project, as one step for Undo. `Keep all <n> in project` does so for all values that can be kept |
| Summary | Number of the values that the restart loses |
| Warning | Everything on the board stops, then it starts again |
| `Look again` | Reads the device again and compares it with the present project |

The restart loses every value that was set since the start. After a deployment, the device has the
values of the project, and after a restart those of its files. A value that cannot be kept has one
of these reasons:

| Text after `Cannot be kept:` | Condition |
| - | - |
| `belongs to the firmware, not to the project` | A file of `/int` has the param |
| `the project has no param of this name` | A renamed block counts as another one |
| `the param has another type in the project, value <value>` | |
| `the module that uses it is not known` | A block without a name uses the param on the device, or no block does |
| `used by <uses> on the device, by <uses> in the project` | Other blocks, or other inputs of them, use the param. A renamed block counts as another one |
| `outside of the range in the project, <min> to <max>` | |

When the values cannot be compared, such as after a stopped load, the question says so with the
reason, and with the number of writes since the start if the device tells it.

The editor cannot know whether a vehicle is armed. The question has this warning directly above its
buttons, with `the files that it has` before a restart:

> Everything on the board stops, then it starts again with the files of the project. Vehicle has to
> be safe to approach: no propellers, or no motor power

Only a click with the pointer on `Deploy and restart` or `Restart device` starts the work. No key
does, and nothing starts by itself. The question holds for the present run of the device and for
the present state of the project. After a restart of the device or a change of the project, also by
`Keep in project`, the button is dimmed until `Look again` has compared both. A device that runs the
project already has no such button.

The device is compared once more after the click. When it is not as in the question, nothing is
written, and another question names the difference. A value that changes during the upload is found
before the restart. The new files are then on the device, which has not restarted, and the next
question says so.

#### During the deployment

The deployment takes the port of the connection, and the log has the line `-- Deployment --`. The
dialog has the present step, the number of uploaded files and the steps so far. The upload of one
file has no progress of its own.

| Action | Before the replacement | During the replacement | After it |
| - | - | - | - |
| `Cancel` | Stops after the present file, from the first moment on. The device keeps its files | Not available | Not available |
| End of the program | Refused until the deployment is cancelled | Refused | Refused until the device is back |

An AI client can edit the project meanwhile. The deployment keeps the state that the user has
confirmed, and its end tells that the project has changed.

#### End of the deployment

`Device runs this project` appears after the device has confirmed the configuration, with the
project and the digest. The values from before the restart are gone. Log lines from the time of the
restart can be missing.

A failure appears at once. The editor then asks the device what it has, which can take minutes.
`Close` ends the dialog at once, and the panel Device tells that the device is still asked. The
result then does not appear. Otherwise the dialog tells what the device has: each file as new, old,
missing or unknown, or as unchanged when it had the content of the project before, whether the
device has restarted, and what it runs. `Restart possibly requested, end unknown` means that the
link was lost around the request for the restart. `Try again` leads to a new
question.

[AI clients](#ai-client) cannot deploy or restart, and see nothing of the dialog. With the switch
for the [device](#device-for-a-client), they learn that a deployment runs.

| Text | Condition |
| - | - |
| `[deploy error]: Cannot deploy, files changed on disk` | Others have changed files, and the user has not answered |
| `[deploy error]: Link to device lost before start of deployment` | Nothing was written |
| `[deploy error]: Device restarted before start of deployment` | Nothing was written |
| `[deploy error]: Missing build of project` | In the question before a restart. Without a project, or with one that has errors, the values are not compared |

### Firmware update

`Update firmware...` in the panel Device opens a window beside the graph. It replaces the firmware
of the connected board over USB, restores a backup, and repairs a board after an interrupted write.
The steps and the checks are those of [`nfdevice update`](nfdevice.md#update), and so are the tested
boards. The work on the project goes on during an update.

The first installation in place of another firmware needs
[`nfdevice update --dfu`](nfdevice.md#update).

| Part of the question | Meaning |
| - | - |
| Board | Name, target, chip ID, build and port of the connected device. The window asks the device for the name when it opens |
| `Board in boot loader` | Without a connected device. Reads the flash of the only board in the boot loader, and changes nothing |
| `Firmware build` | Output directory of a firmware build, with `flash.hex` and `catalog/` |
| `Backup` | Backup file of an earlier update. It has its own files of `/int` |
| `Files of /int` | `Keep`, the default, leaves the files of the board. `Replace` writes all files of the build |
| `Write backup of present firmware` | On at first. Without a backup, the present firmware cannot be restored from this computer |
| `Directory for backups` | At first `backups` in the data directory of the user. The editor stores another choice in the [settings](#settings) |
| `Gets written` | Build and target of the content that was read from the source |

The update stops everything that the board runs, and the board then starts again with the new
firmware. The editor cannot know whether a vehicle is armed. The question for a connected board
therefore has this warning above its answers:

> Everything on the board stops, then it starts again with the new firmware. Vehicle has to be safe
> to approach: no propellers, or no motor power

A board in the boot loader runs nothing until the end of an update or a repair, and has another
one:

> The board starts its firmware at the end. Vehicle has to be safe to approach: no propellers, or no
> motor power

Only a click on the start button, which has the name of the board, begins the update. No key does,
and a click has no effect for a moment after a change of what the button does.

A backup is a new file `nodeflight-<board>-<build>-<time>.nfbackup`, with the first 12 characters
of the build ID and the time in UTC. A number follows when the name exists. The editor replaces and
deletes no backup.

#### During the update

The update takes the port of the connection. The device gets no other request, reads end, and the
log has the line `-- Firmware update --`. After the update, the editor connects to the device again,
first at the port at which the new firmware has answered. Another chip at the port ends the
connection.

| Action | Before the write | During the write |
| - | - | - |
| `Cancel`, `Disconnect` | The update stops at the end of the present step, and the old firmware starts again | Not available |
| Closing the window | Cancels the update | Hides the window. The panel Device shows the progress |
| End of the program | Refused until the update is cancelled | Refused until the end of the update |

The cable has to stay in from the start of the write on.

The panel Device shows the end of an update whose window is closed. After an update that has ended
well, with the configuration loaded, `Update firmware...` then opens the next question. Any other
result stays in the window until the user leaves it.

#### Exceptions

The check refuses some boards that the user can know to be right. After such a refusal,
`Try again` shows its reason with a box that accepts it:

- The board has another name than the build, or none.
- The port is not known as the USB port of the chip, such as the one of a debug probe.
- The backup is one of another chip.

An exception holds for the same chip with the same content only. A device without a chip ID
therefore has none: nothing tells after the update that the device at the port is the one before
it. [`nfdevice update`](nfdevice.md#update) has options for these cases.

#### After a failure

The window tells the reason and what the board has now, and has buttons for the ways that can work.

| Button | Effect |
| - | - |
| `Try again` | Back to the question. The source is read again |
| `Restore backup` | Back to the question, with the backup of the failed update as the source |
| `Board in boot loader` | Reads the board that is in the boot loader now |

`Firmware written and checked, but no reply after start` tells that the flash has the new content.
The firmware can have another version of the protocol, which the editor does not detect: connect
with the tools of its release before a repair.

A board that stays in the boot loader ends the connection. After an interrupted write, no firmware
starts. The window then keeps what it needs for a repair, also while it is closed, and the panel
Device shows `Interrupted update, board needs repair`. The end of the program forgets this, and asks
before. `Give up repair` forgets it as well. The board can then need
[`nfdevice update --dfu`](nfdevice.md#update).

Two boards with the same content cannot be told apart during a repair when their boot loader does
not tell the chip ID, and both were at the same USB port.

[AI clients](#ai-client) cannot start or stop an update. With the switch for the
[device](#device-for-a-client), they learn that one runs, and nothing else of it.

| Text | Condition |
| - | - |
| `[update error]: Changed content since question, <path>` | The source has other content than the window has shown. Nothing was written |
| `[update error]: Link to device lost before start of update` | The connection has ended before the update could begin |
| `[update error]: Connection ended, no firmware after update` | In the panel Device. The board is in the boot loader, or was not found there |
| `[io error]: Cannot create <path>: <reason>` | The directory for backups cannot be created. Nothing was written |

## Simulation

The panel Simulation lists the scenarios (`.nfscen`) of the open project and runs one with the
native firmware, as [`nfsim`](nfsim.md) does. No device takes part. The run needs Linux.

Before the first run, choose the native firmware in the [settings](#settings). It is the program
of the build that exported the catalog of the scenario. The choice belongs to the computer: the
project does not name the program.

| Element | Effect |
| - | - |
| `Run` | Runs the selected scenario. One runs at a time |
| `Stop` | Ends the run and the firmware |
| `Search again` | Reads the list again. The editor also does so when its window gets the focus |
| `New scenario` | Begins a [draft](#draft-of-a-scenario) for the graph on the screen |

- The list has the scenarios in the directory of the project file and below it that name the
  project. The group `Not in Git` below them has those in directories that a `.gitignore` names,
  such as scenarios that a program has written. It is closed at first, unless it is the only one.
- The list leaves out hidden directories, `build`, `node_modules`, an `out` that no `.gitignore`
  names, directories with the file `CACHEDIR.TAG`, such as the output of cargo, symbolic links to
  directories, other repositories and exported catalogs. It ends after 20000 directories, and the
  group after 2000, where deeper ones come later. A `.gitignore` counts as for the
  [search after a rename](commands.md#scenarios-after-a-rename), which leaves out the group.
- A scenario with an error in its text can be in the list of a project that it does not belong to.
- The project runs as it is on the screen, also when it is not saved. The scenario and the files
  that only it names come from the disk.
- The run changes no file of the project. The firmware ends with the editor, also after a crash,
  and after 60 s. A crash can leave temporary directories `nf-sim-*`.

A run ends with one of these results behind the path of the scenario:

| Result | Content |
| - | - |
| `passed`, `failed` | Each check with its limit, and the values that decide it with their times, as in the [report](nfsim.md) of `nfsim`. Warnings follow |
| `completed` | `No checks`: the scenario has none, so the run proves nothing. `Show in plot` shows its signals |
| `error` | The errors of the files, with paths relative to the directory of the scenario, or the reason why the firmware has no results. `Log of the firmware` has its lines |
| `stopped` | `Stop` has ended the run |

`Outdated: the project or the scenario has changed since the run` stands above a result of an
earlier state. The editor compares the open project and the file of the scenario. It does not
notice a change of another file that only the scenario names, such as a graph, a record or its
catalog.

`Show in plot` above the checks opens the [panel Plot](#simulation-in-the-plot) with the recorded
signals of the run. They stay with the result until the next run ends or the project closes.

`[identity error]: Expected build ID ...` appears when the firmware is of another build than the
catalog of the scenario.

### Draft of a scenario

`New scenario` begins a draft for the graph of the active tab, whose form stands below the
results. `Simulate` in the menu of selected blocks begins one in which only these blocks run:
every wire from another block is an input. A block that the graph gets later is left out too.

`Run` runs the draft over the project as it is on the screen. The draft is in no file until it is
saved, and ends with the project. It is no step of the undo history.

| Part | Content |
| - | - |
| `Catalog` | Catalog of the native firmware, which a scenario has to name. The list has those of the scenarios of the project, and the only one is chosen at first. `Choose catalog...` takes another directory |
| `Duration` | Simulated time |
| `Inputs` | Each signal that comes from outside of the running blocks, with its curve: `constant`, `step`, `ramp`, `sine`, `switch` or [`record`](#curve-from-a-record). Values have the units of the project. `Set others to 0` gives the constant 0 or `false` to each input without a curve |
| `Schedules` | Rate, and for a schedule port the priority, of each schedule that no running block drives. The rate of the project stands there where it is known |
| `Recorded signals` | Signals of the run. `Record in simulation` in the menu of a wire adds its signal, also one inside of an instance when the draft is of the top graph. At first, they are the outports of the graph and the signals that go to blocks for a record or to blocks that are left out |

- Blocks whose module the native firmware lacks, such as the driver of a sensor, are left out. The
  panel names them, and their outputs are inputs of the draft.
- `Run` is dimmed while something is missing. Its tooltip names the first missing part, such as an
  input without a curve.
- A signal of the type `int`, `arming`, `heartbeat` or a vector has no curve. A draft in which
  one is an input cannot run.
- A field takes its text with `Enter` or when the keyboard leaves it, and `Escape` drops the text. A
  text that is no value stays in the field in red, with the reason in its tooltip.
- The curves stay when the project changes. A curve whose input is gone is marked
  `curve without input`, and plays no part.
- A question comes before a draft with changes is lost by `Discard`, by another draft or with the
  project.

`Save as scenario...` writes the draft to a file `.nfscen` below the directory of the project,
which the list shows then. The draft stays open, and `Save scenario` writes it to the same file
again, unless another program has changed the file. A saved scenario does not open as a draft: it
changes in its file only.

A draft has no checks. To add one, write a [`check`](formats/nfscen.md#limits) into the saved
file. `Save scenario` is refused from then on, so the check stays.

#### Curve from a record

`record` in the list of curves shows a dialog for a [record](formats/README.md), such as one of a
flight. The input then has the values of one channel: the one with the name of the input, or else
the first one of its type. The line below has the file, which another click replaces, the channel,
and `start`, the time of the first sample in the simulation. The values are in base units, as the
record has them.

The scenario names the record and does not copy it. A run in CI needs a record below the
directory of the project.

An [AI client](#ai-client) can neither run a scenario nor open the panel, and does not learn the
path of the firmware or a draft. The panel is covered in a [picture](#picture-for-a-client).

## AI client

An AI client on the same computer can work on the open project beside the user. It sees the
present state with the unsaved changes, and its edits show in the window at once. The editor
is a server for the Model Context Protocol then, with the [tools](nfmcp.md#tools) of `nfmcp`
and some for [the window](#view-of-a-client) and [the connected device](#device-for-a-client).
For a project that is not open in an editor, there is [`nfmcp`](nfmcp.md).

The access is off when a project opens, and the editor does not store it. It ends with the
project, also when another one opens in the window. `AI client` in the menu of the window opens
the dialog:

| Part | Function |
| - | - |
| `Off` | No access, and no server |
| `Read` | The client reads every input file of the project, and sees and changes [what the window shows](#view-of-a-client), also as a [picture](#picture-for-a-client). What it reads goes to the service behind the client |
| `Edit` | The client also changes the files that the [`ai` node](formats/nfproj.md#ai-access) of the project file gives the level `edit` |
| `Read connected device` | The client also reads the [device](#device-for-a-client). Off at each start of the access |
| `Address` | Address of the server, `http://127.0.0.1:<port>/mcp` |
| `Port` | 17613 by default, 1024 to 65535. The editor keeps another choice. It changes while the access is off |
| `Copy configuration` | Puts the configuration of the client on the clipboard, with the token |
| `New token` | Makes the token invalid and ends all sessions. Each client needs the new configuration |
| `Use free port` | Takes any free port until the access ends. It appears when another program, such as a second editor, has the port |

A choice of the level applies at once. Sessions stay when it changes between `Read` and
`Edit`. The dialog tells when the project file gives no file the level `edit`, as without an
`ai` node, with the error that a change gets. A client reads everything and changes nothing then.

The status bar shows `AI client` with the level, `device` when the client reads the device,
and the time since the last call while the access is on, `question waits` for an [edit that needs
consent](#question-of-a-client), and `failed` when the server cannot start. The reason
is under the pointer, and a click opens the dialog.

### Configuration of the client

1. Choose `Read` or `Edit` in the dialog.
2. Press `Copy configuration` and put the text into the configuration of the client:

   ```json
   {
     "mcpServers": {
       "nodeflight-editor": {
         "headers": {
           "Authorization": "Bearer <token>"
         },
         "type": "http",
         "url": "http://127.0.0.1:17613/mcp"
       }
     }
   }
   ```

3. Start or reconnect the client.

The configuration stays valid for later runs of the editor and for other projects, until
`New token` or another port. The client gets an answer only while the access is on.

### Edits of a client

- An edit is one step of the undo history. The tooltips of the buttons
  `Undo` and `Redo` name it with the mark `(AI client)`, as in `Add low-pass (AI client)`. The
  user can undo it like any other step.
- It stays unsaved until the user saves. The client has no tool for that. The recovery file has
  it like a change of the user.
- The client can undo its own last step while no other step came after it.
- An edit is made from a state of the project. When the user has changed the project in the
  meantime, the edit starts again from the new state. It is refused when a file that it is about
  has another [revision](commands.md#revisions).
- An action that the user has begun, such as a drag, an open dialog or a text in a field, belongs
  to the state in which it began. After an edit of the client in between, it changes nothing,
  and the reason is at the place of the action.
- For 0.5 s after an edit, `Save`, `Undo`, `Redo` and the actions of the menu on the selection
  are refused, by the rule of [Actions just after a change](#actions-just-after-a-change).
- A block with a [warning](#blocks-with-a-warning) needs the consent of the user; see
  [Question of a client](#question-of-a-client).

An edit waits up to 5 s for the window. These errors of an edit are about the editor:

| Error | Condition |
| - | - |
| `[conflict error]: Cannot edit, files changed on disk, choice of user in editor first` | The question of [Files](#files) has no answer yet, also after `Later` or `Decide later` |
| `[conflict error]: Cannot edit, answer of user to question in editor first` | A question about unsaved changes is open, before a build or another project |
| `[conflict error]: Cannot edit, project changed during each attempt, edit dropped` | The user changed the project during five attempts |
| `[editor error]: Missing answer of window, edit dropped` | The window has shown no frame for 5 s. The edit does not come later |
| `[access error]: Cannot access project, access ended` | The user has ended the access during the call |

### Question of a client

An edit that adds a block with a [warning](#blocks-with-a-warning) changes nothing by itself. The
client gets an [error](nfmcp.md#consent-of-the-user) at once, and the dialog `Apply edit of AI
client?` shows the label of the edit, the warnings with the new blocks, and each command with
all of its fields.

| Choice | Effect |
| - | - |
| `Refuse` | None. `Escape` does the same |
| `Apply` | Applies the edit as a step of the client, with the mark `(AI client)` |

- The question waits while the user is in the middle of something, by the rule of the
  [view](#view-of-a-client), and for the choice about [changed files](#files). The status bar
  shows `question waits` until then.
- An open window with the settings or the keyboard shortcuts holds nothing up. The question is above
  it, and `Escape` belongs to the question.
- For the first 0.5 s, the dialog takes no answer, so a key or a click for the window before is
  none. A key or a button that is down extends the time until it is released. The time begins
  again when the user comes back to the window.
- No button has the keyboard at first, so `Enter` does nothing. A click beside the dialog does
  nothing either.
- When a file of the edit has changed since the question, the dialog says so, and only `Refuse`
  is possible.
- There is one question at a time. It ends without a change with the access, with the project,
  with `New token`, and when the level becomes `Read`.

### View of a client

With `Read` and with `Edit`, a client sees which graphs and panels are open and what is
selected in the active graph. It can open a graph, select items there, and open or close a
panel, with the [tools for the window](nfmcp.md#tools-for-the-window). This is no change of
the project and no step of the undo history.

- The window does not come to the front, and the keyboard stays where it is.
- These tools tell nothing of a connected [device](#device). A client does not know the panels
  Device, Log and Plot, and cannot change a value on the device. It does not know the panel
  [Simulation](#simulation) either.
- Items that the client selects come into view as after a click in `Problems`. After 0.5 s, the
  keys act on this selection, as on one of the user. See
  [Actions just after a change](#actions-just-after-a-change).
- Items have the names of the files that the client has read. After a change of these files,
  the client has to read them again, so it never points to another item.
- A window that is hidden or minimized stays so. It has the graph and the selection when the
  user comes back.

The view stays as it is, and the client gets an error, while the user is in the middle of
something:

| Error | Condition |
| - | - |
| `[view error]: Cannot change view, dialog open in editor` | A dialog waits for an answer, also one of the system or a question about files |
| `[view error]: Cannot change view, text entry of user open` | A text field has the keyboard, or has a text that the project has not taken |
| `[view error]: Cannot change view, menu open in editor` | A menu or a list is open |
| `[view error]: Cannot change view, action of user in progress` | A drag, a button of the pointer or a key that is down, a context menu of the graph, or a paste |
| `[view error]: Cannot show items, project has errors` | The project does not load, and the window shows an earlier state |
| `[view error]: Unknown <item> in <graph>` | The graph does not have the item |
| `[view error]: Cannot select <item> beside other items` | A param and a schedule are in a list of the inspector, one at a time |
| `[conflict error]: Cannot change view, project changed during each attempt` | The project changed during five attempts |
| `[editor error]: Missing answer of window, view unchanged` | The window has not answered for 5 s. The view does not change later |

### Device for a client

`Read connected device` in the dialog lets a client read the [device](#device), with
[tools of its own](nfmcp.md#tools-for-the-device): its state with the schedules, the present
values of its params, its log since the connection, and [live values](#live-values).

- The switch is off at every start of the editor, and is not stored. It goes off when the access
  ends, as with another project, and after `New token`. A change between `Read` and `Edit` keeps
  it. It applies to any device that is connected meanwhile. A read that runs ends with it.
- While it is off, each of these tools gives an error, which does not tell whether a device is
  connected.
- The client gets neither the chip ID nor the port, and no names or serial number of the USB
  device.
- The log goes to the client, and so to the service behind it, as it is. When the firmware logs a
  chip ID or anything else, the client reads it.
- A read of live values has up to 16 values for up to 10 s, one read at a time. Beside the switch
  `Live values` and, while that is on, in the corner of the graph area stands
  `AI client reads <n> values, <s> s` with the rest of the time.
- Such a read takes a free monitor of the device, or the one of the live values at the wires. These
  go on with another monitor, in turns when it has fewer channels, or are away until the end of the
  read. They come back by themselves. A [plot](#plot) keeps its monitor, and one that begins ends
  the read.
- The read [costs time of the processor](nfmcp.md#live-values-of-the-device) of the device, as a
  plot does.
- The client gets no files of the device, and cannot connect, change, restart, deploy or update
  it.
- A [picture](#picture-for-a-client) covers the device also while the switch is on.

### Picture for a client

With `Read` and with `Edit`, a client can take a picture of the window, with the tool
[`get_screenshot`](nfmcp.md#picture-of-the-window). The picture goes to the service behind the
client, like everything that the client reads.

- It has the content of the window as it is, also an open dialog, a menu and a text that is not
  entered yet, and the frame of the part with the focus of the keyboard. The levels of the files
  do not limit it.
- Other windows, the desktop and dialogs of the system, such as the one to choose a file, are
  not in it.
- The [device](#device) is not in it: the panels Device, Log and Plot, the windows with a file of the
  device and for a [firmware update](#firmware-update), its text in the status bar, their tooltips,
  the dialog with the ports, the one for a [deployment or a restart](#deployment-and-restart) and
  the one about work on a board at the end of the program are covered in grey, and so are the
  [values of the device](#values-of-the-device) in the panels Inspector and
  Variables and the [live values](#live-values) at the wires and in their tooltips. The mark of a
  block at which a load has stopped or with another value on the device is there, without its
  text.
- The paths in the window with the [settings](#settings) and in the command for a
  [newer firmware build](#newer-firmware-build) are covered in grey.
- The window neither comes to the front nor shows a sign of it. The focus of the keyboard stays,
  and nothing else changes.
- The token of the client is never in it: the dialog `AI client` puts the token on the clipboard
  only.
- A hidden or minimized window gives no picture.

### Actions just after a change

A key or a click can come just after a change by a client and be meant for what the window showed
before. For 0.5 s after the first frame that shows the change, the window refuses the actions that
depend on it:

| Change by a client | Refused | Message |
| - | - | - |
| Edit, undo or redo | `Save`, `Undo`, `Redo` and the actions of the menu on the selection, such as `Duplicate` and `Align left` | `[conflict error]: Changed project, not applied: <action>` |
| The same | Clicks and drags on the panels, whose rows can be at other places | `[conflict error]: Changed project, not applied: Click` |
| Another selection or active graph, also when an edit removes a selected item | Every edit in the graph with a key, the menu or the pointer, `Rename`, `Create subsystem`, `Add label`, `Select all`, `Select nothing`, `Graph above` and the way to the panel Inspector with `Enter`. Copies are possible | `[conflict error]: Changed selection, not applied: <action>` |
| The same | Clicks and drags on the panels, which show the selection | `[conflict error]: Changed selection, not applied: Click` |
| A panel that opens, closes or comes to the front, or a param that the inspector goes to | Clicks and drags on the panels, whose places are others | `[conflict error]: Changed panels, not applied: Click` |

- Each further change begins the time again.
- A button of the pointer that is down, a movement with the arrow keys and an open menu of the
  window extend the time until they end.
- For a hidden window, the time begins when the user sees it again.
- A button that has the keyboard after the key Tab loses it with each of these changes. The graph
  keeps it, since its keys are refused.

### Limits of the server

- It listens on `127.0.0.1` only, so another computer does not reach it.
- Each request needs the token. The token has 256 random bits and is in the file `client-token`
  of the [state directory](#recovery), which only the user can read. A file that others can
  read counts as none, and `New token` replaces it. All editors of the user have the same token.
  Every program of the user can read the file, like the project itself.
- A request with a `Host` other than the address, or from a page of another origin, is refused
  before anything else. This keeps web pages in a browser away.
- A request has at most 1 MiB. There are at most 16 sessions, and one ends after an hour without
  a call.
- The token needs the random numbers of a Unix system. On Windows, the server does not start.

| Error in the dialog | Condition |
| - | - |
| `[port error]: Invalid port, range 1024 to 65535` | The field has no such number |
| `[io error]: Cannot listen, port <port> in use` | Another program has the port |
| `[io error]: Cannot start server, <reason>` | The system refuses the server |

## Recovery

A few seconds after a change, the editor writes the unsaved texts to a recovery
file, which a save and a discard remove. After a crash, the editor offers the
texts when the project opens again, and names the files that others have changed
since. `Restore` is one step of the undo history and writes no project file.

The recovery files, the recent projects, the directory of the last build, the signals in the
[plot](#plot) and the last [device](#device) of each project, the [settings](#settings), the token
for an [AI client](#ai-client) and the size and position of the window are in the state directory
of the user:

| System | Directory |
| - | - |
| Linux | `$XDG_STATE_HOME/nfgui`, by default `~/.local/state/nfgui` |
| Windows, macOS | Directory for local application data |

## One editor per project

A project opens only once. A second start with the same project asks the running editor to
come to the front, and ends. The running editor shows `Project is already open here`.

The [graph and the block](#start-at-a-graph) of the second start go along with the request,
and the running editor shows them. Unsaved changes stay. A text that the user is typing in the
panel Inspector is applied first, as by a click elsewhere. Messages about an unknown graph or
block appear in the window of the running editor, and the exit code of the second start does not
depend on them.

| Result | Output of the second start | Exit code |
| - | - | - |
| The window of the running editor has the focus | None | 0 |
| The window does not get the focus within 1 s | `[project info]: Already open in other editor, process <id>` | 0 |
| The running editor does not answer within 2 s | `[project error]: Already open in other editor without answer, process <id>` | 1 |

The message goes to the error output. When that is no terminal, as after a start from a file
manager, a small window shows the message as well. A start with `--graph` shows no such window
when the running editor has answered, since that editor shows the graph and asks for attention.
The process ID is left out when it is unknown.

The menu, the recent projects and the dialog for a project file do the same in an editor that
runs. That editor keeps the project that it has open, and shows the message in its window.

The system decides whether the window comes to the front:

| System | Behaviour |
| - | - |
| X11 | The editor restores its window and asks the window manager to activate it. Some window managers mark the window instead, for example when it is on another workspace |
| Wayland | A program cannot raise its window. The editor asks for attention, and the desktop decides how to show that |
| Windows | The running editor gets no request and shows no other graph. The second start ends with `[project info]` and exit code 0 |

Paths that lead to the same file through symbolic links are one project. A copy is another
project.

The editor holds a lock of the operating system on the file `<digest>.lock` beside the
recovery file, and listens on the socket `<digest>.socket` there. The lock ends with the
process, also after a crash. The lock file stays and has no meaning by itself.

The lock covers the editors of one user on one computer. `nfutil`, `nfmcp` and text editors can
change the files at any time. When the state directory cannot be written, or its file
system has no locks, the project opens without a lock.
