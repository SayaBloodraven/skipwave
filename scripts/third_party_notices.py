"""Writes the licence notices of the libraries built into xara for one target.

    python scripts/third_party_notices.py [target] > THIRD-PARTY-NOTICES.txt

Lists every crate the target's build links in (normal dependencies of the workspace's
binaries, and of the app's own workspace in app/), with its licence, where its source is published, and the text of the licence
files it ships. Default target: x86_64-pc-windows-msvc.
"""

import json
import pathlib
import subprocess
import sys

TARGET = sys.argv[1] if len(sys.argv) > 1 else "x86_64-pc-windows-msvc"
LICENCE_FILES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")


ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFESTS = (ROOT / "Cargo.toml", ROOT / "app" / "Cargo.toml")


def metadata(manifest):
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET,
         "--manifest-path", str(manifest)],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(out)


def linked(meta):
    """Packages reached from the workspace through normal (not build or dev) dependencies."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, todo = set(), list(meta["workspace_members"])
    while todo:
        pid = todo.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    # xara's own crates: the workspace's members, and the app's path dependencies on them.
    return [p for p in meta["packages"] if p["id"] in seen and p.get("source")]


def licence_texts(pkg):
    root = pathlib.Path(pkg["manifest_path"]).parent
    files = sorted(f for f in root.iterdir() if f.is_file() and f.name.upper().startswith(LICENCE_FILES))
    if pkg.get("license_file"):
        extra = root / pkg["license_file"]
        if extra.is_file() and extra not in files:
            files.append(extra)
    return [(f.name, f.read_text(encoding="utf-8", errors="replace").strip()) for f in files]


def main():
    pkgs = {}
    for manifest in MANIFESTS:
        for p in linked(metadata(manifest)):
            pkgs[(p["name"], p["version"])] = p
    pkgs = [pkgs[k] for k in sorted(pkgs)]
    out = []
    w = out.append
    w("Third-party software in xara")
    w("============================")
    w("")
    w(f"xara for {TARGET} is built with the following libraries. Each keeps its own")
    w("licence; their notices follow. xara itself is under the MIT licence (LICENSE.txt).")
    w("")
    for p in pkgs:
        w(f"  {p['name']} {p['version']}  ({p.get('license') or 'see below'})")
    mpl = [p for p in pkgs if "MPL" in (p.get("license") or "")]
    if mpl:
        w("")
        w("Source code of MPL-2.0 libraries")
        w("--------------------------------")
        w("")
        w("These are under the Mozilla Public License 2.0. Their source code, unmodified,")
        w("is available where they are published:")
        w("")
        for p in mpl:
            w(f"  {p['name']} {p['version']}: {p.get('repository') or 'https://crates.io/crates/' + p['name']}")
            w(f"    also https://crates.io/crates/{p['name']}/{p['version']}")
    for p in pkgs:
        w("")
        w("=" * 78)
        w(f"{p['name']} {p['version']}")
        w(f"Licence: {p.get('license') or 'see below'}")
        if p.get("repository"):
            w(f"Source: {p['repository']}")
        texts = licence_texts(p)
        if not texts:
            w("(No licence file is shipped with this crate; its licence is named above.)")
        for name, text in texts:
            w("")
            w(f"--- {name} ---")
            w("")
            w(text)
    sys.stdout.write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
