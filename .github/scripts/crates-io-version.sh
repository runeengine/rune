#!/usr/bin/env bash
# Says what crates.io has of a crate's version:
#   crates-io-version.sh <crate> <version>
# Prints `missing` when the crate was never published, `new` when it was but not in this
# version, and otherwise the version's checksum (the SHA-256 of its .crate file).
set -euo pipefail

index=${CRATES_INDEX:-https://index.crates.io}
name=$1
version=$2

entries=$(mktemp)
trap 'rm -f "$entries"' EXIT

# Where the index keeps names of four letters or more. 404 is a crate never published; any
# other failure is one of the check, never taken for that.
status=$(curl -sSL --retry 3 -o "$entries" -w '%{http_code}' \
  "$index/${name:0:2}/${name:2:2}/$name")
case $status in
  200) ;;
  404)
    echo missing
    exit 0
    ;;
  *)
    echo "::error::cannot read $name from the crates.io index: HTTP $status" >&2
    exit 1
    ;;
esac

checksum=$(jq -r --arg version "$version" 'select(.vers == $version) | .cksum' "$entries")
echo "${checksum:-new}"
