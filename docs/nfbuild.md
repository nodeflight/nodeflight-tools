# nfbuild

Compiles a [project](formats/nfproj.md) to netlists and a
[manifest](formats/nfman.md).

```sh
nfbuild <project.nfproj> --out <directory>
```

| Option | Effect |
| - | - |
| `--out <directory>` | Directory of the output, required. `--out=<directory>` is the same |
| `-h`, `--help` | Prints the help |
| `-V`, `--version` | Prints the version |

An argument after `--` is a path, also when it starts with `-`.

## Input

The output depends on the contents of the `.nfproj` file, the files that it
names and the version of `nfbuild`. The program reads no environment variable,
clock, repository or other setting, and has no option that changes the output.
The same input gives the same bytes in every directory.

The manifest lists every input file with its digest, see
[Input files](formats/nfman.md#input-files).

## Output

| File | Content |
| - | - |
| `main.nfnet`, `vars.nfnet`, `<stage>.nfnet` | Netlists, see [Output](formats/nfproj.md#output) |
| `main.nfman` | Manifest |

The directory of `--out` is missing or empty, and its parent exists. The
program creates the directory when it is missing. A directory with files is an
error, so output never mixes with files of an earlier build:

```sh
rm -rf build && nfbuild bench.nfproj --out build
```

An error of the project writes nothing. When writing fails, the program removes
the files that it wrote, and the directory if it created it. The manifest is
the last file: a directory without it, such as after a loss of power, holds no
complete output.

Before writing, the compiler checks the netlists together with the `/int` files
of the catalog, as the loader of the firmware does. A finding is an
`[internal error]`, and nothing is written.

## Diagnostics

Errors, warnings and infos go to stderr in the
[common form](formats/common.md#diagnostics), with paths relative to the
directory of the project file. [`nfutil check`](nfutil.md#projects) prints the
same ones without writing output.

| Error | Condition |
| - | - |
| `[usage error]: <headline>` | Wrong arguments; the usage follows |
| `[output error]: Expected empty directory, found files in <path>` | The directory of `--out` is not empty |
| `[io error]: Cannot read directory <path>: <reason>` | `--out` names a file or an unreadable directory |
| `[io error]: Cannot write <path>: <reason>` | A file or the directory cannot be written |

| Exit code | Meaning |
| - | - |
| 0 | The output is written. Warnings and infos do not change the exit code |
| 1 | The project has errors or cannot be read |
| 2 | An error of the table above |

## Limits

- A graph of a library that the project does not use, directly or through
  another graph, is checked without the catalog: a library can have graphs for
  modules that the board does not have. The `graph` nodes of the project are all
  checked against the catalog.
- A graph has at most 10000 blocks, counted with those of its instances.
- `lock` nodes of AI access are errors, `Unsupported lock`. The paths of
  `level` nodes are not checked.
- One quantity error is reported per run.
- Two peripherals with the same instance are found by their resources only: an
  instance without pins and DMA streams, such as `usb_vcp`, may have two tags.
- Schedules that drive each other in a circle are not found.

## Dependencies

The program uses the crates `nf-core`, `nf-kdl` and `sha2` with its
dependencies. `scripts/nfbuild-dependencies.txt` lists them, and
`scripts/ci.sh` compares the list.
