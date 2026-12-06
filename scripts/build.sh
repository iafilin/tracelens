#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
mkdir -p extension/build
cp extension/tracelens.c extension/config.m4 extension/build/
cd extension/build
phpize
./configure --enable-tracelens
make -j2


# Replace the inode to avoid stale executable-signature caches on macOS after rebuilds.
cp modules/tracelens.so modules/tracelens.so.new
mv modules/tracelens.so.new modules/tracelens.so
