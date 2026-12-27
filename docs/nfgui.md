# nfgui

Graphical editor for the graphs of a NodeFlight project. It shows graphs as
[`nfutil render`](nfutil.md) draws them, and moves their blocks. Every change is
a batch of [edit commands](commands.md).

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

macOS has the command key in place of `Ctrl`.

Blocks move on a grid of 10 and align with their neighbours. Bends that a move
makes obsolete go in the same step. An edit of a graph that has changed since the
window showed it fails and changes nothing, and a drag ends when the graph below
it changes.

The graphs of libraries are read-only.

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
