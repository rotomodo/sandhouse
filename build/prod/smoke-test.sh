#!/usr/bin/env bash
# Smoke tests a prod image: starts it against an empty, throwaway Postgres
# and checks that migrations apply, /api/health answers 200, pages render,
# the stylesheets and wasm bundle are served, the worker (ant-worker)
# starts and takes the background jobs, and the PDF service (ant-pdf) makes
# a PDF. CI runs it before pushing
# an image; it works locally too, after building one as build/prod/Dockerfile
# says:
#
#   build/prod/smoke-test.sh sandhouse
#
# Env: SMOKE_PORT  host port to publish the app on (default 16353)
set -euo pipefail

IMAGE="${1:?usage: $0 <image>}"
NAME="ant_smoke_$$"
PORT="${SMOKE_PORT:-16353}"
BASE="http://127.0.0.1:$PORT"

log()  { echo "[smoke] $*"; }
fail() { echo "[smoke] FAIL: $*" >&2; exit 1; }

cleanup() {
    local status=$?
    if [ "$status" -ne 0 ]; then
        echo "---- app logs ----"
        docker logs "$NAME-app" 2>&1 | tail -100 || true
        echo "---- worker logs ----"
        docker logs "$NAME-worker" 2>&1 | tail -50 || true
        echo "---- pdf logs ----"
        docker logs "$NAME-pdf" 2>&1 | tail -50 || true
    fi
    docker rm -f "$NAME-app" "$NAME-worker" "$NAME-pdf" "$NAME-db" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
}
trap cleanup EXIT

docker network create "$NAME" >/dev/null

log "starting postgres"
docker run -d --name "$NAME-db" --network "$NAME" \
    -e POSTGRES_USER=ant -e POSTGRES_PASSWORD=ant -e POSTGRES_DB=ant \
    pgvector/pgvector:pg17 >/dev/null
# Over TCP: during init the image runs a temporary server on the socket only,
# then restarts it, and the app's startup migrations mustn't hit that gap.
for i in $(seq 60); do
    docker exec "$NAME-db" pg_isready -q -h 127.0.0.1 -U ant -d ant && break
    [ "$i" = 60 ] && fail "postgres didn't come up"
    sleep 1
done

DB="postgres://ant:ant@$NAME-db:5432/ant"

# JOBS=off, as prod runs it, so the worker below gets the jobs.
log "starting $IMAGE"
docker run -d --name "$NAME-app" --network "$NAME" \
    -p "127.0.0.1:$PORT:8080" \
    -e DATABASE_URL="$DB" -e JOBS=off \
    "$IMAGE" >/dev/null

for i in $(seq 90); do
    curl -fsS -o /dev/null "$BASE/api/health" && break
    [ "$(docker inspect -f '{{.State.Running}}' "$NAME-app")" = true ] || fail "the app exited"
    [ "$i" = 90 ] && fail "/api/health never answered 200"
    sleep 1
done
log "ok  /api/health"

# GET $1 and check the status is 200 and, if given, the content type starts with $2.
expect() {
    local url="$1" type="${2:-}" got
    got="$(curl -sSL -o /dev/null -w '%{http_code} %{content_type}' "$BASE$url")"
    [[ "$got" == "200 $type"* ]] || fail "GET $url: got '$got', want '200 $type'"
    log "ok  $url ($got)"
}

# The home page redirects to the feed; it must render server side.
expect / text/html
page="$(curl -fsSL "$BASE/")"

css="$(grep -oE 'href="/assets/[^"]+\.css"' <<<"$page" | head -1 | cut -d'"' -f2 || true)"
[ -n "$css" ] || fail "the page links no stylesheet from /assets/"
expect "$css" text/css

# Wherever dx put the wasm bundle under public/, it must be served from there.
wasm="$(docker exec "$NAME-app" find /app/public -name '*.wasm' | head -1 || true)"
[ -n "$wasm" ] || fail "no .wasm under /app/public in the image"
expect "${wasm#/app/public}" application/wasm

# The worker serves nothing; it should take the jobs' lock once it has
# loaded the embedding model.
log "starting the worker"
docker run -d --name "$NAME-worker" --network "$NAME" --no-healthcheck \
    -e DATABASE_URL="$DB" \
    "$IMAGE" /app/ant-worker >/dev/null
for i in $(seq 60); do
    docker logs "$NAME-worker" 2>&1 | grep -q "running the background jobs" && break
    [ "$(docker inspect -f '{{.State.Running}}' "$NAME-worker")" = true ] || fail "the worker exited"
    [ "$i" = 60 ] && fail "the worker never took the background jobs"
    sleep 1
done
log "ok  ant-worker runs the background jobs"

# The PDF service: answers its healthcheck and makes a PDF of a small page
# (an equation and a table: Typst and its fonts are in the image). Called
# from inside its container, as it's never published.
log "starting the PDF service"
docker run -d --name "$NAME-pdf" --network "$NAME" --no-healthcheck \
    "$IMAGE" /app/ant-pdf >/dev/null
for i in $(seq 30); do
    docker exec "$NAME-pdf" curl -fsS -o /dev/null http://127.0.0.1:8090/health && break
    [ "$(docker inspect -f '{{.State.Running}}' "$NAME-pdf")" = true ] || fail "the PDF service exited"
    [ "$i" = 30 ] && fail "the PDF service's /health never answered"
    sleep 1
done
request='{"title":"Smoke","byline":"Now","body":"# Hi\n\n$x^2$\n\n| a | b |\n|---|---|\n| 1 | 2 |","wiki_links":null,"site":"http://localhost"}'
magic="$(docker exec "$NAME-pdf" sh -c "curl -fsS -X POST -H 'content-type: application/json' --data '$request' http://127.0.0.1:8090/pdf | head -c 5")"
[ "$magic" = "%PDF-" ] || fail "the PDF service didn't make a PDF (got '$magic')"
log "ok  ant-pdf makes a PDF"

log "passed"
