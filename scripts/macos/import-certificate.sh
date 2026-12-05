#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# CI only: imports the Developer ID Application certificate into a new
# keychain with a random password, and prints the identity's SHA-1 hash (so
# the certificate holder's name never needs to appear in the repository).
#
#   MACOS_CERTIFICATE_P12_BASE64  the .p12 (certificate and private key), base64
#   MACOS_CERTIFICATE_PASSWORD    its export password
#
# Usage: import-certificate.sh <keychain path>    (delete it with `security delete-keychain`)
set -euo pipefail

keychain=${1:?usage: import-certificate.sh <keychain path>}
: "${MACOS_CERTIFICATE_P12_BASE64:?}" "${MACOS_CERTIFICATE_PASSWORD:?}"

password=$(openssl rand -base64 24)
p12=$(mktemp)
trap 'rm -f "$p12"' EXIT
printf '%s' "$MACOS_CERTIFICATE_P12_BASE64" | base64 --decode > "$p12"

security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >&2
# Let codesign use the key without a prompt.
security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" > /dev/null
# Put the keychain on the search list, keeping the existing ones.
existing=$(security list-keychains -d user | tr -d '"')
# shellcheck disable=SC2086 # one keychain path per word
security list-keychains -d user -s "$keychain" $existing

identity=$(security find-identity -v -p codesigning "$keychain" | awk '/"Developer ID Application/ { print $2; exit }')
if [ -z "$identity" ]; then
    echo "import-certificate.sh: the certificate holds no Developer ID Application identity" >&2
    exit 1
fi
echo "$identity"
