"""Writes the licence notices of the libraries built into Skipwave for one target.

    python scripts/third_party_notices.py [--asio] [target] > THIRD-PARTY-NOTICES.txt

Lists every crate the target's build links in (normal dependencies of the workspace's
binaries, and of the app's own workspace in app/), with its licence, where its source is published, and the text of the licence
files it ships. Default target: x86_64-pc-windows-msvc. --asio: the build with ASIO (the asio
feature, Steinberg's ASIO SDK under GPLv3), which makes the program as distributed GPLv3.
"""

import json
import pathlib
import subprocess
import sys

ARGS = [a for a in sys.argv[1:] if a != "--asio"]
ASIO = "--asio" in sys.argv[1:]
TARGET = ARGS[0] if ARGS else "x86_64-pc-windows-msvc"
LICENCE_FILES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")


ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFESTS = (
    (ROOT / "Cargo.toml", ["--features", "xara/asio"] if ASIO else []),
    (ROOT / "app" / "Cargo.toml", ["--features", "asio"] if ASIO else []),
)


def metadata(manifest, features):
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET,
         "--manifest-path", str(manifest), *features],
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
    for manifest, features in MANIFESTS:
        for p in linked(metadata(manifest, features)):
            pkgs[(p["name"], p["version"])] = p
    pkgs = [pkgs[k] for k in sorted(pkgs)]
    out = []
    w = out.append
    w("Third-party software in Skipwave")
    w("================================")
    w("")
    w(f"Skipwave for {TARGET} is built with the following libraries. Each keeps its own")
    w("licence; their notices follow. Skipwave itself is under the MIT licence (LICENSE.txt).")
    w("")
    if ASIO:
        w("This build includes ASIO, through asio-sys, built with Steinberg's ASIO SDK 2.3.4, which")
        w("Steinberg licenses under its ASIO License or, alternatively, the GNU General Public")
        w("License version 3. It is used here under the GPLv3, so this program, as distributed, is")
        w("under the GPLv3 (COPYING-GPL3.txt). Its complete source code is in the source zip")
        w("handed out beside it; Skipwave's own code within it remains under the MIT licence.")
        w("ASIO is a trademark of Steinberg Media Technologies GmbH.")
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
