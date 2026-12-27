#!/usr/bin/env bash
# Prepares a build of the front by dist, in cli-release.yml (see .github/cli-build-setup.yml).
set -euo pipefail

# The oldest systems supported: docs/design/toolchains.md, "Supported platforms".
case "$RUNNER_OS" in
  Linux)
    glibc=$(getconf GNU_LIBC_VERSION)
    if [ "$glibc" != "glibc 2.43" ]; then
      echo "::error::built against $glibc; the oldest supported is glibc 2.43"
      exit 1
    fi
    ;;
  macOS)
    echo "MACOSX_DEPLOYMENT_TARGET=27.0" >> "$GITHUB_ENV"
    ;;
esac

# dist does not pass --locked to Cargo. This fails when Cargo.lock is out of date; when it is
# not, Cargo keeps to it.
cargo fetch --locked
