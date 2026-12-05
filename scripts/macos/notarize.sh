#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Submits Famulus.app (zipped) or a disk image to Apple's notary service,
# waits, shows Apple's log if it is rejected, then staples the ticket.
#
# Credentials, either:
#   FAMULUS_NOTARY_PROFILE  a keychain profile from `xcrun notarytool store-credentials`
# or an App Store Connect API key:
#   APPLE_API_KEY_PATH, APPLE_API_KEY_ID, APPLE_API_ISSUER_ID
#
# Usage: notarize.sh <Famulus.app | file.dmg>
set -euo pipefail

file=${1:?usage: notarize.sh <Famulus.app | file.dmg>}

if [ -n "${FAMULUS_NOTARY_PROFILE:-}" ]; then
    auth=(--keychain-profile "$FAMULUS_NOTARY_PROFILE")
elif [ -n "${APPLE_API_KEY_PATH:-}" ]; then
    auth=(--key "$APPLE_API_KEY_PATH" --key-id "${APPLE_API_KEY_ID:?}" --issuer "${APPLE_API_ISSUER_ID:?}")
else
    echo "notarize.sh: set FAMULUS_NOTARY_PROFILE, or APPLE_API_KEY_PATH, APPLE_API_KEY_ID and APPLE_API_ISSUER_ID" >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
case "$file" in
    *.app)
        submission="$work/$(basename "$file" .app).zip"
        ditto -c -k --keepParent "$file" "$submission"
        ;;
    *) submission=$file ;;
esac

result="$work/result.json"
xcrun notarytool submit "$submission" "${auth[@]}" --wait --output-format json > "$result" || true
status=$(plutil -extract status raw -o - "$result" 2>/dev/null || echo unknown)
echo "notarize.sh: $(basename "$file"): $status"
if [ "$status" != "Accepted" ]; then
    cat "$result" >&2
    id=$(plutil -extract id raw -o - "$result" 2>/dev/null || true)
    if [ -n "$id" ]; then
        xcrun notarytool log "$id" "${auth[@]}" >&2 || true
    fi
    exit 1
fi

xcrun stapler staple "$file"
xcrun stapler validate "$file"
