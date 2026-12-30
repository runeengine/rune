#!/usr/bin/env bash
# Says what dependabot-review.yml may do with a pull request of Dependabot:
#   classify-dependabot.sh <commits.json> <head sha>
# `commits.json` is GitHub's list of the pull request's commits. Writes `kind` to GITHUB_OUTPUT:
#   compatible  every update keeps to Cargo's compatible versions: reviewed, then merged
#   breaking    some update does not, or cannot be told: reviewed, and left to a person
#   edited      not one signed commit of Dependabot's alone: left to a person altogether
# Dependabot's own `update-type` is not used: it calls 0.263 -> 0.264 minor, which Cargo and
# the crate's authors take for a breaking release.
# Design: docs/design/releasing.md, "Dependabot".
set -euo pipefail

commits=$1
head=$2

# The part of a version that a compatible update leaves alone: `1` of 1.2.3, `0.2` of 0.2.3.
# Fails where there is none: 0.0.3, a pre-release, a commit SHA.
compatible_part() {
  if [[ $1 =~ ^v?([1-9][0-9]*)(\.[0-9]+){0,2}$ ]]; then
    echo "${BASH_REMATCH[1]}"
  elif [[ $1 =~ ^v?(0\.[1-9][0-9]*)(\.[0-9]+)?$ ]]; then
    echo "${BASH_REMATCH[1]}"
  else
    return 1
  fi
}

finish() {
  echo "$1: $2"
  echo "kind=$1" >> "$GITHUB_OUTPUT"
  exit 0
}

# GitHub makes Dependabot's commits, and signs them (`web-flow` is its account for that).
if ! jq -e --arg head "$head" '
  length == 1 and (.[0]
    | .sha == $head
      and .author.login == "dependabot[bot]"
      and .committer.login == "web-flow"
      and .commit.verification.verified)' "$commits" > /dev/null; then
  finish edited "the pull request is not one signed commit of Dependabot's"
fi

message=$(jq -r '.[0].commit.message' "$commits" | tr -d '\r')

# "Bumps [name](url) from 1.0.0 to 1.1.0." for one update; "Updates `name` from 1.0.0 to 1.1.0"
# for each of several.
updates=$(sed -nE \
  -e 's/^Bumps .* from ([^ ]+) to ([^ ]+)\.$/\1 \2/p' \
  -e 's/^Updates `[^`]+` from ([^ ]+) to ([^ ]+)$/\1 \2/p' <<< "$message")
found=$(grep -c . <<< "$updates" || true)
named=$(grep -c '^- dependency-name: ' <<< "$message" || true)
if [[ $found -eq 0 || $found -ne $named ]]; then
  finish breaking "found the versions of $found updates, but $named are named"
fi

while read -r from to; do
  if ! old=$(compatible_part "$from") || ! new=$(compatible_part "$to") || [[ $old != "$new" ]]; then
    finish breaking "$from -> $to is not a compatible update"
  fi
done <<< "$updates"
finish compatible "$found updates, all compatible"
