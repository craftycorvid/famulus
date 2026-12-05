#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Asks Gatekeeper about a notarized disk image and the app copied out of it.
# Both must be accepted with "source=Notarized Developer ID". spctl's
# "origin=" line is left out: it names the certificate holder, and CI logs of
# a public repository are public.
#
# Usage: assess.sh <file.dmg> <Famulus.app>
set -euo pipefail

dmg=${1:?usage: assess.sh <file.dmg> <Famulus.app>}
app=${2:?usage: assess.sh <file.dmg> <Famulus.app>}

# assess <path> <spctl options...>
assess() {
    local path=$1 out
    shift
    if ! out=$(spctl --assess --verbose=2 "$@" "$path" 2>&1); then
        printf '%s\n' "$out" | grep -v '^origin=' >&2 || true
        echo "assess.sh: Gatekeeper rejects $path" >&2
        return 1
    fi
    printf '%s\n' "$out" | grep -v '^origin=' || true
    case "$out" in
        *"source=Notarized Developer ID"*) ;;
        *)
            echo "assess.sh: $path is accepted, but not as notarized" >&2
            return 1
            ;;
    esac
}

# A disk image is assessed as a document to open, by its own signature;
# "--type install" is for installer packages.
assess "$dmg" --type open --context context:primary-signature
assess "$app" --type execute
