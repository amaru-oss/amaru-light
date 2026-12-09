#!/bin/sh
# Installs the amaru-bot command from an Amaru Light release, without Rust
# or a clone of this repository:
#
#   curl -fsSL https://raw.githubusercontent.com/amaru-oss/amaru-light/main/install-amaru-bot.sh | sh
#
# Options, after `sh -s --` when piped (`... | sh -s -- --version early-access`):
#
#   --version <v>   the release to install from: latest (the newest release,
#                   the default), early-access, or a version such as 0.2.0
#   --prefix <dir>  install into <dir>/bin (default: ~/.local)
#
# Run it again to update. AMARU_BOT_VERSION and AMARU_BOT_PREFIX set the same
# as the options; AMARU_BOT_RELEASES_URL replaces the releases location
# (default: https://github.com/amaru-oss/amaru-light/releases).
#
# It downloads the release archive for this system (Linux or macOS, x86_64 or
# aarch64) with curl or wget, checks it against the release's
# checksums_sha256.txt, and installs its bin/amaru-bot as
# <prefix>/bin/amaru-bot. It needs no root unless the prefix does, and it
# never asks for or touches a token.
set -eu

# Everything runs from main, called on the last line, so that a download
# cut short runs nothing.
main() {
    version=${AMARU_BOT_VERSION:-latest}
    prefix=${AMARU_BOT_PREFIX:-$HOME/.local}
    while [ $# -gt 0 ]; do
        case "$1" in
            --version) [ $# -ge 2 ] || fail "--version needs a version"; version=$2; shift 2 ;;
            --version=*) version=${1#--version=}; shift ;;
            --prefix) [ $# -ge 2 ] || fail "--prefix needs a directory"; prefix=$2; shift 2 ;;
            --prefix=*) prefix=${1#--prefix=}; shift ;;
            -h|--help)
                echo "usage: install-amaru-bot.sh [--version latest|early-access|X.Y.Z] [--prefix <dir>]"
                exit 0 ;;
            *) fail "unknown option: $1 (options: --version <v>, --prefix <dir>)" ;;
        esac
    done
    releases=${AMARU_BOT_RELEASES_URL:-https://github.com/amaru-oss/amaru-light/releases}
    case "$version" in
        latest) download=$releases/latest/download ;;
        *) download=$releases/download/$version ;;
    esac
    target=$(target)
    dest=$prefix/bin/amaru-bot

    work=$(mktemp -d "${TMPDIR:-/tmp}/amaru-bot.XXXXXX")
    trap 'rm -rf "$work"' EXIT INT TERM

    fetch "$download/checksums_sha256.txt" "$work/checksums"
    # The archive for this target: amaru-<version>-<target>.tar.gz.
    line=$(grep -E "[[:space:]]\*?amaru-[^[:space:]]+-$target\.tar\.gz\$" "$work/checksums" | head -n 1)
    [ -n "$line" ] || fail "release $version has no archive for $target"
    sum=${line%%[[:space:]]*}
    archive=${line##*[[:space:]]}
    archive=${archive#\*}
    fetch "$download/$archive" "$work/$archive"
    [ "$(sha256 "$work/$archive")" = "$sum" ] || fail "$archive does not match its checksum"

    tar -xzf "$work/$archive" -C "$work" || fail "could not unpack $archive"
    binary=$(find "$work" -path '*/bin/amaru-bot' -type f | head -n 1)
    [ -n "$binary" ] \
        || fail "release $version has no amaru-bot (it ships from 0.2.0; try --version early-access)"
    "$binary" --version >/dev/null 2>&1 || fail "the amaru-bot of $archive does not run on this system"

    mkdir -p "$prefix/bin" || fail "could not create $prefix/bin"
    # Write next to the target, then rename, so a running copy is not cut.
    if ! { cp "$binary" "$dest.new.$$" && chmod 755 "$dest.new.$$" && mv -f "$dest.new.$$" "$dest"; }; then
        rm -f "$dest.new.$$"
        fail "could not write $dest"
    fi
    echo "Installed $dest ($("$dest" --version))"

    case ":$PATH:" in
        *":$prefix/bin:"*) ;;
        *) echo "Note: $prefix/bin is not in your PATH; add it, for example:"
           echo "  export PATH=\"$prefix/bin:\$PATH\"" ;;
    esac
    if [ ! -f "${AMARU_BOT_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/amaru-bot/config}" ]; then
        echo "Next: amaru-bot init    (stores your bot's token), then: amaru-bot run <bot>"
    fi
}

# The Rust target triple of the release archive for this system.
target() {
    case "$(uname -m)" in
        x86_64|amd64) arch=x86_64 ;;
        aarch64|arm64) arch=aarch64 ;;
        *) fail "no release for the CPU $(uname -m) (x86_64 and aarch64 only)" ;;
    esac
    case "$(uname -s)" in
        Linux) echo "$arch-unknown-linux-gnu" ;;
        Darwin) echo "$arch-apple-darwin" ;;
        *) fail "no release for $(uname -s) (Linux and macOS only)" ;;
    esac
}

# fetch <url> <file>
fetch() {
    echo "Downloading $1"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL -o "$2" "$1" || fail "could not download $1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$2" "$1" || fail "could not download $1"
    else
        fail "needs curl or wget"
    fi
}

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    else
        shasum -a 256 "$1" | cut -d ' ' -f 1
    fi
}

fail() {
    echo "install-amaru-bot.sh: $*" >&2
    exit 1
}

main "$@"
