# Test fixtures

| Directory | Content |
| - | - |
| `examples/` | Example projects with their expected compiler output and diagnostics; see [examples/README.md](examples/README.md) |
| `free/` | Project with a small catalog of its own, whose modules `feed` and `feed_rate` have outputs that take the quantity of what they feed |
| `sim/` | Project for the native firmware with three schedules, each with a `sim_in_f` and a `sim_out_f`, and the catalog of that firmware |
| `firmware/` | Copies of the description files (`.nfmod`, `.nfunits`, `.nfperiph`, `.nfchip`, `.nfboard`) and of `boot.nfnet` and `defaults.nfnet` of `nodeflight-fw`, at their paths in that repository |
| `filters/` | Copies of `lowpass2.nfmod`, `notch.nfmod`, `bandpass.nfmod` and `units.nfunits` of `nodeflight-fw`, whose coefficients are [vectors](../../docs/formats/descriptions.md#vectors) |
| `cards/` | The `/ext/nf/` netlists on the SD cards of the NUCLEO-F722ZE and NUCLEO-F746ZG test beds, as `<board>/ext/nf/<file>` |

The files in `firmware/`, `filters/` and `cards/` are byte-exact copies, except for
`sch_decim` as below; do not edit them. Comments in the card netlists name
files with the former suffix of netlists.

## Source revision

`sch_decim` has no argument `out_frequency` since commit
`24848f312ca22934fad97fe2258e09758e0c4b0e`. In `firmware/` and in both
catalogs, the argument is removed from `sch_decim.nfmod`, and in `cards/` its value
from the lines of the module.

`firmware/` holds the files of `nodeflight-fw` commit
`7d36912a76de0320c91e3b1b6a3317ef6ca2c2ea`.

`filters/` holds files of `src/module/` and `src/module/filter/` of commit
`05acf865a34d81d84fbfd50bed215684f55e7d11`.

`examples/bench/catalog/` is the catalog that the build of `nodeflight-fw`
commit `82c84b5895c389c1e0c59c3bacf104f50ae45e21` exports for the
NUCLEO-F746ZG, copied with `nfutil catalog import`. A new export changes
`examples/bench/build/main.nfman`: write it again with `nfbuild`.

`sim/catalog/` is the catalog that a build of the native firmware exports,
copied with `nfutil catalog import`. Its `catalog.nfcat` names the build. The
tests take the build ID from the program that they run, so another build with
the same modules needs no new copy.

In both catalogs, `arithmetic.nfmod` and `arithmetic.nfsym` are those of commit
`254ef309cf543e38b3ca574cddc575cb3b19d47b`, and `arming_gate.nfmod`, `logic.nfmod` and
`logic.nfsym` are those of commit `c1b4b3fae978426a985b408ed299f36eb0e63d08`.

## Refresh the copies

With `fw` set to a checkout of `nodeflight-fw`, from the repository root:

```sh
commit=$(git -C "${fw:?}" rev-parse HEAD) &&
    rm -rf tests/fixtures/firmware
git -C "$fw" ls-tree -r --name-only "$commit" |
    grep -E '^src/.*\.(nfmod|nfunits|nfperiph|nfchip)$|^deployments/.*/(board\.nfboard|boot\.nfnet|defaults\.nfnet)$' |
    while read -r path; do
        mkdir -p "tests/fixtures/firmware/$(dirname "$path")"
        git -C "$fw" show "$commit:$path" > "tests/fixtures/firmware/$path"
    done
echo "$commit"
```

Put the printed hash into this file. The card netlists come from the SD cards
of the test beds: copy their `/ext/nf/*.nfnet` files into
`cards/<board>/ext/nf/`.
