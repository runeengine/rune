#!/usr/bin/env bash
# Checks what crates.io would take from each crate's directory alone and what Cargo does not
# check itself (see docs/design/toolchains.md, "Before publishing"). Run from the
# repository root.
#
# - Every crate has the license texts of the root, unchanged: `cargo package` takes only
#   what is inside a crate's directory, and both licenses ask for their text to go with every
#   copy.
# - `rust-version` in Cargo.toml is the Rust version of rust-toolchain.toml.
# - READMEs link with absolute URLs: crates.io and docs.rs show a README without the rest of
#   the repository, where a relative link leads nowhere.
# - Every crate takes the lints of the workspace: Cargo says nothing about one that does not.
set -euo pipefail

failed=0

for dir in crates/*/; do
  for license in LICENSE-MIT LICENSE-APACHE; do
    if ! cmp -s "$license" "$dir$license"; then
      echo "::error file=$dir$license::differs from $license at the root, or is missing: copy it again"
      failed=1
    fi
  done
done

for readme in crates/*/README.md; do
  # Every link target on its own, from inline links and images, `](target)`, and reference
  # definitions, `[name]: target`; those that are not a URL or an anchor in the same page.
  relative=$(grep -noE '\]\([^) ]+|^\[[^]]+\]: *[^ ]+' "$readme" |
    grep -vE '^[0-9]+:(\]\(|\[[^]]+\]: *)(https?:|mailto:|#)' || true)
  if [ -n "$relative" ]; then
    while IFS= read -r line; do
      echo "::error file=$readme,line=${line%%:*}::relative link ${line#*:}: crates.io and docs.rs cannot follow it, use https://github.com/runeengine/rune/(tree|blob)/main/..."
    done <<< "$relative"
    failed=1
  fi
done

for manifest in crates/*/Cargo.toml; do
  if ! grep -A1 -x '\[lints\]' "$manifest" | grep -qx 'workspace = true'; then
    echo "::error file=$manifest::does not take the lints of the workspace: add [lints] with workspace = true"
    failed=1
  fi
done

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
rust_version=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
# rust-version names the minor version alone (1.100), the channel a release (1.100.0).
if [ "${channel%.*}" != "$rust_version" ]; then
  echo "::error file=Cargo.toml::rust-version is \"$rust_version\" but rust-toolchain.toml has $channel: raise them together"
  failed=1
fi

exit "$failed"
