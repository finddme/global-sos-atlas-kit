#!/bin/sh
# Copy one slice of a map edition from the Organic Maps community mirror to
# this project's GitHub release, one file at a time:
#
#   transfer.sh EDITION SHARD PART OF      e.g. transfer.sh 261110 a 1 4
#
# The mirror is run by volunteers. Each job downloads one file at a time at no
# more than RATE (default 10 MB/s); the workflow runs two jobs at once, so the
# whole transfer stays near 20 MB/s. Files already in the release are skipped,
# so a failed run can simply be started again.
#
# Every file is checked against the size in countries-EDITION.json before it
# is uploaded. Writes sha256-SHARD-PART.tsv: file, size, sha256.
# DRY_RUN=1 downloads and checks but uploads nothing (no GitHub access needed).
set -eu
EDITION="$1" SHARD="$2" PART="$3" OF="$4"
HERE="$(cd "$(dirname "$0")" && pwd)"
MIRROR="${MIRROR:-https://omaps.webfreak.org/maps}"
RATE="${RATE:-10M}"
WORK="${WORK:-$(mktemp -d)}"
OUT="${OUT:-$PWD}/sha256-$SHARD-$PART.tsv"
TAG="maps-$EDITION-$SHARD"
LIMIT="${LIMIT:-0}"   # stop after this many files (0 = all); for trial runs

python3 -I "$HERE/names.py" plan "$HERE/countries-$EDITION.json" |
    awk -F'\t' -v tag="$TAG" -v part="$PART" -v of="$OF" '$3 == tag { if (n++ % of == part - 1) print }' >"$WORK/slice.tsv"
[ -s "$WORK/slice.tsv" ] || { echo "nothing to do for $TAG part $PART/$OF" >&2; exit 1; }

if [ -z "${DRY_RUN:-}" ]; then
    gh release view "$TAG" --json assets -q '.assets[].name' >"$WORK/have.txt"
else
    : >"$WORK/have.txt"
fi

: >"$OUT"
done_count=0
while IFS="$(printf '\t')" read -r file size tag asset; do
    url="$MIRROR/$EDITION/$(python3 -I -c 'import sys,urllib.parse;print(urllib.parse.quote(sys.argv[1]))' "$file")"
    if grep -qxF "$asset" "$WORK/have.txt"; then
        echo "skip (already uploaded): $asset"
        continue
    fi
    curl -fsS --retry 3 --retry-delay 20 --limit-rate "$RATE" -o "$WORK/$asset" "$url"
    got=$(wc -c <"$WORK/$asset")
    if [ "$got" != "$size" ]; then
        echo "size mismatch for $file: expected $size, got $got" >&2
        exit 1
    fi
    sum=$(sha256sum "$WORK/$asset" | cut -d' ' -f1)
    [ -n "${DRY_RUN:-}" ] || gh release upload "$tag" "$WORK/$asset"
    printf '%s\t%s\t%s\n' "$file" "$size" "$sum" >>"$OUT"
    rm -f "$WORK/$asset"
    done_count=$((done_count + 1))
    [ "$LIMIT" = 0 ] || [ "$done_count" -lt "$LIMIT" ] || break
done <"$WORK/slice.tsv"
echo "$TAG part $PART/$OF: $done_count file(s) -> $OUT"
