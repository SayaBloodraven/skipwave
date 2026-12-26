#!/bin/bash
# Build and package the macOS binaries for the host architecture.
# The counterpart of release_bins.sh, which is for linux.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "${1:-$root/target/dist}" && cd "${1:-$root/target/dist}" && pwd)
ver=$(awk -F'"' '/^version = /{print $2; exit}' "$root/Cargo.toml")
case $(uname -m) in
arm64) target=aarch64-apple-darwin ;;
x86_64) target=x86_64-apple-darwin ;;
*) echo "unsupported architecture $(uname -m)" >&2 && exit 1 ;;
esac
name=skipwave-$ver-$target
toolchain=$(cat "$root/.rust-version")
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
cargo "+$toolchain" build --manifest-path "$root/Cargo.toml" --locked --release --target "$target" -p xara
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
bin=${CARGO_TARGET_DIR:-$root/target}/$target/release
cp "$bin/skipwave" "$bin/skipwave-monitor" "$bin/skipwave-keygen" "$root/LICENSE" "$root/README.md" "$stage/$name/"
cp -R "$root/dist" "$stage/$name/"
tar -C "$stage" -cJf "$out/$name.tar.xz" "$name"
{
    sw_vers
    rustc "+$toolchain" -vV
    cargo "+$toolchain" -V
} > "$out/$name.buildinfo"
ls -l "$out/$name.tar.xz" "$out/$name.buildinfo"
