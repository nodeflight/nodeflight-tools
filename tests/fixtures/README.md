# Test fixtures

| Directory | Content |
| - | - |
| `examples/` | Example projects with their expected compiler output and diagnostics; see [examples/README.md](examples/README.md) |
| `free/` | Project with a small catalog of its own, whose modules `feed` and `feed_rate` have outputs that take the quantity of what they feed |
| `sim/` | Project for the native firmware with three schedules, each with a `sim_in_f` and a `sim_out_f`, and the catalog of that firmware |
| `firmware/` | Copies of the description files (`.nfmod`, `.nfunits`, `.nfperiph`, `.nfchip`, `.nfboard`) and of `boot.nfnet` and `defaults.nfnet` of `nodeflight-fw`, at their paths in that repository |
| `cards/` | The `/ext/nf/` netlists on the SD cards of the NUCLEO-F722ZE and NUCLEO-F746ZG test beds, as `<board>/ext/nf/<file>` |

The files in `firmware/` and `cards/` are byte-exact copies; do not edit
them. Comments in the card netlists name files with the former suffix of
netlists.

## Source revision

`firmware/` holds the files of `nodeflight-fw` commit
`7d36912a76de0320c91e3b1b6a3317ef6ca2c2ea`.

`examples/bench/catalog/` is the catalog that the build of `nodeflight-fw`
commit `a33f8b2004332858ba7e0a0b205b9c618616ed22` exports for the
NUCLEO-F746ZG, copied with `nfutil catalog import`. A new export changes
`examples/bench/build/main.nfman`: write it again with `nfbuild`.

`sim/catalog/` is the catalog that a build of the native firmware exports,
copied with `nfutil catalog import`. Its `catalog.nfcat` names the build. The
tests take the build ID from the program that they run, so another build with
the same modules needs no new copy.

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
