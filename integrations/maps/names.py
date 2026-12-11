#!/usr/bin/env python3
"""Where each map file lives in this project's GitHub releases.

A release holds at most 1000 files and GitHub turns spaces in file names into
dots, so the 1161 map files of one edition go into two releases:

    maps-<edition>-a   files whose name starts with A..M (any case)
    maps-<edition>-b   every other file

and "South Korea_South.mwm" is stored as "South.Korea_South.mwm".

    names.py plan COUNTRIES_JSON [MIRROR_LISTING_HTML]

prints "file<TAB>size<TAB>tag<TAB>asset" for every file to upload (the two
world base maps ship inside the viewer and are left out). With a mirror
listing, exits 1 and names the files that the list has and the mirror lacks.
"""
import json
import re
import sys
import urllib.parse

_NAME = re.compile(r"[A-Za-z0-9_\-]+( [A-Za-z0-9_\-]+)*\.mwm")
IN_VIEWER = {"World.mwm", "WorldCoasts.mwm"}


def asset_name(file: str) -> str:
    if not _NAME.fullmatch(file):
        raise ValueError(f"unexpected map file name: {file!r}")
    return file.replace(" ", ".")


def shard(file: str) -> str:
    asset_name(file)
    return "a" if "A" <= file[0].upper() <= "M" else "b"


def tag(edition: int, file: str) -> str:
    return f"maps-{edition}-{shard(file)}"


def entries(countries_json):
    """(file name, size) of every leaf in countries.json, and the edition."""
    with open(countries_json, encoding="utf-8") as f:
        root = json.load(f)
    out = []

    def walk(node):
        if "g" in node:
            for child in node["g"]:
                walk(child)
        else:
            out.append((node["id"] + ".mwm", int(node["s"])))

    walk(root)
    # A region can be listed under two countries; it is one file.
    sizes = {}
    for name, size in out:
        if sizes.setdefault(name, size) != size:
            raise ValueError(f"{name} is listed with two sizes")
    return sorted(sizes.items()), int(root["v"])


def all_files(countries_json):
    return [name for name, _ in entries(countries_json)[0]]


def main(argv):
    if len(argv) < 3 or argv[1] != "plan":
        sys.exit(__doc__)
    files, edition = entries(argv[2])
    if len(argv) > 3:
        with open(argv[3], encoding="utf-8") as f:
            listed = {urllib.parse.unquote(m) for m in re.findall(r'href="\./([^"/]+\.mwm)"', f.read())}
        wanted = {name for name, _ in files}
        missing = sorted(wanted - listed)
        extra = sorted(listed - wanted)
        for name in extra:
            print(f"only on the mirror: {name}", file=sys.stderr)
        if missing:
            for name in missing:
                print(f"missing on the mirror: {name}", file=sys.stderr)
            if set(missing) - IN_VIEWER:
                sys.exit(1)
    for name, size in sorted(files):
        if name not in IN_VIEWER:
            print(f"{name}\t{size}\t{tag(edition, name)}\t{asset_name(name)}")


if __name__ == "__main__":
    main(sys.argv)
