# nfutil

Tools for netlists, `.nfnet`, and for the [project files](formats/README.md).
The commands need no device. `edit`, `fmt`, `import`, `new`, `catalog import`,
`lock`, `record from-csv`, `record to-csv` and `render --out` write files.

```sh
nfutil check <file.nfnet>... [--map <device directory>=<directory>]... [--catalog <path>]... [--target <target>] [--format text|json]
nfutil check <project file>... [--format text|json]
nfutil fmt [--check] <file or directory>...
nfutil diff [--layout] <old> <new>
nfutil digest [--stream | --params] [--outcome] [--map <device directory>=<directory>]... <file.nfnet>
nfutil import <file.nfnet> --catalog <catalog directory> --out <directory> [--name <project>] [--map <device directory>=<directory>]...
nfutil new --name <project> --catalog <catalog directory> --out <directory>
nfutil catalog import <source> <catalog directory>
nfutil edit [--dry-run] <project file> <commands.json>
nfutil lock [--dry-run] [--add <path>]... <project file> [<path>... | --all]
nfutil query <project file> <subject>
nfutil record info <record>
nfutil record to-csv <record> [<table.csv>]
nfutil record from-csv [--type <channel>=float|bool|int]... [--schedule <name>] [--period <seconds>] [--decimation <runs>] <table.csv> <record>
nfutil render <project file> [--graph <reference>] [--out <file.svg>]
nfutil render <file.nfgraph> [--catalog <catalog directory>] [--out <file.svg>]
```

`-` as a file names stdin, for `check`, `digest` and `import` a netlist, for
`render` a graph, for `edit` the commands, for `record` the input.
`nfutil --help` and `nfutil <command> --help` print the arguments.

## Included files

A netlist names other files by their path on the device: `inc
/ext/nf/main.nfnet`. `--map /ext=card/ext` serves the top directory `/ext` of
the device from the local directory `card/ext`, so `/ext/nf/main.nfnet` is
`card/ext/nf/main.nfnet`. The option is repeated for further directories; the
last one for a directory counts. A local directory that does not exist is an
error with the exit code 2.

Files load in the order of the device: first in, first out, each after the
file that includes it. Names of files are compared as the local file system
does, while the FAT file system of a device ignores case.

## check

The suffix of a file selects the checks. One command may name files of
several kinds.

| Suffix | Checks |
| - | - |
| `.nfnet` | [Netlists](#netlists) |
| `.nfproj` | [Projects](#projects) |
| `.nfscen` | [Scenarios](#scenarios) |
| `.nflib`, `.nfgraph`, `.nfhw`, `.nfvars`, `.nfman`, `.nfcat` | [Single project files](#single-project-files) |
| `.nfsym` | Rules of [symbols](formats/nfsym.md#errors), without the modules that use them |

The other description files of `nodeflight-fw` are an error, `Unsupported suffix`:
`--catalog` reads them.

### Netlists

Checks each file as the start file of a load of its own, together with the
files that it includes. The checks are those of the configuration loader of
`nodeflight-fw`: line length and number of words, instructions and their
number of arguments, stages, names, versions, numbers, types and ranges of
`var` lines, priorities, duplicates, and the `inc` queue. Checks of modules
and peripherals need a [catalog](#catalog-of-a-netlist).

An included file that is missing from a mapped directory is an error. A file of
a directory without `--map`, `/int` included, is left out, and the check goes
on with the next file.

With a catalog, every `mod` line of a module with a
[`warning`](formats/descriptions.md#class-and-warning) gives the warning
`[module warning]: <instance> uses <module>: <warning>`. An `arming` input takes the
output of an `arming` only: `[link error]: Bad type <link>, need arming_gate` for a
`bool`. An `arming` on a `bool` input ends with `need arming_to_bool`. A
[vector](formats/descriptions.md#vectors) goes to an input of the same size only. The
schedules of its two ends are not checked in a netlist, only in a project and by
[`import`](#import).

```console
$ nfutil check boot.nfnet --map /ext=card/ext
card/ext/nf/main.nfnet:4:13: error: [config error]: Bad float 1e3
```

### Projects

Compiles the project as [`nfbuild`](nfbuild.md) does, and writes nothing.
`--map`, `--catalog` and `--target` do not apply. The paths in the diagnostics
are relative to the directory of the project file.

```console
$ nfutil check bench/bench.nfproj
system.nfgraph:36:5: info: [heartbeat info]: filt.in on slow reads lp.out on fast, slow stops with fast
system.nfgraph:36:5: info: [rate info]: filt.in reads lp.out at 100 Hz from 1000 Hz
system.nfgraph:69:5: info: [rate info]: lp_err.pos reads gen.out at 1000 Hz from 100 Hz
system.nfgraph:70:5: info: [feedback info]: lp_err.neg reads lp.out of the previous run
```

The checks are the errors, warnings and infos of the
[formats](formats/README.md), within the [limits](nfbuild.md#limits) of the
compiler. A project without errors compiles.

### Scenarios

Reads the [scenario](formats/nfscen.md), its project with the libraries and
graphs, and its catalog. The names of graphs, blocks, signals, schedules and
params have to exist, and so do the records to play back; every input needs a
stimulus. `--map`, `--catalog` and `--target` do not apply. The paths in the
diagnostics are relative to the directory of the scenario.

```console
$ nfutil check loop.nfscen
loop.nfscen:2:1: error: [scenario error]: Missing stimulus setpoint
```

The check compiles nothing: rates, quantities and arguments of the blocks are
not checked, and neither is the content of a record.

### Single project files

Checks one file without the files that it names: the errors of every format,
and these rules.

| Suffix | Rules |
| - | - |
| `.nflib` | Suffixes of the graphs, files listed twice, a library that names itself |
| `.nfgraph` | Ranges and defaults of params; blocks and inports of wires, params, and schedules of instances that the graph does not have |

A `.nfproj` file gets the rules on suffixes, files listed twice, names, number
and `include` nodes of stages, and locks of files with the level `edit`, in
addition to those of its project.

### Catalog of a netlist

`--catalog` names descriptions of the firmware that runs the netlist:

| `<path>` | Meaning |
| - | - |
| Directory with the file `catalog.nfcat`, or that file | Exported [catalog](formats/nfcat.md), with its own target. The only `--catalog`, without `--target` |
| Other directory | Every `.nfmod`, `.nfunits`, `.nfperiph` and `.nfchip` file in it and its subdirectories. Links to directories are not followed |
| Other file | Description file of one of these suffixes |

The option is repeated for further files and directories; a file counts once.
`--target` selects the chip of the `.nfchip` files:

```sh
nfutil check --catalog nodeflight-fw/src --target stm32f722xe boot.nfnet
```

A source tree can have the chips of several families, each with peripheral types of its own.
A chip file uses the types of the deepest directory that contains it and them. Types that are
nearer to another chip file belong to the family of that one, and are unknown to the first.
Two types with one name at the same depth are an error.

Give the directory `src` of `nodeflight-fw`, not the repository: the build
directory holds copies of the files, whose modules would be duplicates.

| Check | Needs |
| - | - |
| `mod`: module type, number of arguments with those of a [list](formats/descriptions.md#lists-of-inputs), constants with type and range, `-` for optional arguments only, schedules, sources of schedules, schedules that follow each other in a circle, peripheral tags, names of instances, links to parameters | Module descriptions |
| `end`: links between instances, and schedules of the stage that no module drives | Module descriptions |
| `per`: peripheral, number of resources, resource per slot | Peripherals of a target |
| `mod`: type of the peripheral, instance and resources that another argument uses | Module descriptions, peripherals of a target |
| `mod`: rate and mode of a timer, and edge interrupts, that [another peripheral has](formats/nfhw.md#shared-hardware). `<block>` is the name of the instance, or the tag for `-` | Module descriptions, peripherals of a target |
| `begin`: version that the firmware accepts | `catalog.nfcat` |

A check without its data is left out without a message. Errors that a driver
or a module finds when it starts are not checked, such as a combination of
resources that the driver rejects. After a file that is left out or cannot be
read, a name that no line defines is not an error, since that file may define
it.

Errors of the catalog are in [Descriptions](formats/descriptions.md#errors)
and [nfcat](formats/nfcat.md#errors). With one of them, the netlists get the
checks without a catalog only. The [warnings of symbols](formats/nfsym.md#symbols-of-a-catalog)
of an exported catalog are printed and do not change the exit code.

### Output

Form, order and positions of the diagnostics are in
[Common rules](formats/common.md#diagnostics). The path of an included file is
its local path.

`--format json` prints one JSON array on stdout in place of the text on stderr;
it is empty without diagnostics. Each element is an object:

| Key | Value |
| - | - |
| `path` | Path of the file |
| `line`, `column` | Position, counted from 1 |
| `severity` | `error`, `warning` or `info` |
| `code` | Error code without brackets, such as `config error` |
| `headline` | Text after the code |

## fmt

Rewrites KDL files in place, in the
[canonical form](formats/common.md#canonical-form). Files in the formats of
`nodeflight-fw` take the layout-only form of the
[last section](formats/common.md#formats-of-nodeflight-fw).

```sh
nfutil fmt .
nfutil fmt --check .
nfutil fmt - < system.nfgraph
```

- A directory is searched with its subdirectories for the suffixes of the
  [index](formats/README.md). Hidden subdirectories, whose names start with a
  dot, and symbolic links are left out.
- A [catalog](formats/nfcat.md), a directory with the file `catalog.nfcat`, is
  left out, also when the command line names it: its files are copies of those
  of a firmware build. Naming a file in it formats the file.
- Netlists are not KDL, and only `nfbuild` writes manifests. A search leaves
  out `.nfnet` and `.nfman` files; naming one is an error.
- `-` reads stdin and writes stdout. The format node gives the format.
- `--check` writes nothing, and reports each file that is not in its canonical
  form at the first line that differs.

A file with an error of its text, its format node or its nodes stays as it is,
and the command goes on with the next file. For the layout-only form, the
nodes after the format node are not checked. The rules across nodes do not
matter: a file that breaks them is formatted.

The new content replaces the file in one step, through a temporary file in the
same directory. The file keeps its permissions, and a symbolic link on the
command line stays a link. A file that is in canonical form is not written.

## diff

Prints the difference in meaning of two versions of a file, one change per
line. Without a difference, it prints nothing.

```console
$ nfutil diff old/lowpass1.nfgraph new/lowpass1.nfgraph
interface param gain default: 10.0 -> 12.5
interface param gain range: 0.0 to 500.0 -> 0.0 to 200.0
interface inport ref: added quantity x
block err: renamed to diff
int.in: rate.out -> lim.out
block lim: added clamp_f(max=1.0, min=-1.0, schedule=loop, in=rate.out)
layout: also changed
```

The suffix selects the format, one for both files: `.nfgraph`, `.nfvars`,
`.nfhw`, `.nflib`, `.nfproj`, `.nfman` or `.nfnet`. Every other suffix is an
error; `catalog import` reports the modules that differ between two catalogs.

### Lines

A line is `<item>: <change>`:

| Change | Meaning |
| - | - |
| `added <new>` | Only the new version has the item |
| `removed <old>` | Only the old version has the item |
| `<old> -> <new>` | Both versions have it, with other values |
| `added`, `removed`, `changed` | As above, without the content: documentation, digests, or an item without a value |
| `renamed to <name>` | See [Renamed blocks](#renamed-blocks) |

An item that is added or removed gives one line with its values, without its
documentation and layout.

| Item | Example |
| - | - |
| Documentation | `doc: changed`, `block gen doc: added`, `label armed doc: changed` |
| Schedule | `schedule fast priority: 4 -> 5` |
| Param | `param gain default: 10.0 -> 12.5`; also `type`, `quantity`, `unit`, `range` |
| Inport, outport | `inport in quantity: x -> length`, `outport out: int.out -> lim.out`, `outport out from: removed int.out` |
| Block | `block gen module: add_f -> sub_f`, `block gen: add_f -> graph wave/sine_gen` |
| Argument of a block | `block filt arg every: 10 -> 20` |
| Param of an instance | `block lp param gain: added @lp_gain` |
| Input of a block | `lp_err.pos: gen.out -> ref.out`, `lp_rate.b: @lp_gain -> lim.out`, `lp_err.pos: gen.out -> no source` |
| Variable | `value lp/gain: 10.0 -> 12.5` |
| Peripheral | `peripheral uart instance: uart3 -> uart4`, `peripheral uart slot pin_tx: pin_d08 -> pin_c10` |
| Library file | `version: 0.1.0 -> 0.2.0`, `library math version: 1.0 -> 1.1`, `graph pi path: pi.nfgraph -> sub/pi.nfgraph` |
| Project file | `top path: a.nfgraph -> b.nfgraph`, `library wave required: 0.1 -> 0.2`, `stage wave block gen: added` |
| Order | `stages: sensors, wave -> wave, sensors`, `variables paths: a.nfvars, b.nfvars -> b.nfvars, a.nfvars` |
| AI access | `ai default: edit -> read`, `ai level system.nfgraph: added edit`, `ai lock system.nfgraph: changed` |
| Manifest | `catalog deployment: nucleo-f722ze -> nucleo-f746zg`, `source bench.nfhw: changed` |
| Line of a netlist | `line: removed mod dt print_f fast tf_us.out 1000` |

- `@<name>` is a param of the graph, as in a netlist. A block is written as
  `<module>(<argument>=<value>, param <param>=@<param>, <input>=<source>)`.
- `interface` marks a change that affects the graphs that instantiate this
  one: a schedule port, param, inport or outport that is added, removed or
  declared in another way. A graph with a `priority` at a schedule, in either
  version, is a top graph and has no marker.
- The lines are sorted by kind, for a graph in the order of the table, then by
  name. The lines of a block, its arguments and its inputs are together, for a
  renamed block at its new name.

### What counts

- The order of nodes and properties, comments and formatting do not count,
  except for the order of `variables` and `stage` nodes, which has a meaning.
  The order of the schedules of a top graph changes only the order of the
  lines of the netlist, and is not reported.
- Numbers are equal when they give the same value: `10`, `10.0` and `1e1`.
  `0.0` and `-0.0` differ. Quantities are equal when they mean the same:
  `x*time/time` and `x`.
- A default that is written out equals one that is left out: `pin_none`, the
  third number of a required version, the level `read` without an `ai` node.
- A wire through a [label](formats/nfgraph.md#labels) counts as the direct wire from the
  source of the label, and a line of the meaning names that source. The labels
  themselves are layout, apart from their documentation. A direct wire in place of a
  label changes the layout alone. Another source of a label changes the inputs and
  outports that read it.
- The layout is `at`, `size`, `orient`, `side`, `via`, `show`, `note`, `label` and
  `tag`. One line reports it: `layout: also changed`, or `layout: only layout changed`
  when nothing else differs. `--layout` lists the changes in its place:

  ```
  layout block gen at: 340 60 -> 340 70
  layout block gen show: added freq, ampl
  layout block gen output out side: right -> top
  layout lp_err.neg side: left -> bottom
  layout lp_err.neg via: 740 90, 740 150 -> 740 90
  layout note "Low-pass": added 460 260
  ```

  | Item | Example |
  | - | - |
  | Label | `label armed: added gate.out`, `label armed: removed gate.out`, without a source `label armed: added` |
  | Name of a label | `label armed: renamed to ready` |
  | Source of a label, and the wire to it | `label armed from: gate.out -> safe.out`, `label armed via: 300 90 -> 300 120` |
  | Place of a label | `label armed at: 300 100 -> 300 120`, `label armed orient: right -> left` |
  | Tag | `label armed tag front: added`, `label armed tag rear at: 600 400 -> 600 440` |
  | Input or outport that reads a label in a version | `motor_1.armed from: gate.out -> armed.front`, `outport out from: armed.front -> ready.front` |

- Netlists are compared line by line, by their words, without comments and
  blank lines. The order counts, since it is the order of execution: a line
  that moved is removed and added. Numbers are compared as they are written.
  The changes are in the order of the lines.

### Renamed blocks

A name that both versions have is the same block, so two blocks that swap
their names change both. A block that only the old version has is reported as
renamed to one that only the new version has when all of these hold:

- Module or graph, arguments and params of the two are equal.
- Their inputs read the same sources, apart from the names of blocks that are
  renamed as well.
- Every input and outport of both versions that reads one of the two reads the
  other.
- No other block fits either of them.

Otherwise the block is removed and added. The inputs that read a renamed block
give no line. Documentation and layout of the block may differ, and are
reported.

A label is reported as renamed under the same conditions: the source is the same, and
every input and outport of both versions that reads a tag of one of the two reads the
tag of that name of the other. Its readers then give no line.

### Projects

Two `.nfproj` files are compared, then the files that both name in the same
role. The lines of such a file start with its role:

```
name: bench -> bench_2
top: block gen module: add_f -> sub_f
hardware: peripheral bench_tim instance: tim4_ch1 -> tim3_ch1
variables: value lp_gain: 10.0 -> 12.5
graph pi: interface param kp default: 1.0 -> 2.0
library wave: version: 0.1.0 -> 0.1.1
library wave graph lowpass1: interface param gain range: 0.0 to 500.0 -> 0.0 to 200.0
```

- `variables` are the values that apply after all files, not those of each
  file.
- Graphs and libraries are paired by name. A file that only one project names
  gives the line of the project file alone.
- The content of the catalog is not compared.
- A file that cannot be read is left out, with an info on stderr that does not
  change the exit code:
  `[diff info]: Cannot read <path>, <path>: not compared`. With `git difftool`
  this holds for the files of a project in an earlier commit, since git passes
  the project file alone; compare two checkouts to include them.

### git

```sh
git difftool -y -x 'nfutil diff' HEAD~1 -- system.nfgraph
git difftool -y -x 'echo "# $BASE"; nfutil diff' main -- '*.nfgraph' '*.nfvars' '*.nfhw'
```

The second command writes the path of each file above its changes. `nfutil`
does not run git. `/dev/null`, which git passes for a file that is added or
removed, is a version without content; its format is that of the other file.
Two times `/dev/null` is no difference. `--dir-diff` is not supported, since it
passes directories.

### Errors and exit codes

| Exit code | Meaning |
| - | - |
| 0 | Same meaning, also when the layout differs |
| 1 | Different meaning; a documentation text counts |
| 2 | An error; stdout is empty |

A file with an error of its text or its nodes, or of a single line of a
netlist, gives the [diagnostics](formats/common.md#diagnostics) on stderr. The
rules across nodes and lines do not matter, so that a version that `check`
rejects can be compared with its correction. Files of two formats are a usage
error.

## digest

Loads the configuration that starts at the file, and prints the config digest
of `docs/identity.md` in `nodeflight-fw`: the SHA-256 that a device reports
after the same load. The directory of the file serves `/int`, unless `--map`
maps it; for stdin, `/int` has no files.

```sh
nfutil digest --map /ext=card/ext deployments/nucleo-f722ze/boot.nfnet
```

| Option | Effect |
| - | - |
| `--stream` | Prints the canonical stream, the input of the digest, in its place |
| `--params` | Prints the parameter digest in its place: SHA-256 over the `var` lines, as `docs/nfcp-specification.md` in `nodeflight-fw` defines it in section 7.6 |
| `--outcome` | Prints the outcome of the load in a further line |

A device without the card stops at the first file of `/ext`. The digest then
covers the lines up to there, and the outcome names the file:

```
load: stopped outside a stage at /ext/nf/main.nfnet, line 0
```

The load stops in this way at a file of `/ext` without `--map`, and at a
missing file of every mapped directory except `/int`. A missing file of `/int`,
and a file of another directory without `--map`, is an error. The outcome of
every other load is `load: complete`.

A configuration with an error that `nfutil check` reports has no digest: the
command prints the diagnostics and exits with 1.

## import

Creates a project from the netlist of a card. The directory `--out` is missing
or empty; its parent directory exists.

```sh
nfutil import card/ext/nf/main.nfnet --map /ext=card/ext --catalog out/nucleo-f746zg/catalog --out bench
```

| File | Content |
| - | - |
| `<project>.nfproj` | Project with one stage, the version of the stage, and the output directory `/ext/nf` |
| `system.nfgraph` | Schedules, params, and one block per `mod` line, with a computed layout |
| `<project>.nfhw` | Peripherals |
| `variables.nfvars` | No values |
| `catalog/` | Copy of `--catalog`, byte for byte |

The files are in canonical form. After an error, except for
[quantities](#quantities), nothing is written.

### Input

The netlist gets the checks of `nfutil check` with the catalog. The catalog has
the files of `/int`, so `--map /int` is a usage error. Unlike in `check`, an
included file that is missing or not mapped is an error.

- The files of `/int` are not imported. `inc /int/defaults.nfnet` is the only
  include of `/int`. Its peripheral tags stay references to the board; a tag of
  the board is known only when the imported netlist includes that file, as
  `main.nfnet` of a card does. Other things that it defines cannot be used.
- At most one stage has `sch` and `mod` lines, so the output of a project with
  several stages with blocks is refused. The `var` and `per` lines of the other
  stages are joined with it.
- Comments are dropped, also `#@` annotations.

### Names

The project has the name of `--name`, else of the stage with blocks, else of
the file. The name is also that of the stage: an identifier of at most 31
bytes, other than `main` and `vars`.

- A name that is not an identifier, or that is taken, is rewritten: each other
  character becomes `_`, and `_2`, `_3` and so on are appended until the name is
  free. An info reports each change. Valid names have precedence, and a
  rewritten name is none that `/int` defines.
- The names of the project are flat. The hierarchical names in the output of a
  project with instances, such as `gen/amp`, become `gen_amp`, or `gen_amp_2`
  where the netlist has a `gen_amp` of the same kind. The import does not
  restore the graphs: the blocks of all instances are in `system.nfgraph`.
- An instance without a name, `-`, gets the name `<schedule>_src` when it drives
  a schedule, else the name of its module, with a number where that is taken.
  These names are not reported.
- The inputs of a [list](formats/descriptions.md#lists-of-inputs) get the names `a`, `b`
  and so on in the order of their words.
- A peripheral tag that is defined again gives a second peripheral. A definition
  that no block uses before the next one is dropped.

### Quantities

A netlist has no quantities and no units. The value of a `var` line becomes the
`default` of the param, and its quantity follows from the inputs that read it. A
quantity that they leave open is `"1"`. The params get no `unit`.

Wires can connect different quantities, which the firmware accepts and the
compiler does not. The project is then written, the errors of the compiler are
printed with the paths of the new files, and the exit code is 1. The project
compiles once the quantities are corrected.

Other errors of the compiler, such as a param with the name of a `var` line of
`/int/boot.nfnet`, write nothing. Their paths are those that the files would
have.

### Execution order

The compiler orders the blocks by their wires, a netlist by its lines. Where
that changes the function, a warning at the `mod` line reports it:

- per input that reads the value of the same run in one of the two and of the
  previous run in the other. This takes schedules that `sch_decim` triggers, and
  their priorities, into account;
- per block without a schedule that starts before another one in place of after
  it. Some modules depend on the order, such as those that number USB ports.

Warnings and infos do not change the exit code. The import does not print the
warnings of the compiler; `nfutil check` on the project does. It prints the
[module warnings](#netlists) of the netlist.

### Messages

| Error | Severity | Condition |
| - | - | - |
| `[stage error]: Unsupported stage <stage>, blocks also in <stage>` | error | Several stages with `sch` or `mod` lines |
| `[import error]: Unsupported inc <path>` | error | File of `/int` other than `defaults.nfnet` |
| `[import error]: Unsupported use of <word>, defined in /int` | error | Not a peripheral tag |
| `[import error]: Unsupported name <name> of catalog` | error | Name that project files cannot hold |
| `[io error]: Cannot read <path>` | error | Missing or unmapped file |
| `[order warning]: <input> reads <output> of the same run, previous run in netlist` | warning | Also the reverse |
| `[order warning]: <block> starts after <block>, before it in netlist` | warning | Blocks without a schedule |
| `[name info]: Renamed <kind> <name> to <name>` | info | Changed name |
| `[import info]: Dropped peripheral <tag>, replaced before use` | info | Tag defined again |

## new

Creates a project without blocks.

```sh
nfutil new --name bench --catalog out/nucleo-f746zg/catalog --out bench
```

The directory gets the files of [`import`](#import) for an empty netlist: the
project file, a top graph, a hardware file and a variables file without content,
and a copy of the catalog. `--name` has the rules of [`import`](#names). `--out`
is missing or empty; a directory with files is an error and stays as it is.

The catalog gets the checks of [`catalog import`](#catalog-import), and the
project those of the compiler. A catalog without errors can still conflict with
the project, which is an error with the exit code 1:

- `[stage error]: Duplicate stage <project>`: a netlist of `/int` defines a stage
  with the name of the project.
- `[output error]: Missing file <path>, included by <path>`: a netlist of `/int`
  includes a file that neither the catalog nor the output of the project has.

After an error, nothing is written. The paths of errors of the project are those
that the files would have. The command prints no warnings; `nfutil check` on the
project does.

## catalog import

Copies the [catalog](formats/nfcat.md) of a firmware build into a project.

```sh
nfutil catalog import out/nucleo-f746zg/catalog bench/catalog
```

- The source gets all checks of a catalog, those of its `/int` netlists
  included. A netlist that neither `boot.nfnet` nor `defaults.nfnet` includes,
  directly or not, is copied without a check of its lines. The `/int` directory
  of a device has no `catalog.nfcat` and is an error.
- The target is missing, empty, or a catalog. A directory with other files, and
  a catalog with a file that is not one of a catalog, is an error and stays as
  it is.
- The target has exactly the files of a catalog afterwards, byte for byte. Other
  files of the source are left out.
- The new catalog is written beside the target and then renamed. After an error,
  the target has its old content. A process that is killed between the two
  renames leaves the old catalog in `.<name>.<process id>.old` beside the
  target.

When a catalog is replaced, infos report the modules that differ. They do not
change the exit code; `nfutil check` on the project shows what they affect.
Changes of [symbols](formats/nfsym.md) give no info. Their errors in the source
are [warnings](formats/nfsym.md#symbols-of-a-catalog), and the files are copied.

| Info | Condition |
| - | - |
| `[compatibility info]: Added module <module>` | Only in the new catalog |
| `[compatibility info]: Removed module <module>` | Only in the old catalog |
| `[compatibility info]: Expected <declaration> as <item> of <module>, found <declaration>` | First difference of the arguments or outputs |
| `[compatibility info]: Invalid previous catalog, not compared` | The old catalog has errors |

## edit

Applies a batch of [edit commands](commands.md), all or none, and writes the
changed files.

```console
$ nfutil edit bench/bench.nfproj - <<'EOF'
[
    {"op": "rename_block", "in": "system.nfgraph", "name": "lp", "to": "low"},
    {"op": "set_value", "name": "gen_amp", "value": 2}
]
EOF
system.nfgraph
variables.nfvars
system.nfgraph:36:5: info: [heartbeat info]: filt.in on slow reads low.out on fast, slow stops with fast
system.nfgraph:36:5: info: [rate info]: filt.in reads low.out at 100 Hz from 1000 Hz
...
```

- The paths of the changed files are on stdout, one per line, relative to the
  directory of the project file. A batch without effect prints none.
- The diagnostics of the project after the edit are on stderr, as `check` prints
  them.
- A rename changes no scenario. A line on stderr before the diagnostics names each one that
  has the [old name](commands.md#scenarios-after-a-rename), also with `--dry-run`:

  | Warning | Condition |
  | - | - |
  | `[rename warning]: Old name in scenario <path>, not changed` | The scenario has an error since the rename |
  | `[rename warning]: Cannot check scenario <path>, possibly old name` | The scenario has the name as a word, and errors from before |

  The exit code does not depend on them. Scenarios outside the directory of the project are
  not found. The rename of [`nflsp`](nflsp.md#rename) changes the scenarios as well.
- `--dry-run` writes nothing. Below the path of each file, it prints the changes
  in the [lines](#lines) of `diff --layout`, indented by two spaces. A file whose
  meaning stays, such as a number with another spelling, has a path only.
- `--revision <path>=<revision>` applies the batch only while the file has this
  [revision](commands.md#revisions), as `query` gives it. The option can occur
  several times.
- Without `--revision`, a batch applies to the files as they are at the moment of the
  edit. A script that has read the project before gives the revisions, and is refused
  after a change.
- A batch that is refused writes nothing. The error is one of those of the
  [edit commands](commands.md#errors), with the exit code 1.
- An edit can leave a project with errors, which a later edit mends. The files
  are written, and the exit code is 1, so that a CI job sees the errors.
- When a file to write has changed since the command read it, nothing is written:
  `[save error]: Cannot save <path>, changed in storage`, with the exit code 2.
- Each file is replaced as a whole, and several files one after another. After a failure, such
  as a full disk, a file has its old or its new content. A program that is killed can
  leave a file `.<name>.<process>-<n>.tmp` beside it, which can be removed.
- Each file is compared again just before it is replaced. Only a change within that
  moment is overwritten.
- A file with several hard links is a new file after the edit: the other names keep the old
  content. A symbolic link stays one, and the file that it leads to is replaced.

## lock

Writes the SHA-256 of the present content of files into the `lock` nodes of the
[`ai` node](formats/nfproj.md#ai-access), after the user has looked at a change. AI
clients have no such command: a lock stands for a content that the user accepts.

```console
$ nfutil lock bench-lib.nfproj bench.nfhw --add variables.nfvars
bench.nfhw: 85285c275bff -> b25bf4a47dac
variables.nfvars: added 70aff2be1ed1
...
```

| Argument | Effect |
| - | - |
| `<path>` | Updates the `lock` of this file |
| `--all` | Updates every `lock`. Not with `<path>` |
| `--add <path>` | Adds a `lock` for this file. Repeated for further files, also with `<path>` or `--all` |
| `--dry-run` | Prints the same and writes nothing |

- One of `<path>`, `--all` and `--add` is required, so that no lock accepts a change
  that nobody has looked at.
- A path has the spelling of the project file, relative to its directory. It names any
  [input file](formats/nfman.md#input-files) except the project file, those of libraries
  and of the catalog included.
- Stdout has a line per file, sorted by path, with the first 12 digits of the old and the
  new digest, or `unchanged` and the digest. `--all` prints none for a project without a
  `lock`.
- All locks are written or, after an error, none. The rest of the project file stays as
  it is, comments and layout included.
- The diagnostics of the project afterwards are on stderr, as `check` prints them. A
  `lock` that differs from its file still, since it was not named, is among them and
  gives the exit code 1. The project file is written.
- When the project file has changed since the command read it, it stays:
  `[save error]: Cannot save <path>, changed in storage`, with the exit code 2.

These errors have the exit code 1:

| Error | Condition |
| - | - |
| ``[ai error]: Missing lock of <path>, add with `--add` `` | `<path>` has no `lock` |
| `[ai error]: Duplicate lock of <path>` | `--add` of a file that has a `lock`, or twice of one file |
| `[ai error]: Missing ai node in <path>` | `--add` in a project without `ai` node, where every file has the level `read` |
| `[ai error]: Unknown path <path>` | The path is no input file, also for a present `lock` |
| `[ai error]: Invalid lock of <path>, level edit` | The level of the file is `edit`; a locked file needs `read` |
| `[ai error]: Invalid lock of <path>, project file` | The project file cannot contain its own digest |
| `[project error]: Cannot edit project with errors, <headline> in <path>` | A file cannot be read, or a reference between files is wrong |

## query

Describes a project as JSON for scripts. [Queries](queries.md) defines the
subjects and the answers.

```sh
nfutil query bench/bench.nfproj project
nfutil query bench/bench.nfproj graph
nfutil query bench/bench.nfproj graph wave/lowpass1
nfutil query bench/bench.nfproj block system.nfgraph lp
nfutil query bench/bench.nfproj params
nfutil query bench/bench.nfproj peripherals
nfutil query bench/bench.nfproj catalog
nfutil query bench/bench.nfproj module sch_timer
nfutil query bench/bench.nfproj chip
nfutil query bench/bench.nfproj chip spi1
nfutil query bench/bench.nfproj diagnostics
```

```console
$ nfutil query bench/bench.nfproj chip usb_vcp
{"instance":"usb_vcp","peripheral":"usb_vcp","type":"serial"}
```

- The answer is one line on stdout. Nothing is written to files.
- The names of the answers are those of the [edit commands](commands.md), so a
  part of an answer can go into a batch of [`edit`](#edit).
- Errors of the project, as `check` reports them, are on stderr with the exit
  code 1. Warnings and infos are left out. The answer has what is known in spite
  of them. The answer to `diagnostics` has every diagnostic, and stderr none.
- An unknown graph, block, module or instance gives
  `[query error]: Unknown <kind> <name>`, with the exit code 2. A graph or a
  catalog with errors of its own has no answer, with the exit code 1.

## record

Describes and converts records of samples, `.nfrec`. The document
`docs/record_format.md` of `nodeflight-fw` defines the format. A record can be
larger than the memory.

```console
$ nfutil record from-csv --type armed=bool --schedule fast --period 0.000125 input.csv input.nfrec
$ nfutil record info input.nfrec
schedule:   fast
period:     0.000125 s
decimation: 1
build:      -
config:     0000000000000000000000000000000000000000000000000000000000000000
parameters: 0000000000000000000000000000000000000000000000000000000000000000
channel 0:  setpoint float
channel 1:  armed bool
samples:    3 over 1500000 us, 0 missing in 0 gaps
```

`info` prints the header and the extent of the samples. A digest of zeros stands
for a missing one, a period of 0 for an unknown one. The time over which the
samples extend includes the gaps.

`to-csv` writes a line per sample, to stdout without `<table.csv>`:

```
number,time_us,setpoint,armed
0,0,0,0
1,100000,1,1
2,1500000,-1,1
```

- The columns are the number of the sample, its time since the first sample in
  microseconds, and the channels.
- A `float` has the fewest digits that give the same value back, such as
  `0.1` or `1e+02`. A NaN is `nan`, without its payload. A `bool` is `0` or `1`.
- Names with a comma, a quote or a line break are in quotes.

`from-csv` reads such a table, or one without `number` and with the time in
seconds:

```
time,setpoint
0,0
0.1,1
1.5,-1
```

- The first columns are `number`, which may be left out, and then `time_us`, an
  integer, or `time`, in seconds. A time in seconds is rounded down to a
  microsecond. Every further column is a channel.
- The first sample is at time 0. The times do not decrease.
- Without `number`, the samples count from 0. A given number is above the one
  before it; after 4294967295 the numbers start again at 0.
- A channel is `float` unless `--type` gives another type. The last option for a
  channel counts.
- `--schedule`, `--period` and `--decimation` go into the header. Without them,
  the record belongs to no schedule, its period is unknown, and its decimation is
  1. The record has no build ID and no digests.
- Empty lines do not count.

An output file is complete or, after an error, as it was before. `to-csv` onto
stdout has the samples before the error. Samples that are cut by the end of a
record are left out without an error.

| Error | Condition |
| - | - |
| `[format error]: <problem> in <record>, byte <offset>` | The record is malformed; `<offset>` is the position of the field in the file |
| `<table.csv>:<line>:<column>: error: [format error]: <problem>` | The table is malformed; at the field, or at the start of the line |
| ``[usage error]: Unknown channel <channel> of `--type` `` | No column has the name |
| `[output error]: Expected record or no file at <path>` | The output of `from-csv` is a file with other content |
| `[output error]: Expected table or no file at <path>` | The output of `to-csv` is a record |

## render

Draws one graph as SVG, on stdout or into the file `--out`.

```sh
nfutil render bench/bench.nfproj --out bench.svg
nfutil render bench/bench.nfproj --graph wave/lowpass1 --out lowpass1.svg
nfutil render system.nfgraph > system.svg
nfutil render system.nfgraph --catalog bench/catalog > system.svg
```

- A project gives the catalog, the graphs that blocks instantiate, and the
  computed values. `--graph` names a graph of the project, `<graph>`, or of one
  of its libraries, `<library>/<graph>`. The default is the top graph.
- A graph file is drawn without its project: every module and graph in it is
  unknown.
- `--catalog` gives a graph file the modules of a [catalog](formats/nfcat.md), a
  directory with the file `catalog.nfcat`, with their ports and symbols. A module that
  the catalog does not have is unknown, and so is every graph. Without the option, no
  catalog is searched for.
- `--out` creates the file, or replaces a file that is empty or starts with
  `<svg`. Any other content is an error and stays as it is.
- The same input gives the same bytes. A drawing has one element per line, so
  versions can be compared as text.

### Drawing

Places, sizes and ports follow the [layout](formats/nfgraph.md#layout) of the
graph.

| Item | Drawing |
| - | - |
| Block of a module | Rectangle with thin outline: name, module, and one line `<input> = <param>` per input that reads a param |
| Block of a module with a [symbol](formats/nfsym.md#in-a-diagram) | The symbol, with the name of the block below it. The title has the module |
| Block of a graph | The rectangle with thick outline; also `<param> = <param>` per binding |
| Unknown module or graph | Dashed outline, with the ports that the graph shows: inputs of the block, outputs that it places on a side, outputs that a wire reads |
| Inport, outport | Rounded shape with its name |
| [Label](formats/nfgraph.md#labels), tag of a label | Flag with the name of the label, pointed in the direction of the signal. The title has the source of the label |
| Note | Grey text; automatic wires go around it |
| Port | Name inside the block. An open arrowhead marks a port without a wire, also where the [missing source](formats/nfgraph.md#wires) is an error. The free input of a [list](formats/descriptions.md#lists-of-inputs) has none unless the list needs it |
| Wire with `via` | Through its bends |
| Wire without `via` | Routed around the blocks. It also goes around the texts and the sign beside a block, where a way of similar length and shape exists |
| Wires of one output | Share their first part and split at a dot |

- The lines of a block keep a distance to each other and to the names of the ports.
  In a block that is too low for this, the name and the module are in one row.
- Lines that do not fit into a block are beside it, on the first side without
  ports of bottom, top, right and left.
- The name of a block with a symbol is to the right of the wire when a port is at the
  bottom. Below it are the lines `<input> = <param>` that the symbol does not show.
- Names of ports at the top or bottom are upright where they would overlap.
  Port names of a block that still overlap are smaller, down to half the size.
- A stripe along the inside of a block shows its
  [schedule](formats/nfgraph.md#schedules-and-rates): the schedule that runs it,
  else the one that it is the source of. The stripe of an instance has one part
  per schedule at its schedule ports, in the order of the file.
- The stripe is at the first side without ports of top, bottom, left and right.
  With ports on every side, it is in the largest space between the port names.
- A symbol with a circle or a polygon as outline has a dot in place of the stripe, at
  the upper right of the outline. It is at the upper left, lower right or lower left
  when a wire or a text is there.
- Blocks without schedule or of an unknown module have no stripe, nor have blocks
  that are too small for one.
- The schedules of a graph take eight colours in the order of the file. The colours
  stay apart with the common kinds of colour blindness: deuteranopia, protanopia and
  tritanopia. The pattern of the stripe tells schedules apart without colours: solid,
  dashed, dotted, dash-dotted, and again from the fifth. The ninth schedule has the
  colour of the first again, but is dashed. The 33rd has the look of the first.
- The dot has a form per pattern: a disc for solid, a ring for dashed, a ring with a
  point for dotted, and a half-filled ring for dash-dotted.
- A triangle with an exclamation mark at a corner of a block is the sign of a module of the
  [class](formats/descriptions.md#class-and-warning) `dangerous`, or of an instance that
  contains one at any depth. The title of the block begins with the warning, also for a
  module without the class.
- A wire of the type `arming` is magenta, wider than the others and dashed. The outline
  of a label with such a source, and of its tags, has the same look.
- A wire whose source or input does not exist is left out.
- A wire without `via` can have a simple shape, which can cross blocks, when it
  shares its output with wires of about 1000 bends or more.

Marks at the input of a wire show the values that the compiler computes. The
title of a mark, which browsers show under the pointer, has the details.

| Mark | Meaning | Title |
| - | - | - |
| `z⁻¹` in a frame | The input takes the [delay](formats/nfgraph.md#execution-order) of a feedback | `value of the previous run` |
| Diamond | [Rate transition](formats/nfgraph.md#schedules-and-rates) | `from <schedule> at <rate> Hz to <schedule> at <rate> Hz`, or `at unknown rate` |
| Diamond at an instance | The input leads to an input inside of the instance that has a `rate warning` | `<block>.<input>: from <schedule> at <rate> Hz to <schedule> at <rate> Hz` |

- A mark is at the input that the infos and warnings of `check` name.
- A transition that an instance reads through an inport has its mark in the graph
  of the instance. If it has the `rate warning` of `check`, each instance around the
  reader has a mark as well, at the input through which the wire enters. A
  transition to a higher or an unknown rate has none there, and neither has one at an
  input with [`downsample=#true`](formats/descriptions.md#rates).
- `<block>.<input>` in the title at an instance is the reader, with its hierarchical
  name. If the input leads to several such readers, the title has the first one by
  name, and ends with `, and <n> more inputs`.
- Below the top graph, a wire has the marks of all instances of the graph. The
  title begins with the name of the instance.
- The legend below the diagram lists the schedules of the blocks with their
  stripes, dots and rates, and the marks in use, those of dangerous blocks and wires of
  the type `arming` included.
- Below the top graph, a schedule has the rates of all instances, each once:
  `loop, 500 Hz, 1000 Hz`. After three rates follows `…`. `unknown rate` stands for the
  instances without a known rate, beside known ones.
- Without a resolution of every block of the project, or for a graph without
  instances, no wire has a mark.

### Errors

Errors of the project, as `check` reports them, are on stderr with the exit code
1. Warnings and infos are left out. The graph is drawn in spite of errors in
other files: a catalog, a library or a graph that cannot be read makes the blocks
that need it unknown. The same holds for errors in the files of `--catalog`. When
the graph itself has an error of its text or its nodes, nothing is written.

| Error | Condition |
| - | - |
| `[usage error]: Unknown graph <reference> of <project file>` | `--graph` names no graph of the project |
| ``[usage error]: Invalid argument `--graph` with graph file, expected project file`` | |
| ``[usage error]: Invalid argument `--catalog` with project file, expected graph file`` | A project names its own catalog |
| `[io error]: Cannot read <path>` | `--catalog` names no directory |
| `[output error]: Expected SVG file or no file at <path>` | `--out` names a directory, or a file with other content |

## Exit codes

[`diff`](#errors-and-exit-codes) has its own.

| Exit code | Meaning |
| - | - |
| 0 | No error; for `check`, also no warning other than a [`[symbol warning]`](formats/nfsym.md#symbols-of-a-catalog); for `fmt --check`, every file is in canonical form |
| 1 | The input has errors or cannot be read, also when `render` writes a drawing, `edit` the files or `query` an answer; a batch of `edit` or a file of `lock` that is refused; for `check`, also other warnings; for `fmt --check`, also a file in another form |
| 2 | Usage error, a directory of `--map`, a path of `--catalog` or a source of `catalog import` that cannot be read, a graph that the project of `render` does not have, a name that the project of `query` does not have, an output directory or file with other content, a directory that `fmt` cannot search, output or a file that cannot be written, or a file that changed while `edit` or `lock` ran |

A usage error prints `[usage error]: <headline>` on stderr, followed by the
usage of the command where it is known.
