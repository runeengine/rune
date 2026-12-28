#!/usr/bin/env bash
# Builds the prototype: the wasm modules and glue in www/pkg, and the demo's rpak. Then it puts
# what `rune run --web` starts in the toolchain directory given, target/debug by default, as `web`.
# Needs rustup and Node.js. Run it again after a change; `node serve.mjs` serves www.
set -euo pipefail
if [ $# -gt 0 ]; then set -- "$(realpath "$1")"; fi
cd "$(dirname "$0")"
root=../..
toolchain=${1:-$root/target/debug}

rustup target add wasm32-unknown-unknown wasm32-wasip2

bindgen_version=$(sed -n 's/^wasm-bindgen = "=\(.*\)"/\1/p' Cargo.toml)
bindgen=${WASM_BINDGEN:-target/tools/bin/wasm-bindgen}
if [ "$("$bindgen" --version 2> /dev/null)" != "wasm-bindgen $bindgen_version" ]; then
  cargo install wasm-bindgen-cli --version "$bindgen_version" --locked --root target/tools
  bindgen=target/tools/bin/wasm-bindgen
fi

# One at a time: built together, each would get the features the other turns on.
for crate in front runtime; do
  cargo build --locked --release --target wasm32-unknown-unknown -p "$crate"
  "$bindgen" --target web --no-typescript --remove-name-section --out-dir www/pkg \
    "target/wasm32-unknown-unknown/release/$crate.wasm"
done

npm ci --prefix jco/js --no-audit --no-fund
node jco/js/build.mjs www/pkg/jco

# What compiled mods are kept by: they fit only the jco they were made with.
rune=$(sed -n 's/^version = "\(.*\)"/\1/p' $root/crates/rune/Cargo.toml | head -n 1)
id() { cat "$@" | sha256sum | cut -c 1-16; }
front_id=$(id www/pkg/front_bg.wasm)
jco_id=$(id www/pkg/jco/js/*.js www/pkg/jco/vendor/*.wasm)
cat > www/pkg/build.js << EOF
export default {
  rune: "$rune",
  id: "$rune-$front_id",
  jco: "jco-$jco_id",
};
EOF

cargo build --locked --release --target wasm32-wasip2 --manifest-path demo/spinner/Cargo.toml
cp demo/spinner/target/wasm32-wasip2/release/spinner.wasm demo/hello_web/mods/spinner/
cargo run --quiet --manifest-path $root/Cargo.toml -p runeengine_rpak --example pack -- \
  demo/hello_web www/hello_web.rpak

cargo build --locked --release -p rune-rt-web
mkdir -p "$toolchain/web"
cp target/release/rune-rt-web "$toolchain/web/"
rm -rf "$toolchain/web/www"
mkdir "$toolchain/web/www"
cp -r www/index.html www/*.js www/pkg "$toolchain/web/www/"
