#!/bin/sh
# Builds the prototype: see build.mjs.
exec node "$(dirname "$0")/build.mjs" "$@"
