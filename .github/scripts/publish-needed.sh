#!/usr/bin/env bash
# Says whether release.yml still has to publish a crate of the runtime:
#   publish-needed.sh <crate>
# Writes `publish=true` or `publish=false` to GITHUB_OUTPUT. A version already on crates.io,
# from a run that failed later, is skipped only if it is the same package, byte for byte.
# Design: docs/design/releasing.md, "Publishing crates, and running it again".
set -euo pipefail

crate=$1
version=$(cargo pkgid -p "$crate" | sed 's/.*[@#]//')

published=$(bash "$(dirname "$0")/crates-io-version.sh" "$crate" "$version")
case $published in
  new)
    echo "$crate $version: to be published"
    publish=true
    ;;
  missing)
    # Trusted publishing cannot make a crate. Not a failure, which would hold back the index.
    echo "::warning::$crate is not on crates.io: publish its first version by hand from this commit, once this run is done (docs/design/releasing.md)"
    publish=false
    ;;
  *)
    rm -rf target/package
    cargo package --locked --no-verify -p "$crate"
    checksum=$(sha256sum "target/package/$crate-$version.crate" | cut -d ' ' -f 1)
    if [ "$checksum" != "$published" ]; then
      echo "::error::$crate $version on crates.io ($published) is not the one of this commit ($checksum): fix it with a new version"
      exit 1
    fi
    echo "$crate $version: already published, the same"
    publish=false
    ;;
esac
echo "publish=$publish" >> "$GITHUB_OUTPUT"
