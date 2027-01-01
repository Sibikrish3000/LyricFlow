#!/bin/sh
# Runs a command in the Linux build image: docker/run.sh cargo test --workspace
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
docker image inspect lyricflow-linux >/dev/null 2>&1 || docker build -t lyricflow-linux -f "$root/docker/linux.Dockerfile" "$root/docker"
# The repository read-only, so that nothing in it is changed or owned by root.
exec docker run --rm \
    -v "$root:/src:ro" -w /src \
    -v lyricflow-target:/target -e CARGO_TARGET_DIR=/target \
    -v lyricflow-cargo:/usr/local/cargo/registry \
    lyricflow-linux "$@"
