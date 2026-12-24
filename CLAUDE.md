# tui-do — working notes for Claude

A local-first terminal client for Vikunja. Rust workspace, ratatui UI, SQLite store.

**Before planning or starting any feature work, read `md/TODO.md` first.** It is the live
backlog: what is planned, what is blocked on a decision that has not been taken, and what
was promised publicly and is therefore owed. Anything newly agreed goes into that file in
the session it is agreed in — a feature that lives only in a chat log or a design note is
not planned, and the next session will not find it.

`PLAN.md` is the *foundation* plan and is historical: phases 0-5 shipped and it does not
describe what comes after them. `bugs.md` holds defects. `md/TODO.md` holds intent.

## The rules that matter

**1. The render loop never awaits I/O.**
`tui-do-ui` is pure and synchronous. `update(&mut Model, Msg) -> Vec<Effect>` describes side
effects as values; the effect runtime in `crates/tui-do` executes them and sends results back
as `Msg`. `tui-do-ui` has no `reqwest`, no `rusqlite`, no `tokio` dependency, and must never
gain one. Be precise about what that buys: all three arrive *transitively* through
`tui-do-core`, and `tui_do_core::Store` is a public re-export that `update` could call
and block the render thread with. `use rusqlite::…` will not compile here; `Store::open`
would. What actually holds the rule is that `update` is synchronous and nothing in the
crate calls a store — asserted by `a_pure_ui_names_no_io`, which greps the crate's own
source for `Store`, `.await`, `spawn_blocking` and the three crate names.

*Why:* the project tui-do replaces awaited network calls while holding a lock on its
application state, freezing the terminal for the duration of every slow request.

**One filesystem call does reach the render thread, and it is accepted.** `Model.now` is
in `Zone::Local` (BUG-20, below), so every offset lookup in `relative_date`, `Theme::due`
and `past_due_note` goes through `chrono::Local`'s thread-local cache. That cache re-reads
`TZ` and `stat`s `/etc/localtime` when it is more than a second old, and re-parses the zone
only if one of them changed — so at most about one `stat` a second, from inside chrono, and
nothing awaited. The rule exists to stop a network round trip holding the terminal, and a
cached `stat` of a local file is not that. If profiling ever shows it in a frame, the fix
is for the runtime to resolve the offsets the frame needs and hand them in with
`Msg::Tick`, not to go back to a fixed offset.

**2. No `show_x_modal: bool` fields.**
Screen and modal state is `enum Screen` plus a `Vec<Modal>` stack. Adding a modal means
adding one enum variant.

*Why:* cria's `App` struct has ~100 fields including 22 `show_*_modal` bools paired with
`Option<Modal>` values, so illegal states are representable and every modal needs a branch in
a 790-line function.

**3. No endpoint is called that isn't in `spec/vikunja.json`.**
That file is the OpenAPI document fetched from a live server (`/api/v1/docs.json`). A
conformance test asserts every path template the client builds exists in it. Refresh the spec
with `cargo xtask fetch-spec` when the server is upgraded.

*Why:* cria hardcoded `/tasks/all`, which upstream renamed to `/tasks`, and its response was
a 195-line "Method 1 / Method 2 / Method 3" fallback chain that guessed at endpoints.

**4. Pagination is never assumed.**
Read `x-pagination-total-pages` and `x-pagination-result-count`; take the page cap from
`/api/v1/info`'s `max_items_per_page` (50 on our server) rather than hardcoding it.

*Why:* cria requests `per_page=10000`, is silently capped at 50, and drops tasks past the
first page without telling anyone.

**5. Writes are optimistic, and merged before they are sent.**
`update` mutates the local store immediately and queues an outbox entry. On rejection the
sync engine emits `Msg::SyncFailed`, which rolls back and toasts. Undo/redo rides on this
mechanism rather than a parallel one.

A queued `UpdateTask` is *not* sent as it was queued. The push reads the server's current
copy and replays the user's field-level change onto it (`Task::merge_onto`), because
tui-do is multi-instance — see below.

**A failure blocks one task, not the queue.** Ordering is a contract *within* a task —
two edits to one task must arrive in order — and not between tasks, which have no causal
relationship. The drain used to stop dead at the first failure, so one unreachable task
held back every other change the user had made. It now blocks that task's subject and
carries on.

**One dependency crosses subjects, and blocking by subject cannot see it.** An
`AttachLabel` built on a `CreateLabel` has the *task* as its subject and carries the
provisional label id by value. The rejection path was widened for that with
`sync::references`; the *blocking* path was not, so a create that took a 500 or a timeout
still let its attach go out naming an id no server had issued — answered `404`/`403`,
which is a 4xx, which discarded the attach **and every other entry for that task**,
including unrelated edits, while the create went on to succeed and leave a label attached
to nothing. Both paths ask `references` now, and an entry still inside its backoff blocks
what depends on it exactly as a freshly deferred one does — otherwise the same failure
simply arrives on the next pass, five seconds later.

**A failed entry waits before it is retried.** `attempts` was recorded from the first
commit and never read by anything; `store::outbox::backoff` now schedules
`next_attempt_at`, exponential from 5s to a 15-minute ceiling, and the server's
`Retry-After` wins when it sent one. There is deliberately **no** attempt cap and no
dead-letter: a permanent failure is a 4xx, which `is_permanent` already rolls back, so
what is left retrying is a 5xx or a transport error — things that may genuinely recover,
and discarding a user's edit because a server was down for a day is not tui-do's decision
to make. `Store::queue_health` reports how many are failing and why, and the status line
says `3 queued (1 failing)`.

**A sync the user asked for ignores that schedule.** `r` and `R` pass
`Backoff::Ignore` and retry everything queued; startup, the timer, and the push that
follows a write pass `Backoff::Respect` and do not. The backoff is right about a server
that is down and wrong about a user who has just fixed their network, and a keystroke is
the only way that news can reach the queue — found driving F7 on 2026-08-30, where a
create came due fourteen seconds after the startup pass had looked at it and nothing
retried for five minutes, with no key that would. In the runtime the trigger is tracked
beside the pass rather than folded into it (`Trigger::Asked`), including through the
coalescing an in-flight pass does: a `fetch_max` over one combined code would let a
scheduled full pass outrank an asked-for delta and silently drop the force.

**A queued mutation's subject is a `Subject`, not a task id.**
`Subject { Task(TaskId), Label(LabelId) }`, stored as `subject_id` plus a
`subject_kind` column (schema v5). Provisional ids count down from `-1` *per kind*, so an
untyped `subject_id` makes provisional task `-1` and provisional label `-1` the same value
in the same column — and nothing about that fails loudly. `retain_tasks`'s delete guard
would spare a task because a *label* was queued; `settle_create`, adopting task `-1`,
would rewrite the payload of a `CreateLabel` whose subject is label `-1`. Eight SQL sites
read that column and all eight filter on the kind; the plan that added it named five, the
sixth (`upsert_tasks_from_server`'s pending check) and seventh (`retain_projects`'s task
cascade) came out of review, and the eighth is `labels::is_being_created`, the BUG-14
guard that lets `upsert_label` write a provisional label only while its `CreateLabel` is
queued.

**A `CreateLabel` that has already failed reads before it writes.** `is_already_done` has
arms for a replayed attach, detach and label rename, and deliberately **no arm for a
create**: a label title is not unique and `PUT /labels` ignores the body's `id`, so a
replay answers `201` and a second label with nothing in the response to tell it from the
first (measured 2026-08-29, above). So a retry — gated on `entry.is_failing()`, because a
first attempt has no earlier attempt of its own to find — asks `GET /labels?s=<title>`
first and adopts an exact match instead of creating. It protects this box's own replay and
not two boxes creating the same title at once, which nothing can without a unique
constraint the server does not have.

**There is no `DeleteLabel`, and a create is not on the undo stack.** `Mutation::inverse`
answers `None` for `CreateLabel` and `U` reaches past it, because undoing a create means
deleting a label — the one label operation `U` cannot honestly reverse, since the label
would come back with a new id detached from every task it was on. If delete is ever built
it needs a confirmation and an honest "this cannot be undone", not a broken undo.

## Wire-format facts the spec does not tell you

The OpenAPI document describes what the server *means*, not what it *emits*. Each of these
cost a live failure to find; all are handled in `tui-do-api`, and new code must route
through the same helpers rather than rediscover them.

**Dates: "unset" is Go's zero time**, `"0001-01-01T00:00:00Z"`, never `null` — the SQL
columns are `NOT NULL`. Parse naively and every dateless task reads as 2000 years overdue.
Clearing a date means *sending* that value; `null` is rejected. All date fields go through
`models::datetime`.

**Collections: "empty" is `null`**, not `[]` — Go marshals a nil slice that way, and
Vikunja leaves collections nil whenever an endpoint did not populate them. `serde(default)`
does not save you: it covers an absent field, not a present null, so one `"labels": null`
fails the whole page. All `Vec`/`HashMap` fields go through `models::nullable`.

**Path parameters lose to the request body.** Vikunja binds the path first and the JSON
body second, so a body field that shadows a path parameter silently overwrites it. Sending
a new task with `project_id: 0` to `PUT /projects/31/tasks` makes the server look up
project 0 and answer `404 / 3001 "This project does not exist."` — about the project you
just created. Write the path value into the body.

**The spec is authoritative for paths, not for methods or bodies.** Four counts so far,
all decided in the server's favour: `PUT /migration/vikunja-file/migrate` is documented
`post` (server: `405 Allow: OPTIONS, PUT`); `POST /tasks/{taskID}/comments/{commentID}`
documents no request body but requires one; `repeat_mode`'s prose says the third variant is
`3` while the enum in the same document says `2`; and a label update is documented
`put /labels/{id}`, which the server answers `405` — `OPTIONS` replies
`Allow: OPTIONS, DELETE, GET, POST`. Only live integration tests catch this class of
error, and the fourth sat in `Client::update_label` from the first commit because nothing
called it.

**`/projects` returns pseudo-projects.** Observed on dev: `-1` Favorites, `-2` My Open
Tasks, `-3` Inbox — saved filters and built-ins presented as projects. They reject writes,
so anything offering a project to create in must filter to `id > 0`. It is also why a
project count from the API does not match the count in the web UI's sidebar.

**An unfiltered `GET /tasks` includes done tasks.** Verified on dev 2026-08-24: of
3,877 tasks the listing returned 1,942 done, and `filter=done = true` returned exactly
those same 1,942 with none missing. What filters completed tasks out is a *project
view* — the default List view carries `done = false` — not the plain collection
endpoint. The sync engine's pull depends on this: it deletes every local task the
listing did not mention, so a server that quietly omitted done tasks would erase the
user's entire completed history in one pass. `tests/live.rs` asserts it differentially,
and reports "inconclusive" rather than passing quietly if dev holds no done tasks.

**A listing says nothing about comments unless asked, and may refuse to be asked.** Measured
2026-12-24. `expand=comments` gives each task's first 50, in no order; `expand=comment_count`
says how many there are, and the pull fetches the thread when it got fewer. Vikunja 1.0 and
2.0 answer 200 with neither. 2.8 answers **401 for the whole listing** when the token lacks
`tasks_comments`, so the pull asks again without them. Adding or deleting a comment moves the
task's `updated`; *editing* one does not, so an edit made elsewhere shows at the next full pull.

**Only a full pull may delete.** A pull comes in two reaches (`sync::Reach`). `Full` asks
for the whole listing — 78 pages and 15s against dev — and deletes every local task those
pages did not mention. `Incremental` asks `updated > <watermark>`, which is one page, and
**must not run the retain step**: a filtered listing names what changed, and every task
that did not change is missing from it, so retaining against that list would erase all but
the last few days of the user's tasks. That is the whole reason the enum exists, and it is
asserted by `an_incremental_pull_does_not_delete_what_it_did_not_mention`.

The cost is real and is the user's decision, taken 2026-08-28: `r` is incremental and
cannot see a task deleted in another client, so `R` is bound to a full pull and `r` names
it in its toast. Startup is full. **The timer is incremental, and full once an hour**
(`FULL_PULL_EVERY`, decided 2026-11-10): it reads `LAST_RECONCILE` and pulls in full when no
full pull, its own or `R`'s, has reconciled within the hour. That was 288 full pulls a day
at the default interval and is now 24, and a deletion made elsewhere can take up to an hour
to show.

Two state keys, because they stopped being the same fact: `LAST_PULL` is "everything up to
here has been seen" and both reaches advance it; `LAST_RECONCILE` is "and nothing else is
gone", which only `Full` can claim. The watermark is stamped from **before** the requests,
not after — a task edited while the pages were being fetched may or may not have landed in
one of them — and the filter reaches a further two minutes back, because the watermark
comes from this machine's clock and `updated` from the server's, and a few seconds of
disagreement would drop a task in the gap permanently.

**Reminders travel in the task body too, and cost a real bug.** `POST /tasks/{id}`
replaces a task's reminders from the request body exactly as it replaces assignees —
the spec does not say so, and marks only `attachments` and `labels` read-only.
`Task` serialises every field, so a task read back out of a store with nowhere to keep
reminders went to the server carrying `"reminders": []`, and the server deleted them:
renaming a task destroyed its reminders, silently, every time. Measured on dev
2026-08-29 (one reminder in, zero out). The store keeps them now — `task_reminders`,
schema v3 — so the body carries them back, and
`a_task_update_replaces_reminders_from_the_body` asserts both halves: carrying them
preserves them, and sending `[]` still clears them.

**There is no general rule here, and the one this used to state was wrong.** It read
"any `Vec` on `Task` that the spec does not mark read-only is replaced from the body",
which is both unfounded and false. Unfounded: the OpenAPI document sets `readOnly` on
*none* of them — what `attachments` and `labels` have is a sentence of English prose,
one of which contains a typo (`This property is read-onlym`). And false: measured on dev
2026-08-30, a `POST /tasks/{id}` carrying `related_tasks: {}` and `attachments: []` left
a relation and an attachment **untouched**, where the same shape deletes reminders.

| collection | replaced from the body? |
|---|---|
| `reminders` | **yes** — measured, cost a live bug |
| `assignees` | **yes** — measured |
| `related_tasks` | no — measured 2026-08-30 |
| `attachments` | no — measured 2026-08-30 |
| `labels` | no; attached and detached through their own endpoints |
| `positions` (2.8.0) | no — measured 2026-11-08: omitted and `[]` both left list and kanban order untouched |

**A relative reminder must carry `relative_to`, or the whole update is refused.** Measured on
dev 2026-11-10 (probe task 4375): a reminder sent with `relative_period: -3600` and no
`relative_to` answered `400`, code `4022`, "Please provide what the reminder date is
relative to" — and `null` and `""` answered the same. `TaskReminder` had no such field until
1.2.2, so it was dropped on read, and **every edit to a task with a relative reminder was
refused and rolled back**. An absolute reminder (`relative_period: 0`) is accepted without
it, and the server echoes `"relative_to": ""`, its spelling of "absolute". Stored since
schema v7, where it is part of `task_reminders`' key.

**`cover_image_attachment_id` is a scalar the body clears.** Same session: set to 6, then an
update that omitted it answered `200` with `0`. It is on `Task` and in the store since 1.2.2
for that reason — the partial-body rule applies to every scalar the model does not carry,
and a field missing from `Task` is invisible to `merge_onto`'s exhaustive destructure.

**Redirects are not followed.** reqwest's default turns a `POST` answered `301` into a `GET`
and reports the redirect target's body as success. The client sets `Policy::none()` and a 3xx
is `ApiError::Redirected`, kept queued rather than rolled back.

So each collection is its own question and the answer only comes from asking the server.
`a_task_update_leaves_relations_alone` in `tests/live.rs` pins the relations half; the
attachment half was measured by hand, because uploading one needs a multipart request the
client has no method for.

**A write's response is not evidence about them either.** That same update answered with
`related_tasks` empty while the relation was still on the server — the request had sent
none and the response echoed none. Nothing may read a write's answer and conclude a task
has no relations, which is the same shape as `sync::with_labels`'s caution one paragraph
up, arrived at from the other direction.

**`GET /projects` omits archived projects unless asked.** `is_archived=true` reads like
a filter and is the opposite — the spec words it "if true, *also* returns all archived
projects". The sync engine feeds that listing to `retain_projects`, which deletes every
project the listing did not name **and cascades to its tasks**, so the missing parameter
deleted the user's archived projects and everything in them on *every* pull. Not
contained by `Reach`, either: both reaches call `pull_lists` unconditionally, which is
why the delete-safety reasoning about `Full` versus `Incremental` did not cover it.
`an_archived_project_and_its_tasks_survive_a_pull` mocks the two shapes the way the
server answers them.

**2.8.0 deletes a project into a trash, and tui-do cannot tell.** `DELETE /projects/{id}`
now moves the project and its sub-projects to a trash for 30 days. Measured on dev
2026-11-08: a trashed project is absent from `GET /projects` *with and without*
`is_archived=true`, its tasks are absent from `GET /tasks`, and `GET /tasks/{id}` answers
`404`. So to every read tui-do makes, trashed is deleted, and a full pull's retain removes it
locally exactly as before. Restoring it in the web UI brings it back on the next full pull.
**A deleted task goes to the same trash.** `tasks` gained `deleted_at` too: on 2026-11-09, 24
tasks deleted through the API were still rows on dev, and `GET /tasks` left out exactly those
24 (2,033 listed, 2,033 live). Count rows `WHERE deleted_at IS NULL` on both tables, or a
database total disagrees with the API for no fault of tui-do's.
`GET /tasks/{id}` also does not return `positions`, even after one is set; read a position
through `GET /projects/{id}/views/{view}/tasks`.

**Writing a label: three findings, measured on dev 2026-08-29.** The label lifecycle is
not the task lifecycle with a different noun.

- **The update verb is `POST /labels/{id}`**, not the `put` the spec documents. See above.
- **A partial body clears what it omits**, exactly as a task body does: `POST /labels/12`
  carrying only `title` cleared `hex_color` to `""`. A rename sends the whole label.
- **The body's `id` beats the path, and silently writes to a different label.**
  `POST /labels/12` carrying `"id": 13` updated label **13**, left 12 untouched, and
  answered with 13. This is the same path-versus-body binding order as
  `PUT /projects/31/tasks`, but the failure is worse: the task case 404s about a project
  that does not exist, and this one succeeds against the wrong row. `update_label` takes
  the whole label and derives the path from it so the two cannot disagree; anything that
  ever splits them must write the path id into the body.

**A label title is not unique, so a replayed create is undetectable.** Creating
`tui-do probe alpha` twice answered `201` twice with two different ids. There is nothing
in the response to tell a duplicate from a first creation, so `is_already_done` cannot
grow an arm for it — a `CreateLabel` whose response was lost must reconcile against
`GET /labels?s=<title>` before it retries, or the user gets two labels. Creation ignores
the body's `id` entirely: `0` and `-7` both came back with a server-assigned id, so
carrying a provisional id on the wire is harmless.

The rest of the replay table, same measurement session:

| asked | answered |
|---|---|
| delete a label that is already gone | `404`, code `8002`, "This label does not exist." |
| rename a label that is already gone | `404`, code `8002`, the same |
| create a label whose title already exists | `201`, a second label |

**Assignees travel in the task body; labels do not.** `POST /tasks/{id}` replaces the task
from the body, and an empty `assignees` clears them. Labels are the opposite: they are
attached and detached through their own endpoints and the body's `labels` field is ignored.

Verified on dev by assigning a user and re-reading through a list endpoint: **list results
do populate assignees**, so a task fetched from a list can be passed back to `update_task`
safely, and a `null` assignees field means genuinely nobody rather than "not loaded". What
is still unsafe is *constructing* a task from partial data and sending it — anything that
does must fill assignees itself or it will unassign everyone.

**A description is Markdown, plain text, or HTML, and nothing on the wire says which.**
Measured on dev 2026-08-30 across 487 non-empty descriptions: 367 carry no tag at all, 108
are TipTap HTML from the web editor, and the rest are mixed. A task written through the API
keeps what was sent; a task touched in the web editor comes back as HTML. Both persist, so
every reader meets both.

What tells them apart is a **recognised HTML block tag**, not a `<`: real descriptions say
`Use Vec<String> here` and `# - CAM_<CAMERA_MAC>_NAME=fr`, and routing those to an HTML
parser deletes the bracketed word. `markdown::looks_like_html` is the one place that
decision is taken.

Two `comrak` options in `markdown::render` are load-bearing and both fail *silently, by
deleting text*. `render.hardbreaks` keeps a single newline as a line break — CommonMark
joins consecutive lines, which runs an address block together, and roughly 350 of those 367
descriptions carry their structure in single newlines. `render.escape` keeps text that looks
like a tag as text — without it `<String>` is read as raw HTML and dropped, and the line
reads `Use Vec here`. Each has a named regression test.

`html2text`'s CSS parser drops a stylesheet block's final declaration silently if it lacks a
trailing `;` — `add_agent_css` returns `Ok` either way, so a missing semicolon on the last
rule in a block is a no-op and headings simply come out uncoloured. Every rule needs its own
trailing `;`, including the last.

`html5ever` strips `<script>` and `<style>` element bodies on its own; nothing here needs to
repeat that filtering.

**A label change that has already happened answers three different ways**, and only one of
them is the one you would guess. Measured on dev 2026-08-24, because the spec describes
none of it:

| asked | answered |
|---|---|
| delete a task that is already gone | `404` |
| attach a label that is already attached | `400`, Vikunja code `8001`, "This label already exists on the task." |
| detach a label that is already detached | **`403 Forbidden`** — no code, no message beyond the word |

That last one matters because a lost response means a retry, and every one of these is a
4xx, which `sync::is_permanent` treats as the server's final answer. Without an arm for
each, a replayed attach rolls the label back off the task and a replayed detach puts it
back on — undoing, in both cases, exactly what the user asked for. `is_already_done` has
all three, each with a test that fails when its arm is removed.

Treating *any* `403` on a detach as "already done" does swallow a genuine permission
failure. That is the deliberate trade: the label is then still on the server's copy, so
the next pull restores it and the user sees the truth. The alternative rolls back a detach
the server has already honoured.

**A task write does echo its labels back**, contrary to what `sync::with_labels` was
written to compensate for: a write carrying one label answered with one label, matching
the task. The helper stays as belt and braces — one measurement of one shape, guarding a
silent failure — but it is no longer the load-bearing step its comment claimed.

**Dates the user sees are resolved in the user's zone, not UTC.** `Model.now` is a
`ZonedTime` — `DateTime<tui_do_core::Zone>` — stamped by `runtime::now()` in
`Zone::Local`, and it is the only clock the interface sees. It was `Utc::now()`, which
meant `due today` resolved to 23:59 UTC — 18:59 the same evening for a UTC-5 user, so
every task turned overdue hours early — and `relative_date` compared UTC calendar days,
so a task due this evening read as "Tomorrow" and then flipped to "Today" at midnight
UTC. This is the bug cria has, and `quickadd/dates.rs`'s own doc comment claims to have
fixed it; the parser always was correct, and only the wiring was wrong. Anything asking
"what day is it" converts into `now.timezone()` first. Anything asking "has this instant
passed" does not need to.

**A zone, not an offset (BUG-20).** It was `Local::now().fixed_offset()` until
2026-11-08, which froze *today's* offset: `due 2027-07-04` typed in January resolved at
-05:00 and was 00:59 on the 5th once July's -04:00 was in force, because 23:59 and 00:00
sit one hour from a day boundary. `Zone` is `Local` or `Fixed(FixedOffset)` and
implements `TimeZone` by delegating, so `to_utc`'s ambiguous and skipped-hour arms are
reachable again. Two things about it are load-bearing. Its offset type carries the
variant, because `DateTime<Tz>` stores only the offset and rebuilds the zone with
`from_offset` — a bare `FixedOffset` there would turn `now.timezone()` back into a fixed
offset, which is the bug. And no zone database is involved: `chrono::Local` on unix
parses `TZ` and `/etc/localtime` itself and caches the result per thread, which works in
the static musl binary; `chrono-tz` is a dev-dependency only, for the tests. Tests pin
`Zone::Fixed` through `zone::pinned`, so they do not depend on the machine's zone.

**Opening a link is the runtime's job, and whether to open at all is the environment's.**
`o` reaches `markdown`-adjacent `urls::extract`, which is pure string work over the task's
title *and* description — 245 of the 576 linked tasks on dev carry their URL in the title,
so reading only the description misses nearly half of them. It scans for the scheme and
reads to the first character that cannot be in a URL, which terminates all three shapes at
once: bare text, Markdown's `)`, and HTML's `"`. No second grammar is parsed.

Two things about it are easy to get wrong and are pinned by tests. `)` is **not** a
terminator — it appears inside real addresses (`…/wiki/Rust_(programming_language)`) and a
terminator can only cut a URL short, never restore it — so parens are counted afterwards
instead. And `&amp;` in an `href` is `&`; a query string carrying the entity is not the
address anyone copied.

**`xdg-open` is wrong on most of the fleet.** Over SSH it either fails or opens a browser
on the machine at the far end of the connection, which is not where the person is sitting,
and tui-do is used across boxes over Tailscale. So `Model::url_action` — set once by
`runtime::url_action()` beside the theme, never sniffed in `tui-do-ui` — says whether `o`
opens or copies, and the copy goes out as **OSC 52** so it lands in the clipboard of the
terminal the *user* is at. `wl-copy` would have put it on the wrong machine's clipboard,
which is the whole reason a local clipboard tool is not used. A terminal that ignores OSC
52 leaves the clipboard untouched and reports nothing, which is why the toast names what
it copied rather than merely saying "copied".

**This is the platform seam the macOS port fills in**, and the reason Phase 5's
`MarkdownRenderer` trait was dropped rather than built: rendering turned out to need no
platform knowledge at all, and URL opening genuinely does.

## tui-do is multi-instance

A developer with a fleet of boxes, tui-do on each, all against one Vikunja. Each box has
its own SQLite store; the server is the only shared state. So the concurrency that matters
is **concurrent writers against one server**, not two processes on one database file —
there is no shared file, and nothing here needs cross-process locking.

**Vikunja offers nothing to build on.** No version field, no ETag, and `updated` is
server-set and explicitly unwritable. There is no conditional write to ask for.

**A partial body clears every field it omits.** Measured on dev 2026-08-29: a
`POST /tasks/{id}` carrying only `id` and `title` cleared `description` to `""`, `priority`
to `0` and `due_date` to the zero time. So "send only what changed" is not available
either — a write must carry the whole task.

Both roads being closed is what forces the third: **read, merge, write.** `Task::merge_onto`
is a three-way merge of `before` (what the user started from), `after` (what they want)
and the server's current copy — their fields win, everything else keeps the server's value.
It does not make concurrent editing safe; it narrows the window from "since this box last
pulled", which is minutes at best and hours after an offline spell, to one request.

On a true collision — both changed the same field — the user's value wins and
`SyncEvent::Overwrote` toasts it. Refusing would lose what they just typed; overwriting in
silence is how a fleet loses work nobody can account for.

`server` is destructured exhaustively in `merge_onto` on purpose: a new field on `Task`
fails to compile there rather than silently keeping the server's value, which is how a
field quietly becomes uneditable.

## Environment

| | |
|---|---|
| **Dev server** | `https://dev-box.example.net:8443` — use this for everything |
| **Prod server** | `https://prod-box.example.net:8443` — the author's real task data, daily-driven. **Never an automated test target;** see below |
| **Vikunja version** | v2.8.0 on both, read from `/api/v1/info` on 2026-11-08, when the spec was refreshed from dev. They have drifted before (2.5.0 against 2.6.0 until 2026-09-14), and this row sat on 2.6.0 for weeks after both servers moved, so re-read `/api/v1/info` on both after any upgrade rather than trusting it. Dev is the conformance target for Rule 3, so a spec refresh takes dev's answer, not prod's |
| **TLS** | Tailscale Serve certs are publicly trusted; never disable certificate verification |

The dev deployment kit — the compose stack, `reset-dev.sh`, `seed-from-prod.sh`,
`snapshot-dev.sh` — lives in `deploy/` on this workstation and is **not tracked**: it
targets one specific instance and is unusable by anyone else. `scripts/test-ubuntu.sh` is
the exception and is in the repository, because it needs no host.

`crates/tui-do` no longer refuses to start against the prod URL, and there is no
`--i-know-this-is-prod` flag. **Integration tests still refuse to run unless
`TUI_DO_TEST_URL` points at dev, and that guard does not move.**

The startup guard was removed on 2026-09-06, after every host had been driven and prod
had been exported and dumped. It was right while tui-do was one person's dev tool and
wrong in a shipped one: **to every real user, their own server is production.** A released
binary that refuses to start against "the production server" is either nonsense or, as
here, dead code that could only ever match this author's two hostnames. Testing against
real data before asking anyone else to is the point, not a risk to be flagged.

What remains is the distinction that was actually load-bearing:

- **A person writes to prod** through the interface, like any user of the software.
- **Nothing automated does.** `TUI_DO_TEST_URL` refuses anything but dev, and
  `seed-from-prod.sh` and `reset-dev.sh` refuse to target prod. Those guards protect
  against unattended writes, which is a different thing from protecting against the
  author using their own client.

## Driving another box by hand

The fleet is hand-driven constantly — the hardware checks, the offline checks, an rc
install — and one thing about it fails every single time.

**Never hand the user multi-line shell content to paste into a remote terminal.** It
arrives mangled. Measured twice within minutes on 2026-09-06 while installing
`v1.0.0-rc.1` on `arm-host-1`: a `cat > config.yaml <<'EOF'` block came through with every
line indented, so the closing `EOF` no longer matched its delimiter, bash sat at the `>`
continuation prompt, and `^C` aborted the command *before it ran* — leaving no file and
an error identical to the one being fixed. The `printf` written to avoid the heredoc then
lost a `\n` and gained a stray `s`, collapsing `url:` and `token_file:` onto one line.

So: **move the file, do not retype it.** `scp` from a box that already has a working one
copies something already proven to parse, and it is one short line with nothing in it to
corrupt — that is what worked, for both the token and the config. Where something must be
typed, keep it to one short line, no escape sequences, no leading whitespace, and follow
it with a `cat` so what actually landed is visible before anything depends on it.

A mangled config does at least fail loudly, because `deny_unknown_fields` rejects what it
does not recognise. Say so when handing one over: it means a parse error is the paste, not
the binary.

**`~` does not survive the trip either, and the error names a path nobody typed.** Measured
2026-09-07 handing over an `scp` line: `~/.config/tui-do/config.yaml` arrived as
`/.config/tui-do/config.yaml` — on *both* halves of the same command, so the source pointed
at nothing and the remote half was aimed at the root filesystem. scp answered
`stat local "/.config/tui-do/config.yaml": No such file or directory`, which reads like a
missing file rather than a mangled command. The line also arrived indented, which is the
same tell the heredoc gave.

So a path handed over is **absolute or it is nothing**: `/home/swasko/…`, never `~/…`, and
not `$HOME/…` either — that is one expansion away from the same class of problem.

**`~/tui-do-keys.sh` cannot provision a Mac, and fails silently when pointed at one.**
Found 2026-09-14 on `sw-mba`: it had `config.yaml` and `prod-token` under
`~/.config/tui-do/`, and a store under `~/.local/share/tui-do/` — the *Linux* paths. tui-do
on macOS reads neither. `dirs 6.0.0`'s `mac.rs` is unambiguous — `config_dir()` and
`data_dir()` both return `$HOME/Library/Application Support`, XDG variables are not
consulted on that platform at all, and `Config::config_dir` is byte-identical from `v1.0.0`
through today. So the script deposits a **live production API token** somewhere the client
will never look, and the box appears provisioned while being unusable.

The proof it was the script rather than a hand-copy is the timestamp: `sw-mba`'s
`prod-token` is 43 bytes at `Sep 6 16:09`, and `sw-x1`'s is 43 bytes at `Sep 6 16:09` — the
`-p` this section recommends, preserving mtime across the copy.

Two consequences worth carrying. **An uninstall on a Mac has to clear both path families**,
or a prod credential survives a cleanup that looked complete. And **this is the strongest
argument for `tui-do login` there is**: it writes through `Config::resolve_path`, so it puts
the config and token wherever the platform actually reads them, and the script's whole class
of error disappears rather than being documented around.

**`~/tui-do-keys.sh` on `sw-x1` is this procedure for Linux hosts, so it stops being
retyped.** It asks for
a destination, then copies `config.yaml` and *the token the config names* — it reads
`token_file:` rather than carrying a filename, so the pair cannot disagree and switching
between prod and dev needs no edit. It creates the remote directory first, copies with
`-p`, chmods the token anyway in case `-p` was lost to an sftp fallback, checks the token is
readable at the absolute path the config names (which silently assumes a matching username
and home), and `cat`s what landed. It names the server in its confirmation prompt, because
prod and dev are one line apart in that file.

**A trailing `#` comment is not a comment in zsh, and backticks in one are executed.**
zsh does not set `interactive_comments` by default — bash does — so a handed-over line like

```
cargo uninstall tui-do        # if `cargo install` had it
```

pasted into a stock macOS shell runs the backticks as a command substitution *and* passes
`#`, `if`, `had`, `it` as arguments. Measured on `sw-mba` 2026-09-14, where exactly that line
produced two `command not found: cargo` rather than one, and where
`brew uninstall tui-do  # if brew had it` handed Homebrew five extra formula names and
triggered an autoremove that uninstalled two unrelated packages.

This is the paste-mangling rule arriving from a third direction — the first was a heredoc
losing its delimiter, the second a `~` that vanished — and it is the nastiest of the three,
because the other two *failed* while this one silently did something else. So: **commands
handed over for pasting carry no trailing comments.** Put the explanation on its own line
above the block, or tell the reader to `setopt interactive_comments` first. Never put
backticks in either.

**Scratch files are deleted by whoever made them**, on this workstation, on a remote host,
and in the working tree. `md/ruflo-audit/`, `md/bloat-detector/` and `md/minify/` are what
happens otherwise — untracked and unignored for days, and one of them held a credential that
a single `git add -A` would have committed. They are ignored now; the habit is the actual
fix.

## Platform policy

Linux only at 1.0 — tested on Omarchy (Arch, this workstation) and on Ubuntu **two ways**:
`cargo test` in an `ubuntu:26.04` container in CI, and the hand-driven checks on real
hardware, x86-64 and aarch64.

**The two used to be different releases, and that gap is closed.** This paragraph used to
explain why 26.04 in CI and 24.04 on hardware were deliberate rather than a discrepancy —
the container proving the build against the newer LTS, the hardware proving the shipped
static binary against the LTS people actually run. Both are now driven by hand: 24.04.4 and
**26.04 on 2026-09-07**, along with Raspberry Pi OS (64-bit) on a Pi 5 and 24.04 on a Pi 4.
The old wording is worth remembering only as the shape of the argument — a claim about "the
supported platform" that rests on two different kinds of evidence should say which is which.

**macOS (Apple Silicon) is supported, as of 2026-11-09.** It has shipped as a release
binary since v1.1.0. Before that it was a post-1.0 port with a non-gating `cargo check` in
CI. CI now runs the workspace tests on `macos-latest` and gates on them, and the Homebrew
tap installs the release binary rather than building from source. Intel Macs are not built.
Windows is answered with "use WSL" and is not a build target.

Still write portably where it is free: paths via `dirs`, never cwd-relative writes,
`rusqlite` with `bundled`. Platform-varying behavior (URL opening, markdown rendering,
clipboard, `$EDITOR`) goes behind a small trait with a Linux impl — that trait is the seam
the macOS port uses later.

## Where a test that spans layers goes

Rule 1 buys purity at a price: `tui-do-ui` cannot see a store and `tui-do-core` cannot see
a keystroke, so the assertions that matter most have nowhere to live. The UI tests fake the
store's answers and the store tests fake the user, and *between* them is a seam where a
message can be produced with arguments nobody agreed on while every test stays green.

The manual-check procedures (`md/MANUAL-CHECKS*.md`), the implementation plans and the
session handoffs are likewise kept on disk and out of the repository. The design documents
under `md/` are tracked deliberately: they are the "why" a contributor needs.

`crates/tui-do-smoke` is that seam's home — `publish = false`, no binary, depends on both.
`Harness` reimplements the effect runtime faithfully but small: same store calls, same
messages back, and a push deferred until the reload it races has landed, because the real
runtime's reload is a local read and its push is a round trip. Getting that order wrong is
not cosmetic — with the push run inline, the label form picked the server's id up through
`absorb_created` and the F3 smoke passed with the engine's adoption event *deleted*.

What it cannot see is the runtime's own wiring, which is why the manual checks stay.

## Commands

```sh
cargo build --workspace
cargo build --workspace --release         # what `tui-do` on PATH actually runs -- see below
cargo clippy --workspace --all-targets    # must be clean; CI runs with -D warnings
cargo fmt --all
cargo test --workspace
cargo xtask fetch-spec                    # refresh spec/vikunja.json from the dev server
scripts/test-ubuntu.sh                    # build + test in the ubuntu:26.04 container
```

**`~/.local/bin/tui-do` is whatever was last installed there, and on `sw-x1` it is a real
file rather than a symlink** — checked 2026-09-14, when it was a statically linked 1.0.0
release binary and was replaced with the 1.0.2 one. This paragraph used to state flatly that
it is a symlink to `target/release/tui-do`; where that is true `cargo build --release` is
enough to change what a manual check runs, and where it is not, a release build changes
nothing until it is installed. **Run `ls -l ~/.local/bin/tui-do` rather than assuming
either.** A debug build proves the tests pass and changes nothing the user
is looking at: handing over a fix without `--release` means they retest the old code and
report it still broken. Build release before saying a fix is ready to try.

Workspace lints deny `unwrap`, `panic`, `todo`, `dbg!` and forbid `unsafe`. Tests may
`allow` them at module level; production code may not.

## Commit messages

Subject says what changed. Body says why.

- Under 50 characters. One idea.
- **If the subject needs "and", it is two commits.**
- No "because", "so that", or "before someone" in the subject. That is body text.
- Body is two to four plain sentences. Numbers if something was measured. Then stop.

Words that make it read like a machine wrote it, because one did: *scaffold*,
*guardrails*, *seam*, *surface* as a noun, *worth keeping*, *deliberately*, *honestly*.
Openers to avoid: *Say that…*, *Record that…*, *Note that…* — three of the first thirteen
commits in the log start that way.

```
bad   Say that GitHub is a mirror, before someone writes a patch
good  Note GitHub is a read-only mirror

bad   Scaffold tui-do workspace with architectural guardrails
good  Set up the workspace with lints and CI

bad   Add a social preview card, and correct the status line's version
good  Add the social preview card          (the version fix is its own commit)
```

`Version 1.0.2` and `Rename the project to tui-do` are already right. Aim there.

**The first 304 commits do not follow this and are not being rewritten.** The tags
`v1.0.0`, `v1.0.1` and `v1.0.2` point at specific SHAs, carry published GitHub releases,
and are what the four crates.io versions were cut from. Rewriting orphans all of it, for
prose.

**Releases are tag-triggered.** `git tag v1.2.3 && git push origin v1.2.3` runs
`.github/workflows/release.yml`, which gates on the full suite, builds a static musl binary
for `x86_64` and `aarch64`, refuses to publish one that is not statically linked, and
attaches both tarballs plus `SHA256SUMS` to a GitHub Release. A tag containing a hyphen
(`v1.0.0-rc.1`) publishes as a pre-release; one without publishes as a full release, which
is the whole of the difference between an rc and GA.

The version lives in **seven** places — `[workspace.package] version` and the three internal
path dependencies in `Cargo.toml`, which carry a literal version because `cargo-deny`'s
`wildcards = "deny"` rejects a versionless path dependency, plus the explicit `version` in
`crates/tui-do-api/Cargo.toml`, `crates/tui-do-core/Cargo.toml` and
`crates/tui-do-ui/Cargo.toml`. Core and ui went to 2.x in 1.1.0 and api in 1.2.2, for
breaking API changes, while the binary stays on 1.x, so each path dependency's version
matches its own crate, not the workspace. The
obvious `sed` one-liner using `|` as both delimiter and alternation **silently bumps only
the first and exits 0** — verified 2026-09-06. Use line-addressed substitution.

Three things in that workflow look odd and are deliberate. The static check greps twice,
accepting either `static-pie linked` or plain `statically linked`, because aarch64 comes out
non-PIE while x86_64 is PIE. `cargo install cargo-about` needs `--features=cli` or it
installs no binary at all. And `sha256sum` runs inside `dist/` while the release glob reads
from the repo root, because `SHA256SUMS` must carry bare filenames for the README's
`sha256sum --check` to work.

## Where tui-do keeps things

The config is at `~/.config/tui-do/config.yaml`, the store at
`~/.local/share/tui-do/tui-do.db`, and `~/.local/bin/tui-do` is a symlink to
`target/release/tui-do`. None of the three is inside the repository, so a change here does
not reach them — which is why a fix has to be built with `--release` before it can be
tried.

**`--config` does not move the store, and that catches people driving a command by hand.**
The two are independent: `--config` (and `TUI_DO_CONFIG`) name the config, `TUI_DO_DB` names
the store. So `tui-do --config /tmp/scratch.yaml add --offline 'probe'` looks contained and
is not — the task and its outbox entry land in the **real** store, and the next ordinary
launch pushes them to whatever server *that* run's config names, which on `sw-x1` is prod.
Done exactly that way on 2026-09-14 while checking a credential change; the stray entry was
removed from `outbox` and `tasks` by hand before anything sent it. **Set both, or neither.**

`cria` is the *predecessor*, still checked out at `../cria`. Every mention of it is
deliberate.

## The name, and the other tui-do

**There is a second `tui-do` and it is not a mistake to be corrected.**
`github.com/gouveags/tui-do` is a terminal to-do app written in C on the Clay UI framework,
MIT, created 2026-01-25 and last pushed 2026-05-20 — 0 stars, 0 forks, and published to npm
under the *scoped* name `@gouveags/tui-do`. Same category, seven months older, dormant.

**Decided 2026-09-07: keep the name.** Neither side holds a trademark and both are permissive,
so there is nothing to settle legally; the languages and the registries differ; and on the day
it was found neither project ranked for "tui-do" in a web search, so there was no mindshare to
inherit or to lose. Against that, renaming would have touched **894 occurrences across 97
tracked files**, five crate names, the XDG paths (`~/.config/tui-do/`,
`~/.local/share/tui-do/`) and every `TUI_DO_*` variable — and it was cheaper on that day than
it will ever be again, which is the reason the question was taken seriously rather than waved
off.

**The cost is accepted, not denied.** Two terminal to-do apps with one name is the confusable
kind of collision, and if tui-do gets traction it inherits the confusion — issues on the wrong
tracker, "is this the C one?". That is the trade. Do not re-litigate it without a new fact;
the analysis is above and the answer was deliberate.

**The crates.io names are claimed.** `tui-do`, `tui-do-api`, `tui-do-core` and `tui-do-ui`
were published at **1.0.1 on 2026-09-07**, from the `v1.0.1` tag rather than from `main`.
The next publish was **2026-11-10** from `v1.2.2`: `tui-do` 1.2.2 and the three libraries at
2.0.0.
`tui-do-smoke` is `publish = false` and is correctly absent. Bare `tui-do` and `tui_do` on npm
were free the same day and are not claimed.

**Publishing from the tag is the rule, not a detail.** A crates.io version is immutable —
yankable, never replaceable — so a publish from `main` spends the number on a tree no tag
points at. The order is forced by the dependency graph and each step verifies against the
previous: `tui-do-api`, `tui-do-core`, `tui-do-ui`, `tui-do`.

**Two things about that publish worth keeping.** The yanked `chacha20` in `Cargo.lock` warns
on every one and blocks none; do *not* `cargo update` to silence it before publishing, because
that edits the tree away from the tag. And `cargo install tui-do` now resolves — it is still
not the recommended path, because `rusqlite` is `bundled` and wants a C toolchain, which is
the friction the static binary exists to remove.

**`clap_complete` is pinned with a tilde, `~4.6.9`, on purpose.** Shell name completion
(`crates/tui-do/src/complete.rs`, the `dynamic-completion` feature, on by default) is built
on clap_complete's `unstable-dynamic`, which upstream may change in any minor release, and
`cargo install tui-do` resolves without `--locked`, so a caret would let a 4.7 break it on a
stranger's machine. Before bumping it: check `CompleteEnv` and `ArgValueCompleter` still
compile, run `tests/complete_names.rs` and `complete::tests`, and build with
`--no-default-features` too.

What ships in each crate was checked rather than assumed: `cargo package --list` carries
nothing but `src/` and `tests/` — no `deploy/`, no `md/`, no credentials — and all four
declare `description`, `license` and `repository`. Re-check that list before adding a crate,
because the packaged set is not the working tree.

## Reference material

`../cria` is the predecessor, checked out for reference. Read it to learn *what* a screen
shows or *how* the quick-add syntax behaves — its `tests/` are a useful behavioral spec. Do
not copy its code: it carries no license (no `LICENSE` file was ever committed), and its
architecture is the thing tui-do exists to replace.

The Vikunja web UI is the design reference for layout and interaction.
