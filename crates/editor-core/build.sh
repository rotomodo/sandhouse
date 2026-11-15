#!/usr/bin/env bash
# Builds the editor's wasm (this crate) into crates/ui/assets/markdown/core/,
# where the editor loads it from (editor.js `preload`). Run after changing
# this crate or what it calls in `markdown`, and commit what it writes, as
# with `npm run build` in crates/ui/js. Needs wasm-bindgen at the version in
# Cargo.lock (dx keeps one in ~/.local/share/.dx/tools/), and shrinks the
# result with wasm-opt (binaryen) if it's there.
set -euo pipefail
cd "$(dirname "$0")/../.."

version=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"$/\1/p')
bindgen=$(command -v wasm-bindgen || true)
if [ -z "$bindgen" ] || ! "$bindgen" --version | grep -q " $version\$"; then
  bindgen="$HOME/.local/share/.dx/tools/wasm-bindgen-$version/wasm-bindgen"
fi
[ -x "$bindgen" ] || { echo "wasm-bindgen $version not found" >&2; exit 1; }

cargo build -p ant-editor-core --lib --target wasm32-unknown-unknown --profile editor-core
target="${CARGO_TARGET_DIR:-target}"
out=crates/ui/assets/markdown/core
rm -rf "$out"
"$bindgen" --target web --no-typescript --out-dir "$out" \
  "$target/wasm32-unknown-unknown/editor-core/ant_editor_core.wasm"
if command -v wasm-opt >/dev/null; then
  # The features Rust's wasm target uses, and only those: --all-features
  # would let it use ones browsers don't have yet.
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
    --enable-mutable-globals --enable-reference-types --enable-multivalue \
    "$out/ant_editor_core_bg.wasm" -o "$out/ant_editor_core_bg.wasm"
fi
ls -l "$out"
