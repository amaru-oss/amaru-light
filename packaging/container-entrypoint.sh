#!/bin/bash
# Container entrypoint: activate the ripwire agent skills for Claude Code and
# Codex in the runtime user's home, choose the settings, start Wanaku, then
# start amaru.
#
# The home directory is usually a volume, so the skills are activated at each
# start rather than at build time. The installer is idempotent: it links the
# skills shipped in the image and prunes the ones it created before. Set
# AMARU_RIPWIRE_SKILLS=0 to skip this step.
set -eu
skills=/usr/local/share/ripwire/skills/install.sh
if [ "${AMARU_RIPWIRE_SKILLS:-1}" != 0 ] && [ -x "$skills" ]; then
    for client in --claude --codex; do
        "$skills" "$client" >/dev/null 2>&1 \
            || echo "entrypoint: ripwire skills installer $client failed; continuing" >&2
    done
fi
# A daemon file mounted at /config/amaru.yaml is read. Without one,
# the daemon starts with its defaults, keeps its state on the /data volume,
# listens on every address, and is set up on the web page.
if [ -z "${AMARU_CONFIG:-}" ] && [ -f /config/amaru.yaml ]; then
    export AMARU_CONFIG=/config/amaru.yaml
fi
if [ -z "${AMARU_CONFIG:-}" ]; then
    export AMARU_STATE_DIR="${AMARU_STATE_DIR:-/data}"
    export AMARU_LISTEN="${AMARU_LISTEN:-0.0.0.0:8765}"
fi

# Settings as code: each time the daemon starts, what changed in these files
# since the last start is stored. A change on the web page stays until the
# image brings another value for that setting. A file that cannot be applied
# stops the start, before any ticket runs on other settings than it asks for.
case " $* " in
*" serve "*)
    if [ -f /config/amaru-config.yaml ]; then
        if [ -f /config/project.yaml ]; then
            /app/bin/amaru config apply --changes /config/amaru-config.yaml /config/project.yaml
        else
            /app/bin/amaru config apply --changes /config/amaru-config.yaml
        fi
    fi
    ;;
esac

# Wanaku, the MCP gateway every agent reaches its MCP servers through, runs
# next to the daemon unless AMARU_WANAKU=0. The daemon reads AMARU_WANAKU
# too, so the one switch turns both off: agents then get their servers
# directly. Wanaku uses /config/wanaku.yaml when there is one, else the
# bundled /app/wanaku.yaml, and keeps its forwards and audit log on /data.
if [ "${AMARU_WANAKU:-1}" = 0 ]; then
    export AMARU_WANAKU=0
    exec /app/bin/amaru "$@"
fi
export AMARU_WANAKU=1
wanaku_config=/app/wanaku.yaml
if [ -f /config/wanaku.yaml ]; then
    wanaku_config=/config/wanaku.yaml
fi
export WANAKU_PERSIST_PATH="${WANAKU_PERSIST_PATH:-/data/wanaku}"
mkdir -p "$WANAKU_PERSIST_PATH"

wanaku_pid=
start_wanaku() {
    wanaku-server --wanaku-config "$wanaku_config" &
    wanaku_pid=$!
}

# Wait until the management API answers, so that the daemon can register
# its forwards at once.
start_wanaku
for attempt in $(seq 1 60); do
    if curl -fsS -o /dev/null --max-time 2 http://127.0.0.1:8080/healthz 2>/dev/null; then
        break
    fi
    if ! kill -0 "$wanaku_pid" 2>/dev/null; then
        wait "$wanaku_pid" || true
        echo "entrypoint: Wanaku did not start; set AMARU_WANAKU=0 to run without it" >&2
        exit 1
    fi
    if [ "$attempt" = 60 ]; then
        echo "entrypoint: Wanaku did not answer on :8080/healthz in 30 seconds; starting amaru anyway; it retries registering the forwards for about a minute" >&2
    fi
    sleep 0.5
done

# The daemon and Wanaku stop cleanly on SIGTERM; Wanaku saves its state,
# which takes up to 10 seconds. A stop signal goes to both, and the
# entrypoint waits for both; `podman stop` needs a timeout over 10 seconds
# for that (`--stop-timeout 30` on `run`, or `podman stop -t 30`).
/app/bin/amaru "$@" &
amaru_pid=$!
stopping=0
stop_both() {
    stopping=1
    kill -TERM "$amaru_pid" 2>/dev/null || true
    kill -TERM "$wanaku_pid" 2>/dev/null || true
}
trap stop_both TERM INT

# A Wanaku that exits on its own is started again, and says so in the log:
# meanwhile every MCP call of an agent fails, and no turn falls back to the
# servers' own addresses. The container ends with the daemon.
amaru_status=
while :; do
    status=0
    wait -n "$amaru_pid" "$wanaku_pid" || status=$?
    if [ "$stopping" = 1 ]; then
        break
    fi
    if ! kill -0 "$amaru_pid" 2>/dev/null; then
        amaru_status=$status
        stop_both
        break
    fi
    echo "entrypoint: Wanaku exited with status $status; starting it again in 5 seconds" >&2
    sleep 5
    if [ "$stopping" = 1 ]; then
        break
    fi
    start_wanaku
done

if [ -z "$amaru_status" ]; then
    amaru_status=0
    wait "$amaru_pid" || amaru_status=$?
fi
wait "$wanaku_pid" 2>/dev/null || true
exit "$amaru_status"
