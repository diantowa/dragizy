#!/bin/sh
# Builds the two archives of a release and their checksums in dist/:
#   dragizy-vX.Y.Z-linux-x86_64.tar.gz            with the window, for a desktop
#   dragizy-vX.Y.Z-linux-x86_64-terminal.tar.gz   one file without any needs, for the rest
# The second one needs a C compiler for musl: musl-tools on Ubuntu, and
# `rustup target add x86_64-unknown-linux-musl`.
set -eu
cd "$(dirname "$0")"
version=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(uname -m)
id=app.dragizy.Dragizy
# Keeps the home folder of whoever builds this out of the program.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --release --locked --target-dir target/dist
cargo build --release --locked --target-dir target/dist \
  --target "$arch-unknown-linux-musl" --no-default-features --features static
rm -rf dist && mkdir -p dist/window dist/terminal
cp target/dist/release/dragizy "data/$id.desktop" "data/$id.svg" LICENSE dist/window/
cp "target/dist/$arch-unknown-linux-musl/release/dragizy" LICENSE dist/terminal/

pack() {
  (cd "dist/$1" && tar --owner=0 --group=0 -czf "../$2" -- *)
  (cd dist && sha256sum "$2" > "$2.sha256")
  rm -r "dist/$1"
}
pack window "dragizy-$version-linux-$arch.tar.gz"
pack terminal "dragizy-$version-linux-$arch-terminal.tar.gz"
ls -l dist
