#!/usr/bin/env bash
# Checks that a release's tag was signed by the key for tags, on the commit that was built:
#   check-release-tag.sh [--local] <tag> <commit>
# With --local the tag is read from this clone, before it is pushed, not from GitHub. Design:
# docs/design/releasing.md#signing-the-tag.

set -euo pipefail

# shellcheck source=.github/scripts/release-tag-signer.sh
source "$(dirname "${BASH_SOURCE[0]}")/release-tag-signer.sh"

local=false
if [ "$1" = --local ]; then
  local=true
  shift
fi
tag=$1
commit=$2
ref="refs/tags/$tag"
remote="https://github.com/$GITHUB_REPOSITORY.git"

fail() {
  echo "::error::$1"
  exit 1
}

if [ "$local" = false ] && ! git fetch --quiet --no-tags --depth 1 "$remote" "+$ref:$ref"; then
  fail "cannot fetch tag $tag"
fi

if [ "$(git cat-file -t "$ref")" != tag ]; then
  fail "$tag is a lightweight tag, which cannot be signed"
fi
# The name inside the signed object: the ref's own name is not signed.
name=$(git for-each-ref --format='%(tag)' "$ref")
if [ "$name" != "$tag" ]; then
  fail "$tag holds a tag signed as $name"
fi
target=$(git rev-parse "$ref^{commit}")
if [ "$target" != "$commit" ]; then
  fail "$tag is on $target, not on $commit, which was built"
fi

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all; rm -rf "$GNUPGHOME"' EXIT
curl --proto '=https' -fsSL --retry 3 "https://github.com/$signer.gpg" -o "$GNUPGHOME/signer.asc"
gpg --batch --quiet --import "$GNUPGHOME/signer.asc"

# GOODSIG is absent when the key expired or was revoked. The last field of VALIDSIG is the
# primary key's fingerprint, also when a subkey signed.
if ! status=$(git -c gpg.format=openpgp verify-tag --raw "$ref" 2>&1) ||
  ! grep -q '^\[GNUPG:\] GOODSIG ' <<<"$status" ||
  ! grep -Eq "^\[GNUPG:\] VALIDSIG .* $fingerprint\$" <<<"$status"; then
  echo "$status"
  fail "$tag has no valid signature by $fingerprint"
fi

echo "$tag is signed by $fingerprint, on $commit"
