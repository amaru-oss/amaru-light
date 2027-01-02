# The ripwire release to bundle, a tag of github.com/redhat-et/ripwire, and
# the SHA-256 of its Linux archives: change the three together.
ARG RIPWIRE_VERSION=v0.7.0
ARG RIPWIRE_SHA256_X64=480494c9a0606088bec95f9fcceca82add9e5c9e3e98b60961fba012773117a3
ARG RIPWIRE_SHA256_ARM64=127e79428f0f0b7eeffedeee7b462c041c7066e8c645702999be8903ea659f6d
# The Wanaku build to bundle; a tag of quay.io/wanaku/wanaku-server, the full
# variant (with its Admin UI), built for x86_64 and aarch64. `early-access` is
# the rolling build of the next release: it moves, so pull it again before a
# local build, and set a release (such as 0.3.1) to go back to a fixed one.
ARG WANAKU_VERSION=early-access

# The web page, embedded into the daemon by the backend stage.
FROM docker.io/library/node:22-bookworm-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM docker.io/library/rust:1.98-bookworm AS backend
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY agent-cli/ agent-cli/
COPY guard/ guard/
COPY forge/ forge/
COPY support/ support/
COPY plugin/ plugin/
COPY workflow/ workflow/
# Workspace members: cargo reads their manifests, the image ships none of them.
COPY bot/ bot/
COPY runtime/ runtime/
COPY simhub/ simhub/
COPY prompts/ prompts/
COPY --from=web /web/dist web/dist
# The commit the image is built from, which `amaru --version` and the web page
# show; none when the build does not say.
ARG AMARU_REVISION=
# The prompt guard in amaru links a prebuilt ONNX Runtime that the build
# downloads. The binary is stripped: its symbols are about a fifth of it.
ENV CARGO_PROFILE_RELEASE_STRIP=symbols
RUN cargo build --release --locked -p amaru-light

# ripwire (https://github.com/redhat-et/ripwire), a code map tool that lets
# agents find the code for a task in few tokens. This is its release binary,
# which runs on any Linux with glibc 2.28 or later; compiling it takes longer
# than the rest of the image. On x86-64 it needs an x86-64-v3 CPU (AVX2).
# The agent skills are kept next to the binary; the entrypoint activates them.
FROM docker.io/library/rust:1.98-bookworm AS ripwire
ARG RIPWIRE_VERSION
ARG RIPWIRE_SHA256_X64
ARG RIPWIRE_SHA256_ARM64
RUN set -eu; \
    case "$(uname -m)" in \
        x86_64) arch=x64 sha256=$RIPWIRE_SHA256_X64 ;; \
        aarch64) arch=arm64 sha256=$RIPWIRE_SHA256_ARM64 ;; \
        *) echo "ripwire has no release for $(uname -m)" >&2; exit 1 ;; \
    esac; \
    name="ripwire-${RIPWIRE_VERSION#v}-linux-$arch"; \
    curl -fsSL --retry 3 -o /tmp/ripwire.tar.gz \
        "https://github.com/redhat-et/ripwire/releases/download/$RIPWIRE_VERSION/$name.tar.gz"; \
    echo "$sha256  /tmp/ripwire.tar.gz" | sha256sum -c -; \
    mkdir -p /src /out/share/ripwire; \
    tar -xzf /tmp/ripwire.tar.gz -C /src --strip-components=1 --no-same-owner; \
    install -D -s -t /out/bin /src/ripwire; \
    cp -R /src/skills /out/share/ripwire/skills

# Wanaku (https://github.com/wanaku-ai/wanaku), the MCP gateway every agent
# reaches its MCP servers through. The binary embeds its Admin UI. Its image
# is built on fedora-minimal:44 and this one on 45: glibc and libstdc++ keep
# their sonames, OpenSSL 3 is installed below as `openssl3-libs` (45 has
# OpenSSL 4), and scripts/test-image.sh checks that it runs.
# Its symbols are stripped here, on an image that has `strip` already.
FROM quay.io/wanaku/wanaku-server:${WANAKU_VERSION} AS wanaku-release

FROM docker.io/library/rust:1.98-bookworm AS wanaku
COPY --from=wanaku-release /usr/local/bin/wanaku-server /out/wanaku-server
RUN strip /out/wanaku-server

FROM registry.fedoraproject.org/fedora-minimal:45
# ripwire needs `libstdc++`; its skills installer needs `bash` and `diffutils`.
# The agents run shell commands that use `patch`, `rg`, `find`, `jq`, `which`,
# `ps`, `less`, `tar`, `gzip` and `unzip`.
# Jira projects are read with `curl`; the minimal image may already have it.
# Node.js and npm install the agent CLIs from the web page's Agents page:
# Amaru does not ship the CLIs themselves. Kimi Code needs Node.js 24.15 or
# later, and Fedora's unversioned `nodejs` is still 22.
# Grok Build's install script needs `awk`, and its sandbox `bwrap`.
# `wanaku-server` links OpenSSL 3 (`openssl3-libs`).
RUN microdnf install -y --setopt=install_weak_deps=0 ca-certificates gh git-core openssh-clients shadow-utils \
        bash bubblewrap diffutils libstdc++ openssl3-libs nodejs24 nodejs24-npm nodejs24-npm-bin \
        patch ripgrep findutils gawk jq which procps-ng less tar gzip unzip \
    && { command -v curl >/dev/null || microdnf install -y --setopt=install_weak_deps=0 curl; } \
    && microdnf clean all \
    && useradd --create-home --uid 1000 amaru

COPY --from=ripwire /out/bin/ripwire /usr/local/bin/ripwire
COPY --from=ripwire /out/share/ripwire/ /usr/local/share/ripwire/
COPY --from=wanaku /out/wanaku-server /usr/local/bin/wanaku-server

WORKDIR /app
COPY --from=backend /build/target/release/amaru bin/amaru
# The prompt guard, on PATH where the daemon looks for it by default: amaru
# itself, which runs the guard when it is started under this name. Its
# model is downloaded at the first start into ~/.cache/amaru-guard.
RUN ln -s /app/bin/amaru /usr/local/bin/amaru-guard
COPY examples/ examples/
COPY packaging/container-entrypoint.sh entrypoint
# Wanaku's settings: auditing only. A file mounted at /config/wanaku.yaml is
# used instead.
COPY packaging/wanaku.yaml wanaku.yaml
# Keep the state (database, mirrors, worktrees) on a volume at /data. With
# no settings file the daemon uses /data and is set up on the web page; a
# file mounted at /config/amaru.yaml is read instead (set `state_dir: /data`
# and `web.listen: 0.0.0.0:8765` in it).
RUN chmod +x entrypoint \
    && mkdir -p /config /data \
    && chown amaru:amaru /config /data

ENV HOME=/home/amaru
# Agent CLIs installed from the web page land in ~/.local, on the home
# volume, and come first. oh-my-pi installs with bun, which has its own folder.
ENV PATH=/home/amaru/.local/bin:/home/amaru/.bun/bin:$PATH
USER amaru
VOLUME ["/data"]
# The web interface. Without AMARU_WEB_TOKEN, the daemon prints a token at
# the first start and keeps it in /data/web-token.
EXPOSE 8765
# Wanaku's Admin UI and management API, which have no authentication:
# publish it only where the web page is (-p 127.0.0.1:8080:8080), and set
# AMARU_WANAKU_UI_PORT when the host port is not 8080. Its MCP
# (8081), inference (8083) and A2A (8084) listeners stay inside the
# container, where a project's tests cannot bind those ports.
# AMARU_WANAKU=0 runs the daemon without Wanaku.
EXPOSE 8080
ENTRYPOINT ["/app/entrypoint"]
CMD ["serve"]
