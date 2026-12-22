#!/usr/bin/env python3
"""Prints the licence texts of every library that is built into the programs.

Usage: python3 packaging/third_party.py > THIRD-PARTY.txt
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAMS = {"sortie-app", "sortie-net"}
LICENCE_FILE = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense)", re.I)
# C libraries inside a crate, and where their licence is.
BUNDLED = {"sdl2-sys": "SDL/LICENSE.txt", "lua-src": "lua-5.4*/lua.h"}


def host():
    out = subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout
    return re.search(r"^host: (.+)$", out, re.M)[1]


def used_packages():
    """Packages that end up in the programs: no build or test dependencies."""
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", host()],
        cwd=ROOT, capture_output=True, text=True, check=True,
    ).stdout
    meta = json.loads(out)
    packages = {p["id"]: p for p in meta["packages"]}
    links = {n["id"]: n["deps"] for n in meta["resolve"]["nodes"]}
    todo = [i for i, p in packages.items() if p["name"] in PROGRAMS]
    seen = set()
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        # Crates that hold C sources, such as Lua, are build dependencies.
        todo += [
            d["pkg"] for d in links[i]
            if any(k["kind"] is None for k in d["dep_kinds"]) or packages[d["pkg"]]["name"].endswith("-src")
        ]
    return sorted((packages[i] for i in seen if packages[i]["source"]), key=lambda p: (p["name"], p["version"]))


def main():
    texts = {}
    for p in used_packages():
        folder = Path(p["manifest_path"]).parent
        files = [f for f in sorted(folder.iterdir()) if f.is_file() and LICENCE_FILE.search(f.name)]
        if p["name"] in BUNDLED:
            files += folder.glob(BUNDLED[p["name"]])
        name = f'{p["name"]} {p["version"]} ({p["license"]})'
        if not files:
            print(f"no licence file in {name}", file=sys.stderr)
            texts.setdefault("See the licence named above.", []).append(name)
        for f in files:
            text = f.read_text(errors="replace")
            if f.suffix == ".h":
                # Lua keeps its licence in the last comment of its header.
                text = text[text.rindex("/***"):text.rindex("***/")].strip("/* \n")
            texts.setdefault(text.strip(), []).append(name)
    print("Libraries built into Sortie, with their licences.")
    for text, names in texts.items():
        print("\n" + "=" * 80)
        print("\n".join(dict.fromkeys(names)))
        print("-" * 80)
        print(text)


if __name__ == "__main__":
    main()
