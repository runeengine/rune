#!/usr/bin/env bash
# Prints the commit a version of the front's crate was published from:
#   front-commit.sh <version>
set -euo pipefail

version=$1
case $(bash "$(dirname "${BASH_SOURCE[0]}")/crates-io-version.sh" runeengine_cli "$version") in
  new | missing)
    echo "::error::runeengine_cli $version is not on crates.io: publish it with crates.yml first" >&2
    exit 1
    ;;
esac

name="runeengine_cli-$version"
crate=$(mktemp)
trap 'rm -f "$crate"' EXIT
curl -fsSL --retry 3 -o "$crate" "https://static.crates.io/crates/runeengine_cli/$name.crate"
tar -xzOf "$crate" "$name/.cargo_vcs_info.json" | jq -er .git.sha1
