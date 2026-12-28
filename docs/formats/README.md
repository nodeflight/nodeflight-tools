# File formats

Terms: [Terminology](../terminology.md). Rules that hold for every format:
[Common rules](common.md).

| Suffix | Format node | Content | Specification |
| - | - | - | - |
| `.nfproj` | `nodeflight-project` | Project: catalog, top graph, hardware, variables, libraries, output | [nfproj.md](nfproj.md) |
| `.nflib` | `nodeflight-library` | Library: name, version, graphs | [nflib.md](nflib.md) |
| `.nfgraph` | `nodeflight-graph` | Graph: interface, blocks, wires, labels, layout | [nfgraph.md](nfgraph.md) |
| `.nfhw` | `nodeflight-hw` | Hardware: peripheral instances, pins and DMA | [nfhw.md](nfhw.md) |
| `.nfvars` | `nodeflight-vars` | Variables: values of params | [nfvars.md](nfvars.md) |
| `.nfman` | `nodeflight-manifest` | Manifest: digests and input files of a build | [nfman.md](nfman.md) |
| `.nfcat` | `nodeflight-catalog` | Catalog index: deployment, target, firmware build | [nfcat.md](nfcat.md) |
| `.nfscen` | `nodeflight-scenario` | Scenario: inputs, recorded signals and limits of a simulation | [nfscen.md](nfscen.md) |

The repository `nodeflight-fw` defines the other formats:

| Suffix | Format node | Content | Document in `nodeflight-fw` |
| - | - | - | - |
| `.nfmod` | `nodeflight-modules` | Module descriptions | `docs/module_description_format.md` |
| `.nfsym` | `nodeflight-symbols` | Symbols of modules | `docs/symbol_format.md` |
| `.nfunits` | `nodeflight-units` | Quantities and unit symbols | `docs/module_description_format.md` |
| `.nfperiph` | `nodeflight-peripherals` | Peripheral types | `docs/peripheral_descriptions.md` |
| `.nfchip` | `nodeflight-hardware` | Chip family | `docs/hardware_descriptions.md` |
| `.nfboard` | `nodeflight-board` | Board metadata | `docs/board_metadata.md` |
| `.nfnet` | none, not KDL | Netlist | `docs/configuration.md` |
| `.nfrec` | none, not KDL | Record: samples of a schedule, binary | `docs/record_format.md` |

The errors that the tools report in the KDL files of this table are in
[Descriptions](descriptions.md), and for `.nfsym` in [Symbols](nfsym.md).
`nfutil record` reads and writes
[records](../nfutil.md#record).

The layout of the netlists that `nfbuild` writes is in
[Output](nfproj.md#output) and [Compiled lines](nfgraph.md#compiled-lines).
