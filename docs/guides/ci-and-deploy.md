# CI and deploying

`.github/workflows/ci.yml` checks every push to `main` and builds the
production image that the droplet pulls from GHCR: the droplet doesn't have
the RAM to compile the app itself. Other branches only run it by hand
(Actions → CI → Run workflow), to save Actions minutes; run the checks
locally before merging (docs/guides/testing.md).

## What CI runs

| Job | Does | Fails when |
|---|---|---|
| Lint and test | `cargo clippy` for the server and every crate (tests included) and for wasm, `-D warnings`; regenerates `.sqlx/` against a Postgres with every migration applied; unit tests with the embedding model present; database tests | Any warning; `.sqlx/` differs from what's committed; any test fails |
| Dependency audit | `cargo audit` on `Cargo.lock` | A crate has a RustSec advisory not ignored, with its reason, in `.cargo/audit.toml` |
| Production image | Main only, after both above: `dx bundle` on the runner, packages it with `build/prod/Dockerfile`, runs `build/prod/smoke-test.sh` on it, pushes it | The image doesn't come up healthy against an empty database and serve its pages, CSS and wasm |

To see a run fail before you push, run the same things on the host:

```sh
cargo lint -- -D warnings
cargo lint-web -- -D warnings
cargo test --workspace
DATABASE_URL=postgres://ant:ant@127.0.0.1:5432/ant cargo test --features db-tests --test db
```

`cargo lint` and `cargo lint-web` are aliases in `.cargo/config.toml`, for
the two clippy runs over the workspace: the server build of every crate,
tests included, and the browser build of the crates that go into the wasm
bundle. CI runs the same aliases, so changing one changes both.

`Cargo.lock` is committed, so a `Cargo.toml` change needs its `Cargo.lock`
change alongside.

## The image

`ghcr.io/retomodo/sandhouse`, tagged `latest` and `sha-<short commit>` from
every push to `main` that passes. Deploy a `sha-` tag rather than `latest`,
so a rollback is deploying the previous tag.

The app is compiled on the runner (ubuntu-24.04), not in Docker, and
`build/prod/Dockerfile` only packages `dist/` onto `debian:trixie-slim`. So
the runner's glibc must not be newer than trixie's: bump the runner and the
base image together. The image also carries the embedding model, so it
needs no volume and no download on start. It runs as uid 10001, serves on
8080, and applies migrations on startup; `/api/health` answers 503 until the
database is reachable, and the image's `HEALTHCHECK` uses it.

To build and check it by hand (slow: a full release build):

```sh
dx bundle --web --release --out-dir dist
docker build -f build/prod/Dockerfile -t sandhouse .
build/prod/smoke-test.sh sandhouse
```

## Running it on prod

The package is private unless you make it public in the org's package
settings, so log the server in once with a personal access token (classic)
that has `read:packages`:

```sh
echo "$TOKEN" | docker login ghcr.io -u <github user> --password-stdin
```

Run it next to a `pgvector/pgvector:pg17` database, behind a reverse proxy
(it has no TLS or rate limiting of its own; see `build/dev/nginx/`). The
proxy must pass websocket upgrades through (`Upgrade` and `Connection`
headers, as `build/dev/nginx/conf.d/proxy_params.inc` does): voice calls run
over one. It must also pass `/.well-known/` through (MCP clients find
where to sign in there; see [MCP](mcp.md#oauth)), which a rule hiding
dotfiles would block.

Run a single instance for now: voice calls and live presentations in
progress are kept in each process's memory (they move to a shared gateway
later; see the system design page on the SandHouse board). The rest is
ready for more than one:

- **Cookies**: give every instance the same `COOKIE_KEY`, or a Google
  sign-in that starts on one fails on another.
- **Background jobs** (embeddings, meeting reminders, pruning;
  `backend::jobs`) run in one process at a time, whichever holds a postgres
  advisory lock; another takes over if it stops. `JOBS=off` keeps an
  instance out, and `ant-worker` (`crates/worker`) runs only the jobs, so
  the instances answering requests can leave the embedding model's batches
  to it. It isn't in the image yet.
- **Rate limits** (contact form, new OAuth apps) are counted in postgres
  (`db::rate_limits`), shared by every instance.

Environment (`build/dev/env/.env.example` explains each one):

| Variable | Needed | Notes |
|---|---|---|
| `DATABASE_URL` | Yes | `postgres://user:pass@db:5432/ant` |
| `COOKIE_KEY` | Yes | At least 32 random bytes (`openssl rand -base64 48`), the same on every instance and kept across deploys: it encrypts the cookie that carries a Google sign-in across the round trip. Without it each process makes its own and logs a warning, which only works with a single instance and interrupts sign-ins in flight on a restart |
| `JOBS` | No | `off` keeps this process from running the background jobs (some other instance, or `ant-worker`, must). On by default |
| `PUBLIC_URL` | Yes | Where browsers reach the site, `https://…`. It sets `Secure` cookies, the links in emails, and the OAuth issuer and MCP address clients are told (no trailing path; a trailing `/` is dropped) |
| `SMTP_HOST`, `SMTP_PORT`, `SMTP_TLS`, `SMTP_USERNAME`, `SMTP_PASSWORD`, `MAIL_FROM` | For email | Without `SMTP_HOST`, emails are only logged. On DigitalOcean use `SMTP_PORT=2465`: 465 and 587 are blocked |
| `OPENAI_APPS_CHALLENGE` | No | The token ChatGPT's plugin directory gives to check the domain; served at `/.well-known/openai-apps-challenge`. See [MCP](mcp.md#assistants-and-the-plugin) |
| `ADMIN_EMAIL_DOMAIN` | No | Verified accounts at this domain become admins; see [admin.md](admin.md) |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | For Google sign-in | Off without them |
| `VOICE_STUN_URLS` | No | STUN servers for voice calls, comma-separated. Default Google's `stun:stun.l.google.com:19302`; empty for none |
| `VOICE_TURN_URLS`, `VOICE_TURN_USERNAME`, `VOICE_TURN_PASSWORD` | No | A TURN relay (coturn, say) for calls between browsers that can't reach each other directly; see [voice.md](voice.md) |
| `RUST_LOG` | No | Default `info` |

## Email DNS

Mail goes out through Resend from `mail.sandhouse.app`; the DNS is on
Cloudflare. What keeps it out of spam is mostly these records, not code:

| Record | What it's for |
|---|---|
| `resend._domainkey.mail` TXT | Resend's DKIM key (from Resend's domain page) |
| `rsend.mail` CNAME | Resend's bounce address, which carries the SPF |
| `_dmarc` and `_dmarc.mail` TXT | DMARC, reports to `dmarc@rotomodo.com`. Another domain only gets reports if it says so: `rotomodo.com` has `sandhouse.app._report._dmarc` TXT `v=DMARC1` |
| `default._bimi.mail` TXT | The logo mail apps show (BIMI): `v=BIMI1; l=https://sandhouse.app/bimi.svg;`. Only counts with DMARC at `p=quarantine` or `p=reject`; Gmail and Apple Mail also want a mark certificate (`a=`) |

`/bimi.svg` is `crates/ui/assets/icons/bimi.svg`, a copy of the logo in SVG
Tiny PS (square, solid background, `<title>`, no `<style>`). Redo it from
`logo.svg` if the logo changes. To check a change, send a password reset to
a [mail-tester](https://www.mail-tester.com) address.
