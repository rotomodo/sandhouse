#!/bin/bash
# Builds the iOS app for the App Store: OUT/SandHouse.ipa, signed for
# distribution, to upload with Transporter (or `xcrun altool
# --upload-package`). See docs/guides/app-store.md ("Uploading").
#
#   build/ios/release.sh [OUT]        OUT defaults to dist/
#
# dx builds and bundles the app; this adds what dx 0.7.10 can't:
# - the privacy manifest (PrivacyInfo.xcprivacy, next to this script),
#   which has to sit at the app's top level;
# - the app icons, compiled from Assets.xcassets (see icon.sh);
# - a launch screen: dx's Info.plist names a LaunchScreen storyboard it
#   never makes, which shows black, so this uses an empty UILaunchScreen
#   (the system background) instead;
# - a build number of its own for each upload (CFBundleVersion), which App
#   Store Connect insists on, and the Info.plist keys Xcode would add (the
#   minimum iOS, the SDK and Xcode it was built with);
# - signing for distribution, with the App Store profile and the
#   entitlements it grants.
#
# SANDHOUSE_IOS_PROFILE   an App Store provisioning profile for
#                         app.sandhouse (.mobileprovision); default
#                         build/prod/certs/SandHouse_App_Store.mobileprovision
#                         (gitignored)
# SANDHOUSE_IOS_IDENTITY  the certificate, as `security find-identity`
#                         names it; default the profile's own
# SANDHOUSE_BUILD_NUMBER  CFBundleVersion; default the time, YYYYMMDDHHMM,
#                         which only goes up
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
out=$(mkdir -p "${1:-$root/dist}" && cd "${1:-$root/dist}" && pwd)
cd "$root"
SANDHOUSE_IOS_PROFILE=${SANDHOUSE_IOS_PROFILE:-$root/build/prod/certs/SandHouse_App_Store.mobileprovision}
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}

profile=${SANDHOUSE_IOS_PROFILE:?set SANDHOUSE_IOS_PROFILE to the App Store .mobileprovision}
build_number=${SANDHOUSE_BUILD_NUMBER:-$(date -u +%Y%m%d%H%M)}
work="$root/target/ios-release"
rm -rf "$work"
mkdir -p "$work"

# The profile has to be an App Store one for this team's app.sandhouse.
decoded="$work/profile.plist"
security cms -D -i "$profile" > "$decoded"
read_profile() { /usr/libexec/PlistBuddy -c "Print :$1" "$decoded" 2>/dev/null; }
app_id=$(read_profile Entitlements:application-identifier || true)
if [[ "$app_id" != "BS8KWZH3T8.app.sandhouse" ]]; then
    echo "release.sh: the profile is for ${app_id:-another platform}, not iOS BS8KWZH3T8.app.sandhouse" >&2
    exit 1
fi
if [[ "$(read_profile Entitlements:get-task-allow)" == true ]] || read_profile ProvisionedDevices > /dev/null; then
    echo "release.sh: that's a development or ad hoc profile; App Store uploads need an App Store one" >&2
    exit 1
fi

# By default, the profile's own certificate (by its SHA-1, which codesign
# takes): "Apple Distribution" alone is ambiguous once a keychain has two.
if [[ -n "${SANDHOUSE_IOS_IDENTITY:-}" ]]; then
    identity=$SANDHOUSE_IOS_IDENTITY
else
    signing=$(security find-identity -v -p codesigning)
    identity=
    n=0
    while read_profile "DeveloperCertificates:$n" > "$work/cert.der"; do
        sha=$(openssl x509 -inform DER -in "$work/cert.der" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')
        if grep -q "$sha" <<< "$signing"; then identity=$sha; break; fi
        n=$((n + 1))
    done
    [[ -n "$identity" ]] || { echo "release.sh: none of the profile's certificates is in a keychain" >&2; exit 1; }
fi

dx bundle --ios --release --fullstack=false --target aarch64-apple-ios \
    --package-types ios --out-dir "$work/bundle"
built=$(find "$root/target/dx/sandhouse/release/ios" -maxdepth 1 -name '*.app' -type d | head -1)
[[ -n "$built" ]] || { echo "release.sh: dx made no .app" >&2; exit 1; }
app="$work/Payload/SandHouse.app"
mkdir -p "$work/Payload"
ditto "$built" "$app"
"$root/build/includes/split-markdown.sh" "$app/assets"

plist="$app/Info.plist"
buddy() { /usr/libexec/PlistBuddy -c "$1" "$plist"; }
# Sets $1 to $3 (of type $2), whether or not it's there.
put() { buddy "Delete :$1" 2> /dev/null || true; buddy "Add :$1 $2 $3"; }
put CFBundleVersion string "$build_number"
put CFBundleName string SandHouse
put CFBundlePackageType string APPL
put CFBundleInfoDictionaryVersion string 6.0
# Dioxus.toml's deployment target, which dx builds for but doesn't write.
minimum=$(sed -n 's/^deployment_target = "\(.*\)"/\1/p' "$root/Dioxus.toml")
put MinimumOSVersion string "${minimum:?no deployment_target in Dioxus.toml}"
# What Xcode would write: App Store Connect reads the SDK and Xcode from
# these, to hold uploads to the SDK it requires (see app-store.md).
sdk_version=$(xcrun --sdk iphoneos --show-sdk-platform-version)
sdk_build=$(xcrun --sdk iphoneos --show-sdk-build-version)
xcode_version=$(xcodebuild -version | sed -n 's/^Xcode //p')
xcode_build=$(xcodebuild -version | sed -n 's/^Build version //p')
IFS=. read -r major minor patch _ <<< "$xcode_version.0.0"
put DTPlatformName string iphoneos
put DTPlatformVersion string "$sdk_version"
put DTPlatformBuild string "$sdk_build"
put DTSDKName string "iphoneos$sdk_version"
put DTSDKBuild string "$sdk_build"
put DTXcode string "$(printf '%02d%d%d' "$major" "$minor" "$patch")"   # 26.6 -> 2660
put DTXcodeBuild string "$xcode_build"
put DTCompiler string com.apple.compilers.llvm.clang.1_0
put BuildMachineOSBuild string "$(sw_vers -buildVersion)"
buddy "Delete :UILaunchStoryboardName" 2> /dev/null || true
buddy "Delete :UILaunchScreen" 2> /dev/null || true
buddy "Add :UILaunchScreen dict"
cp "$root/build/ios/PrivacyInfo.xcprivacy" "$app/PrivacyInfo.xcprivacy"
# The app icons: actool makes Assets.car and the small PNGs from the 1024px
# images (rendered by build/ios/icon.sh), and names them in a partial
# Info.plist (CFBundleIcons) that goes into ours.
xcrun actool "$root/build/ios/Assets.xcassets" --compile "$app" \
    --platform iphoneos --target-device iphone \
    --minimum-deployment-target "$minimum" --app-icon AppIcon \
    --output-partial-info-plist "$work/assets.plist" \
    --errors --warnings --output-format human-readable-text
buddy "Delete :CFBundleIcons" 2> /dev/null || true
buddy "Delete :CFBundleIcons~ipad" 2> /dev/null || true
buddy "Delete :CFBundleIconName" 2> /dev/null || true
buddy "Merge $work/assets.plist"
cp "$profile" "$app/embedded.mobileprovision"
rm -rf "$app/_CodeSignature"

# The entitlements: what the profile grants that the app uses, with the
# profile's wildcards (keychain groups) narrowed to this app.
entitlements="$work/entitlements.plist"
ent() { /usr/libexec/PlistBuddy -c "$1" "$entitlements" > /dev/null; }
team=$(read_profile Entitlements:com.apple.developer.team-identifier || true)
ent "Add :application-identifier string $app_id"
ent "Add :com.apple.developer.team-identifier string $team"
ent "Add :keychain-access-groups array"
ent "Add :keychain-access-groups:0 string $app_id"
if read_profile Entitlements:com.apple.developer.applesignin > /dev/null; then
    ent "Add :com.apple.developer.applesignin array"
    ent "Add :com.apple.developer.applesignin:0 string Default"
else
    echo "release.sh: the profile doesn't grant Sign in with Apple; regenerate it in the developer portal" >&2
    exit 1
fi
if aps=$(read_profile Entitlements:aps-environment); then
    ent "Add :aps-environment string $aps"
fi
if [[ "$(read_profile Entitlements:beta-reports-active)" == true ]]; then
    ent "Add :beta-reports-active bool true"
fi

# Anything nested first (none from dx today), then the app.
find "$app" -depth \( -name '*.framework' -o -name '*.dylib' -o -name '*.appex' \) -print0 \
    | xargs -0 -r -n1 codesign --force --sign "$identity" --timestamp=none
codesign --force --sign "$identity" --timestamp=none --entitlements "$entitlements" "$app"
codesign --verify --strict "$app"

ipa="$out/SandHouse.ipa"
rm -f "$ipa"
(cd "$work" && zip -qry "$ipa" Payload)
version=$(buddy "Print :CFBundleShortVersionString")
echo "Made $ipa: version $version, build $build_number"
