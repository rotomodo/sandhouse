# Background jobs

What runs in the background (`backend::jobs`), where, and the two parts
with the most moving pieces: the embedding queue, and the new space menu's
order. Read this before adding a job, something to embed, or a kind of
space.

## Where they run

Any process with jobs on takes part: every app copy unless it's started
with `JOBS=off`, and `ant-worker` (`crates/worker`), which runs nothing
else. Prod runs the apps with `JOBS=off` and one or more workers; dev runs
both the app (jobs on) and a `worker` container, so either alone works.
`ant-worker migrate` runs no jobs: it applies the migrations, SQL and
data ([Model changes](model-changes.md#data-sql-cant-move)), and exits.
With `DATA_MIGRATIONS=auto` (dev's) the worker does that first, then
runs the jobs.

| Job | How often | Runs in |
|---|---|---|
| Embedding posts, people and boards (`embed::worker`) | As jobs are queued | Every process taking part, side by side |
| Pushes to phones ([Notifications](notifications.md)) | As messages and notices arrive, and every 30 s | One process at a time |
| Meeting reminders; folding space documents' edit logs | Every minute | One process at a time |
| Emails about inbox notices unopened for a day ([Notifications](notifications.md#email-unopened-notices)), with email set up | Every 10 minutes | One process at a time |
| The embedding queue's sweep | Every 5 minutes | One process at a time |
| Channel files never sent, moving uploaded files kept in Postgres to R2, and deleting those nothing uses ([Uploaded files](file-storage.md#clearing-out)) | Every 10 minutes | One process at a time |
| Snapshots of boards whose spaces changed; hourly, pruning old ones ([Board history](board-history.md)) | Every 5 minutes | One process at a time |
| Old meetings, rate limit hits | Hourly | One process at a time |
| The new space menu's clusters; old events, OAuth rows, guests, space activity | Daily, and at start | One process at a time |

"One process at a time" is whoever holds the jobs' Postgres advisory lock
(`jobs::Lock`); another takes over within 30 s if it goes. Those jobs must
be safe to run twice during a handover. The lock lives on its connection,
so it's taken on the direct pool (`Pools::direct`, `DATABASE_DIRECT_URL`),
never through PgBouncer; the jobs themselves use the pooled one.

## The embedding queue

Vectors (`post_embeddings`, `user_embeddings`, `board_embeddings`) follow
what they're of through a queue in Postgres (`embed_jobs`,
`db::embed_jobs`), not a broker: a job is queued by a trigger in the same
transaction as the change, so a change can't be saved without its job, and
there's no second system to go down.

- **Queuing.** Triggers call `queue_embed(target, id)` when what's
  embedded changes: a post's kind, title, tags or body (and its author's
  profile, which lists their open posts); a user's bio or interests; a
  board's name or description, or a new board. Queuing something already
  waiting renews it (a new `ticket`), so five quick edits are one job.
  Each queuing sends `NOTIFY embed_jobs`.
- **Claiming.** A worker claims a batch with `FOR UPDATE SKIP LOCKED`, so
  workers in any number of processes take different jobs. A claim is a
  time limit (`claimed_until`), committed at once, not a transaction held
  open while the model runs: a worker that dies lets its jobs go when it
  passes.
- **Finishing.** `done` deletes the job, unless it was queued again while it
  ran (a different ticket), in which case it's let go to run again with the
  new text.
- **Failing.** `failed` tries it again later, waiting twice as long each
  time up to an hour, and gives up after `MAX_ATTEMPTS`. A job whose
  claims kept running out is given up on by the sweep. A new change to the
  thing starts it over. Given-up jobs stay in the table, with `last_error`.
- **Workers.** Each process runs one listener and one worker per copy of
  the model (`EMBED_SESSIONS`, default 1). The listener wakes the workers
  on each notification and whenever it (re)connects; the workers also look
  every 30 s, since a notification sent while nobody's listening is lost.
  To embed faster, add worker containers or copies.
- **When things go wrong.** Postgres down: nothing can be saved either, so
  nothing goes unqueued; workers retry, and the backlog waits. A missed
  notification: the 30 s look. A trigger nobody wrote, or rows from before
  the queue, or a new `MODEL_ID`: the sweep queues whatever's missing a
  vector or has a stale one (`db::embeddings::stale_*`), every 5 minutes.
  Without the model anywhere, jobs pile up (one per thing, no more) and
  wait for a process that has it.
- **Doing a job twice is harmless:** a worker reads the thing as it is
  then, and a vector is kept by its text's hash, so an unchanged text is
  only checked.

### Embedding something new

1. A table for its vectors, like `board_embeddings`, and its queries in
   `db::embeddings`: `stale_*` (ids, for the sweep), `*_sources` (by ids),
   `save_*`, `check_*`.
2. A value in `embed_target` and `Target`, and its text in `embed::text`.
3. Triggers that call `queue_embed` when its text changes, including on
   insert.
4. An arm in `worker::round`, and a line in `worker::sweep`.
5. Tests in `tests/db/embed_jobs.rs` that its changes queue it.

## The new space menu's order

The new space dialog shows the four kinds of space a board most likely
wants, then **More kinds**. The order comes with the board's side panel
data (`BoardNav::space_order`, from `space_order::order`), so the dialog
opens without asking. Two things go into it
(`models::space::order_kinds`):

- **The board's own use**, read live: its spaces of each kind, plus the
  days something in them changed (`space_activity`, one row per space per
  day, kept by triggers on what spaces hold), each day worth half as much
  every 30 days back, for 60 days. It counts `n / (n + OWN_PRIOR)` of the
  order (`OWN_PRIOR` 2), `n` the total: so a new board goes by boards like
  it, and after a few spaces or days of work mostly by itself. Making a
  space moves its kind up at once.
- **What boards like it use.** Boards are embedded by name and description
  (the queue above). Every night `space_order::rebuild` groups the first
  256 numbers of the vectors into clusters (k-means, about 10 boards
  each, up to 100, starting from last night's), and keeps each cluster's
  average share of use per kind (`board_cluster_kinds`). A board takes the
  mix of its 3 nearest clusters, the nearest weighing most: set when it's
  embedded (`space_order::place`) and at each rebuild.

Things to keep true:

- **No one board shows through.** Each board counts once in its cluster
  (its use as shares adding up to 1), each cluster's shares are evened out
  with 5 boards' worth of everyone's average, and there are no clusters
  until there are `MIN_BOARDS` (20) boards with vectors; cluster 0, every
  board's average, stands in until then, and for boards without a vector.
- **A new kind** is in the order through `SpaceKind::ALL` with no changes
  here; give its tables an activity trigger (see
  [Board spaces and roles](spaces-and-roles.md#adding-a-kind)).
- The order is worked out on every side panel fetch: three small indexed
  queries. Keep it that way, or cache it, if you add to it.
