# nfgui

Graphical editor for the graphs of a NodeFlight project. It shows graphs as
[`nfutil render`](nfutil.md) draws them, and edits their wires, blocks, ports and
notes. Every change is a batch of [edit commands](commands.md), and one step of the
undo history.

```sh
nfgui [project.nfproj]
```

| Option | Meaning |
| - | - |
| `-h`, `--help` | Prints the arguments |
| `-V`, `--version` | Prints the version |

| Exit code | Meaning |
| - | - |
| 0 | The user has closed the window |
| 1 | The window cannot open |
| 2 | Usage error |

Without a project, the window offers the dialog for a project file and the recent
projects. The editor has one project open at a time.

## Window

| Part | Content |
| - | - |
| Button bar | Menu with every action, and buttons for the frequent ones. A disabled button gives the reason under the pointer |
| Panel Project | Graphs, other files and libraries of the project. A click on a graph opens it in a tab. `*` marks a file with unsaved changes |
| Panel Catalog | Modules, graphs of the project and graphs of its libraries, for new blocks. The search looks for every word in names and descriptions. The panel is a tab behind the panel Project at first |
| Graph area | Open graphs. A double click on a block with a graph opens that graph; the names above the graph lead back |
| Panel Problems | Diagnostics of the project, as in `nfutil check` |
| Status bar | Unsaved changes, read-only graphs, changed files, and the numbers of errors and warnings |

A drag of its tab moves a panel. A closed panel opens at its default place. The
arrangement is not stored.

The compiler runs in the background after each change. Until it has a result, the
marks and quantities on the wires are those of the state before.

The menu has the choice between a light and a dark theme. `System` is the default.
On Linux the window system does not report a theme to the editor, and `System` is
dark there.

## Actions

| Action | Key or pointer |
| - | - |
| Open project | `Ctrl+O` |
| Save | `Ctrl+S` |
| Undo, redo | `Ctrl+Z`, `Ctrl+Shift+Z` or `Ctrl+Y` |
| Graph above | `Alt+Up` |
| Fit graph | `Home` |
| Select several blocks | Click with `Shift`, or a drag of a frame |
| Move the selected blocks | Drag |
| Delete the selection | `Delete` or `Backspace` |
| Rename a block or a port, edit a note | `F2`, or a double click on a port or a note. `Enter` or a click elsewhere ends the change, `Escape` cancels it. In a note, `Enter` starts a line |
| Resize a block | Drag of a corner of the selected block |
| Turn the selected blocks | `R` rotates, `F` flips |
| Connect | Drag from one port to another |
| Move an end of a wire | Drag of the end to another port |
| Disconnect | Drag of the end to an empty place |
| Draw the route of a wire | Drag of a segment |
| Add a block | Drag from the catalog, or a double click there |
| Context menu | Right click on a block, a wire, a port or an empty place |

macOS has the command key in place of `Ctrl`. The keys for the graph work while the
pointer is over it and no text field has the focus.

The context menu also opens the graph of a block, gives a block the size of its
ports, puts a port on a side of its block, and gives a wire its automatic route.

Blocks move on a grid of 10 and align with their neighbours. Bends that a move
makes obsolete go in the same step. An edit of a graph that has changed since the
window showed it fails and changes nothing, and a drag ends when the graph below
it changes. An open menu, an open field for a name and a drag from the catalog belong
to the graph as it was when they began.

A message at the place of the action gives the reason when an edit is refused. The
graphs of libraries are read-only and refuse every change.

### Wires

During the drag of a wire, the ports are marked that it can go to: those whose types
and quantities fit all present wires, by the rules of the compiler. A drop on
another port changes nothing. An input has one wire, and a new one replaces it.

An outport always has a source, so its wire moves to another source and is not taken
away. Its route is always automatic.

### New blocks

A new block has a free name, made from the name of its module or graph, and a free
place near the pointer. When the graph has one schedule, the block takes it for each
argument that needs one. The other arguments and the inputs are empty. The project
stays editable with such a block and can be saved, and the panel Problems names what
is missing.

A deletion takes the wires of the deleted items along.

## Files

The editor writes a file of the project only when the user saves. A save changes
the lines of the edited items and leaves the others as they are.

The editor compares the files on disk with those that it has read: after a signal
of the file system, when the window gets the focus, and before a save. When others
have changed files:

- Without unsaved changes, a message offers to reload them.
- With unsaved changes, a dialog names the files and offers three choices. The
  project cannot be saved before one of the first two:
  - `Reload` loads the files. An undo brings the own changes back.
  - `Keep mine` leaves the files as they are until the next save overwrites them.
    A further change by others asks again.
  - `Decide later` closes the dialog. The status bar and the next save open it.

A reload of project files is one step of the undo history.

A project file with a text error does not load. The window then shows the last
state without the error, read-only, and the error in the panel Problems. Editing
goes on after a reload of the repaired file.

## Recovery

A few seconds after a change, the editor writes the unsaved texts to a recovery
file, which a save and a discard remove. After a crash, the editor offers the
texts when the project opens again, and names the files that others have changed
since. `Restore` is one step of the undo history and writes no project file.

The recovery files, the recent projects and the settings of the window are in the
state directory of the user:

| System | Directory |
| - | - |
| Linux | `$XDG_STATE_HOME/nfgui`, by default `~/.local/state/nfgui` |
| Windows, macOS | Directory for local application data |

Two editors with the same project share its recovery file.
