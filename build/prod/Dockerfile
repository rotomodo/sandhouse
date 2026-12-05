# syntax=docker/dockerfile:1
# ---------------------------------------------------------------------------
# ant :: production image
# Carries the release build (the app, `/app/server`, the background jobs'
# worker, `/app/ant-worker`, the PDF service, `/app/ant-pdf`, and the LaTeX
# service, `/app/ant-latex`) and the embedding model, nothing else: no
# Rust, no dx, no source. CI builds the app first (`dx bundle --web --release
# --out-dir dist`, see .github/workflows/ci.yml) and this only packages it,
# so the build cache stays in CI and the droplet just pulls the image.
#
# To build it locally, run the same dx bundle into dist/, then
# `build/includes/split-markdown.sh dist/public/assets`, and copy the
# worker and the two services in (`cargo build --release -p ant-worker -p
# ant-pdf -p ant-latex`, then those three from target/release/ to dist/)
# first, then:
#   docker build -f build/prod/Dockerfile -t sandhouse .
#
# Needs at runtime (environment):
#   DATABASE_URL   postgres with pgvector; migrations run on startup
#   PUBLIC_URL     https://sandhouse.app (also turns on Secure cookies)
#   COOKIE_KEY     the same on every copy of the app
#   SMTP_*, MAIL_FROM, GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET (optional),
#   APPLE_* (optional; Sign in with Apple and pushes, docs/guides/notifications.md)
#   PDF_URL        the PDF service below, e.g. http://pdf:8090 (optional)
#   LATEX_URL      the LaTeX service below, e.g. http://latex:8091 (optional)
# The worker (command /app/ant-worker) needs DATABASE_URL, plus APPLE_KEY_ID,
# APPLE_PRIVATE_KEY and APPLE_TEAM_ID for pushes (it runs the push job), and
# serves nothing, so turn the healthcheck off for it.
# The PDF service (command /app/ant-pdf) needs nothing, listens on 8090
# (PDF_ADDR), and its healthcheck is `curl -fsS http://127.0.0.1:8090/health`.
# The LaTeX service (command /app/ant-latex) needs Tectonic and the TeX
# bundle in /opt/tex, which aren't in the image (2.8 GB): a volume there,
# filled once by running /usr/local/bin/fetch-tex.sh with network, then
# mounted read only. Listens on 8091 (LATEX_ADDR); healthcheck
# `curl -fsS http://127.0.0.1:8091/health`. See docs/guides/latex.md.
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
    && useradd --system --uid 10001 --home-dir /app app \
    && mkdir -p /opt/tex /var/cache/ant-latex \
    && chown app:app /opt/tex /var/cache/ant-latex

WORKDIR /app
# What rarely changes first, so its layers come from the cache unchanged
# and a deploy only downloads the binaries' layers, not the model again.
COPY --from=model --chown=app:app /models /models
# Fills a volume at /opt/tex (owned by app, so an empty one is too).
COPY --chmod=755 build/dev/fetch-tex.sh /usr/local/bin/fetch-tex.sh
# The server serves public/ from next to its own binary.
COPY --chown=app:app dist/server /app/server
COPY --chown=app:app dist/public /app/public
COPY --chown=app:app dist/ant-worker /app/ant-worker
COPY --chown=app:app dist/ant-pdf /app/ant-pdf
COPY --chown=app:app dist/ant-latex /app/ant-latex

ENV IP=0.0.0.0 \
    PORT=8080 \
    EMBED_MODEL_DIR=/models/embeddinggemma-300m \
    TEX_DIR=/opt/tex \
    LATEX_TECTONIC=/opt/tex/bin/tectonic \
    LATEX_BUNDLE=/opt/tex/bundle \
    LATEX_CACHE=/var/cache/ant-latex \
    RUST_LOG=info

USER app
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/api/health >/dev/null || exit 1

CMD ["/app/server"]
