#!/bin/sh
# Screenshots of the web page of a commit, into web/screenshots/. The
# page's code is untrusted and never touches the host: the committed web/
# folder is piped into a container volume, its dependencies install without
# install scripts and only from the npm registry, and the page is built and
# captured without network access and without any host folder. A last
# container, which runs no code of the page, copies out only the PNG files.
# This script and the Makefile run on the host: on a pull request's branch,
# check that the pull request does not change them.
# `make attach-screenshots PR=<number>` posts them.
#
# Usage: scripts/screenshots.sh [git revision | pull request number]
#        (default HEAD: the checked-out commit, without uncommitted changes)
# Environment: RUNTIME (podman or docker; default podman if installed),
#              SCREENS (comma-separated screen names; default all).
set -eu
if [ -z "${RUNTIME:-}" ]; then
    if command -v podman >/dev/null 2>&1; then RUNTIME=podman; else RUNTIME=docker; fi
fi

fail() {
    printf 'screenshots: %s\n' "$1" >&2
    exit 1
}

target=${1:-HEAD}
case $target in
    *[!0-9]*)
        commit=$(git rev-parse --verify "$target^{commit}") || fail "unknown revision $target"
        ;;
    *)
        # The pull request's head, fetched from the remote of the repository
        # gh works with, without checking it out.
        repo=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
        remote=$(git remote -v | awk -v r="$repo" '$1 != "" && index($2, r) { print $1; exit }')
        [ -n "$remote" ] || fail "no git remote points at $repo"
        git fetch --quiet "$remote" "refs/pull/$target/head"
        commit=$(git rev-parse FETCH_HEAD)
        ;;
esac

# The image must match the exact @playwright/test version of this checkout.
version=$(tr -d '\r' <web/package.json |
    sed -n 's/^[[:space:]]*"@playwright\/test":[[:space:]]*"\([0-9][0-9.]*\)",*[[:space:]]*$/\1/p' | head -n 1)
[ -n "$version" ] || fail 'web/package.json must pin an exact @playwright/test version'
image="mcr.microsoft.com/playwright:v$version-noble"

out="$PWD/web/screenshots"
rm -rf "$out"
mkdir -p "$out"

name="amaru-screenshots-$$"
volume="$name"
cleanup() {
    "$RUNTIME" rm -f "$name" >/dev/null 2>&1 || true
    "$RUNTIME" volume rm -f "$volume" >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' HUP INT TERM
"$RUNTIME" volume create "$volume" >/dev/null

limits="--init --memory=4g --pids-limit=2048"

# 1. Unpack the committed web/ folder and install its dependencies, with
#    network access but without any package's scripts, without the pull
#    request's npm settings, and only from the npm registry.
# shellcheck disable=SC2086
git archive --format=tar "$commit:web" |
    "$RUNTIME" run --rm -i --name "$name" $limits -v "$volume:/work" -w /work "$image" \
        sh -c 'tar -xf - && rm -f .npmrc &&
            if grep "\"resolved\":" package-lock.json | grep -v "\"https://registry.npmjs.org/"; then
                echo "screenshots: package-lock.json resolves packages outside the npm registry" >&2; exit 1
            fi &&
            npm ci --ignore-scripts --no-audit --no-fund --registry=https://registry.npmjs.org/'

# 2. Build the page and take the screenshots, without network access.
status=0
# shellcheck disable=SC2086
"$RUNTIME" run --rm --name "$name" $limits --network=none -v "$volume:/work" -w /work \
    -e SCREENS="${SCREENS:-}" "$image" \
    sh -c 'npx vite build --logLevel warn && npx playwright test' || status=$?

# 3. Copy out the screenshots: regular files with the names the spec
#    gives, nothing else. Only the image's own tools run here.
owner=''
if [ "$RUNTIME" = docker ]; then owner="$(id -u):$(id -g)"; fi
# shellcheck disable=SC2086
"$RUNTIME" run --rm --name "$name" $limits --network=none \
    -v "$volume:/work:ro" -v "$out:/out:Z" -e OWNER="$owner" "$image" \
    sh -c 'for f in /work/screenshots/*.png; do
            n=$(basename "$f")
            if [ -f "$f" ] && [ ! -L "$f" ] && printf "%s\n" "$n" | grep -Eqx "[a-z0-9-]+-(light|dark|mobile)\.png"; then
                cp "$f" "/out/$n"
            fi
        done
        if [ -n "$OWNER" ]; then chown -R "$OWNER" /out; fi'

[ "$status" -eq 0 ] || fail "the screenshots failed; the ones taken are in $out, but cannot be attached"
# The commit the screenshots show; attach-screenshots checks it.
printf '%s\n' "$commit" >"$out/COMMIT"
printf 'screenshots: %s, of %s\n' "$out" "$commit"
