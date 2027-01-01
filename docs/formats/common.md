# Common rules

These rules hold for `.nfproj`, `.nflib`, `.nfgraph`, `.nfhw`, `.nfvars`,
`.nfman`, `.nfcat` and `.nfscen`. The files are KDL v2 in the subset that
`nodeflight-fw` defines in `docs/module_description_format.md`, section "KDL
subset".

## Format node

The first node of a file is its format node, `nodeflight-<kind>`, once, with
the property `version=1` and nothing else. The format node identifies the
file. The suffix matches it; the pairs are in the [index](README.md).

## Versions

- `version` is an integer, counted per format. Every change of a format that
  a reader of the previous version rejects or misreads raises it. Unknown
  nodes and properties are errors, so a new node raises it.
- A reader accepts the versions it knows and rejects others. A writer writes
  the newest version it knows.
- Before the first release of the tools no version rises: a change of a format takes
  place in the present version, without support for files of the former form.

## Tables of nodes and properties

- Parent "file" means the top level.
- Count is the number of nodes in one parent: `1`, `0..1`, `0..n` or `1..n`.
- The rows of one parent are in canonical order, and so are the properties
  of one node.
- A node takes exactly the listed arguments, properties and children.
- "default" in the column Required gives the meaning of a property that is
  left out. The canonical form leaves out a property that has its default
  value. A format can say the same of a node whose properties all have their
  defaults.

## Types

| Type | Values | Canonical spelling |
| - | - | - |
| name | C identifier of at most 64 bytes, other than `true`, `false`, `null`, `inf` and `nan` | bare |
| hierarchical name | Names joined by `/`, at most 64 bytes in all | bare without `/`, else quoted |
| word | A letter, then letters, digits, `_` and `-`; not a word that a name excludes | bare |
| keyword | One of the listed words | bare |
| text | Any string | quoted |
| path | See [Paths](#paths) | quoted |
| graph reference | See [References](#references) | quoted |
| wire reference | See [References](#references) | quoted |
| signal | See [Signals](nfscen.md#signals); at most 64 bytes in the name of the block and in the one of the output | quoted |
| channel name | String of 1 to 64 bytes without NUL | quoted |
| quantity | Quantity expression of `docs/module_description_format.md` in `nodeflight-fw` | quoted |
| version | Decimal integers without leading zeros, joined by `.`; the format gives their number | quoted |
| device path | See [Paths](#paths) | quoted |
| commit | 40 lowercase hexadecimal digits, optionally followed by `-dirty`; or `unknown` | quoted |
| time | Time in UTC, `YYYY-MM-DDThh:mm:ssZ` | quoted |
| digest | `sha256:` and 64 lowercase hexadecimal digits | quoted |
| hex | Lowercase hexadecimal digits; the format gives their number | quoted |
| int | Integer in the range of `int32_t` | number |
| float | Number, with or without a fraction, that rounds to a finite binary32 value | number |
| bool | `#true`, `#false` | keyword of KDL |

Letters and digits are ASCII. Names compare bytewise, and "sorted" means in
ascending order of the bytes. A reader accepts a string bare or quoted.

## Names

Nodes of one kind and parent have different first arguments when that argument
is a name or a hierarchical name; `level` and `lock` nodes have different
paths. Nodes of different kinds may share a name: a graph may have a `block`
and a `param` `amp`. The nodes `block` and `label` of a graph are the exception: they
share their names, since a wire reference can mean either of them.

A hierarchical name identifies an item below an instance of a graph:
`<instance>/<name>`, where `<instance>` is the hierarchical name of the
instance. Block `ph` of the instance `gen` is `gen/ph`; param `kp` of the
instance `roll` in the instance `ctrl` is `ctrl/roll/kp`. An item of the top
graph has its own name.

## References

| Reference | Form | Names |
| - | - | - |
| Graph | `"<graph>"` | A graph of the same project or the same library |
| Graph | `"<library>/<graph>"` | A graph of a library |
| Wire | `"<block>.<output>"` | An output of a module, or an outport of an instance |
| Wire | `"<label>.<tag>"` | A tag of a [label](nfgraph.md#labels) of the same graph |
| Wire | `"<inport>"` | An inport of the same graph |

Every part is a name. All other references are names: params, schedules,
peripheral tags.

## Paths

- A path is relative to the directory of the file that contains it. Its
  components are joined by `/`.
- A component consists of letters, digits, `.`, `_`, `-` and `+`. The
  components `.` and the empty component are invalid, so a path has no
  leading, trailing or double `/`.
- `..` is valid only in `.nfproj`, in `.nfscen` and in the `source` nodes of
  `.nfman`, and only before every other component.
- A path names a file, unless the format says directory.
- The file names of the `.nfproj` file, of the `.nflib` files and of the files
  of the catalog follow the rule for a component as well.
- **Project path:** the path of a file relative to the directory of the
  `.nfproj` file. It is the path that names the containing file's directory,
  joined with the path in that file: graph `sine_gen.nfgraph` of the library
  at `lib/nf-wave` has the project path `lib/nf-wave/sine_gen.nfgraph`.
  Symbolic links are not resolved.

A device path, such as `/ext/nf/main.nfnet`, starts with `/`. Its components
follow the same rule, and `..` is invalid.

## Canonical form

`nfutil fmt` and every tool that writes a file produce the canonical form.
Writing an unchanged canonical file gives identical bytes. The canonical form
depends on the file alone, never on the catalog or on other files.

### Characters and lines

- UTF-8 without byte order mark. Lines end with a line feed; a reader also
  accepts carriage return and line feed.
- One node per line, without `;`. Exactly one line feed ends the file.
- Indentation is 4 spaces per level. Lines have no trailing spaces.
- A node is its name, its arguments, then its properties, separated by one
  space. Around `=` there is none.
- A child block opens with ` {` on the line of the node and closes with `}` on
  a line of its own, at the indentation of the node. A block without nodes
  and comments is left out.

### Strings

- The type gives the spelling, see [Types](#types). A string argument of a
  module (`kind=string`) is bare when it is a name, else quoted.
- In a quoted string, `"`, `\`, line feed and tab are written `\"`, `\\`, `\n`
  and `\t`. Every other character stands for itself.

### Numbers

- A number keeps its value and its kind: an integer stays an integer, and a
  number with a fraction or an exponent has a fraction.
- No `+`, no leading zeros, no exponent. A fraction has at least one digit
  and no further trailing zeros: `10.0`, `0.8`, `-3.1415927`, `2.5e3` as
  `2500.0`. The integer `-0` is `0`; `-0.0` keeps its sign.
- A hexadecimal integer is written in decimal.
- A number whose canonical spelling exceeds 64 characters keeps its spelling.
- A tool that writes a new `float` value writes the shortest decimal that
  rounds to its binary32 value, with a fraction.

### Order

- Nodes of one parent are in the order of the rows of the node table. Nodes
  of one row are sorted by their first argument, sorted by the number of a
  property, or keep the order of the file, as the format says. Sorting is stable.
- Properties are in the order of the property table.

### Blank lines

One blank line separates two groups of top-level nodes. The groups are listed
per format; an empty group adds no blank line. There is no other blank line.

### Comments

- A comment on a line of its own belongs to the next node of the same parent,
  and moves with it. It is written directly above the node, at its
  indentation.
- A comment after the last node of a parent stays last in the parent.
- A comment that follows a node, `{` or `}` on the same line stays at the end
  of that line, after one space.
- The text of a comment, from `//` on, is unchanged except for trailing
  spaces, tabs and carriage returns, which are removed.

### Formats of nodeflight-fw

For the KDL formats of `nodeflight-fw`, `nfutil fmt` applies "Characters and
lines" and "Comments" only. The order of nodes, the
order of the arguments and properties of a node, which may be mixed, the
spelling of strings and numbers, and blank lines stay, except that several
blank lines become one, and blank lines at the start and the end of the file
or of a child block are removed.

## Diagnostics

```
<path>:<line>:<column>: <severity>: [<code>]: <headline>
```

- `<path>` is the project path when the command names a `.nfproj` file, the
  path relative to the directory of the scenario when it names a `.nfscen`
  file, and the path as given on the command line when it names another file
  itself.
- `<line>` and `<column>` count from 1. A column is one Unicode character; a
  tab is one.
- The position is the first character of the item at fault: the argument, or
  the key of the property. Otherwise it is the name of the node: for a
  missing item the parent node, for a missing top-level item the format
  node, for a duplicate the later node. For `[kdl error]` it is the first
  character that cannot be parsed; for an unterminated string its opening
  quote, for an unsupported escape its backslash, for a missing `}` the end
  of the file.
- A file that cannot be read is reported at the path that names it, or at
  `1:1` of the file itself when the command line names it.
- In the tables of errors, `<...>` stands for the text of the item, without
  quotes. A control character in it is written as an escape, such as `\r`.

| Severity | Table | Meaning |
| - | - | - |
| `error` | E | The project does not compile. `nfbuild` writes nothing |
| `warning` | W | The project compiles; the result may differ from the intent |
| `info` | I | A computed property worth showing |

Checks run in three phases: every file is read and parsed; then the nodes of
every file are checked against the tables; then the rules across nodes and
files. A phase runs only when the phases before it found no error. Within a
file, the first phase stops at the first error. It also reports what keeps a
file from being read: a path with the wrong suffix, a missing or unreadable
file, a directory that is no library, and a missing file of the catalog. The
files that a `.nfproj` file names are read once that file passes the first two
phases, and so are those of a `.nflib` or `.nfscen` file. A command that names a single
file other than a `.nfproj` or `.nfscen` file runs the third phase only for the
rules that need no other file.
[Netlists](#netlists) have rules of their own.

Diagnostics go to stderr, sorted by path, line, column, then by the rest of
the line. An error that has the same text at the same position as another is
reported once.

| Exit code | Meaning |
| - | - |
| 0 | No error. For `nfutil check`: no error and no warning other than a [`[symbol warning]`](nfsym.md#symbols-of-a-catalog). For `nfutil fmt --check`: every file is canonical |
| 1 | The input has errors, or fails the check of the line above |
| 2 | Usage error, or an I/O failure other than an input file that cannot be read |

`nfutil diff` uses the [codes of `diff`](../nfutil.md#errors-and-exit-codes).

### Netlists

Severities, form, order and exit codes hold for `.nfnet` files as well. The
checks follow the configuration loader of `nodeflight-fw`: its checks, in its
order, with its messages (`docs/configuration.md` there, section "Errors"),
as `[config error]: <message>` or `[link error]: <message>`. The loader stops
at the first rejected line; a tool checks every line and reports the first
error of each. A rejected line counts as if it had opened or closed its stage,
or defined its name, so that one mistake gives one error.

The loader resolves the links between instances at the `end` line of their
stage. A tool reports each of these errors at the word of the link, in
addition to the first error of its line.

The position is the word at fault, and the first word of the line for a wrong
number of words or a wrong place; for `Line >509B` it is the first byte beyond
the limit. `No end <name>` is at the `begin` line.

These errors are not messages of the loader in this form:

| Error | Severity | Condition |
| - | - | - |
| `[encoding error]: Invalid byte <byte>, expected ASCII` | E | A byte above 0x7f, also in a comment; `<byte>` as in `0xc3`. The first one of a line |
| `[io error]: Cannot read <path>` | E | An `inc` line names a file that is missing or unreadable; `<path>` is the device path |
| `[config error]: Recursive inc <path>` | E | The file includes itself, directly or not, so that the load never ends |
| `[config error]: No period <schedule>` | E | No module drives the schedule when its stage ends; at the name in the `sch` line. The loader gives the text as the reason of the stop |
| `[range error]: Invalid value <value> of <argument>, range <min> to <max>` | E | A constant of a `mod` line is outside the range of the module description, which the firmware does not contain. The line takes effect. A missing limit is `-inf` or `inf` |

### Errors of every format

| Error | Severity | Condition |
| - | - | - |
| `[io error]: Cannot read <path>` | E | A named file or directory is missing or unreadable |
| `[encoding error]: Invalid UTF-8` | E | The file is not UTF-8 |
| `[encoding error]: Invalid byte order mark` | E | The file starts with one |
| `[kdl error]: Unsupported KDL: <construct>` | E | Valid KDL v2 outside the subset. `<construct>` is `block comment`, `slashdash comment`, `type annotation`, `raw string`, `multi-line string`, `line continuation`, `escape \<c>`, `keyword <word>`, `number <word>`, `property key` or `nesting above 128 levels` |
| `[kdl error]: Invalid character <c>` | E | The character starts no token |
| `[kdl error]: Invalid identifier <word>` | E | Bare `true`, `false`, `null`, `inf`, `-inf` or `nan` |
| `[kdl error]: Unterminated string` | E | The line ends inside a string |
| `[kdl error]: Expected node name` | E | Another token at the start of a node |
| `[kdl error]: Expected value of property <key>` | E | No value after `=` |
| `[kdl error]: Expected end of node <node>` | E | A token follows the `}` of the node, or an `=` without a key |
| `[kdl error]: Duplicate property <key>` | E | A key is given twice in a node |
| `[kdl error]: Missing }` | E | The file ends inside a child block |
| `[format error]: Expected <node>, found <node>` | E | The first node is not the format node of the suffix. The second `<node>` is `nothing` in a file without nodes |
| `[format error]: Expected format node, found <node>` | E | The first node of a file without a name, such as stdin, is no format node of the index |
| `[format error]: Unknown suffix <suffix>` | E | The suffix is not in the index; `<suffix>` is `nothing` for a name without one |
| `[format error]: Unsupported suffix <suffix>` | E | The command does not take files of the format; `Unsupported format <node>` for a file without a name |
| `[format error]: Expected canonical form` | E | `nfutil fmt --check` only; at the start of the first line that differs |
| `[format error]: Unknown version <n>, expected 1` | E | The reader does not know the version |
| `[schema error]: Unknown node <node>` | E | The node is not in the table for its parent |
| `[schema error]: Missing node <node>` | E | Fewer nodes than the count |
| `[schema error]: Duplicate node <node>` | E | More nodes than the count |
| `[schema error]: Unknown property <key>` | E | The property is not in the table for the node |
| `[schema error]: Missing property <key>` | E | A required property is left out |
| `[schema error]: Expected <n> arguments, found <m>` | E | Wrong number of arguments. `<n>` is `1 or more` for a list |
| `[schema error]: Invalid <type> <value>` | E | The value is not of the type of the table. `<type>` is the name of the type, `int, float or bool` for a value of a param and `float or bool` for a `constant` |
| `[range error]: Invalid value <value> of <item>, range <min> to <max>` | E | An `int` is outside the range of the table. `<item>` is the key of the property, or the node of an argument |
| `[path error]: Invalid file name <path>` | E | See [Paths](#paths). At the item that names the file or its directory, and at `1:1` of the `.nfproj` file |
| `[schema error]: Invalid keyword <value>, expected <list>` | E | `<list>` holds the keywords of the table, joined by a comma and a space |
| `[name error]: Duplicate <node> <name>` | E | Two nodes have the same first argument, see [Names](#names) |
