#!/bin/bash
# Builds the Mac app for release, as .github/workflows/release-apps.yml
# does (it can run anywhere with Xcode and dx):
#
#   OUT/SandHouse-macos-arm64.dmg           what /download links to
#   OUT/SandHouse-macos-arm64.app.tar.gz    what the app updates itself
#                                           from (ui::native::update)
#
#   build/macos/release.sh [OUT]            OUT defaults to dist/
#
# Signed and notarized when it's given what for (otherwise unsigned, for
# trying the build; SANDHOUSE_REQUIRE_SIGNING=true makes that an error):
#
# SANDHOUSE_SIGN_IDENTITY  a Developer ID Application certificate in a
#                          keychain, as `security find-identity` names it
# SANDHOUSE_PROFILE        a Developer ID provisioning profile for
#                          app.sandhouse
# SANDHOUSE_NOTARY_KEY     an App Store Connect API key (.p8) for notarytool,
#   _KEY_ID, _ISSUER       with its key id and issuer id
#
# See docs/guides/native-apps.md ("The Mac release").
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
out=$(mkdir -p "${1:-$root/dist}" && cd "${1:-$root/dist}" && pwd)
cd "$root"

name=SandHouse
# /download links to the first (a test there checks), latest.json to the
# second; keep both the same from release to release.
dmg="$out/SandHouse-macos-arm64.dmg"
archive="$out/SandHouse-macos-arm64.app.tar.gz"
work="$root/target/mac-release"

signing=false
if [[ -n "${SANDHOUSE_SIGN_IDENTITY:-}" && -n "${SANDHOUSE_PROFILE:-}" ]]; then
    signing=true
elif [[ "${SANDHOUSE_REQUIRE_SIGNING:-}" == true ]]; then
    echo "release.sh: SANDHOUSE_SIGN_IDENTITY and SANDHOUSE_PROFILE are needed to sign" >&2
    exit 1
fi
notarizing=false
if [[ -n "${SANDHOUSE_NOTARY_KEY:-}" && -n "${SANDHOUSE_NOTARY_KEY_ID:-}" && -n "${SANDHOUSE_NOTARY_ISSUER:-}" ]]; then
    notarizing=true
elif [[ "${SANDHOUSE_REQUIRE_SIGNING:-}" == true ]]; then
    echo "release.sh: SANDHOUSE_NOTARY_KEY, _KEY_ID and _ISSUER are needed to notarize" >&2
    exit 1
fi

rm -rf "$work"
mkdir -p "$work"
dx bundle --macos --release --fullstack=false --package-types macos --out-dir "$work/bundle"

# dx 0.7.10 makes the .app twice: building it, with the Info.plist that
# Dioxus.toml describes ([macos], [macos.plist], [permissions]), then
# bundling it, with one of its own that has none of that: no microphone
# string (voice would get silence), macOS 10.13, the name "Sandhouse".
# The bundle has the icon, so it's the one to keep, with the build's
# Info.plist, pointed at the icon.
built=$(find "$root/target/dx/sandhouse/release/macos" -maxdepth 1 -name '*.app' -type d | head -1)
bundled=$(find "$work/bundle" -name '*.app' -type d -prune | head -1)
[[ -n "$built" && -n "$bundled" ]] || { echo "release.sh: dx made no .app" >&2; exit 1; }
app="$work/$name.app"
ditto "$bundled" "$app"
cp "$built/Contents/Info.plist" "$app/Contents/Info.plist"
"$root/build/includes/split-markdown.sh" "$app/Contents/Resources/assets"
# The menu bar's name; dx's is "Sandhouse".
/usr/libexec/PlistBuddy -c "Set :CFBundleName $name" "$app/Contents/Info.plist"
# dx 0.7.10 scales every size in its .icns (up to 1024px) from the first PNG
# in Dioxus.toml's list, the 32px one, so the icon comes out blurry. This
# one is made from the 1024px render instead (build/icons/render.sh).
icon=$(cd "$app/Contents/Resources" && ls -- *.icns 2>/dev/null | head -1 || true)
icon=${icon:-$name.icns}
iconset="$work/$name.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" build/icons/1024x1024.png --out "$iconset/icon_${size}x${size}.png" > /dev/null
    sips -z $((size * 2)) $((size * 2)) build/icons/1024x1024.png --out "$iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/$icon"
/usr/libexec/PlistBuddy -c "Set :CFBundleIconFile $icon" "$app/Contents/Info.plist" 2>/dev/null \
    || /usr/libexec/PlistBuddy -c "Add :CFBundleIconFile string $icon" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" > /dev/null
/usr/libexec/PlistBuddy -c 'Print :NSMicrophoneUsageDescription' "$app/Contents/Info.plist" > /dev/null \
    || { echo "release.sh: the Info.plist has no microphone string" >&2; exit 1; }

# Notarizes $1 (a .zip or .dmg) and staples the ticket to $2, so it opens
# offline too.
notarize() {
    xcrun notarytool submit "$1" --wait \
        --key "$SANDHOUSE_NOTARY_KEY" --key-id "$SANDHOUSE_NOTARY_KEY_ID" --issuer "$SANDHOUSE_NOTARY_ISSUER"
    staple "$2"
}

# Fetches the ticket from Apple (CloudKit) and attaches it. Apple's side
# drops the connection now and then, and a ticket can take a minute to
# show up after "Accepted" (stapler's errors 65 and 68), so it tries a few
# times before giving up; notarizing again wouldn't help.
staple() {
    local try
    for try in 1 2 3 4 5; do
        if xcrun stapler staple "$1"; then
            return 0
        fi
        echo "release.sh: stapling $1 failed (try $try of 5); trying again in $((try * 20))s" >&2
        sleep $((try * 20))
    done
    return 1
}

if $signing; then
    SANDHOUSE_SIGN_RELEASE=1 "$root/build/macos/sign.sh" "$app"
    if $notarizing; then
        ditto -c -k --keepParent "$app" "$work/$name.zip"
        notarize "$work/$name.zip" "$app"
    fi
fi

# The update: the .app at the archive's top, which the updater unpacks in
# place of the installed one. No ._ files (COPYFILE_DISABLE).
COPYFILE_DISABLE=1 tar -czf "$archive" -C "$work" "$name.app"

# The disk image: the app and a link to drag it onto.
stage="$work/dmg"
mkdir -p "$stage"
ditto "$app" "$stage/$name.app"
ln -s /Applications "$stage/Applications"
rm -f "$dmg"
hdiutil create -volname "$name" -srcfolder "$stage" -ov -format UDZO "$dmg"
if $signing; then
    codesign --force --timestamp --sign "$SANDHOUSE_SIGN_IDENTITY" "$dmg"
    if $notarizing; then
        notarize "$dmg" "$dmg"
    fi
fi

ls -l "$dmg" "$archive"
