#!/usr/bin/env bash
# Deletes the caches of main that a newer one has replaced:
#   prune-caches.sh
# Swatinem/rust-cache names them `v0-rust-<job>-<system>-<environment>-<dependencies>`, the last
# two hashes. Of those that differ only in the hashes, the newest is kept: rust-cache restores it
# for other dependencies too. Needs GH_TOKEN with `actions: write`, and GITHUB_REPOSITORY.
set -euo pipefail

# Assigned first, so that a failure to list them ends the script.
caches=$(gh api --method GET --paginate "repos/$GITHUB_REPOSITORY/actions/caches" \
  -f ref=refs/heads/main -f key=v0-rust- -F per_page=100 \
  --jq '.actions_caches[]')

replaced=$(jq --slurp --raw-output '
  map(select(.ref == "refs/heads/main" and (.key | test("^v0-rust-.+-[0-9a-f]{8}-[0-9a-f]{8}$"))))
  | group_by(.key | sub("-[0-9a-f]{8}-[0-9a-f]{8}$"; ""))[]
  | sort_by(.created_at)[:-1][]
  | "\(.id) \(.key)"' <<<"$caches" | tr -d '\r')

failed=0
while read -r id key; do
  [ -n "$id" ] || continue
  echo "Deleting $key"
  # It may be gone already: GitHub drops caches too, and so does another run of this.
  if ! error=$(gh api --method DELETE "repos/$GITHUB_REPOSITORY/actions/caches/$id" 2>&1); then
    case $error in
      *"HTTP 404"*) echo "It is gone already" ;;
      *)
        echo "::error::could not delete $key: $error"
        failed=1
        ;;
    esac
  fi
done <<<"$replaced"
exit "$failed"
