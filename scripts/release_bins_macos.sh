#!/bin/bash
# Build and package the macOS binaries for the host architecture.
# The counterpart of release_bins.sh, which is for linux.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "${1:-$root/target/dist}" && cd "${1:-$root/target/dist}" && pwd)
ver=$(awk -F'"' '/^version = /{print $2; exit}' "$root/Cargo.toml")
case $(uname -m) in
arm64) target=aarch64-apple-darwin mac=apple-silicon ;;
x86_64) target=x86_64-apple-darwin mac=intel ;;
*) echo "unsupported architecture $(uname -m)" >&2 && exit 1 ;;
esac
name=skipwave-$ver-$target
toolchain=$(cat "$root/.rust-version")
export RUSTUP_TOOLCHAIN=$toolchain
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
cargo "+$toolchain" build --manifest-path "$root/Cargo.toml" --locked --release --target "$target" -p xara
# The app is its own workspace, so its window libraries stay out of the modem's build.
cargo "+$toolchain" build --manifest-path "$root/app/Cargo.toml" --locked --release --target "$target"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
bin=${CARGO_TARGET_DIR:-$root/target}/$target/release
cp "$bin/skipwave" "$bin/skipwave-monitor" "$bin/skipwave-keygen" "$root/LICENSE" "$root/README.md" "$stage/$name/"
cp -R "$root/dist" "$stage/$name/"
rm -r "$stage/$name/dist/windows" "$stage/$name/dist/macos" "$stage/$name"/dist/README-*.txt
cp "$root/dist/README-macos.txt" "$stage/$name/"
python3 "$root/scripts/third_party_notices.py" "$target" > "$stage/$name/THIRD-PARTY-NOTICES.txt"

# The app as a bundle: macOS lets a program hear an audio input only when its Info.plist says
# why, and gives silence otherwise. Signed ad hoc: no Apple certificate.
app=$stage/$name/Skipwave.app/Contents
mkdir -p "$app/MacOS" "$app/Resources" "$stage/skipwave.iconset"
cp "$root/app/target/$target/release/skipwave-app" "$app/MacOS/"
sed "s/VERSION/$ver/" "$root/dist/macos/Info.plist" > "$app/Info.plist"
plutil -lint "$app/Info.plist"
"$app/MacOS/skipwave-app" --write-icons "$stage/skipwave.iconset"
iconutil -c icns -o "$app/Resources/skipwave.icns" "$stage/skipwave.iconset"
codesign --force --sign - "$stage/$name/Skipwave.app"
codesign --verify --strict "$stage/$name/Skipwave.app"

# A zip of the app alone, which Finder opens with a double click.
zip=Skipwave-$ver-macos-$mac
mkdir "$stage/$zip"
cp -R "$stage/$name/Skipwave.app" "$stage/$name/README-macos.txt" "$stage/$name/LICENSE" \
    "$stage/$name/THIRD-PARTY-NOTICES.txt" "$stage/$zip/"
ditto -c -k --keepParent "$stage/$zip" "$out/$zip.zip"
tar -C "$stage" -cJf "$out/$name.tar.xz" "$name"
{
    sw_vers
    rustc "+$toolchain" -vV
    cargo "+$toolchain" -V
} > "$out/$name.buildinfo"
ls -l "$out/$name.tar.xz" "$out/$name.buildinfo" "$out/$zip.zip"
