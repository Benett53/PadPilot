#!/bin/sh
# Builds dist/padpilot-<version>-x86_64-linux.tar.gz and its checksum.
set -e
cd "$(dirname "$(readlink -f "$0")")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
name="padpilot-$version-x86_64-linux"
# Keep build machine paths out of the binary.
RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --locked
rm -rf "dist/$name"
mkdir -p "dist/$name"
install -m 755 target/release/padpilot packaging/install.sh "dist/$name/"
install -m 644 README.md LICENSE "dist/$name/"
tar -C dist --owner=0 --group=0 --numeric-owner -czf "dist/$name.tar.gz" "$name"
rm -rf "dist/$name"
(cd dist && sha256sum "$name.tar.gz" > SHA256SUMS)
echo "dist/$name.tar.gz"
