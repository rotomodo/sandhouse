# syntax=docker/dockerfile:1
# ---------------------------------------------------------------------------
# ant :: production image
# Carries the release build (the app, `/app/server`, the background jobs'
# worker, `/app/ant-worker`, and the PDF service, `/app/ant-pdf`) and the
# embedding model, nothing else: no
# Rust, no dx, no source. CI builds the app first (`dx bundle --web --release
# --out-dir dist`, see .github/workflows/ci.yml) and this only packages it,
# so the build cache stays in CI and the droplet just pulls the image.
#
# To build it locally, run the same dx bundle into dist/ and copy the
# worker and the PDF service in (`cargo build --release -p ant-worker -p
# ant-pdf`, then target/release/ant-worker and ant-pdf to dist/) first,
# then:
#   docker build -f build/prod/Dockerfile -t sandhouse .
#
# Needs at runtime (environment):
#   DATABASE_URL   postgres with pgvector; migrations run on startup
#   PUBLIC_URL     https://sandhouse.app (also turns on Secure cookies)
#   COOKIE_KEY     the same on every copy of the app
#   SMTP_*, MAIL_FROM, GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET (optional)
#   PDF_URL        the PDF service below, e.g. http://pdf:8090 (optional)
# The worker (command /app/ant-worker) only needs DATABASE_URL, and serves
# nothing, so turn the healthcheck off for it.
# The PDF service (command /app/ant-pdf) needs nothing, listens on 8090
# (PDF_ADDR), and its healthcheck is `curl -fsS http://127.0.0.1:8090/health`.
# ---------------------------------------------------------------------------

# The embedding model, pinned and checksummed by the same script dev uses.
FROM debian:trixie-slim AS model
RUN apt-get update && apt-get install -y --no-install-recommends \
        bash ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY build/dev/fetch-model.sh /usr/local/bin/fetch-model.sh
RUN EMBED_MODEL_DIR=/models/embeddinggemma-300m bash /usr/local/bin/fetch-model.sh

# trixie: the build runs on glibc 2.39 (CI's ubuntu-24.04); trixie has 2.41.
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /app app

WORKDIR /app
# The server serves public/ from next to its own binary.
COPY --chown=app:app dist/server /app/server
COPY --chown=app:app dist/public /app/public
COPY --chown=app:app dist/ant-worker /app/ant-worker
COPY --chown=app:app dist/ant-pdf /app/ant-pdf
COPY --from=model --chown=app:app /models /models

ENV IP=0.0.0.0 \
    PORT=8080 \
    EMBED_MODEL_DIR=/models/embeddinggemma-300m \
    RUST_LOG=info

USER app
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/api/health >/dev/null || exit 1

CMD ["/app/server"]
