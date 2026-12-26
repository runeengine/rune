#!/usr/bin/env bash
# Compares packaged crates with crates.io, for those whose version is already there:
#   check-published.sh [--deny] <file.crate>...
# A crate that changed since needs a new version before it is published again, and so do the
# crates that use what changed. On a pull request that is only a warning, since versions are
# raised when a release is made; --deny makes it an error, for publishing.
# Design: docs/design/releasing.md, "Checking crates".
#
# Left out of the comparison, since they change without the crate: the commit it was packaged
# from (.cargo_vcs_info.json) and the lockfile, which only `cargo install --locked` reads.
set -euo pipefail

downloads=${CRATES_DOWNLOADS:-https://static.crates.io/crates}

level=warning
if [ "${1:-}" = --deny ]; then
  level=error
  shift
fi
if [ $# -eq 0 ]; then
  echo "::error::no packaged crates given"
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
changed=0

for file in "$@"; do
  # <name>-<version>.crate: names here have no `-`, versions may (0.1.0-rc.1).
  base=$(basename "$file" .crate)
  name=${base%%-*}
  version=${base#*-}

  published=$(bash "$(dirname "$0")/crates-io-version.sh" "$name" "$version")
  case $published in
    missing)
      echo "$name $version: not on crates.io yet"
      continue
      ;;
    new)
      echo "$name $version: a new version"
      continue
      ;;
  esac

  rm -rf "$work/ours" "$work/theirs"
  mkdir "$work/ours" "$work/theirs"
  curl -fsSL --retry 3 -o "$work/published.crate" "$downloads/$name/$base.crate"
  tar -xzf - -C "$work/ours" <"$file"
  tar -xzf - -C "$work/theirs" <"$work/published.crate"
  if differences=$(cd "$work" && diff -rq -x .cargo_vcs_info.json -x Cargo.lock theirs ours); then
    echo "$name $version: as published"
  else
    echo "$differences"
    echo "::$level::$name differs from the $version on crates.io: raise its version before publishing it, or a crate that uses the change"
    changed=1
  fi
done

if [ "$level" = error ]; then
  exit "$changed"
fi
