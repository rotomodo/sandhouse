# CI and deploying

`.github/workflows/ci.yml` checks every push to `main` and builds the
production image that the droplet pulls from GHCR: the droplet doesn't have
the RAM to compile the app itself. Other branches only run it by hand
(Actions → CI → Run workflow), to save Actions minutes; run the checks
locally before merging (docs/guides/testing.md). A push that only changes
`docs/` or the Markdown at the root (`README.md`, `AGENTS.md`) skips CI too
(`paths-ignore`): nothing built reads them. The help pages and blog posts
the app shows are Markdown under `crates/`, so changing those still runs it.

## What CI runs

Every job runs on its own runner, side by side: the image is built while the
checks run, only tagged for deploying once they've all passed, and then
deployed. A check that fails (`lint`, `lint-web`, `test`, `audit`) cancels
the whole run from its last step (`gh run cancel`, hence those jobs'
`actions: write`): nothing will be deployed, and the app and image builds
would otherwise carry on for another ~15 minutes. The failed job keeps its
red mark; the others show as cancelled.

```
lint ───────┐
lint-web ───┤
test ───────┼──▶ release ──▶ deploy ──▶ notify
audit ──────┤
app ──┐     │
binaries ┴▶ image
```

| Job | Does | Fails when |
|---|---|---|
| `lint` | `cargo lint` (clippy for the server and every crate, tests included, `-D warnings`) against a Postgres with every migration applied, regenerating `.sqlx/` in the same pass | Any warning; `.sqlx/` differs from what's committed |
| `lint-web` | `cargo lint-web` (clippy for the wasm build) | Any warning |
| `test` | Unit tests with the embedding model present; database tests | Any test fails |
| `audit` | `cargo audit` on `Cargo.lock` | A crate has a RustSec advisory not ignored, with its reason, in `.cargo/audit.toml` |
| `app` | Main only: `dx bundle` (the server and the wasm bundle), kept as an artifact | It doesn't build |
| `binaries` | Main only: `ant-worker`, `ant-pdf` and `ant-latex`, kept as an artifact. Apart from `app`, as cargo's `release` profile shares nothing with dx's | They don't build |
| `image` | Packages both with `build/prod/Dockerfile`, runs `build/prod/smoke-test.sh` on it, pushes it as `candidate-<commit>` | The image doesn't come up healthy against an empty database and serve its pages, CSS and wasm; the worker doesn't take the jobs; the PDF service doesn't make a PDF; the LaTeX service doesn't run, or the image can't fill its TeX volume |
| `release` | Once all of the above pass: tags the candidate `latest` and `sha-<short commit>` (copying its manifest, so seconds) | |
| `deploy` | Main only, once the repository has the `DEPLOY_HOST` variable: SSHes to the droplet and deploys that `sha-` tag ([below](#deploying-from-ci)) | The deploy stops on a copy that doesn't come up healthy (the other keeps serving the old image) |
| `notify` | Always, last, once the repository has the `SANDHOUSE_ALERT_WEBHOOK` secret (a channel's webhook from board settings → Integrations, or Discord's): posts passed, passed and deployed, or failed with the failed jobs' names. A run that was only cancelled (by a newer push) posts nothing | Never: a post that fails is a warning |

The `test` job runs the unit and database tests from one build,
`cargo test --workspace --features db-tests` (the packages and features
`cargo lint` checks). Running `--test db` on its own, as locally, resolves
features for the `ant` package alone and rebuilt much of the workspace a
second time. With full debug info the test build ran the runner out of
disk, so it builds with `CARGO_PROFILE_DEV_DEBUG=line-tables-only`
(backtraces still give file and line) and first deletes SDKs the runner
ships with but the tests don't use. If a job runs out of disk again, give it
the same two.

Each job keeps its own Rust cache (rust-cache keys them by job). They share
the repository's 10 GB of Actions cache with the image's Docker layers and
the app builds' caches; if it fills, the oldest are dropped and the next run
of that job builds cold, which costs far more minutes than a warm one. So
caches are only saved from runs on `main` (`save-if`): a run by hand on a
branch, or a tag's run of `release-apps.yml`, would save one that only that
branch or tag can restore. To see what's using it: Actions → Caches.

To see a run fail before you push, run the same things on the host:

```sh
cargo lint -- -D warnings
cargo lint-web -- -D warnings
cargo clippy -p ant -p ant-ui -p ant-api -p ant-models --no-default-features --features desktop -- -D warnings
cargo audit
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

`ghcr.io/rotomodo/sandhouse`, tagged `latest` and `sha-<short commit>` from
every push to `main` that passes. Deploy a `sha-` tag rather than `latest`,
so a rollback is deploying the previous tag. Every push to `main` also
leaves a `candidate-<commit>` tag, passed or not: never deploy one of
those, and prune old ones now and then (the package's settings on GitHub,
or a cleanup action), as they each hold an image.

The app is compiled on the runner (ubuntu-24.04), not in Docker, and
`build/prod/Dockerfile` only packages `dist/` onto `debian:trixie-slim`. So
the runner's glibc must not be newer than trixie's: bump the runner and the
base image together. The image also carries the embedding model, so it
needs no volume and no download on start. Next to the app (`/app/server`) it
carries the worker, `/app/ant-worker`, the PDF service, `/app/ant-pdf`
([PDF export](pdf.md)), and the LaTeX service, `/app/ant-latex`
([LaTeX spaces](latex.md)), each run as a container of its own. The
LaTeX service's TeX files (2.8 GB) aren't in the image but in a volume
on the server. Layers that rarely change (the model, `fetch-tex.sh`) come
before the binaries in `build/prod/Dockerfile`, so they're cached
unchanged and a deploy downloads only the binaries' layers again. It runs as uid 10001, serves on
8080, and applies migrations on startup; `/api/health` answers 503 until the
database is reachable, and the image's `HEALTHCHECK` uses it.

To build and check it by hand (slow: a full release build):

```sh
dx bundle --web --release --out-dir dist
cargo build --release -p ant-worker -p ant-pdf -p ant-latex \
  && cp target/release/ant-worker target/release/ant-pdf target/release/ant-latex dist/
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
headers, as `build/dev/nginx/conf.d/proxy_params.inc` does): the gateway
and live presentations run over one. Voice calls need LiveKit beside it,
reached at `/livekit/` through the proxy (see [Voice](voice.md#setting-it-up)). It must also pass `/.well-known/` through (MCP clients find
where to sign in there; see [MCP](mcp.md#oauth)), which a rule hiding
dotfiles would block.

### More than one copy

Prod runs two copies of the app, one `ant-worker`, one `ant-pdf` and one `ant-latex` (the compose file and
nginx config are in the `containers` repo, next to this one), so a crash or
a deploy that restarts one copy leaves the other answering. What lets them
share the work:

- **Cookies**: give every copy the same `COOKIE_KEY`, or a Google sign-in
  that starts on one fails on another.
- **Background jobs** (`backend::jobs`; see
  [Background jobs](background-jobs.md)): embedding runs from a queue in
  every process taking part, side by side, so more workers embed faster;
  the rest (reminders, clustering, pruning) run in one process at a time,
  whichever holds a postgres advisory lock; another takes over if it
  stops. The image carries `/app/ant-worker` (`crates/worker`), which runs
  only the jobs; prod starts the apps with `JOBS=off` so the embedding
  model's batches stay off the copies answering requests. Scale embedding
  with more worker containers, or `EMBED_SESSIONS` per container. The
  worker needs only `DATABASE_URL` and `DATABASE_DIRECT_URL` (and the
  model), and serves nothing, so
  its container turns the image's healthcheck off.
- **PDF export** goes through one `ant-pdf` container (command
  `/app/ant-pdf`), which every copy reaches at `PDF_URL`. It keeps
  nothing, so it can restart any time; give it its own healthcheck,
  `curl -fsS http://127.0.0.1:8090/health`, in place of the image's. Keep
  it on the private network only: it fetches the pictures pages show, and
  doesn't need to be reachable from outside.
- **LaTeX compiles** go through one `ant-latex` container (command
  `/app/ant-latex`), which every copy reaches at `LATEX_URL`. Its TeX
  files are a volume that a one-off container (`/usr/local/bin/fetch-tex.sh`)
  fills before it starts: 2.9 GB the first time, a quick check on later
  deploys. It keeps nothing else, so it can restart any time (it remakes
  its LaTeX format in seconds); healthcheck
  `curl -fsS http://127.0.0.1:8091/health`. Put it on an internal network
  with only the apps, as compiles run what people write. It needs Landlock
  (Linux 5.13+) or it won't start. See [LaTeX spaces](latex.md).
- **Rate limits** (contact form, new OAuth apps) are counted in postgres
  (`db::rate_limits`), shared by every copy.
- **Live updates** go through postgres (`LISTEN/NOTIFY`, see
  [the gateway](gateway.md)), so a change made through one copy reaches
  pages connected to the other.
- **Database connections**: PlanetScale caps them (`max_connections`, by
  cluster size; ours was 25), across every database on the cluster. So
  `DATABASE_URL` goes through PgBouncer (port 6432), which shares a few
  server connections among however many the apps open, and
  `DATABASE_DIRECT_URL` reaches postgres itself (5432) for what needs one
  connection throughout: each app's change listener, the jobs' lock, and
  migrations (`backend::Pools`). That's 3 or 4 direct connections in all.
  Without PgBouncer, keep every process's `DB_MAX_CONNECTIONS` added up
  under the cap, or the last to grow gets "pool timed out" 500s.
- **Migrations** run when each copy starts; sqlx takes a lock, so two
  starting at once take turns. During a deploy the old copy keeps running
  against the new schema for a minute, so a migration must not break the
  code before it (add a column first, drop the old one a deploy later).

**Voice calls** share through LiveKit, one container every copy reaches
([Voice](voice.md)), so any copy serves them. **Live presentations** don't
share yet: their rooms live in the memory of the copy that holds them
(`backend::presenting::PresentHub`). So the proxy sends every request that
opens, reads or ends one to one copy, with the other as its backup. Those
are the routes under:

| Path | Touches |
|---|---|
| `/api/boards/{board}/presenting`, `/api/boards/{board}/presentations/…` | who's presenting, presenting and following, trashing or deleting a presentation |
| `/api/boards/{board}/spaces/{space}/trash` | trashing a space ends its presentations |

A new server function that calls `state.presenting` must sit under one of
these, or the proxy's list must grow. (The proxy's list may still carry
`/api/voice/…` and `/api/boards/{board}/channels/…` from when calls were
held in memory too; they can go.)

To deploy a new image, `deploy-sandhouse.sh` in the `containers` repo pulls
it and replaces one copy at a time, waiting for each to report healthy. CI
runs it after every passing push to main, through `deploy-from-ci.sh`
([below](#deploying-from-ci)); to deploy or roll back by hand, run that on
the droplet with the tag: `./deploy-from-ci.sh sha-1a2b3c4`.

### A release with a data migration

Most migrations run themselves when a copy starts. A data migration
(`backend::migrate`, for data only Rust can write; see
[Model changes](model-changes.md#data-sql-cant-move)) doesn't: until it's
run, what it moves is missing from the app, which logs an error at
startup saying so, and board history takes no snapshots. For a release
that adds one:

1. Back up the database.
2. Run the release's `/app/ant-worker migrate`, with the worker's database
   settings (`DATABASE_URL`, `DATABASE_DIRECT_URL`). It applies the SQL
   migrations, then each data migration with something left to move,
   and exits; running it again moves only what's new.
3. Deploy that tag.

CI's `deploy` job neither runs it nor waits for it, so cancel that job
and deploy by hand after step 2. Safest is with the app and worker
stopped: old copies still running write to the old tables, and while a
deck they add is picked up by running it again, a change to one already
moved is lost.

The migration that later drops the old tables goes out in a release of
its own, after that. It refuses to run while anything is unmoved (so the
release's copies fail their health check and the old ones stay up):
deploy the release with the move and run it first.

### Is it all up?

`/isalive` (`backend::routes::isalive`) checks everything at once from the
copy that answers: 🟢 working, 🟡 slow, behind or not set up, 🔴 down. A
browser gets a page; anything else (or `?format=json`) gets JSON. It
answers 503 when anything is 🔴, so an uptime monitor can watch it. It reports
postgres, the change notices' listener, the background jobs (some process
holds their lock: the worker), the embedding queue's backlog, the PDF and
LaTeX services, R2, SMTP and the search model. Containers the app doesn't
otherwise talk to come from `ISALIVE_CHECKS`, `name=url` pairs: prod's
compose lists both copies' `/api/health`, nginx's `/healthz` and redis. A
new service the apps call gets a check there, or in `isalive.rs` if the app
has a client for it. Results are kept 15 s, so hitting it often costs the
services nothing more.

The page shows internal host names and error messages to anyone who opens
it. Put it behind nginx's `allow`/`deny` if that matters.

### Deploying from CI

The `deploy` job SSHes to the droplet as the user that runs the
containers (it has the GHCR login), with a key that may only run
`deploy-from-ci.sh`, which takes nothing but a `sha-` tag. That script
deploys one build at a time (a later one waits), in a session of its own,
so a cancelled job or dropped connection doesn't stop a deploy halfway; it
logs to `deploy.log` next to it, and once the deploy succeeds writes the tag
into `.env` as `SANDHOUSE_IMAGE`. To set it up, once:

1. Make a key for CI only (on your machine): `ssh-keygen -t ed25519 -N '' -C sandhouse-ci -f deploy`.
2. On the droplet, add `deploy.pub` to that user's `~/.ssh/authorized_keys`,
   restricted to the script:
   `restrict,command="/home/<user>/rotomodo/containers/deploy-from-ci.sh" ssh-ed25519 AAAA… sandhouse-ci`
3. Get the droplet's host key from the droplet itself (not over the
   network): `cat /etc/ssh/ssh_host_ed25519_key.pub`. The job files it
   under `DEPLOY_HOST` and prints its fingerprint, to compare with
   `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` there.
4. In the repository's settings (Secrets and variables → Actions): secrets
   `DEPLOY_SSH_KEY` (the private key, `deploy`) and `DEPLOY_KNOWN_HOSTS`
   (step 3's key, `ssh-ed25519 AAAA…`); variables `DEPLOY_USER` and `DEPLOY_HOST` (the IP).
   The job is skipped until `DEPLOY_HOST` is set.
5. Check it from your machine: `ssh -i deploy <user>@<droplet ip> sha-<a released tag>`
   deploys that tag; anything else is refused.

Environment (`build/dev/env/.env.example` explains each one):

| Variable | Needed | Notes |
|---|---|---|
| `DATABASE_URL` | Yes | `postgres://user:pass@db:5432/ant`. On prod, PlanetScale's PgBouncer (port 6432) |
| `DATABASE_DIRECT_URL` | With PgBouncer | Postgres itself (port 5432), for the change listener, the jobs' lock and migrations, which can't go through PgBouncer. Without it, they use `DATABASE_URL` |
| `DB_MAX_CONNECTIONS`, `DB_ACQUIRE_TIMEOUT`, `DB_IDLE_TIMEOUT` | No | The `DATABASE_URL` pool: connections at once (default 10), seconds a request waits for one before a 500 (5), seconds an unused one is kept (60) |
| `COOKIE_KEY` | Yes | At least 32 random bytes (`openssl rand -base64 48`), the same on every copy and kept across deploys: it encrypts the cookie that carries a Google sign-in across the round trip. Without it each process makes its own and logs a warning, which only works with a single copy and interrupts sign-ins in flight on a restart |
| `EMBED_SESSIONS` | No | Copies of the embedding model a process loads, each embedding one batch at a time (default 1; each a few hundred MB). Keep it times `EMBED_THREADS` (default 2) within the cores |
| `JOBS` | No | `off` keeps this process from running the background jobs (another copy, or `ant-worker`, must). On by default; prod turns it off on the apps |
| `DATA_MIGRATIONS` | No | `auto` has `ant-worker` run pending data migrations when it starts, as dev does. Prod leaves it out and runs them by hand ([above](#a-release-with-a-data-migration)) |
| `PDF_URL` | For PDF export | Where the apps reach the PDF service, e.g. `http://pdf:8090`. Without it, exporting answers that it isn't set up. The service itself takes `PDF_ADDR` (default `0.0.0.0:8090`) and `PDF_JOBS` (pages laid out at a time, default 2) |
| `R2_ACCOUNT_ID`, `R2_BUCKET`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | For uploaded files | Where every upload's bytes are kept (avatars, pictures, channel files, LaTeX files and PDFs), on every app copy and the worker; see [Uploaded files, and R2](file-storage.md#setting-up-r2). Without them, they're kept in Postgres (fine for dev) and the app logs a warning; some but not all of them is an error. With them, the worker moves what's in Postgres to R2. `R2_ENDPOINT` replaces `R2_ACCOUNT_ID` for the bucket's S3 API address or another S3-compatible store |
| `PUBLIC_URL` | Yes | Where browsers reach the site, `https://…`. It sets `Secure` cookies, the links in emails, and the OAuth issuer and MCP address clients are told (no trailing path; a trailing `/` is dropped) |
| `SMTP_HOST`, `SMTP_PORT`, `SMTP_TLS`, `SMTP_USERNAME`, `SMTP_PASSWORD`, `MAIL_FROM` | For email | Without `SMTP_HOST`, emails are only logged. On DigitalOcean use `SMTP_PORT=2465`: 465 and 587 are blocked |
| `OPENAI_APPS_CHALLENGE` | No | The token ChatGPT's plugin directory gives to check the domain; served at `/.well-known/openai-apps-challenge`. See [MCP](mcp.md#assistants-and-the-plugin) |
| `SIGNUP_ALERT_TO` | No | Comma-separated addresses emailed about each new account (password, Google or Apple; not guests), e.g. `alfred@rotomodo.com,ray@rotomodo.com`. Needs `SMTP_HOST`; see `auth::signup_alerts` |
| `SANDHOUSE_ALERT_WEBHOOK` | No | The webhook the team's alerts are posted to (each new account, with how they signed up and their `?src=` tag): a channel's (board settings → Integrations) or Discord's. A secret; see `backend::alerts`. CI's `notify` uses a repository secret of the same name |
| `ADMIN_EMAIL_DOMAIN` | No | Verified accounts at this domain become admins; see [admin.md](admin.md) |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | For Google sign-in | Off without them |
| `APPLE_TEAM_ID`, `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY` | For Sign in with Apple and pushes to the iOS app | The team, and the one `.p8` key with Sign in with Apple and APNs on it (one line, `\n` for its breaks, or only its base64). The worker needs them too: it runs the push job. See [notifications.md](notifications.md). Off without them |
| `APPLE_CLIENT_ID` | For Sign in with Apple in the apps | `app.sandhouse` |
| `APPLE_SERVICES_ID` | For Sign in with Apple in the Mac app | The Services ID its browser sign-in goes through (`app.sandhouse.signin`); see [native-apps.md](native-apps.md#apple-in-the-mac-app-the-browser) |
| `LIVEKIT_API_KEY`, `LIVEKIT_API_SECRET` | For voice | LiveKit's key, on the apps and the worker. Without them nobody can join a voice channel; see [voice.md](voice.md#setting-it-up) |
| `LIVEKIT_URL` | No | LiveKit's API on the private network. Default `http://livekit:7880` |
| `LIVEKIT_PUBLIC_URL` | No | Where browsers reach LiveKit. Default `PUBLIC_URL`'s `/livekit` as `wss://` |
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
