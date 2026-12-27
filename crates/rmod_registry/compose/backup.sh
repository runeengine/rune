#!/usr/bin/env bash
# Backs up the registry's database and archives to one file:
#   backup.sh [directory]        (default: backups, next to this script)
# The registry is stopped meanwhile: its database cannot be copied safely while it is open.
# Restoring is described in README.md.
set -euo pipefail

destination=$(realpath -m "${1:-$(dirname "$0")/backups}")
cd "$(dirname "$0")"

# Backups hold accounts.
umask 077
mkdir -p "$destination"
file="$destination/rmod-registry-$(date -u +%Y%m%dT%H%M%SZ).tar.gz"

# docker would create a missing volume, and back up nothing.
docker volume inspect rmod-registry >/dev/null

running=$(docker compose ps --quiet --status running registry)
finish() {
  rm -f "$file.partial"
  if [ -n "$running" ]; then
    docker compose start registry
  fi
}
trap finish EXIT

docker compose stop registry
# Caddy's image is there already, and has tar.
docker run --rm --volume rmod-registry:/registry:ro caddy:2 \
  tar -cz -C /registry . >"$file.partial"
# Under its final name only once complete.
mv "$file.partial" "$file"
echo "$file"
