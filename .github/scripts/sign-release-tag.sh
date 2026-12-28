#!/usr/bin/env bash
# Signs a release's tag with the key in RUNE_TAG_KEY (base64) and pushes it with GH_TOKEN:
#   sign-release-tag.sh <tag> <commit> <message>
#   sign-release-tag.sh --check
# With --check it signs a tag that stays here, to try the key. No tag can be moved or deleted once
# pushed, so what is signed is checked first. A tag that exists is left as it is: run
# check-release-tag.sh after this. Design: docs/design/releasing.md#signing-the-tag.

set -euo pipefail

scripts=$(dirname "${BASH_SOURCE[0]}")
# shellcheck source=.github/scripts/release-tag-signer.sh
source "$scripts/release-tag-signer.sh"

fail() {
  echo "::error::$1"
  exit 1
}

if [ "$1" = --check ]; then
  push=false
  tag=check-key
  commit=$(git rev-parse HEAD)
  message="Never pushed"
else
  push=true
  tag=$1
  commit=$2
  message=$3
fi
ref="refs/tags/$tag"
remote="https://github.com/$GITHUB_REPOSITORY.git"

if [ "$push" = true ]; then
  existing=$(git ls-remote "$remote" "$ref")
  if [ -n "$existing" ]; then
    echo "$tag exists already: not signed again"
    exit 0
  fi
  # A shallow clone may lack the commit, or push it as one without parents.
  if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
    git fetch --quiet --no-tags --unshallow "$remote" "$commit"
  fi
fi

if [ -z "${RUNE_TAG_KEY:-}" ]; then
  fail "the environment has no secret RUNE_TAG_KEY"
fi

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all; rm -rf "$GNUPGHOME"' EXIT
if ! printf '%s' "$RUNE_TAG_KEY" | base64 -d | gpg --batch --quiet --import; then
  fail "RUNE_TAG_KEY is not a GPG key in base64"
fi
unset RUNE_TAG_KEY

keys=$(gpg --batch --with-colons --list-secret-keys)
key=$(awk -F: '$1 == "fpr" { print $10; exit }' <<<"$keys")
if [ "$key" != "$fingerprint" ]; then
  fail "RUNE_TAG_KEY holds the key ${key:-(none)}, not $fingerprint, which release-tag-signer.sh trusts"
fi

# The tagger is whom the key names: GitHub shows a tag as verified only when they agree.
uid=$(awk -F: '$1 == "uid" { print $10; exit }' <<<"$keys")
if [[ ! $uid =~ ^(.+)\ \<([^\<\>]+)\>$ ]]; then
  fail "the key's user ID is not \"Name <email>\""
fi
export GIT_COMMITTER_NAME="${BASH_REMATCH[1]}" GIT_COMMITTER_EMAIL="${BASH_REMATCH[2]}"

git -c gpg.format=openpgp -c gpg.program=gpg tag --sign --local-user "$fingerprint" \
  --message "$message" "$tag" "$commit"
bash "$scripts/check-release-tag.sh" --local "$tag" "$commit"

if [ "$push" = true ]; then
  git push "https://x-access-token:$GH_TOKEN@github.com/$GITHUB_REPOSITORY.git" "$ref"
fi
