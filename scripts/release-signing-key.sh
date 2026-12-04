#!/bin/sh
# Print the JReleaser signing settings in the format of $GITHUB_ENV.
#
# They come from GPG_PUBLIC_KEY, GPG_PRIVATE_KEY and GPG_PASSPHRASE (the
# repository secrets). A dry run without those secrets gets a throwaway key,
# so it can check everything but the real signature; a real release without
# them fails here, before it publishes anything.
#
# Usage: scripts/release-signing-key.sh >> "$GITHUB_ENV"
# Environment: GPG_PUBLIC_KEY, GPG_PRIVATE_KEY, GPG_PASSPHRASE, DRY_RUN.
set -eu

emit() {
    delimiter="EOF_$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
    printf '%s<<%s\n%s\n%s\n' "$1" "$delimiter" "$2" "$delimiter"
}

if [ -n "${GPG_PRIVATE_KEY:-}" ]; then
    [ -n "${GPG_PUBLIC_KEY:-}" ] || { echo 'release-signing-key: GPG_PUBLIC_KEY is not set' >&2; exit 1; }
    emit JRELEASER_GPG_PUBLIC_KEY "$GPG_PUBLIC_KEY"
    emit JRELEASER_GPG_SECRET_KEY "$GPG_PRIVATE_KEY"
    emit JRELEASER_GPG_PASSPHRASE "${GPG_PASSPHRASE:-}"
    exit 0
fi
if [ "${DRY_RUN:-false}" != true ]; then
    echo 'release-signing-key: set the GPG_PUBLIC_KEY, GPG_PRIVATE_KEY and GPG_PASSPHRASE secrets to sign a release' >&2
    exit 1
fi

echo 'release-signing-key: dry run without signing secrets, using a throwaway key' >&2
GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'rm -rf "$GNUPGHOME"' EXIT HUP INT TERM
passphrase=dry-run
gpg --batch --quiet --pinentry-mode loopback --passphrase "$passphrase" \
    --quick-generate-key 'Amaru Light dry run <dry-run@invalid>' rsa3072 sign never
emit JRELEASER_GPG_PUBLIC_KEY "$(gpg --batch --armor --export)"
emit JRELEASER_GPG_SECRET_KEY "$(gpg --batch --pinentry-mode loopback --passphrase "$passphrase" --armor --export-secret-keys)"
emit JRELEASER_GPG_PASSPHRASE "$passphrase"
