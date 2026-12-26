# Catalog index, `.nfcat`

Identifies the firmware build that a catalog comes from. A catalog is a
directory with the file `catalog.nfcat` and copies of files of that build. The
firmware build writes it; `nfutil catalog import` copies it into a project.
Types, paths and the canonical form: [Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-catalog` | file | none | 1 | | Format node |
| `deployment` | file | word | 1 | | Deployment of the firmware: `nucleo-f746zg` |
| `target` | file | word | 1 | | Target of the deployment: `stm32f746xg` |
| `format` | file | version | 1 | | Version of the netlist format, 2 numbers, for `begin` lines |
| `firmware` | file | none | 1 | | Firmware build |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-catalog` | `version` | int | yes | `1` |
| `firmware` | `commit` | commit | yes | Commit of `nodeflight-fw`, as the firmware reports it |
| `firmware` | `build-id` | hex | yes | Build ID of the firmware image, 40 digits |

All nodes form one group of the canonical form.

## Files of a catalog

| Path | Count | Content |
| - | - | - |
| `catalog.nfcat` | 1 | This format |
| `board.nfboard` | 0..1 | Board metadata |
| `int/boot.nfnet` | 1 | Boot file of the device |
| `int/defaults.nfnet` | 0..1 | Default `per` lines of the board |
| `int/*.nfnet` | 0..n | Further netlists of `/int`, beside `boot.nfnet` and `defaults.nfnet` |
| `units.nfunits` | 1 | Quantities |
| `modules/*.nfmod` | 1..n | Descriptions of the modules in the firmware |
| `hw/*.nfperiph` | 0..n | Peripheral types of the target |
| `hw/*.nfchip` | 1 | Chip family of the target, with the chip `<target>` |

`nfbuild` reads every file of the table and no other file of the directory.
File names follow the rule for a component of a [path](common.md#paths). The
formats of the files, `catalog.nfcat` apart, are those of `nodeflight-fw`.

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[catalog error]: Missing file <path>` | E | A file with the count `1` or `1..n` is missing; at the `catalog` node of the project, or at `1:1` of `catalog.nfcat` without a project. `<path>` is as in the table of files |
| `[catalog error]: Expected one .nfchip file, found <n>` | E | More than one file in `hw/`; at the place of a missing file |
| `[catalog error]: Expected target <target>, found <target>` | E | The `target` of `board.nfboard` differs from the one of `catalog.nfcat` |
| `[catalog error]: Unknown chip <target>` | E | The `.nfchip` file does not have the target |
| `[catalog error]: Duplicate module <module>, also <path>` | E | Two `.nfmod` files describe the module |
| `[catalog error]: Duplicate peripheral <type>, also <path>` | E | Two `.nfperiph` files describe the type |

Errors in the copies of firmware files have the position in the copy; see
[Descriptions](descriptions.md#errors), and
[Netlists](common.md#netlists) for the `int/` files.

## Example

`catalog.nfcat`:

```kdl
// Written by nfutil catalog import from nodeflight-fw out/nucleo-f746zg/catalog, do not edit
nodeflight-catalog version=1
deployment nucleo-f746zg
target stm32f746xg
format "0.1"
firmware commit="e059299000000000000000000000000000000000" build-id="5d0c9a1f3be8e2e6a0f4d1c27b8a90e3f1c4b2d7"
```
