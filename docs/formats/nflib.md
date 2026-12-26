# Library, `.nflib`

Graphs that several projects share. A library is a directory with exactly one
`.nflib` file; it holds no hardware, variables or catalog. Types, paths and the
canonical form: [Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-library` | file | none | 1 | | Format node |
| `name` | file | name | 1 | | Name of the library, first part of its graph references |
| `version` | file | version | 1 | | Version of the library, 3 numbers |
| `doc` | file | text | 0..1 | | Description |
| `library` | file | name | 0..n | sorted | Library that graphs of this one use |
| `graph` | file | name, path | 0..n | sorted | One graph of the library |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-library` | `version` | int | yes | `1` |
| `library` | `version` | version | yes | Lowest accepted version, 2 or 3 numbers |

Groups of the canonical form: `nodeflight-library`, `name`, `version`, `doc`;
`library`, `graph`.

## Rules

- Every graph file that a graph reference reaches is listed as `graph`. A
  graph file is listed once.
- A graph of the library refers to another graph of it as `"<graph>"`, and to
  a graph of a listed library as `"<library>/<graph>"`.
- A `library` node has no path. The project gives the path; the version rule
  is the one of [`.nfproj`](nfproj.md#rules).

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[path error]: Expected suffix .nfgraph, found <path>` | E | `graph` names another kind of file |
| `[path error]: Duplicate file <path>` | E | Two `graph` nodes name one file |
| `[library error]: Invalid library <name>, names itself` | E | A `library` node has the name of the file's library |
| `[library error]: Expected version <version>, found <version>` | E | The library that the project lists does not satisfy the version |

## Example

`wave.nflib`:

```kdl
// Library of signal generators and filters, used as a git submodule
nodeflight-library version=1
name wave
version "0.1.0"
doc "Signal generators and filters built from the NodeFlight primitives. No hardware blocks."

graph lowpass1 "lowpass1.nfgraph"
graph sine_gen "sine_gen.nfgraph"
```
