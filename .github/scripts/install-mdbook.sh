#!/usr/bin/env bash
# Installs mdBook from its release, checked against a hash written here, so that a replaced
# archive is refused. Linux x86-64 only. To raise the version, change both lines (GitHub lists
# the hash beside the release's assets), and check it.
set -euo pipefail

version=0.5.4
sha256=5222beabd3e37dc5be0d18ff99b79058469354db5c220153a1b92db5ba12be89

name="mdbook-v$version-x86_64-unknown-linux-musl"
cd "$RUNNER_TEMP"
curl --proto '=https' --tlsv1.2 -sSfL -o "$name.tar.gz" \
  "https://github.com/rust-lang/mdBook/releases/download/v$version/$name.tar.gz"
echo "$sha256  $name.tar.gz" | sha256sum --strict -c -
mkdir -p "$RUNNER_TEMP/bin"
tar -xzf "$name.tar.gz" -C "$RUNNER_TEMP/bin" mdbook
echo "$RUNNER_TEMP/bin" >> "$GITHUB_PATH"
"$RUNNER_TEMP/bin/mdbook" --version
