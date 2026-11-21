#!/usr/bin/env bash
# Puts the editor's scripts back as crates/ui/js/build.mjs made them, in a
# build dx has made.
#
#   build/includes/split-markdown.sh ASSETS
#
# ASSETS is the build's assets folder: dist/public/assets for the web,
# SandHouse.app/assets for iOS, SandHouse.app/Contents/Resources/assets for
# macOS.
#
# dx copies crates/ui/assets/markdown into a build through esbuild
# `--bundle`, which, without code splitting, folds every chunk editor.js and
# reader.js import when they need one (each code language, Mermaid, KaTeX)
# back into both: reader.js goes from 1 KB to 2.4 MB, and a page fetches
# all of it before it can show its text. The files are already minified,
# so they go in as they are.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
assets=${1:?usage: split-markdown.sh ASSETS}
[[ -d "$assets/markdown" ]] || { echo "split-markdown.sh: no markdown folder in $assets" >&2; exit 1; }
rm -rf "$assets/markdown"
cp -R "$root/crates/ui/assets/markdown" "$assets/markdown"
