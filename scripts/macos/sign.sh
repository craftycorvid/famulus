#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Signs Famulus.app from the inside out with the hardened runtime: the two
# helpers, each with its own identifier, then the bundle (and so its main
# executable, famulus). Never --deep.
#
#   FAMULUS_SIGN_IDENTITY  codesigning identity; without it, signs ad-hoc
#   FAMULUS_KEYCHAIN       keychain holding the identity (CI's temporary one)
#
# Usage: sign.sh <Famulus.app>
set -euo pipefail

app=${1:?usage: sign.sh <Famulus.app>}
bundle_id=io.github.craftycorvid.Famulus

if [ -n "${FAMULUS_SIGN_IDENTITY:-}" ]; then
    flags=(--force --options runtime --timestamp --sign "$FAMULUS_SIGN_IDENTITY")
else
    echo "sign.sh: FAMULUS_SIGN_IDENTITY isn't set; signing ad-hoc" >&2
    flags=(--force --options runtime --sign -)
fi
if [ -n "${FAMULUS_KEYCHAIN:-}" ]; then
    flags+=(--keychain "$FAMULUS_KEYCHAIN")
fi

for helper in famulusd famulusctl; do
    codesign "${flags[@]}" --identifier "$bundle_id.$helper" "$app/Contents/MacOS/$helper"
done
codesign "${flags[@]}" "$app"

for code in "$app/Contents/MacOS/famulusd" "$app/Contents/MacOS/famulusctl" "$app"; do
    codesign --verify --strict --verbose=2 "$code"
done
# Not the Authority or TeamIdentifier lines: they name the certificate holder,
# and CI logs of a public repository are public. CodeDirectory's flags show
# the hardened runtime ("runtime").
codesign --display --verbose=2 "$app" 2>&1 | grep -E '^(Identifier|Format|CodeDirectory|Signature)=' || true
