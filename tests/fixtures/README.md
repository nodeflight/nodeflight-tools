# Test fixtures

| Directory | Content |
| - | - |
| `examples/` | Example projects with their expected compiler output and diagnostics; see [examples/README.md](examples/README.md) |
| `free/` | Project with a small catalog of its own, whose modules `feed` and `feed_rate` have outputs that take the quantity of what they feed |
| `sim/` | Project for the native firmware with three schedules, each with a `sim_in_f` and a `sim_out_f`, and the catalog of that firmware |
| `firmware/` | Copies of the description files (`.nfmod`, `.nfsym`, `.nfunits`, `.nfperiph`, `.nfchip`, `.nfboard`) and of `boot.nfnet` and `defaults.nfnet` of `nodeflight-fw`, at their paths in that repository. Without `src/target/driver_test/`, which is firmware for tests of the drivers |
| `cards/` | The `/ext/nf/` netlists on the SD cards of the NUCLEO-F722ZE and NUCLEO-F746ZG test beds, as `<board>/ext/nf/<file>` |

The files in `firmware/` and `cards/`, and the two catalogs, are byte-exact copies; do not
edit them. In `cards/`, two things differ from the cards: `sch_decim` has no value for the
argument `out_frequency`, which it lost in commit `24848f312ca22934fad97fe2258e09758e0c4b0e`,
and comments name files with the former suffix of netlists.

## Source revision

Firmware commit: `52121a5ba92be8e7ef19b973617b067c4f421d4a`

`firmware/`, `examples/bench/catalog/` and `sim/catalog/` come from this commit of
`nodeflight-fw`. The two catalogs are those that the builds for the NUCLEO-F746ZG and for
the native firmware export, copied with `nfutil catalog import`. Their `catalog.nfcat`
names the build. The tests of the simulation take the build ID from the program that they
run, so another build with the same modules needs no new copy.

## Refresh the copies

With `fw` set to a checkout of `nodeflight-fw` without local changes, set up as its
`docs/install.md` describes:

```sh
(cd "${fw:?}" && ./configure.sh &&
    ninja out/nucleo-f746zg/catalog/catalog.nfcat out/native/catalog/catalog.nfcat) &&
    scripts/refresh-fixtures.sh "$fw"
```

The script copies the files, writes `examples/bench/build/` again with `nfbuild`, and puts
the commit into this file. A second argument names the catalog of a native build that is
elsewhere. Then run the tests, and decide for each failure whether the test expects the old
firmware or the tools have an error.

These recorded results do not come from the script. Compare each one with the change of the
firmware that causes it before it is written:

- `examples/servo-wave/build/` and `crates/nf-layout/tests/golden/symbols.svg`
- the answers in `crates/nfutil/tests/golden/query-*.txt`
- the config digests in `crates/nf-core/tests/netlist.rs` and `crates/nfutil/tests/cli.rs`, which
  `tools/config_digest.py` of `nodeflight-fw` computes
- the packets in `crates/nfcp/tests/common/examples.rs`, from `docs/nfcp-specification.md` of
  `nodeflight-fw`

The card netlists come from the SD cards of the test beds: copy their `/ext/nf/*.nfnet`
files into `cards/<board>/ext/nf/`.
