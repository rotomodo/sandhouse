#!/usr/bin/env bash
# Regenerates .sqlx/ the way CI checks it (docs/guides/model-changes.md,
# step 5): against a fresh database holding only the migrations, never the
# dev database. sqlx works out which columns can be NULL from the query
# plan, and the plan depends on what's in the tables, so a cache made
# against the seeded dev data can differ from CI's and fail it.
#
# Needs the dev stack's Postgres up. Pass extra cargo args after it if
# you like (e.g. `-q`).
set -euo pipefail
cd "$(dirname "$0")"

# Without a psql of its own, use the dev database container's.
if ! command -v psql >/dev/null; then
  psql() { docker exec -i ant_dev_db psql "$@"; }
fi

server=${SQLX_PREPARE_SERVER:-postgres://ant:ant@127.0.0.1:5432}
db=sqlx_prepare_$$
admin="$server/ant"

backup=$(mktemp -d)
cp .sqlx/*.json "$backup"/
cleanup() {
  # A build that failed partway leaves .sqlx/ half written: put it back.
  if [ "$done" != 1 ]; then
    rm -f .sqlx/*.json
    cp "$backup"/*.json .sqlx/
  fi
  rm -rf "$backup"
  psql "$admin" -qc "DROP DATABASE IF EXISTS $db WITH (FORCE)"
}
done=0
psql "$admin" -v ON_ERROR_STOP=1 -qc "CREATE DATABASE $db"
trap cleanup EXIT

# Plain psql, in name order, as CI applies them.
for f in migrations/*.sql; do
  psql "$server/$db" -v ON_ERROR_STOP=1 -q <"$f" >/dev/null
done

rm -f .sqlx/*.json
touch crates/backend/src/lib.rs
SQLX_OFFLINE=false SQLX_OFFLINE_DIR="$PWD/.sqlx" DATABASE_URL="$server/$db" \
  cargo check --workspace --all-targets --features db-tests "$@"
done=1

git status --short -- .sqlx
