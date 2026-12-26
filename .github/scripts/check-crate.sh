#!/usr/bin/env bash
# Checks that crates.yml can publish a crate, before anyone is asked to approve it:
#   check-crate.sh <crate>
# - It is a crate that workflow publishes, already on crates.io, in a new version.
# - Every workspace crate it depends on, directly or not, is on crates.io as it is here: the
#   crate is built against those, not against the workspace.
# Design: docs/design/releasing.md, "Publishing the front and shared crates".
set -euo pipefail

crate=$1
scripts=$(dirname "$0")

fail() {
  echo "::error::$1"
  exit 1
}

metadata=$(cargo metadata --no-deps --format-version 1 --locked)
version_of() {
  jq -r --arg name "$1" '.packages[] | select(.name == $name) | .version' <<<"$metadata"
}

release=$(jq -r --arg name "$crate" \
  '.packages[] | select(.name == $name and .publish == null) | .metadata.rune.release' <<<"$metadata")
case $release in
  front | own) ;;
  runtime) fail "$crate is published by release.yml, with its runtime" ;;
  "") fail "$crate is not a crate this repository publishes" ;;
  *) fail "$crate belongs to the release $release, which crates.yml does not publish" ;;
esac

version=$(version_of "$crate")
published=$(bash "$scripts/crates-io-version.sh" "$crate" "$version")
case $published in
  new) ;;
  missing) fail "$crate is not on crates.io: its first version is published by hand (docs/design/releasing.md)" ;;
  *) fail "$crate $version is already on crates.io: raise its version first" ;;
esac

# Those without a version are dev-dependencies, dropped from the package.
dependencies=$(jq -r --arg name "$crate" '
  .packages as $packages
  | [$name | recurse(
      . as $user
      | $packages[] | select(.name == $user)
      | .dependencies[] | select(.path != null and .req != "*") | .name
    )]
  | unique[] | select(. != $name)' <<<"$metadata")

packages=(-p "$crate")
unpublished=0
for dependency in $dependencies; do
  packages+=(-p "$dependency")
  dependency_version=$(version_of "$dependency")
  published=$(bash "$scripts/crates-io-version.sh" "$dependency" "$dependency_version")
  case $published in
    missing | new)
      echo "::error::$crate uses $dependency $dependency_version, which is not on crates.io: publish that first"
      unpublished=1
      ;;
  esac
done
if [ "$unpublished" != 0 ]; then
  exit 1
fi

# Packaged but not built: `cargo publish` does that, against crates.io.
rm -rf target/package
cargo package --locked --no-verify "${packages[@]}"
bash "$scripts/check-published.sh" --deny target/package/*.crate

echo "$crate $version can be published"
