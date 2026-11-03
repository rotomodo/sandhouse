#!/bin/sh
# Signs a dx-built SandHouse.app so Sign in with Apple works in it
# (ui::native::apple): embeds a provisioning profile that grants the
# entitlement, then signs with sandhouse.entitlements. dx signs Mac apps
# without a profile, and macOS won't open an app that claims Sign in with
# Apple without one. See docs/guides/native-apps.md ("Signing the Mac app").
#
#   build/macos/sign.sh target/dx/sandhouse/debug/macos/Sandhouse.app
#
# SANDHOUSE_PROFILE: the profile (a .provisionprofile from the developer
#   portal); default build/macos/dev.provisionprofile (gitignored).
# SANDHOUSE_SIGN_IDENTITY: the certificate to sign with, as `security
#   find-identity -v -p codesigning` lists it; default "Apple Development",
#   which works when there's only one.
# SANDHOUSE_SIGN_RELEASE=1: sign for release (build/macos/release.sh), as
#   notarization wants: the hardened runtime and a secure timestamp. Needs
#   a Developer ID certificate and a Developer ID profile.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
app=${1:?usage: build/macos/sign.sh path/to/SandHouse.app}
profile=${SANDHOUSE_PROFILE:-$here/dev.provisionprofile}
identity=${SANDHOUSE_SIGN_IDENTITY:-Apple Development}
entitlements=$here/sandhouse.entitlements

[ -d "$app/Contents" ] || { echo "sign.sh: $app isn't an app bundle" >&2; exit 1; }
[ -f "$profile" ] || { echo "sign.sh: no profile at $profile (set SANDHOUSE_PROFILE)" >&2; exit 1; }

# The profile has to be for this team's app.sandhouse, with Sign in with
# Apple; otherwise the app is killed on launch or the sheet fails.
decoded=$(mktemp)
trap 'rm -f "$decoded"' EXIT
security cms -D -i "$profile" > "$decoded"
app_id=$(/usr/libexec/PlistBuddy -c 'Print :Entitlements:com.apple.application-identifier' "$decoded")
if [ "$app_id" != "BS8KWZH3T8.app.sandhouse" ]; then
    echo "sign.sh: the profile is for $app_id, not BS8KWZH3T8.app.sandhouse" >&2
    exit 1
fi
if ! /usr/libexec/PlistBuddy -c 'Print :Entitlements:com.apple.developer.applesignin' "$decoded" > /dev/null 2>&1; then
    echo "sign.sh: the profile doesn't grant Sign in with Apple; regenerate it in the developer portal" >&2
    exit 1
fi

if [ "${SANDHOUSE_SIGN_RELEASE:-}" = 1 ]; then
    how="--options runtime --timestamp"
else
    how="--timestamp=none"
fi

cp "$profile" "$app/Contents/embedded.provisionprofile"
# shellcheck disable=SC2086 # $how is two flags
codesign --force $how --sign "$identity" --entitlements "$entitlements" "$app"
codesign --verify --strict "$app"
echo "Signed $app"
