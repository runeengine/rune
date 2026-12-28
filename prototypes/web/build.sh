#!/usr/bin/env bash
# Builds the prototype: the wasm modules and glue in www/pkg, and the demo's rpak.
# Needs rustup, Node.js, curl and patch. Run it again after a change; `node serve.mjs` serves www.
set -euo pipefail
cd "$(dirname "$0")"
root=../..

rustup target add wasm32-unknown-unknown wasm32-wasip2

# Copies of wasmtime and wasvy_wasm with our patches, made again when a patch changes.
vendor() { # <crate> <version> <sha256 of its archive, as in Cargo.lock>
  local stamp
  stamp="$2 $(sha256sum < "patches/$1.patch")"
  if [ "$(cat "vendor/$1.stamp" 2> /dev/null)" = "$stamp" ]; then return; fi
  rm -rf "vendor/$1" "vendor/$1-$2"
  mkdir -p vendor
  curl -sSfL "https://static.crates.io/crates/$1/$1-$2.crate" -o "vendor/$1.crate"
  echo "$3  vendor/$1.crate" | sha256sum --check --quiet
  tar xzf "vendor/$1.crate" -C vendor
  mv "vendor/$1-$2" "vendor/$1"
  patch --quiet -d "vendor/$1" -p1 < "patches/$1.patch"
  rm "vendor/$1.crate"
  echo "$stamp" > "vendor/$1.stamp"
}
vendor wasmtime 50.0.5 5ec74999077003c094912f100aff22c88848e26675e018bf4774ae731e6f434a
vendor wasvy_wasm 0.0.11 4444de6bc6a8dbd91178e5c678722f30e049d228904d027f40f6bc65c21d564a

bindgen_version=$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' Cargo.toml)
bindgen=${WASM_BINDGEN:-target/tools/bin/wasm-bindgen}
if [ "$("$bindgen" --version 2> /dev/null)" != "wasm-bindgen $bindgen_version" ]; then
  cargo install wasm-bindgen-cli --version "$bindgen_version" --locked --root target/tools
  bindgen=target/tools/bin/wasm-bindgen
fi

# One at a time: built together, the runtime would get the compiler's features, and the
# compiler with them.
module() { # <crate> <name> [option of cargo]...
  cargo build --locked --release --target wasm32-unknown-unknown -p "$1" "${@:3}"
  "$bindgen" --target web --no-typescript --remove-name-section --out-dir www/pkg --out-name "$2" \
    "target/wasm32-unknown-unknown/release/$1.wasm"
}
module front front
module compiler compiler
module runtime runtime_pulley --features pulley
module runtime runtime_jco --features jco

npm ci --prefix jco/js --no-audit --no-fund
node jco/js/build.mjs www/pkg/jco

# What compiled mods are kept by: they fit only the compiler and runtime they were made with.
rune=$(sed -n 's/^version = "\(.*\)"/\1/p' $root/crates/rune/Cargo.toml | head -n 1)
id() { cat "$@" | sha256sum | cut -c 1-16; }
front_id=$(id www/pkg/front_bg.wasm)
jco_id=$(id www/pkg/jco/js/*.js www/pkg/jco/vendor/*.wasm)
pulley_id=$(id www/pkg/compiler_bg.wasm www/pkg/runtime_pulley_bg.wasm)
cat > www/pkg/build.js << EOF
export default {
  rune: "$rune",
  id: "$rune-$front_id",
  backends: {
    jco: "jco-$jco_id",
    pulley: "pulley-$pulley_id",
  },
};
EOF

cargo build --locked --release --target wasm32-wasip2 --manifest-path demo/spinner/Cargo.toml
cp demo/spinner/target/wasm32-wasip2/release/spinner.wasm demo/hello_web/mods/spinner/
cargo run --quiet --manifest-path $root/Cargo.toml -p runeengine_rpak --example pack -- \
  demo/hello_web www/hello_web.rpak
