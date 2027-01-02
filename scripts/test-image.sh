#!/bin/sh
# Smoke test for the base image. It checks the tools and the user, then
# starts the daemon with the example settings and checks that it keeps
# running, that the entrypoint activated the ripwire skills, that it
# created its database and that the web interface answers. Run it from the
# repository root, or use `make image-check`.
#
# Usage: scripts/test-image.sh [image]
# Environment: RUNTIME (podman or docker; default podman if installed).
set -eu
image=${1:-localhost/amaru-light:latest}
if [ -z "${RUNTIME:-}" ]; then
    if command -v podman >/dev/null 2>&1; then RUNTIME=podman; else RUNTIME=docker; fi
fi
name="amaru-image-check-$$"

fail() {
    printf 'test-image: %s\n' "$1" >&2
    "$RUNTIME" logs "$name" >&2 2>&1 || true
    exit 1
}

cleanup() {
    "$RUNTIME" rm -f "$name" >/dev/null 2>&1 || true
}
trap cleanup EXIT HUP INT TERM

# The tools that the image must contain, run without the entrypoint.
for tool in "git --version" "gh --version" "curl --version" "patch --version" "rg --version" "find --version" "bwrap --version" "awk --version" "jq --version" "unzip -v" "node --version" "npm --version" "ripwire --version" "wanaku-server --version" "amaru-guard --version" "/app/bin/amaru --version"; do
    # shellcheck disable=SC2086
    "$RUNTIME" run --rm --entrypoint "" "$image" $tool >/dev/null \
        || fail "'$tool' does not run in the image"
done

# Kimi Code has the highest requirement of the agent CLIs.
"$RUNTIME" run --rm --entrypoint "" "$image" node -e '
    const [major, minor] = process.versions.node.split(".").map(Number);
    process.exit(major > 24 || (major === 24 && minor >= 15) ? 0 : 1)' \
    || fail "Node.js is older than 24.15, which Kimi Code needs"

# Start the daemon on the example settings, with the state on /data. With no
# token every poll fails, which the daemon must survive.
"$RUNTIME" run -d --name "$name" --entrypoint /bin/sh "$image" -c '
    sed -e "s|^state_dir: .*|state_dir: /data|" -e "s|^  listen: 127.0.0.1:|  listen: 0.0.0.0:|" \
        /app/examples/amaru.yaml > /config/amaru.yaml
    # The guard downloads its model at the first start; the smoke test
    # checks the daemon without it.
    sed -e "s|^  guard_enabled: .*|  guard_enabled: false|" \
        /app/examples/daemon.yaml > /config/amaru-config.yaml
    cp /app/examples/project.yaml /config/project.yaml
    exec /app/entrypoint --config /config/amaru.yaml serve' >/dev/null

attempt=0
until "$RUNTIME" exec "$name" test -f /data/amaru.db 2>/dev/null; do
    attempt=$((attempt + 1))
    [ "$attempt" -lt 30 ] || fail "the daemon did not create /data/amaru.db in 30 seconds"
    "$RUNTIME" container inspect -f '{{.State.Running}}' "$name" | grep -qx true \
        || fail "the container stopped"
    sleep 1
done
sleep 3
"$RUNTIME" container inspect -f '{{.State.Running}}' "$name" | grep -qx true \
    || fail "the daemon exited"

[ "$("$RUNTIME" exec "$name" id -un)" = amaru ] || fail "the image does not run as amaru"
"$RUNTIME" exec "$name" test -d /home/amaru/.claude/skills \
    || fail "the entrypoint did not activate the ripwire skills for Claude Code"
"$RUNTIME" exec "$name" test -d /home/amaru/.agents/skills \
    || fail "the entrypoint did not activate the ripwire skills for Codex"
"$RUNTIME" exec "$name" test -e /home/amaru/.claude/agents/ripwire-locator.md \
    || fail "the entrypoint did not install the ripwire-locator subagent for Claude Code"

# The web interface, asked from inside the container with bash alone.
"$RUNTIME" exec "$name" bash -c '
    exec 3<>/dev/tcp/127.0.0.1/8765
    printf "GET /api/health HTTP/1.0\r\n\r\n" >&3
    cat <&3' | grep -q '"ok":true' || fail "the web interface does not answer on port 8765"

# Wanaku runs next to the daemon, answers on 8080 and keeps its state on
# /data; a stop signal stops both cleanly.
"$RUNTIME" exec "$name" pgrep -x wanaku-server >/dev/null || fail "Wanaku does not run"
"$RUNTIME" exec "$name" curl -fsS -o /dev/null --max-time 10 http://127.0.0.1:8080/healthz \
    || fail "Wanaku does not answer /healthz on port 8080"
"$RUNTIME" exec "$name" test -d /data/wanaku || fail "Wanaku does not keep its state in /data/wanaku"
"$RUNTIME" stop -t 30 "$name" >/dev/null
[ "$("$RUNTIME" container inspect -f '{{.State.ExitCode}}' "$name")" = 0 ] \
    || fail "the daemon and Wanaku did not stop cleanly"

# Without a settings file the daemon starts on /data, listens on every
# address and makes an API token, which the API then requires. With
# AMARU_WANAKU=0, Wanaku does not start. The guard is on by default, and the
# web interface waits for the download of its model, however slow that is.
# Without a network the download fails at once, and the daemon starts anyway.
"$RUNTIME" rm -f "$name" >/dev/null
"$RUNTIME" run -d --name "$name" --network none \
    -e AMARU_RIPWIRE_SKILLS=0 -e AMARU_WANAKU=0 "$image" >/dev/null
attempt=0
until "$RUNTIME" exec "$name" test -f /data/web-token 2>/dev/null; do
    attempt=$((attempt + 1))
    [ "$attempt" -lt 30 ] || fail "the daemon without settings did not start in 30 seconds"
    sleep 1
done
"$RUNTIME" exec "$name" bash -c '
    exec 3<>/dev/tcp/127.0.0.1/8765
    printf "GET /api/setup HTTP/1.0\r\n\r\n" >&3
    cat <&3' | grep -q " 401 " || fail "the API answers without the token"
"$RUNTIME" exec "$name" pgrep -x wanaku-server >/dev/null \
    && fail "Wanaku runs although AMARU_WANAKU=0"

printf 'OK: %s\n' "$image"
