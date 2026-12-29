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
# Checks formatting, lints and tests of the workspace, the dependencies of
# nfbuild, and that the programs without a window depend on no crate of the editor. Builds
# offline, from a cargo source replacement or the local registry cache, unless
# --online is given.
#
#   scripts/ci.sh [--online]

set -euo pipefail

net=(--offline)
for arg in "$@"; do
    case $arg in
        --online) net=() ;;
        *)
            echo "[usage error]: Unknown argument \`$arg\`" >&2
            exit 2
            ;;
    esac
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."

cargo fmt --all --check
cargo clippy "${net[@]}" --locked --workspace --all-targets -- -D warnings
cargo test "${net[@]}" --locked --workspace

# nfbuild is meant to be reviewed as a whole, so a new dependency is a change of
# the list. Names only: versions are in Cargo.lock.
dependencies=$(cargo tree "${net[@]}" --locked -p nfbuild -e normal --target all --prefix none --format '{p}' |
    cut -d ' ' -f 1 | LC_ALL=C sort -u)
if ! diff -u scripts/nfbuild-dependencies.txt - <<< "$dependencies"; then
    echo "[dependency error]: Unexpected dependencies of nfbuild, expected those of scripts/nfbuild-dependencies.txt" >&2
    exit 1
fi

# These programs run on machines without a display. Every GUI crate of the
# workspace depends on one of the listed crates. Only the editor listens on a port,
# with axum.
for program in nfbuild nfdevice nflsp nfmcp nfsim nfutil; do
    dependencies=$(cargo tree "${net[@]}" --locked -p "$program" -e normal,build --target all --prefix none --format '{p}')
    if found=$(cut -d ' ' -f 1 <<< "$dependencies" | LC_ALL=C sort -u | grep -xE 'axum|eframe|egui|wgpu|winit'); then
        echo "[dependency error]: Unexpected crates of the editor in $program: ${found//$'\n'/, }" >&2
        exit 1
    fi
done
