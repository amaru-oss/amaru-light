#!/bin/sh
# Check a version before the early-access or release workflow publishes it:
# it must equal the version of the amaru-light package in Cargo.toml, fit in
# a container tag, and be a plain X.Y.Z for a release.
#
# Usage: scripts/check-version.sh early-access|release VERSION
set -eu
channel=${1:?Usage: scripts/check-version.sh early-access|release VERSION}
version=${2:?Usage: scripts/check-version.sh early-access|release VERSION}
fail() { printf 'check-version: %s\n' "$1" >&2; exit 1; }

package=$(cargo metadata --locked --no-deps --format-version 1 \
    | jq -r '.packages[] | select(.name == "amaru-light") | .version')
[ "$version" = "$package" ] \
    || fail "version $version does not match the amaru-light version in Cargo.toml: $package"
printf '%s\n' "$version" | grep -Eq '^[0-9A-Za-z][0-9A-Za-z._-]{0,127}$' \
    || fail "version $version cannot be used as a container tag"
case "$channel" in
    release)
        printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' \
            || fail "a release version must be X.Y.Z, not $version" ;;
    early-access) ;;
    *) fail "unknown channel $channel (early-access or release)" ;;
esac
printf 'Version %s (%s) matches Cargo.toml\n' "$version" "$channel"
