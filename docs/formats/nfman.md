# Manifest, `.nfman`

Identifies one netlist: the project, the tool, the firmware build, the digests
that the device reports, the files and the inputs. Only `nfbuild` writes it,
as `main.nfman`. Types, paths and the canonical form:
[Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-manifest` | file | none | 1 | | Format node |
| `project` | file | name | 1 | | `name` of the project |
| `tool` | file | word | 1 | | Compiler, `nfbuild` |
| `catalog` | file | none | 1 | | Firmware build, from `catalog.nfcat` |
| `config-digest` | file | digest | 1 | | See [Digests](#digests) |
| `param-digest` | file | digest | 1 | | See [Digests](#digests) |
| `file` | file | device path | 3..n | file | One netlist file, by its device path |
| `source` | file | path | 1..n | sorted | One input file, by its project path |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-manifest` | `version` | int | yes | `1` |
| `tool` | `version` | version | yes | Version of `nfbuild`, 3 numbers |
| `catalog` | `deployment` | word | yes | `deployment` of the catalog |
| `catalog` | `firmware-commit` | commit | yes | `commit` of the catalog |
| `catalog` | `build-id` | hex | yes | `build-id` of the catalog, 40 digits |
| `file` | `sha256` | hex | yes | SHA-256 of the bytes of the file, 64 digits |
| `source` | `sha256` | hex | yes | SHA-256 of the bytes of the file, 64 digits |

Groups of the canonical form: `nodeflight-manifest`, `project`, `tool`,
`catalog`; `config-digest`, `param-digest`; `file`; `source`.

## Digests

The digests cover a complete load of a device whose `/int` holds the `int/`
files of the catalog and whose output directory holds the netlist files. The
load starts at `/int/boot.nfnet` and follows the `inc` lines. An `int/` file
that no line includes is a `source` and not part of the digests.

- **`config-digest`:** the config digest of `docs/identity.md` in
  `nodeflight-fw`: SHA-256 over the words of every line except comments, in
  the order of loading. Comments of the netlist, annotations included, do not
  change it. When `int/boot.nfnet` does not include `<out>/main.nfnet`, it
  covers the `/int` files alone.
- **`param-digest`:** the parameter digest of `docs/nfcp-specification.md`,
  section 7.6, in `nodeflight-fw`: SHA-256 over name, type and value of every
  `var` line of the same load, sorted by name. It includes the `var` lines of
  `int/boot.nfnet`, and has the values of the netlist. A device reports it
  until a value changes.
- **`file`:** SHA-256 over all bytes of the file as written, comments
  included. The nodes are in the order of loading: `main.nfnet`, `vars.nfnet`,
  the stages. The manifest itself has no node.
- **`source`:** SHA-256 over all bytes of an input file as read.

## Input files

`source` nodes list every file that `nfbuild` reads, each once:

- the `.nfproj` file,
- the files of its `top`, `hardware`, `variables` and `graph` nodes,
- the `.nflib` file of every `library` node and the files of its `graph`
  nodes, whether an instance uses them or not,
- the [files of the catalog](nfcat.md#files-of-a-catalog), other than the
  `.nfsym` files.

The argument is the [project path](common.md#paths): `system.nfgraph`,
`lib/nf-wave/sine_gen.nfgraph`, `../shared/wave.nflib`. With `sha256sum -c` in
the directory of the project file, the nodes check a checkout.

The manifest has no commit of the project, no time stamp, no absolute path and
no host name.

## Comments

`nfbuild` writes three comments: `// Written by nfbuild; do not edit` above
the format node, and the comments above `config-digest` and the first `source`
as in the example. The second one names the `/int` files that `boot.nfnet` and
`defaults.nfnet` reach with `inc` lines, these two included, in the order of
loading; `/int/defaults.nfnet` is left out when the catalog does not have the
file. The third one has the name of the project file.

## Errors

Only the errors of every format, see [Common rules](common.md#diagnostics).

## Example

`main.nfman` of `bench`, for brevity with two of its `source` nodes:

```kdl
// Written by nfbuild; do not edit
nodeflight-manifest version=1
project bench
tool nfbuild version="0.1.0"
catalog deployment=nucleo-f746zg firmware-commit="cc089da8fc613d42230b33336b4f3133f6cc0536" build-id="b1aadf124c835d0e778935d305683970e9231c63"

// Over /int/boot.nfnet, /int/defaults.nfnet and the files below, as the firmware computes it
config-digest "sha256:038da299cbe1f2984aaac6cd17c02e37bfe32982940055f5ff0f859f08b186c5"
param-digest "sha256:a5ec0888ae9ce657b52e37e93d0fdd5286519338a1215389ebd4df0af5dc0fa5"

file "/ext/nf/main.nfnet" sha256="6605c1b7f0bd546425862ac5a298270c9f6eb0f560ddd64166bc08e2dc6c0001"
file "/ext/nf/vars.nfnet" sha256="1d49e88dcc10b9d5af1b2e9d012440f9024f8cc3ca22b3e2f1265a933ee33a87"
file "/ext/nf/bench.nfnet" sha256="6f53ee9e54cf9b6a7bbef0bc22dbf0fd91f4451e09ad588c4ed4e637931c0ad3"

// Every input file, relative to bench.nfproj, sorted by path; no commit, no time stamp.
source "bench.nfhw" sha256="9d8b4c009bf0e9bc0ac065af00d418203346ac625cf85c6396f8a14f48f081d2"
source "bench.nfproj" sha256="f561034142c1d9d0caa229b2021acb1e4986eb6d95a07b4eae1b808d8e3b9543"
```
