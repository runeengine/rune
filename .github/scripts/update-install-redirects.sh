#!/usr/bin/env bash
# Points https://dist.runeengine.org/install.sh and install.ps1 to a release of the front:
#   update-install-redirects.sh <version>
# Changes the version in the targets of the two Redirect Rules at Cloudflare, found by their
# `ref`, then checks that both addresses give the files of the release. An older version than the
# current one changes nothing, so that running an old release's job again does no harm. Needs
# CLOUDFLARE_ZONE_ID, and CLOUDFLARE_API_TOKEN, which may edit the zone's redirects. Design:
# docs/design/releasing.md#the-domain.
set -euo pipefail

version=$1
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "::error::$version is not a version to give everyone"
  exit 1
fi
if [ -z "${CLOUDFLARE_API_TOKEN:-}" ]; then
  echo "::error::CLOUDFLARE_API_TOKEN is not set: see \"Setting up the repository\" in docs/design/releasing.md"
  exit 1
fi

zone="https://api.cloudflare.com/client/v4/zones/$CLOUDFLARE_ZONE_ID"
releases="https://github.com/runeengine/rune/releases/download/cli/v"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

target() {
  echo "$releases$1/runeengine_cli-installer.$2"
}

# api <method> <address> [<body>]: prints the result. The token is not among curl's arguments,
# which other processes can read.
api() {
  local answer
  answer=$(curl --silent --show-error --max-time 30 --retry 3 --request "$1" \
    --header @<(echo "Authorization: Bearer $CLOUDFLARE_API_TOKEN") \
    --header "Content-Type: application/json" ${3:+--data "$3"} "$2")
  if ! jq -e '.success == true' <<<"$answer" >/dev/null; then
    echo "::error::Cloudflare refused $1: $(jq -c .errors <<<"$answer" || true)" >&2
    return 1
  fi
  jq .result <<<"$answer"
}

ruleset=$(api GET "$zone/rulesets/phases/http_request_dynamic_redirect/entrypoint")
ruleset_id=$(jq -r .id <<<"$ruleset")

# Both rules are read before either is changed.
for ext in sh ps1; do
  jq --arg ref "dist_install_$ext" '.rules[]? | select(.ref == $ref)' <<<"$ruleset" >"$work/$ext.json"
  current=$(jq -r .action_parameters.from_value.target_url.value "$work/$ext.json")
  current_version=${current#"$releases"}
  current_version=${current_version%%/*}
  if [ -z "$current" ] || [ "$current" != "$(target "$current_version" "$ext")" ]; then
    echo "::error::The Redirect Rule dist_install_$ext is missing, or its target is not an installer: \"$current\""
    exit 1
  fi
  newest=$(printf '%s\n' "$current_version" "$version" | sort --version-sort | tail -n 1)
  if [ "$newest" != "$version" ]; then
    echo "::notice::install.$ext gives $current_version, newer than $version: nothing is changed"
    exit 0
  fi
done

for ext in sh ps1; do
  curl --silent --show-error --fail --location --retry 3 --output "$work/release.$ext" \
    "$(target "$version" "$ext")"
done

for ext in sh ps1; do
  # The whole rule: what is left out would be reset.
  rule=$(jq -c --arg to "$(target "$version" "$ext")" \
    '{ref, description, enabled, expression, action, action_parameters}
      | .action_parameters.from_value.target_url = {value: $to}' "$work/$ext.json")
  api PATCH "$zone/rulesets/$ruleset_id/rules/$(jq -r .id "$work/$ext.json")" "$rule" >/dev/null
done

# A change takes a few seconds to reach all of Cloudflare.
for ext in sh ps1; do
  address="https://dist.runeengine.org/install.$ext"
  for attempt in {1..12}; do
    if curl --silent --show-error --fail --location --max-time 30 \
      --output "$work/served.$ext" "$address" &&
      cmp --silent "$work/served.$ext" "$work/release.$ext"; then
      echo "$address gives $version"
      continue 2
    fi
    echo "$address does not give $version yet ($attempt)"
    sleep "${RETRY_DELAY:-5}"
  done
  echo "::error::$address does not give the installer of $version"
  exit 1
done
