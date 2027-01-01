#!/usr/bin/env bash
# NodeFlight - platform for embedded control systems
# Copyright (C) Max Sikström
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# Renews the copies of the firmware in tests/fixtures/ from a build of nodeflight-fw:
# the description files in firmware/, the catalogs of examples/bench and sim, and the
# manifest of examples/bench. Builds nfutil and nfbuild offline.
#
#   scripts/refresh-fixtures.sh <nodeflight-fw checkout> [<native catalog>]
#
# The checkout has the output of `ninja out/nucleo-f746zg/catalog/catalog.nfcat`. The
# native catalog is out/native/catalog of the checkout unless another one is named. Both are
# builds of the same commit, without local changes.

set -euo pipefail

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
    echo "[usage error]: Expected <nodeflight-fw checkout> [<native catalog>]" >&2
    exit 2
fi
fw=$(realpath -- "$1")
board=$fw/out/nucleo-f746zg/catalog
native=$(realpath -m -- "${2:-$fw/out/native/catalog}")

cd "$(dirname "${BASH_SOURCE[0]}")/.."
fixtures=tests/fixtures

# Prints the firmware commit of a catalog, which has to be 40 hex digits: a build with local
# changes has the suffix -dirty.
commit_of() {
    local commit
    commit=$(sed -n 's/^firmware commit="\([0-9a-f]\{40\}\)" .*/\1/p' "$1/catalog.nfcat")
    if [ -z "$commit" ]; then
        echo "[catalog error]: Expected catalog of build without local changes: $1" >&2
        exit 1
    fi
    echo "$commit"
}

commit=$(commit_of "$board")
native_commit=$(commit_of "$native")
if [ "$commit" != "$native_commit" ]; then
    echo "[catalog error]: Different firmware commits: $commit in $board, $native_commit in $native" >&2
    exit 1
fi

run() {
    cargo run --quiet --offline --locked -p "$1" -- "${@:2}"
}

# The sources come from the commit of the builds, not from the files of the checkout.
# The firmware of the driver tests has a second chip `native`, and no project uses it.
new=$(mktemp -d "$fixtures/.firmware.XXXXXX")
trap 'rm -rf "$new"' EXIT
git -C "$fw" ls-tree -r --name-only "$commit" |
    grep -E '^src/.*\.(nfmod|nfsym|nfunits|nfperiph|nfchip)$|^deployments/.*/(board\.nfboard|boot\.nfnet|defaults\.nfnet)$' |
    grep -v '^src/target/driver_test/' |
    while read -r path; do
        mkdir -p "$new/$(dirname "$path")"
        git -C "$fw" show "$commit:$path" > "$new/$path"
    done
chmod 755 "$new"
rm -rf "$fixtures/firmware"
mv "$new" "$fixtures/firmware"

run nfutil catalog import "$board" "$fixtures/examples/bench/catalog"
run nfutil catalog import "$native" "$fixtures/sim/catalog"

rm -rf "$fixtures/examples/bench/build"
run nfbuild "$fixtures/examples/bench/bench.nfproj" --out "$fixtures/examples/bench/build"

sed -i -E "s/^(Firmware commit: )\`[0-9a-f]{40}\`/\1\`$commit\`/" "$fixtures/README.md"
if ! grep -qF "Firmware commit: \`$commit\`" "$fixtures/README.md"; then
    echo "[fixture error]: Missing line 'Firmware commit' in $fixtures/README.md" >&2
    exit 1
fi

git status --short -- "$fixtures"
