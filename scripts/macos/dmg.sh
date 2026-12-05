#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Makes a compressed disk image holding Famulus.app and a link to
# /Applications. With FAMULUS_SIGN_IDENTITY set, signs the image too.
#
# Usage: dmg.sh <Famulus.app> <out.dmg>
set -euo pipefail

app=${1:?usage: dmg.sh <Famulus.app> <out.dmg>}
dmg=${2:?usage: dmg.sh <Famulus.app> <out.dmg>}

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
# ditto keeps signatures, stapled tickets and extended attributes.
ditto "$app" "$stage/Famulus.app"
ln -s /Applications "$stage/Applications"

rm -f "$dmg"
hdiutil create -volname Famulus -srcfolder "$stage" -ov -format UDZO "$dmg"

if [ -n "${FAMULUS_SIGN_IDENTITY:-}" ]; then
    flags=(--force --timestamp --sign "$FAMULUS_SIGN_IDENTITY")
    if [ -n "${FAMULUS_KEYCHAIN:-}" ]; then
        flags+=(--keychain "$FAMULUS_KEYCHAIN")
    fi
    codesign "${flags[@]}" "$dmg"
    codesign --verify --strict --verbose=2 "$dmg"
fi
echo "$dmg"
