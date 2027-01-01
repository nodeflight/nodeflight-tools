# Project, `.nfproj`

What one `nfbuild` run builds: the files it reads and the netlist it writes.
A directory may hold several projects that share files. Types, paths and the
canonical form: [Common rules](common.md).

## Nodes

| Node | Parent | Arguments | Count | Order | Meaning |
| - | - | - | - | - | - |
| `nodeflight-project` | file | none | 1 | | Format node |
| `name` | file | name | 1 | | Name of the project |
| `doc` | file | text | 0..1 | | Description |
| `catalog` | file | path | 1 | | Directory of the [catalog](nfcat.md) |
| `top` | file | path | 1 | | Top graph, a [`.nfgraph`](nfgraph.md) |
| `hardware` | file | path | 0..1 | | Hardware file, a [`.nfhw`](nfhw.md) |
| `variables` | file | path | 0..n | file | One [`.nfvars`](nfvars.md) |
| `library` | file | name | 0..n | sorted | One [library](nflib.md) |
| `graph` | file | name, path | 0..n | sorted | One graph of the project beside the top graph |
| `output` | file | none | 1 | | Netlist to write |
| `stage` | `output` | name | 0..n | file | One stage of the netlist |
| `include` | `stage` | one or more names | 0..1 | sorted arguments | Blocks of the stage |
| `ai` | file | none | 0..1 | | Files that AI clients may change |
| `level` | `ai` | path, keyword `read` or `edit` | 0..n | sorted | Level of one file or directory |
| `lock` | `ai` | path | 0..n | sorted | Accepted content of one file |

| Node | Property | Type | Required | Meaning |
| - | - | - | - | - |
| `nodeflight-project` | `version` | int | yes | `1` |
| `library` | `path` | path | yes | Directory of the library |
| `library` | `version` | version | yes | Lowest accepted version, 2 or 3 numbers |
| `output` | `dir` | device path | yes | Directory on the device |
| `ai` | `default` | keyword `read` or `edit` | yes | Level of every file without a `level` |
| `lock` | `sha256` | hex | yes | SHA-256 of the bytes of the file, 64 digits |

Groups of the canonical form: `nodeflight-project`, `name`, `doc`; `catalog`,
`top`, `hardware`, `variables`; `library`, `graph`; `output`; `ai`.

## Rules

- The project lists every library it uses, including the libraries that its
  libraries need. The name of a `library` node equals the `name` of the
  `.nflib` file.
- A library version satisfies a required version when it is not lower and has
  the same major number; for major number 0, also the same minor number. A
  missing third number of the required version is 0.
- `variables` files apply in the order of the file. The last value of a param
  wins.
- The top graph is not listed as `graph`. A graph file is listed once.

### Stages

- Without `stage` nodes, the netlist has one stage with the name of the
  project, which holds every block.
- With `stage` nodes, the stages load in the order of the file, the most
  critical first. The first stage has no `include`. Every other stage has
  one: it names blocks of the top graph. A block that no `include` names
  belongs to the first stage. An instance of a graph belongs to one stage
  with all its contents.
- A stage name has at most 31 bytes, and is neither `main` nor `vars`, in any
  case. Stage names differ also when case is ignored, since each names a file
  on a FAT file system. There are at most 13 stages, the limit of the `inc` queue of
  the firmware.
- A block reads outputs of its own stage and of earlier ones. It runs in schedules of its
  own stage, which are those whose source is in the stage.

#### Schedules of earlier stages

A schedule runs its blocks with access to the memory of one stage, so a block of a later stage
cannot run in it. A stage that needs the rate of an earlier schedule has a schedule of its own,
which `sch_decim` drives from the earlier one. With `decimation_factor=1`, it runs once after each
run of the earlier schedule.

The argument `schedule_in` of `sch_decim` has the mark
[`any_stage`](descriptions.md#schedules-of-any-stage) in its description. An argument with it can
name a schedule of an earlier stage. A catalog without any mark comes from an older firmware, which
runs each block in a schedule of its own or an earlier stage. With such a catalog, both are valid.

### AI access

- The level of a file regulates changes only: `edit` lets AI clients change the
  file, `read` does not. Without an `ai` node the level is `read` for every file.
- A client that the user gives access to the project reads every input file. What it
  reads goes to the service behind the client. No level keeps a file from it: the only
  way is to give no access to the project.
- The input files of a project are those that
  [the manifest lists](nfman.md#input-files): the `.nfproj` file, the files that
  it names, each library with all its graphs, and the catalog. `level` and
  `lock` name input files only, not a scenario or another file beside them.
- The path of a `level` is an input file, or a directory that contains one. A
  directory covers every file below it. The longest path that covers a file
  gives its level. `..` covers the directory of the `.nfproj` file as well, and
  `../..` covers `..`; both give way to a path further inside, whatever its
  length.
- The user gives access in the tool and not in the project file, as `read` or `edit`.
  The lower of this consent and the level applies to a change. No level lets an AI
  client change the `ai` node.
- `lock` records the content of a file that the user accepted. `nfbuild`
  fails when the SHA-256 of the file differs. Every byte counts, also of a
  comment or a line end, so a checkout that converts line ends breaks the lock.
  [`nfutil lock`](../nfutil.md#lock) adds locks and writes the digests.
- The level of a locked file is `read`, whether it comes from a `level`
  of the file, from one of a directory, or from `default`.
- The `.nfproj` file has a level but no lock, since it cannot contain its own
  digest.
- The path of a `level` or `lock` has the spelling of the
  [project path](common.md#paths) of the file, and compares bytewise. Another
  spelling, such as one in another case, through a symbolic link, or through
  `..` and the name of the directory of the project, is an unknown path and not
  a lock without effect. When the project itself names one file by two such
  paths, they are two input files, each with its own level and lock.

## Output

`nfbuild <project.nfproj> --out <dir>` writes these files. `<out>` is the
`dir` of `output`, the place of the files on the device.

| File | Content |
| - | - |
| `main.nfnet` | `inc` lines: `/int/defaults.nfnet` if the catalog has it, `<out>/vars.nfnet`, then `<out>/<stage>.nfnet` per stage |
| `vars.nfnet` | Stage `vars`: one `var` line per param, sorted by name. Written also without params |
| `<stage>.nfnet` | One stage: `sch`, `per` and `mod` lines |
| `main.nfman` | [Manifest](nfman.md) |

Every netlist is ASCII, ends lines with a line feed, and separates words by
one space. Its first line is

```
# Compiled by nfbuild <version> from <project file>; do not edit
```

where `<project file>` is the file name without directory. The lines after it:

- `main.nfnet`: the `inc` lines, without blank lines.
- `vars.nfnet`: with at least one `variables` node, `# Values from <files>,
  else the default of the declaration`, where `<files>` holds the paths of the
  `variables` nodes joined by a comma and a space. Then a blank line,
  `begin vars <format>`, the `var` lines, `end vars`.
- `<stage>.nfnet`: for each earlier stage whose schedules the stage uses, `#
  Uses the schedule <name> of stage <stage>`, or `schedules` and the names
  joined as `a and b` or `a, b and c`, in the order of the top graph. Then,
  each after a blank line and left out when empty:
  1. `begin <stage> <format>`
  2. the `sch` lines, in the order of the top graph
  3. the `per` lines, sorted by tag
  4. the `mod` lines of blocks that no schedule runs, sorted by name, without those of 6
  5. per schedule, `# Schedule <name>, <rate> Hz, in execution order` or,
     with an unknown rate, `# Schedule <name>, in execution order`; a blank
     line; the `mod` lines of its blocks in execution order
  6. `# Blocks without schedule, after those that they name`; a blank line; the `mod` lines
     of blocks that no schedule runs and that [name another block](nfgraph.md#arguments),
     sorted by name
  7. `end <stage>`

`<format>` is the `format` of the catalog. A `sch` line is in the stage of the
source of the schedule, a `per` line in the stage of the block that uses it.
[Compiled lines](nfgraph.md#compiled-lines) gives the lines, the order of the
schedules, the execution order, the rates and the annotations.

A `float` word of a netlist is the shortest decimal that rounds to the
binary32 value, without exponent, and without fraction when it is an integer:
`10`, `0.8`, `1000000`. A string word that is empty or contains a space is in
double quotes.

## Errors

| Error | Severity | Condition |
| - | - | - |
| `[path error]: Expected suffix <suffix>, found <path>` | E | `top`, `graph`, `hardware` or `variables` names another kind of file |
| `[path error]: Duplicate file <path>` | E | Two `variables` nodes, or two of `top` and `graph`, name one file |
| `[library error]: Expected one .nflib file in <path>, found <n>` | E | The directory is no library |
| `[library error]: Expected library <name>, found <name>` | E | The name differs from the `.nflib` file |
| `[library error]: Expected version <version>, found <version>` | E | The library does not satisfy the version |
| `[library error]: Missing library <name>, used by <library>` | E | A library needs one that the project does not list; at the format node of the project |
| `[stage error]: Invalid stage name <name>` | E | Longer than 31 bytes, `main` or `vars`; also for the name of a project without `stage` nodes |
| `[stage error]: Duplicate stage <name>` | E | Only case differs, or a stage of the `/int` files that the load reaches has the name; at `catalog` for `vars`. Two equal names are a `[name error]` |
| `[stage error]: Expected at most 13 stages, found <n>` | E | Too many stages; at the 14th |
| `[stage error]: Invalid include in first stage` | E | The first stage has an `include` |
| `[stage error]: Missing include in stage <name>` | E | A later stage has none |
| `[stage error]: Unknown block <name>` | E | `include` names no block of the top graph |
| `[stage error]: Duplicate block <name>` | E | Two `include` nodes, or one twice, name the block |
| `[stage error]: Invalid read of <reference> in stage <stage>, defined in later stage <stage>` | E | An input reads an output of a later stage; at the `input` of the top graph that the wire passes first, with its `from` as `<reference>` |
| `[stage error]: Invalid use of block <name> in stage <stage>, defined in later stage <stage>` | E | An argument [names a block](nfgraph.md#arguments) of another stage, or of an `earlier stage`; at the property of `arg` |
| `[stage error]: Invalid use of schedule <name> in stage <stage>, defined in later stage <stage>` | E | A block, or one in the instance, is run by it or uses it; at the property of `arg` in the top graph |
| `[stage error]: Invalid use of schedule <name> in stage <stage>, defined in earlier stage <stage>` | E | The same for an argument without the mark `any_stage`, when the catalog [has marks](#schedules-of-earlier-stages) |
| `[output error]: Missing file <path>, included by <path>` | E | An `inc` line of an `/int` file of the load names a file that is neither in the catalog nor in the output; at the path in that line. Both are device paths |
| `[output error]: Invalid line of <item>, expected at most 509 bytes and 32 words` | E | The line of a block, param, peripheral, schedule, stage or `inc` path exceeds a limit of the loader; at the node of the item, for a path at `dir` |
| `[output warning]: Missing inc <path> in int/boot.nfnet` | W | The boot file does not load `<out>/main.nfnet`, directly or not; at `dir`. Not reported with a `Missing file` error |
| `[internal error]: Invalid netlist, <finding>` | E | The loader would reject the output, a fault of the compiler; at the format node |
| `[ai error]: Unknown path <path>` | E | A `level` or `lock` names no input file, and `level` no directory of one; at the path |
| `[ai error]: Invalid lock of <path>, level edit` | E | The level of a locked file is `edit`, also from a directory or `default`; at the path of the `lock` |
| `[ai error]: Invalid lock of <path>, project file` | E | The `lock` names the `.nfproj` file; at the path |
| `[ai error]: Changed file <path>, differs from lock` | E | The SHA-256 of the bytes of the file differs; at the path of the `lock` |

## Example

`servo-wave.nfproj`:

```kdl
// NUCLEO-F722ZE test bed: the sine generator of the library wave on servo 1, the accelerometer on servo 2
nodeflight-project version=1
name servo_wave
doc "Servo 1 follows a 1 Hz sine from the library wave, servo 2 the z acceleration of the MPU-6500."

catalog "catalog"
top "system.nfgraph"
hardware "servo-wave.nfhw"
variables "variables.nfvars"

library wave path="lib/nf-wave" version="0.1"

// Stages in the order of their criticality: sensors starts first and keeps running
// when wave fails to load. A top-level block not named here belongs to the first stage.
output dir="/ext/nf" {
    stage sensors
    stage wave {
        include decim gen servo_1
    }
}
```
