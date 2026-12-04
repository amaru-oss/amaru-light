# Releasing

Amaru Light publishes two kinds of builds: a nightly image from every change
on `main`, and releases from version tags. Both go to
`ghcr.io/amaru-oss/amaru-light` for `amd64` and `arm64`.

## What is published

| Build | Trigger | Image tags | Other artifacts |
| --- | --- | --- | --- |
| Nightly | Push to `main`, daily at 03:00 UTC, or run by hand | `nightly`, `nightly-YYYYMMDD`, the commit SHA | — |
| Pre-release | Tag such as `0.1.0-alpha.1` | `0.1.0-alpha.1` | Binary archives, `SHA256SUMS`, a GitHub pre-release |
| Release | Tag such as `0.1.0` | `0.1.0`, `0.1`, `latest` | Binary archives, `SHA256SUMS`, a GitHub release |

`latest` always names the newest release, never a nightly or a pre-release.
Use `nightly` to follow `main`, and a version tag to pin a release. The daily
nightly build also picks up updates of the base images.

The binary archives are built with `scripts/package.sh` for
`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` (on Ubuntu 22.04,
so they run on glibc 2.35 and newer) and `aarch64-apple-darwin`.

An image is published only after `make fmt-check`, `make clippy`,
`make test` and the image smoke test (`scripts/test-image.sh`) pass on both
architectures. Each architecture is pushed under a run-specific tag first;
the final tags are a multi-architecture manifest over those images.

## Versions

Versions follow [Semantic Versioning](https://semver.org). Tags are the bare
version, with no `v` prefix. Until the first stable release, versions are
pre-releases of `0.1.0`: `0.1.0-alpha.1`, `0.1.0-alpha.2`, then
`0.1.0-beta.1` and so on.

## Make a release

1. Set `version` in `Cargo.toml` and in `guard/Cargo.toml` to the same
   value, and run `cargo check` so `Cargo.lock` agrees.
2. Merge the change to `main` and wait for its nightly build to pass.
3. Tag that commit and push the tag:

   ```sh
   git tag -a 0.1.0-alpha.1 -m "Amaru Light 0.1.0-alpha.1"
   git push origin 0.1.0-alpha.1
   ```

4. Check the release workflow, the GitHub release and its notes, and the
   image tags.

The release workflow stops before publishing anything when the tag differs
from the version of the `amaru-light` package in `Cargo.toml`. A tag with a
`-` (such as `-alpha.1`) makes a GitHub pre-release and moves no floating
image tag.

To redo a failed release, fix the cause on `main` and release the next
version. Do not move a pushed tag.

## Registry

The optional repository variables `CONTAINER_REGISTRY` (default `ghcr.io`)
and `CONTAINER_GROUP` (default the repository owner) change where the image
is published. The workflows log in with `GITHUB_TOKEN`; another registry
needs its own credentials in `.github/workflows/image.yml`.
