#!/usr/bin/env bash
# Installs cargo-deny from its release, checked against a hash written here rather than the
# one published beside it, so that a replaced archive is refused. Linux x86-64 only. To raise
# the version, change both lines (the hash is in the release's .sha256 asset), and check it.
set -euo pipefail

version=0.22.3
sha256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c

name="cargo-deny-$version-x86_64-unknown-linux-musl"
cd "$RUNNER_TEMP"
curl --proto '=https' --tlsv1.2 -sSfL -o "$name.tar.gz" \
  "https://github.com/EmbarkStudios/cargo-deny/releases/download/$version/$name.tar.gz"
echo "$sha256  $name.tar.gz" | sha256sum --strict -c -
tar -xzf "$name.tar.gz"
install -m 755 "$name/cargo-deny" "$HOME/.cargo/bin/cargo-deny"
cargo-deny --version
