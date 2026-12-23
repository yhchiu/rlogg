#!/bin/bash
# Builds rlogg for Linux systems with glibc 2.27 or later.
#
# usage: scripts/build-linux.sh      build dist/rlogg
#
# Needs Docker and Rust. See docs/adr/0004.
set -euo pipefail
cd "$(dirname "$0")/.."

docker build --tag rlogg-build packaging/linux
cargo fetch --locked
mkdir -p dist target/linux
docker run --rm --network none --user "$(id -u):$(id -g)" \
    --volume "$PWD:/src:ro" --volume "$PWD/target/linux:/src/target" --workdir /src \
    --volume "${CARGO_HOME:-$HOME/.cargo}/registry:/cargo/registry" \
    --volume "$(rustc --print sysroot):/rust:ro" \
    rlogg-build cargo build --release --locked --offline -p rlogg
cp target/linux/release/rlogg dist/
ls -l dist/rlogg
