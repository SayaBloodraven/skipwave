#!/bin/bash
set -euo pipefail
ref=${1:-HEAD}
root=$(git rev-parse --show-toplevel)
out=$(mkdir -p "${2:-$root/target/dist}" && cd "${2:-$root/target/dist}" && pwd)
ver=$(git -C "$root" show "$ref:Cargo.toml" | sed -n 's/^version = "\(.*\)"$/\1/p;T;q')
name=skipwave-$ver
# The source package unpacks into a directory called skipwave (xara before the rename;
# the EmComm Tools installer and others expected that layout).
top=skipwave
mtime=$(git -C "$root" log -1 --format=%ct "$ref")
stage=$out/stage
rm -rf "$stage" && mkdir -p "$stage"
git -C "$root" archive --format=tar --prefix="$top/" "$ref" -- . ':!.gitignore' | gzip -9n > "$out/$name.tar.gz"
tar -xzf "$out/$name.tar.gz" -C "$stage"
mkdir -p "$stage/$top/.cargo"
(cd "$stage/$top" && cargo vendor --offline --locked vendor > .cargo/config.toml)
find "$stage/$top/vendor" -path '*-pc-windows-gnu*/lib/*.a' -delete
python3 -I -c '
import json, os, sys
for c in os.scandir(sys.argv[1]):
    p = os.path.join(c.path, ".cargo-checksum.json")
    j = json.load(open(p))
    j["files"] = {f: h for f, h in j["files"].items() if os.path.exists(os.path.join(c.path, f))}
    json.dump(j, open(p, "w"))
' "$stage/$top/vendor"
tar -C "$stage" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$mtime" \
    --mode=u+rwX,go+rX,go-w \
    -cf - "$top/vendor" "$top/.cargo" | xz -9 > "$out/$name-vendor.tar.xz"
rm -rf "$stage"
"$root/scripts/release_buildinfo.sh" > "$out/$name.buildinfo"
ls -l "$out/$name.tar.gz" "$out/$name-vendor.tar.xz" "$out/$name.buildinfo"
