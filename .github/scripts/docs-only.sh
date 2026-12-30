#!/usr/bin/env bash
# Prints `true` when the checked out commit differs from another only in documentation that no
# build, test or package reads, and `false` otherwise:
#   docs-only.sh <commit>
# Whatever keeps it from telling, an empty or unknown commit included, gives `false`, so that
# CI (ci.yml) then runs everything.
set -euo pipefail

base=${1-}

everything() {
  echo "$1: everything runs" >&2
  echo false
  exit 0
}

[ -n "$base" ] || everything "No commit to compare with"

files=$(mktemp)
trap 'rm -f "$files"' EXIT
# Without renames, so that a file moved into docs/ also counts where it was.
git diff --name-only --no-renames -z "$base" HEAD -- >"$files" || everything "Cannot compare with $base"
[ -s "$files" ] || everything "No file differs from $base"

while IFS= read -r -d '' file; do
  case $file in
    # `*` matches `/` too. READMEs in crates/ are in none of these: they are packaged.
    docs/*.md | changelogs/*.md | book/*) ;;
    */*) everything "$file is not only documentation" ;;
    *.md) ;;
    *) everything "$file is not only documentation" ;;
  esac
done <"$files"

echo "Only documentation differs from $base" >&2
echo true
