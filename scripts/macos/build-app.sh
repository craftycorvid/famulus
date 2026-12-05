#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds famulus, famulusd and famulusctl for Apple silicon and Intel, merges
# them into universal binaries and lays out an unsigned dist/Famulus.app.
#
#   FAMULUS_BUILD_NUMBER  CFBundleVersion (default: the number of commits on HEAD)
#
# Works with the bash 3.2 that macOS ships.
set -euo pipefail
cd "$(dirname "$0")/../.."

targets="aarch64-apple-darwin x86_64-apple-darwin"
binaries="famulus famulusd famulusctl"
universal=target/universal-apple-darwin/release
export MACOSX_DEPLOYMENT_TARGET=11.0

# shellcheck disable=SC2086 # word splitting is the point
rustup target add $targets
for target in $targets; do
    cargo build --release --locked --target "$target" -p famulus -p famulusd -p famulusctl
done
cargo build --release --locked -p famulus-bundle

mkdir -p "$universal"
for bin in $binaries; do
    lipo -create -output "$universal/$bin" \
        "target/aarch64-apple-darwin/release/$bin" "target/x86_64-apple-darwin/release/$bin"
    archs=$(lipo -archs "$universal/$bin")
    # -verify_arch exits 0 only if every architecture named is in the file.
    if ! lipo "$universal/$bin" -verify_arch arm64 x86_64; then
        echo "build-app.sh: $bin is not universal ($archs)" >&2
        exit 1
    fi
    echo "$bin: $archs"
done

build=${FAMULUS_BUILD_NUMBER:-$(git rev-list --count HEAD)}
mkdir -p dist
target/release/famulus-bundle --bin-dir "$universal" --out dist/Famulus.app --build "$build"
