#!/usr/bin/env bash
# Renders the iOS app icons into build/ios/Assets.xcassets: the default
# (AppIcon) and the alternates people can pick in Preferences → App icon,
# one per brand/logo-*.svg. build/ios/release.sh compiles the catalog into
# the app with actool, which makes every smaller size from these 1024px
# images.
#
# Needs rsvg-convert (librsvg): brew install librsvg
#
# The list below has to match ui::native::app_icon::ICONS (the names and
# colors the picker shows). Unlike the desktop icon, these are full-bleed
# squares with no corners (iOS masks them) and no alpha channel (App Store
# Connect turns down an icon with one). The ant gets an outline in its own
# color, so the legs still show at the smallest sizes (Settings, 58px).
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

logo=../../brand/logo-white-on-black.svg
ant=$(grep -o ' d="[^"]*"' "$logo" | sed 's/ d="//; s/"$//')
[[ -n "$ant" ]] || { echo "icon.sh: no ant path in $logo" >&2; exit 1; }

# The brand's colors (brand/logo-*.svg).
white='#ffffff' black='#1b1c1f' brown='#5b3a1f' sand='#c9a227' blue='#2893cc'

# name, ant, background. The first is the default.
icons=(
    "AppIcon $white $black"
    "AppIcon-BrownOnWhite $brown $white"
    "AppIcon-BrownOnSand $brown $sand"
    "AppIcon-BlackOnWhite $black $white"
    "AppIcon-BlackOnBlue $black $blue"
)

# The ant in $1 on $2 (none: transparent), as $3.png.
render() {
    local bg=""
    [[ "$2" != none ]] && bg="<rect width=\"1024\" height=\"1024\" fill=\"$2\"/>"
    cat > "$work/icon.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">$bg
<g transform="translate(512 512) translate(-502 -499)">
<path d="$ant" fill="$1" stroke="$1" stroke-width="7" stroke-linejoin="round"/>
</g>
</svg>
EOF
    # -b flattens onto the background, so the PNG has no alpha channel.
    local flatten=()
    [[ "$2" != none ]] && flatten=(-b "$2")
    rsvg-convert -w 1024 -h 1024 ${flatten[@]+"${flatten[@]}"} "$work/icon.svg" -o "$3.png"
}

# One image entry of a Contents.json; $2 is the appearance, if any.
entry() {
    local appearance=""
    [[ -n "${2:-}" ]] && appearance="\"appearances\" : [ { \"appearance\" : \"luminosity\", \"value\" : \"$2\" } ], "
    echo "    { ${appearance}\"filename\" : \"$1\", \"idiom\" : \"universal\", \"platform\" : \"ios\", \"size\" : \"1024x1024\" }"
}

rm -rf Assets.xcassets/AppIcon*.appiconset
for icon in "${icons[@]}"; do
    read -r name fg bg <<< "$icon"
    set="Assets.xcassets/$name.appiconset"
    mkdir -p "$set"
    render "$fg" "$bg" "$set/$name"
    entries=$(entry "$name.png")
    # Only the default has dark and tinted versions: someone who picked an
    # alternate gets the colors they picked, in dark mode too.
    if [[ "$name" == AppIcon ]]; then
        # Dark: the ant on nothing; iOS draws its own dark background.
        render "$white" none "$set/$name-dark"
        # Tinted: grayscale, which iOS recolors with the person's tint.
        render "$white" '#000000' "$set/$name-tinted"
        entries+=$',\n'"$(entry "$name-dark.png" dark)"
        entries+=$',\n'"$(entry "$name-tinted.png" tinted)"
    fi
    printf '{\n  "images" : [\n%s\n  ],\n  "info" : { "author" : "xcode", "version" : 1 }\n}\n' "$entries" > "$set/Contents.json"
done

echo "Rendered ${#icons[@]} icons into Assets.xcassets"
