#!/usr/bin/env bash
# Build the Linux programs and packages inside Ubuntu 22.04, so that they also run on systems whose
# C library is that old. The icons must exist already. From the repository root:
#
#     docker run --rm --volume "$PWD:/src" --volume "$HOME/.cargo:/root/.cargo" \
#         --volume "$HOME/.rustup:/root/.rustup" ubuntu:22.04 bash /src/packaging/linux/build.sh
set -euo pipefail

cd "$(dirname "$0")/../.."
export DEBIAN_FRONTEND=noninteractive PATH="$HOME/.cargo/bin:$PATH"
apt-get update -qq
apt-get install -qq --yes --no-install-recommends \
    build-essential ca-certificates git libxkbcommon-x11-0 patchelf python3 rpm squashfs-tools > /dev/null
# The files belong to the user outside the container.
git config --global --add safe.directory "$PWD"
cargo build --release --locked --package slothbar --package slothbar-cli
python3 packaging/package.py
