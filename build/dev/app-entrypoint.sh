#!/usr/bin/env bash
# Dev entrypoint: `dx serve` builds the server and the wasm bundle, runs the
# server, and on a change hot-reloads rsx/CSS or rebuilds and restarts.
set -euo pipefail

# sqlx::query! checks SQL against the live schema at compile time (this
# container sets DATABASE_URL), so the migrations must be applied before the
# first build; the app's own startup migrate! can't help, since the binary
# won't compile against an empty database. dx doesn't re-run this on change:
# after adding a migration, `docker exec ant_dev_app sqlx migrate run`.
echo "[entrypoint] applying migrations..."
sqlx migrate run

# Example data (build/dev/seed.sql, mounted in by the compose file). It skips
# rows that already exist, so it runs on every start. A seed that has fallen
# behind the schema shouldn't keep the app down, so failures only warn.
if [ -f /app/seed.sql ]; then
    echo "[entrypoint] seeding example data..."
    psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -q -f /app/seed.sql \
        || echo "[entrypoint] WARNING: seed.sql failed; starting without it"
fi

# The embedding model (build/dev/fetch-model.sh, mounted in by the compose
# file), into ./models on the host, so the host and the container share one
# copy and it survives rebuilds. Instant once it's there. Without it the app
# still runs, with keyword search only, so failures only warn.
if [ -x /usr/local/bin/fetch-model.sh ]; then
    echo "[entrypoint] checking the embedding model..."
    /usr/local/bin/fetch-model.sh \
        || echo "[entrypoint] WARNING: couldn't fetch the embedding model; starting without it"
fi

# Listens where the app always has; nginx proxies to it, websockets (hot
# reload) included.
echo "[entrypoint] starting dx serve..."
exec dx serve --web --addr 0.0.0.0 --port 6353 --interactive false --open false
