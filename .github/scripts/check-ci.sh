#!/usr/bin/env bash
# Checks that CI (ci.yml) passed on a commit, on its push to a branch:
#   check-ci.sh <branch> <commit>
# What is published is not tested again: only CI's result is read. Needs GH_TOKEN, with
# `actions: read`, and GH_REPO.
set -euo pipefail

branch=$1
commit=$2

ci=$(gh run list --workflow ci.yml --branch "$branch" --commit "$commit" \
  --event push --limit 1 \
  --json status,conclusion,url --jq '.[0] // empty')
if [ -z "$ci" ]; then
  echo "::error::CI has not run on $commit in $branch"
  exit 1
fi
if [ "$(jq -r .conclusion <<<"$ci")" != success ]; then
  echo "::error::CI on $commit is $(jq -r '.status + " " + .conclusion' <<<"$ci"), not passed: $(jq -r .url <<<"$ci")"
  exit 1
fi
