#!/usr/bin/env bash
# Renders icon.svg into the PNGs and .ico the desktop apps are bundled with
# (Dioxus.toml's [bundle] icon), and the 1024px one build/macos/release.sh
# makes the Mac app's .icns from. Needs rsvg-convert (librsvg) and ImageMagick;
# on NixOS: nix-shell -p librsvg imagemagick --run build/icons/render.sh
set -euo pipefail
cd "$(dirname "$0")"
for size in 32 64 128 256 512 1024; do
  rsvg-convert -w "$size" -h "$size" icon.svg -o "${size}x${size}.png"
done
magick 32x32.png 64x64.png 128x128.png 256x256.png icon.ico
