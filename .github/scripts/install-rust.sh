#!/usr/bin/env bash
# Installs the Rust version rust-toolchain.toml names, and rustup first where the runner has
# none (the fedora container, and possibly Windows on Arm). Run from the repository root.
set -euo pipefail

channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
if [ -z "$channel" ]; then
  echo "::error::no channel in rust-toolchain.toml"
  exit 1
fi

if ! command -v rustup >/dev/null; then
  if [ "${RUNNER_OS:-}" = Windows ]; then
    case "$(uname -m)" in
      aarch64 | arm64) host=aarch64-pc-windows-msvc ;;
      *) host=x86_64-pc-windows-msvc ;;
    esac
    curl --proto '=https' --tlsv1.2 -sSfL -o "$RUNNER_TEMP/rustup-init.exe" \
      "https://static.rust-lang.org/rustup/dist/$host/rustup-init.exe"
    "$RUNNER_TEMP/rustup-init.exe" -y --profile minimal --default-toolchain none
    cargo_bin="$USERPROFILE\\.cargo\\bin"
    cargo_bin_unix=$(cygpath -u "$cargo_bin")
    export PATH="$cargo_bin_unix:$PATH"
  else
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
      sh -s -- -y --profile minimal --default-toolchain none
    cargo_bin="$HOME/.cargo/bin"
    export PATH="$cargo_bin:$PATH"
  fi
  echo "$cargo_bin" >> "$GITHUB_PATH"
fi

rustup toolchain install "$channel" --profile minimal
rustc -vV
