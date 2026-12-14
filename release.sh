#!/bin/sh
# Builds dist/dragizy-vX.Y.Z-linux-x86_64.tar.gz and its checksum.
set -eu
cd "$(dirname "$0")"
version=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=dragizy-$version-linux-$(uname -m).tar.gz
# Keeps the home folder of whoever builds this out of the program.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --release --locked --target-dir target/dist
rm -rf dist && mkdir dist
cp target/dist/release/dragizy data/app.dragizy.Dragizy.desktop data/app.dragizy.Dragizy.svg LICENSE dist/
tar -C dist --owner=0 --group=0 -czf "dist/$name" dragizy app.dragizy.Dragizy.desktop app.dragizy.Dragizy.svg LICENSE
(cd dist && sha256sum "$name" > "$name.sha256" && rm dragizy app.* LICENSE && ls -l)
