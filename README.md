# nodeflight-tools

Host tooling of NodeFlight, a platform for embedded control systems: netlist
tools, project compiler, language server, MCP server, device client, graphical
editor and simulation, later analysis. The firmware lives in the `nodeflight-fw`
repository.

## Build

`vendor/egui_flowgraph` is a git submodule. Fetch it after a clone:

```sh
git submodule update --init
```

Requires Rust 1.95 or later, with the `clippy` and `rustfmt` components for
the checks.

With network access, cargo takes the dependencies from crates.io:

```sh
cargo build --workspace
scripts/ci.sh --online
```

Without network access, a local `.cargo/config.toml` replaces the crates.io
source with a directory of vendored crates. git ignores the file.

```sh
cargo build --offline --workspace
scripts/ci.sh
```

`scripts/ci.sh` checks the formatting, runs clippy with warnings as errors,
runs the tests, compares the crates that `nfbuild` depends on with
`scripts/nfbuild-dependencies.txt`, and checks that the programs without a
window depend on no GUI crate. The tests need neither a display nor a GPU, but
some render pictures: without a GPU, they need the software renderer of Mesa
(`mesa-vulkan-drivers` on Debian and Ubuntu).

The tests of `nf-sim` and `nfsim` with the native firmware run when
`NF_SIM_FIRMWARE` names the program, and the comparison of disk images when
`mtools` is installed. The acceptance test of `nfsim` also needs `NF_SIM_CATALOG`,
the directory of the catalog that the build of the program exported. Without them,
the tests print `skipped` with the reason and pass. With `NF_SIM_REQUIRE_PROGRAMS`
set, a missing program or catalog is an error:

```sh
NF_SIM_REQUIRE_PROGRAMS=1 NF_SIM_FIRMWARE=<native program> NF_SIM_CATALOG=<its catalog> \
    cargo test --offline -p nf-sim -p nfsim
```

## Binaries

| Binary | Purpose | State |
| - | - | - |
| `nfbuild` | Compiles a project to netlists and a manifest | Every node of the project files; see [nfbuild](docs/nfbuild.md) |
| `nfutil` | Formats, checks, converts and inspects netlists and project files | `check` and `digest` for netlists; `check` for project files, with the rules of `nfbuild`, and for [scenarios](docs/formats/nfscen.md); `fmt`; `diff` of two versions of a file; `import` of a netlist as a project; `new` project without blocks; `catalog import`; `render` of a graph as SVG; `edit` with a batch of [edit commands](docs/commands.md); `lock` of accepted files; `query` of a project [as JSON](docs/queries.md); `record` describes records and converts them from and to CSV; see [nfutil](docs/nfutil.md) |
| `nflsp` | Language server for every file kind | Diagnostics, inlay hints, hover, navigation, completion, rename, formatting, semantic tokens; see [nflsp](docs/nflsp.md) |
| `nfmcp` | MCP server on stdio | Queries, edit commands, undo, drawings and build check for one project; the `ai` node limits the edits; see [nfmcp](docs/nfmcp.md) |
| `nfdevice` | Deploys to and reads from a device | `deploy`, `pull`, `info`, `log`, `monitor`, `record`, `vars`, `reset`, `ls`, `get`, `put`, `rm` over a serial port, `update` of the firmware over USB; see [nfdevice](docs/nfdevice.md) |
| `nfgui` | Graphical editor | Creates and opens projects, shows graphs, edits their wires, blocks, ports, [labels](docs/formats/nfgraph.md#labels), notes, schedules, params and arguments, gives hardware blocks their pins, adds blocks from a catalog, copies and aligns items, makes graphs and subsystems, undo, save, a list of the unsaved changes, builds into a directory, shows the state of a [connected device](docs/nfgui.md#device) and compares it with the project, runs [scenarios](docs/nfgui.md#simulation), changes by other programs, [access of an AI client](docs/nfgui.md#ai-client) to the open project, recovery after a crash; see [nfgui](docs/nfgui.md) |
| `nfsim` | Runs scenarios with the native firmware, and checks the recorded signals | `run` of one or more [scenarios](docs/formats/nfscen.md), several at the same time, with reports as text and JSON; Linux only; see [nfsim](docs/nfsim.md) |

## Libraries

| Crate | Purpose | State |
| - | - | - |
| `nfcp` | Host client of the NodeFlight Control Protocol, with a simulated device for tests | Without simulation control; see [nfcp](docs/nfcp.md) |
| `nf-device` | Work with a device for `nfdevice` and the GUI: serial ports, state, deployment and update of the firmware with typed events, comparison of values with a project | See [nf-device](docs/nf-device.md) |
| `nf-dfu` | Client of the USB boot loader in the ROM of STM32 chips, with a simulated boot loader for tests | An update and a restore of the whole flash ran on a NUCLEO-F746ZG; no other chip yet |
| `nf-app` | Open project for `nfutil edit` and `query`, the GUI and the MCP server: [edit commands](docs/commands.md), undo history, [queries](docs/queries.md), access of AI clients; files of a new project for `nfutil import` and `new` | Without background tasks; a program connects a file watcher by itself |
| `nf-record` | Reader and writer of [records](docs/formats/README.md), `.nfrec`, and of their CSV tables | Format version 1 |
| `nf-sim` | Host of the simulation with the native firmware: the sequence from a scenario to its checked limits, with the disk image of a compiled project, sampled stimuli, the process with a time limit, check of build ID and digests, limits on the recorded values | The process needs Unix, tested on Linux |
| `nf-trace` | Samples for a plot, from a live stream or a [record](docs/formats/README.md): storage with a limit, lines reduced to the columns of a drawing, gaps, export of a range | No window; the [plot](docs/nfgui.md#plot) of `nfgui` uses it |
| `nf-mcp` | Tools of `nfmcp`, for a host with an open project of its own as well | Without HTTP transport |
| `nf-diagram` | Diagrams of graphs in the window of the GUI | Draws graphs as `nfutil render` does; turns the actions of the user into edit commands |
| `nf-watch` | Signals when files of an open project may have changed on disk, for the GUI | Tested on Linux |

## Documentation

- [nfbuild](docs/nfbuild.md)
- [nfutil](docs/nfutil.md)
- [nflsp](docs/nflsp.md)
- [nfmcp](docs/nfmcp.md)
- [nfgui](docs/nfgui.md)
- [nfdevice](docs/nfdevice.md)
- [nfsim](docs/nfsim.md)
- [nfcp](docs/nfcp.md)
- [nf-device](docs/nf-device.md)
- [Edit commands](docs/commands.md)
- [Copies of graph items](docs/copies.md)
- [Queries](docs/queries.md)
- [File formats](docs/formats/README.md)
- [Terminology](docs/terminology.md)

## License

GPL-3.0-or-later. See [LICENSE.md](LICENSE.md).
