#!/usr/bin/env bash
# End-to-end usage tests of the iOS app in the simulator, with Maestro
# (docs/guides/native-apps.md#usage-tests), against the dev stack only.
#
#   tests/e2e/ios/run.sh              build the app, run every flow, clean up
#   tests/e2e/ios/run.sh auth.yaml    just that flow
#   tests/e2e/ios/run.sh --cleanup    only delete the test accounts
#
# Never production, three ways:
#   - It builds the app itself with SANDHOUSE_SERVER_URL pinned to the dev
#     stack, so the app under test can't reach sandhouse.app whatever the
#     environment says, and refuses to run if you point it anywhere else.
#   - It stops unless the dev stack answers on that address.
#   - Test accounts are `@ios-e2e.test` and are deleted through the dev
#     stack's database container, which only exists locally.
#
# Needs: the dev stack up (./start.sh), a booted iOS simulator, dx, Xcode,
# and Maestro (`brew install mobile-dev-inc/tap/maestro`).
set -euo pipefail
cd "$(dirname "$0")/../../.."

DEV_URL="http://localhost:8035"
APP_ID="app.sandhouse"
FLOWS="tests/e2e/ios/flows"
OUT="target/ios-e2e"
TAG="ios-e2e"

cleanup() {
    docker exec -i ant_dev_db psql -U ant -d ant -qAt -v ON_ERROR_STOP=1 \
        -c "DELETE FROM users WHERE email LIKE '%@${TAG}.test';" >/dev/null \
        && echo "deleted the @${TAG}.test accounts"
}

if [[ "${1:-}" == "--cleanup" ]]; then
    cleanup
    exit 0
fi

# Guard 1: only ever the dev stack.
if [[ -n "${SANDHOUSE_SERVER_URL:-}" && "${SANDHOUSE_SERVER_URL%/}" != "$DEV_URL" ]]; then
    echo "refusing: SANDHOUSE_SERVER_URL=$SANDHOUSE_SERVER_URL; these tests only run against $DEV_URL" >&2
    exit 1
fi
# Guard 2: and only while it's up.
if [[ "$(curl -s -m 5 -o /dev/null -w '%{http_code}' "$DEV_URL/api/health")" != "200" ]]; then
    echo "the dev stack isn't answering on $DEV_URL; start it with ./start.sh" >&2
    exit 1
fi
command -v maestro >/dev/null || { echo "maestro not found: brew install mobile-dev-inc/tap/maestro" >&2; exit 1; }
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
xcrun simctl list devices booted | grep -q Booted || { echo "boot a simulator first (open -a Simulator)" >&2; exit 1; }

echo "building the app against $DEV_URL"
SANDHOUSE_SERVER_URL="$DEV_URL" dx build --ios --fullstack=false >/dev/null
xcrun simctl install booted target/dx/sandhouse/debug/ios/Sandhouse.app

trap cleanup EXIT
mkdir -p "$OUT"
RUN="$(date +%s)"
targets=("$FLOWS")
[[ $# -gt 0 ]] && targets=("${@/#/$FLOWS/}")
maestro test \
    --env EMAIL="user-${RUN}@${TAG}.test" \
    --env PASSWORD="ios e2e ${RUN} passphrase" \
    --test-output-dir "$OUT" \
    --format junit --output "$OUT/report.xml" \
    "${targets[@]}"
echo "screenshots and report in $OUT"
