#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The whole chain on a Mac: universal build, Famulus.app, signing, disk image,
# and notarization when credentials are set. The result is in dist/.
#
#   FAMULUS_SIGN_IDENTITY   e.g. the "Developer ID Application: …" identity; ad-hoc without it
#   FAMULUS_NOTARY_PROFILE  a notarytool keychain profile; without it, nothing is notarized
#   FAMULUS_BUILD_NUMBER    CFBundleVersion (default: the number of commits on HEAD)
#
# Usage: scripts/macos/package.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../.."

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
dmg="dist/Famulus-$version.dmg"
notarize=no
if [ -n "${FAMULUS_SIGN_IDENTITY:-}" ] && { [ -n "${FAMULUS_NOTARY_PROFILE:-}" ] || [ -n "${APPLE_API_KEY_PATH:-}" ]; }; then
    notarize=yes
fi

"$here/build-app.sh"
"$here/sign.sh" dist/Famulus.app
if [ "$notarize" = yes ]; then
    "$here/notarize.sh" dist/Famulus.app
fi
"$here/dmg.sh" dist/Famulus.app "$dmg"
if [ "$notarize" = yes ]; then
    "$here/notarize.sh" "$dmg"
    spctl --assess --type install --verbose=2 "$dmg"
    spctl --assess --type execute --verbose=2 dist/Famulus.app
else
    echo "package.sh: not notarized (needs FAMULUS_SIGN_IDENTITY and FAMULUS_NOTARY_PROFILE)" >&2
fi
echo "$dmg"
