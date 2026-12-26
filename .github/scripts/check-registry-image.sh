#!/usr/bin/env bash
# Checks that an image of the rmod registry works, as crates/rmod_registry/README.md runs it:
#   check-registry-image.sh <image>
# A token made in one container is accepted by a server in another on the same volume, and the
# server stops cleanly on `docker stop`.
set -euo pipefail

image=$1
name="check-registry-image-$$"

cleanup() {
  docker rm --force "$name" >/dev/null 2>&1 || true
  docker volume rm "$name" >/dev/null 2>&1 || true
}
trap cleanup EXIT

fail() {
  docker logs "$name" || true
  echo "::error::$1"
  exit 1
}

token=$(docker run --rm --volume "$name:/data" "$image" token create --login check)
docker run --detach --name "$name" --volume "$name:/data" --publish 127.0.0.1::8080 "$image" >/dev/null
address=$(docker port "$name" 8080/tcp)

if ! me=$(curl --silent --show-error --fail --noproxy '*' --max-time 10 \
  --retry 30 --retry-delay 1 --retry-all-errors \
  --header "Authorization: Bearer $token" "http://$address/api/v1/me"); then
  fail "the server does not answer"
fi
if [ "$(jq -r .login <<<"$me")" != check ]; then
  fail "the server does not know the token's account: $me"
fi

docker stop --timeout 30 "$name" >/dev/null
code=$(docker inspect --format '{{.State.ExitCode}}' "$name")
if [ "$code" != 0 ]; then
  fail "the server exited with $code when stopped"
fi
echo "$image runs"
