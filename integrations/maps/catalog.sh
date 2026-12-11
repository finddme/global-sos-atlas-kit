#!/bin/sh
# Build the list the kit checks map files against, from what is actually in
# the two releases of an edition:
#
#   catalog.sh EDITION [REPO] > sha256-EDITION.tsv      (file, size, sha256)
#
# Uses the SHA-256 digest GitHub records for each release asset. Fails if a
# file is missing, has the wrong size, or has no digest.
set -eu
EDITION="$1"
REPO="${2:-finddme/global-sos-atlas-kit}"
HERE="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
for shard in a b; do
    gh api --paginate "repos/$REPO/releases/tags/maps-$EDITION-$shard" >"$tmp/rel-$shard.json"
    id=$(python3 -I -c 'import json,sys;print(json.load(open(sys.argv[1]))["id"])' "$tmp/rel-$shard.json")
    gh api --paginate "repos/$REPO/releases/$id/assets?per_page=100" \
        -q '.[] | [.name, (.size|tostring), (.digest // "")] | @tsv' >>"$tmp/assets.tsv"
done
python3 -I "$HERE/names.py" plan "$HERE/countries-$EDITION.json" >"$tmp/plan.tsv"
python3 -I - "$tmp/plan.tsv" "$tmp/assets.tsv" <<'PY'
import sys
plan = [l.rstrip("\n").split("\t") for l in open(sys.argv[1], encoding="utf-8")]
assets = {}
for l in open(sys.argv[2], encoding="utf-8"):
    name, size, digest = (l.rstrip("\n").split("\t") + [""])[:3]
    assets[name] = (size, digest)
bad = 0
for file, size, _tag, asset in plan:
    got = assets.get(asset)
    if got is None:
        print(f"not uploaded: {file}", file=sys.stderr); bad += 1
    elif got[0] != size:
        print(f"wrong size: {file} ({got[0]}, expected {size})", file=sys.stderr); bad += 1
    elif not got[1].startswith("sha256:") or len(got[1]) != 71:
        print(f"no sha256 digest from GitHub: {file}", file=sys.stderr); bad += 1
    else:
        print(f"{file}\t{size}\t{got[1][7:]}")
if bad:
    sys.exit(f"{bad} file(s) are not ready")
PY
