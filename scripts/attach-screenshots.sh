#!/bin/sh
# Posts the screenshots of web/screenshots/ (from `make screenshots`) on a
# pull request, as one comment with the images attached. It refuses
# screenshots of anything but the pull request's head commit, and attaches
# only regular PNG files with the names the screenshot script gives. Needs gh,
# signed in with push access to the repository. Run it from the repository
# root, or use `make attach-screenshots PR=<number>`.
#
# Usage: scripts/attach-screenshots.sh <pull request number>
set -eu

fail() {
    printf 'attach-screenshots: %s\n' "$1" >&2
    exit 1
}

pr=${1:-}
case $pr in
    '' | *[!0-9]*) fail 'give the pull request number: make attach-screenshots PR=<number>' ;;
esac
dir=web/screenshots
[ -f "$dir/COMMIT" ] || fail 'no screenshots; run make screenshots first'

taken=$(cat "$dir/COMMIT")
head=$(gh pr view "$pr" --json headRefOid --jq .headRefOid)
[ "$taken" = "$head" ] || fail "the screenshots show $taken, but the head of #$pr is $head; run make screenshots PR=$pr again"

# Only the files the screenshot script names: <screen>-<variant>.png.
body="$dir/comment.md"
{
    printf '### Screenshots\n\nTaken with `make screenshots` at %s, with made-up data.\n' "$head"
    screen=''
    for file in "$dir"/*.png; do
        name=$(basename "$file")
        case $name in
            *[!a-z0-9.-]* | -*) continue ;;
        esac
        this=${name%-*}
        variant=${name##*-}
        case $variant in
            light.png | dark.png | mobile.png) ;;
            *) continue ;;
        esac
        # A regular PNG file, never a link to some other file.
        if [ -L "$file" ] || [ ! -f "$file" ] || [ "$(head -c 4 "$file" | od -An -tx1 | tr -d ' \n')" != 89504e47 ]; then
            continue
        fi
        if [ "$this" != "$screen" ]; then
            screen=$this
            printf '\n#### %s\n\n' "$screen"
        fi
        printf '![%s, %s](./%s)\n' "$screen" "${variant%.png}" "$name"
    done
} >"$body"

# gh uploads each attached file and rewrites its reference in the body.
set --
for name in $(sed -n 's/^!\[.*\](\.\/\(.*\))$/\1/p' "$body"); do
    set -- "$@" --attach "./$name"
done
[ $# -gt 0 ] || fail "no screenshots in $dir"
cd "$dir"
gh pr comment "$pr" --body-file comment.md "$@"
