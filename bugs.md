# bugs.md

Findings from a full-codebase review on **2026-08-31**, run by seven parallel reviewers
over all ~28,000 lines of production Rust, plus a live smoke test of the built binary.

Each finding names a file and line, a concrete failure scenario, and — where one was run —
the experiment that confirmed or refuted it.

**Nine were fixed on 2026-08-31** and are struck through below with their commit. They were
the ones needing no design decision: each matched a pattern already in the codebase. What
remains is deliberately the harder list — every open item is a real decision or needs
verification first.

After the nine fixes: **687 tests pass** (plus one `#[ignore]`d, which is BUG-1's proof), `cargo clippy --workspace --all-targets -- -D warnings`
exits 0, the release build succeeds, and **no invocation of the binary panicked** under any
malformed input the smoke test could construct.

## How to drive these by hand

**The code snippets below are for whoever fixes each bug. They are not the test procedure.**
`md/MANUAL-CHECKS-BUGS.md` (kept out of the repository) has the hand-driven version — what to press, what a pass looks
like, and what a fail looks like — in the same shape as `md/MANUAL-CHECKS2.md`.

One correction recorded there and worth repeating here, because it was found by driving it:
**editing a task, `Ctrl-S`, then `q` cannot expose BUG-3.** That path queues an `UpdateTask`,
and replaying an update just re-applies the same change to the same id — idempotent, nothing
to duplicate. BUG-3 needs a **create** in flight when you quit. A clean run of the edit
version proves the flush works, not that the bug is absent.

## Every open finding has a test case

Each entry below now carries a **Suggested test** written to *expose* the bug — deterministic
where the bug allows it, and honest about where it does not. Two rules were applied
throughout, both learned the hard way in this pass:

- **Never test a race by sampling it.** BUG-2 reorders 18.3% of the time, so a test that
  fires it and hopes is flaky, and worse, would pass for the wrong reason after a fix. Where
  timing is the mechanism, the test either controls the interleaving (wiremock delays) or
  asserts the invariant the fix establishes.
- **Check the test fails for the right reason.** BUG-1's proof failed twice in ways that
  looked like the bug and were not — once because an unmocked create 404s and rolls back
  correctly, once because the dangling selection and the fallback happened to land on the
  same row. Both are written up under BUG-1 as a warning.

| bug | its test is | deterministic? |
|---|---|---|
| ~~BUG-1~~ | FIXED — three tests, none ignored | yes |
| ~~BUG-30~~ | FIXED — eleven `update` tests pinned at -05:00, the user's case failing on the old code with the reported `2027-03-12T04:59Z` | yes |
| ~~BUG-31~~ | FIXED — four pty runs under `script` (SIGTERM, SIGHUP and SIGQUIT on the interface, SIGTERM on the add prompt), each failing on the old code with raw mode left on, plus loop, flush and prompt tests | yes |
| ~~BUG-34~~ | FIXED — the interface's `a` assigns by id, exact case first, once each, and reports an unknown name; the binary sends `"assignees":[{"id":3,…` to wiremock; the store returns users with ids | yes |
| ~~BUG-35~~ | FIXED — the binary against wiremock: a `412` exits 1 with the message and no `Sent.`, a `201` still says `Sent.`, and both limits refuse a dry run and a real add with no request made | yes |
| ~~BUG-33~~ | FIXED — four `tests/sync.rs` cases: a task and a label create aborted once the held mock has the `PUT` adopt on the next push with no second `PUT`; one with nothing on the server still creates; a first attempt makes no search. The three abort cases fail with the gate reverted | yes |
| ~~BUG-32~~ | FIXED — nine `input_window` table tests, three render tests (`e` on a 120-character title, a long `/` query, a long `tui-do add` line) that failed on the old code | yes |
| ~~BUG-3~~ | FIXED — reproduced by hand, guarded by an abort test | yes |
| BUG-4 | classifier table + one 408 integration test | yes |
| ~~BUG-6~~ | FIXED — two table tests, both directions | yes |
| ~~BUG-7~~ | FIXED — three tests, each fails without the fix | yes |
| ~~BUG-9~~ | FIXED — grapheme table against `truncate`/`wrap` | yes |
| ~~BUG-14~~ | FIXED — five store-level rollback tests, four that failed before the fix | yes |
| ~~BUG-26~~ | FIXED — pure `TextInput` and `edit_layout` tests, eight | yes |
| ~~BUG-20~~ | FIXED — four rows of the table, plus skipped and ambiguous hours, all failing on the old wiring | yes |
| ~~BUG-27~~ | FIXED — seven UI undo, redo and save sequences after a rejected label create, all failing before the fix, plus a store refusal test | yes |
| ~~BUG-25~~ | FIXED — predicate table, loop test, and the binary run with no terminal | yes |
| ~~BUG-15~~ | CONFIRMED by hand, FIXED, two non-vacuous tests | yes |
| ~~BUG-21~~ | FIXED — two drain tests against a mock, one update test | timing-based, wide margins |
| ~~BUG-24~~ | FIXED — table test over 15 strings, title and dates both asserted | yes |
| ~~BUG-22~~ | FIXED — ten `update` tests that place the stale load by hand, and one smoke test that holds writes back | yes |
| ~~BUG-23~~ | FIXED — a parse count per drain, a held-mock mid-drain append, a held-read coalescing test, a panicking-read gate reset; the held-key half by BUG-28, against its ~30 sends/s threshold | yes |
| ~~BUG-28~~ | FIXED — the batched children compared against the per-task reads over a varied store, and a traced statement count that stays at 4 for 3 tasks and for 400 | yes |
| ~~BUG-29~~ | FIXED — the user's sentence plus mid-sentence, end-of-line and two-date tables, title and dates both asserted | yes |

## What is left, at a glance

| | |
|---|---|
| **Found in real use** | ~~BUG-30~~ — FIXED 2026-11-08, Critical: saving the edit form moved a due date a day later. Tasks edited with `e` or `D` since 2026-08-25 may have drifted, and nothing on the server records which |
| **Found in real use** | ~~BUG-32~~ — FIXED 2026-11-08: a single-line field longer than its box scrolls to keep the caret visible, with `…` on the side that hides text. Every one-line field had the bug, not only the edit form's title |
| **Found in review** | ~~BUG-31~~ — FIXED 2026-11-08: SIGTERM, SIGHUP and SIGQUIT quit the way `q` does, restoring the terminal and flushing, and exit with 128 plus the signal. A second signal leaves at once |
| **Found by the `tui-do add` smoke test** | ~~BUG-34~~ — FIXED 2026-11-09: `@user` assigns by id, and an unknown name is reported. ~~BUG-35~~ — FIXED 2026-11-09: a create the server rejects exits 1 with its reason, and the title and repeat limits are checked before queuing. Six minor findings under Minor |
| **Found fixing BUG-31** | ~~BUG-33~~ — FIXED 2026-11-10, Important: a create cut off mid-request made a second task on the next launch. A create is now marked sent in the store before the request leaves, and that mark arms the read-before-retry as a recorded failure does |
| **Decide, then fix** | Nothing. ~~BUG-24~~ was decided and fixed 2026-11-08: a date in digits alone needs `due` or `start`, and `tui-do add` names the dates it set |
| **Accepted, not fixing** | BUG-2 — still accepted, re-argued 2026-09-13: the window is sub-50 µs and the mutations that reach it commute, but its residual is now reproduced (BUG-22), its mutex is implicated a second time (BUG-23), and the MCP crate is constrained not to inherit it |
| **Found by the drain torture test** | ~~BUG-21~~, ~~BUG-22~~, ~~BUG-23~~ and ~~BUG-28~~ are fixed. BUG-23 fixed the drain, the backlog at key-up and the quit wording; ~~BUG-28~~ — FIXED 2026-11-08 — the push while a key is held, by reading a task list's labels, assignees and reminders in one statement each: 141 → 25 ms a read. Fixed against the ~30 sends/s threshold decided when BUG-28 was filed: a held key still costs the push most of its throughput, now 97-182/s against 624/s idle |
| **Found in real use** | ~~BUG-29~~ — FIXED 2026-11-08: a quick-add date leaves the title only from the end of the line; mid-sentence it is still set and stays as typed |
| **Found by the BUG-9 sweep** | ~~BUG-26~~ — FIXED 2026-11-08: text input steps, deletes and places its caret per grapheme |
| **Found fixing BUG-14** | ~~BUG-27~~ — FIXED 2026-11-08: a rejected label create is forgotten from both stacks, the rows and the open forms, and the store refuses an attach or detach naming it; the server's answer is still unmeasured and now unreachable |
| **Structural** | `push_with`, `runtime::add`, `apply_edit` |
| **Minor** | 9 remaining, none urgent; the six from the 2026-11-09 `tui-do add` smoke test, the false `done_at` overwrite and a refused retry search fixed 2026-11-10, and two findings closed as not defects |

Every open item needed either a decision or a measurement — that was the point of the
2026-08-31 pass. **That stopped being true on 2026-09-13:** BUG-21, BUG-22 and BUG-23 are all
mechanical, and both were found by driving load at the write path rather than by reading
the code. Neither is a decision waiting to be taken; they are work waiting to be done.

## Summary

| area | Critical | Important | Minor |
|---|---|---|---|
| UI state machine | **1** | 2 → 1 | 2 |
| Sync engine | 0 | 6 | 7 → 5 |
| Outbox and schema | 0 | 2 → 1 | 0 |
| Rendering | 0 | 3 → 1 | 2 |
| Runtime and CLI | 0 | 6 → 3 | 3 |
| API client | 0 | 1 → 0 | 1 |
| **found** | **1** | **20** | **15** |
| **fixed** | **1** | **10** | **2** |
| **open** | **0** | **10** | **13** |

Plus two of the four structural items, leaving three.

Two things came back clean that were expected to be the weak points, and both were checked
properly rather than assumed:

- **All eight `subject_id` SQL sites filter on `subject_kind`** — verified crate-wide,
  not just in `outbox.rs`, and none reads the column unfiltered. The eighth,
  `labels::is_being_created`, came with the BUG-14 fix. This is the invariant `CLAUDE.md` says has already been got wrong twice.
- **`Reach::Incremental` never runs the retain step.** The delete-safety separation holds on
  every path, `is_archived=true` is still passed, and all three `is_already_done` arms plus
  the deliberately-absent create arm are correct.

---

## ~~BUG-1~~ — FIXED — Critical — the cursor lands on the wrong task after `a`

**Where:** `crates/tui-do-ui/src/update.rs:2212-2219` (the `CreateTask` arm of
`apply_locally`), with `update.rs:65-68` (the selection fallback) and
`update.rs:1026-1038` (`build_task`).

**What happens.** `build_task` ends with `..Task::default()` and never sets an id, so the
optimistic row is built with `TaskId(0)`. `apply_locally` inserts that row and sets
`model.list.selected = Some(task.id)` — that is, `Some(TaskId(0))`. The store then assigns a
*negative* provisional id, and the `Msg::Reload` that follows loads the list back with that
real id. `TaskId(0)` is now in no row, `selected_index()` returns `None`, and
`update.rs:66` silently falls back to `model.data.tasks.first()`.

The comment above the line says the selection "follows it there, which is what tracking the
selection by id is for". The mechanism is right; the id being tracked is the wrong one.

**Failure scenario.** Press `a`, type a task with no due date, press Enter. The cursor is now
on whatever task sorts first — not the one you just made. The next single keystroke acts on
that task: **`x` deletes it, `d` marks it done, `p` re-prioritises it.**

**Confirmed by experiment**, and the first two attempts at that experiment were wrong in
ways worth recording:

1. With no mock mounted, the create 404s, `is_permanent` correctly rolls it back, and the
   test fails for the *right* reason — a false positive.
2. With a create mounted but the new task sorting *first*, both tests pass — because the
   "no selection, take the first row" fallback lands on the same row as the correct answer.
   The bug is invisible.
3. With a create mounted **and** the new task not sorting first, it fails:
   `the cursor landed on "overdue, sorts first"`.

`crates/tui-do-smoke/tests/add_selection.rs` holds all three. The first two pass and are
kept as regression tests; the third is `#[ignore]`d with a pointer here and is run with
`cargo test -p tui-do-smoke -- --ignored`. **Delete the `#[ignore]` when this is fixed.**

**Why no existing test caught it.** The one `tui-do-ui` test covering this state seeds the
*real* provisional id by hand instead of driving `add_task` through the reload path. The id
the interface selects and the id the store assigns are agreed nowhere except in the smoke
crate, which is exactly what that crate exists for.

**Reproduced by hand 2026-08-31**: creating `cursor probe` with no due date and no priority
put the highlight on the top row, id 2071.

**Decision, 2026-08-31: the cursor follows the record just created, whatever detail it was
created with.** So the interface is *told* the id rather than guessing at the row — the
alternative, having the reload adopt the newest row, is a heuristic that would pick wrongly
the moment two creates land together or another client's task arrives in the same pull.

**Fixed.** `Store::queue` allocates the provisional id inside its own transaction and
returns the entry, so the id exists at exactly the moment it is assigned. The runtime now
sends `Msg::TaskCreated(id)` from that returned entry **before** `Msg::Reload`, and `update`
sets the selection from it. By the time `TasksLoaded` arrives the selected id names a real
row, so the "no selection, take the first row" fallback never fires.

The smoke harness mirrors that order, because it reimplements the runtime and `CLAUDE.md`
warns that getting the order wrong there makes tests pass against broken code.

All three tests in `crates/tui-do-smoke/tests/add_selection.rs` now pass and **none is
`#[ignore]`d**. Verified non-vacuous: removing just the `Msg::TaskCreated` half reproduces
the reported symptom exactly — *"the cursor landed on 'overdue, sorts first'"*.

**A test bug found on the way, worth recording.** The first run after the fix still failed,
and not because of the product: `mount_create` echoed a hardcoded title, and since the push
replaces the local row with the server's answer, the mock was renaming the task under the
cursor. The selection was right and the assertion was reading the wrong thing. A fixture
that echoes something other than what was sent is not a harmless simplification.

---

### ~~BUG-30~~ — FIXED — Critical — saving the edit form moves the due date a day later

**Found by the user in real use on 2026-11-08, and confirmed against their store.** A task
was due 10 March 2027 at 23:59 EST, stored as `2027-03-11T04:59Z`. They opened it with `e`,
changed only the title, and saved. The stored due date became `2027-03-12T04:59Z`, which
is 11 March local. **A day lost per save**, on a field nobody touched.

**Two causes, and either alone is a bug.**

1. **The prefill was in UTC.** `EditState::new` (`modal.rs`) and `Action::SetDue`
   (`update.rs`, the `D` prompt) both did `due.format("%d/%m/%Y")` on the stored UTC
   instant. For a 23:59 due date anywhere west of UTC that is the *next* day, so the form
   showed `11/03/2027`. This is the BUG-12 shape again: a date shown to the user without
   converting into `now.timezone()` first.
2. **Save re-parsed Due unconditionally.** `apply_edit` ran `quickadd::parse_due` on the
   field whatever else had changed, so the UTC day was read back as a *local* day at the
   default 23:59: 11 March 23:59 EST, `2027-03-12T04:59Z`. Even with a correct prefill this
   reset any other time of day to 23:59 on every save — a task due 14:00 became due 23:59
   because its title was fixed. `D` then Enter on the prefilled value did the same.

**Who is affected.** It has been there since the edit form was added on 2026-08-25, in
every release including v1.0.2. **Any task edited with `e`, or given Enter in the `D`
prompt, since then may have drifted**: a day later per save west of UTC for a 23:59 date,
and to 23:59 for any other time of day. The server keeps no history of a task's fields, so
there is nothing to compare against and no way to tell which tasks moved. The only record
is the user's own memory of when things were due.

**Fixed 2026-11-08, as the user decided.**

- **Untouched means untouched.** `EditState` and `DueState` keep the text they were
  prefilled with, and `EditDraft::due` and `Submission::Due` carry it to `update` as a
  `modal::Prefilled`, whose `is_untouched` owns the comparison. A field whose text still
  equals its prefill keeps the stored instant exactly, time of day included, and is not
  parsed. Enter on the unchanged `D` prompt queues nothing and says "Nothing changed".
  The project field keeps its own `project_was`, because its comparison folds case.
- **The prefill is in the user's zone**, through one helper both places use,
  `quickadd::due_text` beside `parse_due`, which converts with
  `.with_timezone(&now.timezone())` first. `EditState::new` takes `now` for it.
- **The format is ISO, `2027-03-10`** — the user's choice. A four-digit year parses with
  or without `due` in front (BUG-24) and cannot be read day-first or month-first. A time
  other than the due default (`DateField::Due.default_time()`, 23:59) is shown as
  `2027-03-10 at 14:00`, which `parse_due` reads back to the same minute, so retyping only
  the day keeps the hour. The one exception is the second reading of a repeated hour:
  retyped, `2027-11-07 at 01:30` in New York takes the earlier instant, BUG-20's rule.
  Carrying the offset in the prefill would need offset syntax the parser does not have,
  and an untouched field is never parsed, so it is documented rather than handled.

No other place in `tui-do-ui` formats a stored date as input: the edit form has no start
date field, and display (`rows::relative_date`, `%b %-d` and `%b %-d, %y`) already
converts into the user's zone since BUG-20.

**Tests**, in `crates/tui-do-ui/tests/update.rs`, pinned at -05:00 through
`zone::pinned`:

- `a_title_only_save_keeps_the_due_date_to_the_instant` — the user's case. Failed on the
  old code with exactly the reported `2027-03-12T04:59Z`.
- `saving_twice_never_drifts_the_due_date` — two saves in a row, asserted after both.
- `a_due_time_that_is_not_the_default_survives_a_title_only_save` — 14:00 local; failed on
  the old code, reset to 23:59 and moved a day.
- `enter_on_the_unchanged_due_prompt_queues_nothing` — failed on the old code.
- `a_date_typed_into_the_due_prompt_still_applies`,
  `an_edited_due_field_is_read_as_a_local_date` (`2027-03-15` is 15 March 23:59 local) and
  `an_emptied_due_field_still_clears_the_date` — the edits that must still work.
- `the_edit_form_shows_the_due_date_on_the_users_own_day`,
  `the_due_prompt_shows_the_due_date_on_the_users_own_day` and
  `a_due_time_that_is_not_the_default_is_shown_in_the_form` — all failed on the old code
  (`11/03/2027`, `10/03/2027`).
- In `tui-do-core`'s `quickadd` tests: `due_text_is_iso_in_the_readers_zone`,
  `due_text_reads_back_to_the_same_instant`, and
  `due_text_in_a_repeated_hour_reads_back_as_the_earlier_one`, which pins the exception.

---

## Important

### BUG-2 — ACCEPTED, NOT FIXED — two rapid edits to one task can be applied out of order

`crates/tui-do/src/runtime/mod.rs:253` and `crates/tui-do-core/src/store/mod.rs:179`.

Each `Effect::Apply` is its own `tokio::spawn` around a `spawn_blocking` write that then
races for a `std::sync::Mutex`, which offers no fairness guarantee. Two edits to one task can
therefore take their `outbox.id`s in the wrong order, and the push replays the older `after`
last — reverting the newer edit on the server. This breaks the within-subject ordering
contract the engine assumes: `CLAUDE.md` states ordering is a contract *within* a task even
though it is not one between tasks.

**Measured 2026-08-31, because "there is a race" is not the same as "a user can hit it".**
Two `tokio::spawn`ed `store.queue()` calls, exactly as `perform` issues them, 300 trials per
gap:

| gap between the two spawns | reordered |
|---|---|
| **0 µs** — back to back, which is what the code does | **55/300 (18.3%)** |
| 50 µs | 0/300 |
| 100 µs, 250 µs, 500 µs, 1 ms, 2 ms, 5 ms, 10 ms, 50 ms | 0/300 at every step |

**The window is under 50 microseconds**, so two separately-timed keypresses can never reach
it — the fastest human gap is ~50 ms, a thousand times wider.

**What makes it reachable anyway is the event loop's shape.** `runtime/mod.rs:157-167`
drains every queued message, accumulates all their effects into one `Vec`, and only then
runs `for effect in effects { perform(...) }`. Two `Effect::Apply`s in one drain are spawned
back to back — the 0 µs row. Two key events land in one drain whenever they arrive within a
poll interval while the loop is busy (`INPUT_POLL` is 100 ms), or on key auto-repeat, or on
a paste.

**So: a true bug, narrow but not theoretical**, and 18.3% is far too high to dismiss. One
mitigation worth knowing: it is not entirely silent. The out-of-order second merge sees a
server value that differs from its own `before`, which is a real collision, so
`SyncEvent::Overwrote` toasts *"saved over a change made elsewhere"* — misleading, since
there was no elsewhere, but visible.

**How to test it.** Do **not** test the race; an 18%-failure test is flaky and would pass for
the wrong reason after a fix.

1. **Fix structurally, then assert the invariant.** A single serialized writer — one task
   consuming mutations FIFO — makes ordering not a race at all. The test then issues ~100
   `Effect::Apply`s as fast as possible and asserts `store.pending()` returns them in issue
   order. Deterministic, and it fails on any regression back to per-effect spawning.
2. **A consequence test, worth having regardless.** Queue two edits to one task deliberately
   out of order, push against a mock server, assert the server ends up holding the *older*
   value. Deterministic today, and it pins why ordering is load-bearing.
3. **Keep the sweep as an `#[ignore]`d probe** — it is the evidence for the table above and
   is how the window gets re-checked on other hardware.

**Decision, 2026-08-31: accepted as-is. Not fixed.** The reasoning is not "the window is
small so it probably will not happen" — it is sharper than that, and it came out of checking
whether a *single* keystroke can produce two `Apply`s.

It can. `apply_edit` (`update.rs:1720-1745`) emits `UpdateTask` **plus** one `AttachLabel`
per added label **plus** one `DetachLabel` per removed one, all for the same task subject,
all landing in one `Vec<Effect>` and performed back to back. **So the 0 µs path is not rare
at all — every multi-label edit takes it, and reorders 18.3% of the time.**

It is harmless there, because those mutations **commute**:

- `UpdateTask` writes the task's own fields, and labels are *not* replaced from a task body
  (measured, recorded above in this file).
- `AttachLabel` and `DetachLabel` go to their own endpoints.
- A label can never be in both the attach and the detach set, because the two are computed
  as a diff of one list.

The harmful pairing is **two `UpdateTask`s for one task**, and no single action emits two.
That requires two distinct user actions, which are at least ~50 ms apart — three orders of
magnitude outside the measured window.

**The residual**, stated so nobody thinks it is zero: key auto-repeat on `d` or `u` delivers
~25–35 ms apart, which is still far outside the window, but a loop stalled on a slow draw
could in principle batch two of them. If that ever happened the user would see the
`Overwrote` toast rather than nothing. Revisit if a "saved over a change made elsewhere"
report ever arrives that nobody can explain.

**Three things happened on 2026-09-13, and none of them reverses the decision above.** The
status is still accepted and still not fixed. What has changed is what the acceptance
*rests on*: the residual is no longer hypothetical, the mutex no longer costs one defect,
and the ~50 ms floor is no longer a property of every caller.

**The residual was reproduced, and the trigger this entry set has in effect fired.** Holding
`d` across 1,767 tasks in the drain torture run pushed 17 of them twice — 0.96 %, clustered
in ids 2082–2118, one window rather than a background rate. That is BUG-22, and it arrived
under exactly the key auto-repeat the paragraph above named as the thing that might one day
batch two presses. **It is not this defect and the two must not be merged.** BUG-22 is a
reload racing a write and re-showing a row the user had already marked, so a held key presses
it a second time; BUG-2 is two writes for one task taking their `outbox.id`s in the wrong
order. Fixing the spawn ordering here would not fix BUG-22, which BUG-22's own entry says as
well. What the reproduction does establish is narrower and still worth having: auto-repeat
really does batch work through this path under load, so the residual is a measured shape
rather than a hedge, and "revisit if a report arrives that nobody can explain" is no longer
a trigger waiting to fire.

**The mutex is implicated twice now.** The `Arc<Mutex<Connection>>` unfairness this entry
names as its mechanism also starves the outbox push — fifteen seconds with no requests at
all while a key was held, then four in 350 ms after release, roughly 7 % of the unloaded
rate. That is BUG-23, and a *human* reaches it today with no agent and no MCP server
involved. One lock with no fairness guarantee now accounts for two defects rather than one,
**which is a stronger case for fixing it structurally than either defect makes alone** — and
the structural fix option 1 above already describes, a single serialized writer, would
answer both. That does not make BUG-2 urgent on its own terms; it means the fix stops having
to be justified by BUG-2 alone.

**And the ~50 ms floor is a fact about humans, not about the code.** The load-bearing premise
of this acceptance is that the fastest human gap is three orders of magnitude wider than the
measured window. An MCP server looping `update_task` has no such floor — it issues two
`UpdateTask`s for one task as fast as the runtime will take them, which is the 0 µs row. For
that caller the premise is not weakened, it is simply gone.

**So the answer is a constraint recorded, not a fix taken.** `crates/tui-do-mcp` does not
exist — the five crates under `crates/` are `tui-do`, `tui-do-api`, `tui-do-core`,
`tui-do-smoke` and `tui-do-ui`, and `feature/mcp-server` is an ancestor of `main` carrying
nothing — so there is no defect here to fix today, only a way to write that crate wrong.
**The MCP crate must write sequentially, by construction: it awaits each `store.queue()` in order rather than
`tokio::spawn`-ing each write the way `runtime/mod.rs:253` does**, so within-subject ordering
holds because of the shape of the code and not because of timing. That is a design
requirement and not an implementation detail left to whoever writes it — free while the crate
is unwritten and expensive to retrofit afterwards. It is recorded in `md/TODO.md` item 10(a)
and in `md/2026-09-08-mcp-server-design.md`, which states it as something a test asserts. The
one claim this entry retires is the one about no reachable trigger: it stands for the TUI,
and it will stop standing the day `tui-do mcp` exists without that constraint honoured.

**2026-11-09: `tui-do mcp` will not exist.** Vikunja ships an official MCP server, and the
tui-do one was dropped. The machine-speed caller this section worried about is not coming,
so the acceptance rests on the human floor again. The constraint above still applies to
anything else that ever writes in a loop through `Store::queue`.

### ~~BUG-3~~ — FIXED — quitting mid-request can duplicate a task or label

`crates/tui-do/src/runtime/mod.rs:507` with `crates/tui-do-core/src/sync/mod.rs:646`.

`flush_on_exit` aborts the in-flight pass unconditionally. A `CreateTask`/`CreateLabel`
cancelled mid-request leaves its outbox entry intact with `attempts == 0`, so the immediate
`syncer.push()` re-sends it — and because the read-before-retry reconcile is gated on
`is_failing()`, which is false at zero attempts, it is skipped. Result: a duplicate on the
server. The same hole exists on SIGKILL.

**Confirmed by reading the chain, 2026-08-31.** `flush_on_exit` (`runtime/mod.rs:507`) calls
`handle.abort()` unconditionally before its own push. An aborted request never reaches
`defer()`, so `attempts` stays `0`; `is_failing()` is exactly `attempts > 0`
(`outbox.rs:454`); the read-before-retry reconcile is gated on it and is therefore skipped;
and the push that follows immediately re-sends the create.

**Its window is a full network round trip** — milliseconds to seconds — not BUG-2's 50 µs,
and the trigger is pressing `q` while a sync is in flight, which is ordinary. **This is the
most reachable of the open findings.**

**Suggested test — deterministic, no race.** In `crates/tui-do-smoke`, using wiremock's
controllable delay:

```rust
// PUT /projects/1/tasks answers 201, but only after 2s.
Mock::given(method("PUT")).and(path("/api/v1/projects/1/tasks"))
    .respond_with(ResponseTemplate::new(201)
        .set_delay(Duration::from_secs(2))
        .set_body_json(json!({"id": 77, "project_id": 1, "title": "t"})))
    .expect(1)                     // <-- the assertion: exactly one create reaches the server
    .mount(&server).await;

// queue a CreateTask, start a push, abort it mid-request the way quitting does,
// then run the push flush_on_exit performs.
let handle = tokio::spawn({ let s = sync.clone(); async move { s.push().await } });
tokio::time::sleep(Duration::from_millis(100)).await;   // request is in flight
handle.abort();
let _ = sync.push().await;                              // what flush_on_exit does next
```

The delay makes the interleaving deterministic rather than sampled. `.expect(1)` fails on
drop if the server saw two creates, which is the bug. The same shape with
`PUT /labels` plus a `GET /labels?s=` mock proves the reconcile was skipped.

**REPRODUCED BY HAND, 2026-08-31**, by pausing the dev container and quitting with a create
in flight: two tasks, ids **3889** and **3891**, both `Bug #3 - pause container test`.

**And it was worse than this entry said.** The report described the `is_failing()`-gated
reconcile being skipped. That is true for a label — but `Mutation::CreateTask` has **no
replay guard at all**:

```rust
Mutation::CreateTask { task } => Sent::Created(Box::new(
    self.client.create_task(task.project_id, task).await?,
)),
```

`CreateLabel` reads before it writes; `CreateTask` does not, and cannot easily — a label
title is at least a plausible key, and task titles are not unique in any useful sense
("Call the VA" twice is ordinary). So for a task, *any* replay duplicates, whatever
`attempts` says.

**Fixed by never producing the replay.** `flush_on_exit` aborted the running pass
unconditionally and then pushed, which is the two-overlapping-passes hazard that
`spawn_sync`'s own comment warns about — *"an entry sent twice is a task created twice"* —
reached by a path that bypasses the `RUNNING` guard.

`Sync` now carries a `pushing` flag held by an RAII guard, so an **aborted** push still
reports that it has stopped — `Drop` is the one thing that still runs when a task is
aborted, and a plain store-false at the end of `push_with` would never execute. At quit:

- mid-**pull** — aborted exactly as before; pages are applied, the retain has not run, the
  store is a little stale and the next pull fixes it;
- mid-**push** — given the same five-second grace the flush itself gets. If it finishes, its
  entries are settled and there is nothing left to duplicate. If it does not, tui-do says
  *"Still sending; leaving the rest queued for next time."* and walks away **without
  pushing**. A change that arrives late beats a task that exists twice.

**Fix confirmed by hand on 2026-08-31**, by re-driving the same paused-container procedure
that produced 3889 and 3891: one task, not two.

Guarded by `an_aborted_push_reports_that_it_is_no_longer_pushing` in
`crates/tui-do-core/tests/sync.rs`, verified non-vacuous: emptying the `Drop` body alone
fails it with *"the flag survived an abort"*.

**Still open, and narrower:** SIGKILL. Nothing runs on SIGKILL, so a create killed mid-flight
can still be re-sent on the next launch. Closing that needs the outbox to record "this entry
was handed to the server" durably — a schema change — and is worth doing only if it is ever
seen.

### ~~BUG-4~~ — FIXED — a 408 or 425 discards the user's edit

`crates/tui-do-core/src/sync/mod.rs:949`. `is_permanent` treated every 4xx reaching it as
the server's final answer, so a proxy's **408 Request Timeout** (or 425 Too Early) rolled
back the edit and toasted "the server refused" when nothing had been decided.

**This entry's own description of 403 was wrong**, and the code settles it: `403` arrives as
`ApiError::Forbidden`, which **is** permanent and deliberately so — a detach the server has
already honoured answers `403`, and `is_already_done` catches that before `is_permanent` is
asked. Only `401` (`Unauthorized`) and `429` (`RateLimited`) were ever exempt. The original
sentence listed 403 among the exceptions and then said "401 and 429 are handled correctly"
two lines later, contradicting itself.

**Fixed 2026-09-05**, test-first: `a_timeout_is_not_the_servers_final_answer` failed on 408
before the change and passes after, and `a_refusal_is_the_servers_final_answer` passed
throughout — pinning 400/404/422 and the deliberate `Forbidden` so the fix cannot widen into
them. They are the first unit tests `sync/mod.rs` has had; it had no `mod tests` at all,
which is why GAP-1 in the 2026-09-05 audit found zero coverage here.

**Why it mattered more than the severity suggested:** dev reaches Vikunja directly, so this
was invisible on the instance everything is tested against. Prod is the deployment likely to
sit behind a proxy — the one carrying real tasks is the one that would have lost work.

**Suggested test — two levels, both deterministic.** A unit test on the classifier, which is
the cheap half and pins the decision once it is made:

```rust
for status in [408, 425, 429, 500, 503] {
    assert!(!is_permanent(&ApiError::from_status(status, &body, None)),
            "{status} is not the server's final answer");
}
for status in [400, 403, 404, 422] {
    assert!(is_permanent(&ApiError::from_status(status, &body, None)));
}
```

Then one integration test for the consequence: mock the update endpoint to answer `408`,
push, and assert the outbox entry is **still queued with `attempts == 1`** rather than rolled
back — that is, `store.pending()` is non-empty and the local row still shows the edit.

### ~~BUG-5~~ — FIXED — a server can silence retries indefinitely

`crates/tui-do-core/src/store/outbox.rs:855-882` with
`crates/tui-do-api/src/client.rs:1179-1209`. `Store::defer` honours a `Retry-After` or
`x-ratelimit-reset` **verbatim with no ceiling**, unlike the computed exponential backoff,
which is capped at 15 minutes. A misbehaving server or proxy sending an oversized value
pushes `next_attempt_at` arbitrarily far out. Not unrecoverable — `r`/`R` force a retry via
`Backoff::Ignore` — but automatic retry stops silently.

**Fixed.** `Store::defer` now clamps the server's value with `.min(BACKOFF_CEILING)`, the
same 15-minute ceiling the computed backoff already used. Guarded by
`a_wild_retry_after_cannot_silence_an_entry`, verified non-vacuous — with the clamp removed
it reports `PT2591999.99S`, the full 30 days, and fails.

### ~~BUG-6~~ — FIXED — the production guard is a substring match

`crates/tui-do/src/main.rs:270-279`. `guard_production` matches the literal string
`"prod-box"`. A config naming production **by IP address** passes straight through with no
`--i-know-this-is-prod` required. Proved with the documentation-range address `192.0.2.55`;
the real production host was never contacted. The guard exists precisely so that "yes, I
meant it" is possible to say — and a stale config pointed at prod by IP would write to it.

**Fixed 2026-08-31, and it was wrong in *both* directions.** Matching the URL text rather
than its host missed `https://203.0.113.7:8443`, which is production, and would have
refused `https://dev.example.com/?note=prod-box`, which is not — and a guard that cries wolf
trains people to pass `--i-know-this-is-prod` by reflex, at which point it protects nothing.

`guard_production` now parses the URL with `url::Url` and tests the **host**: a name matches
when it is a production host or when its first label is one, so `prod-box` and
`prod-box.example.net` are caught while `prod-box-notreally.example.com` is not. Port,
path and query never take part, a trailing dot is stripped, and matching is
case-insensitive. Prod's addresses — tailnet and LAN — are listed alongside its name,
because a hostname is not the only way to name a machine. An unparseable URL falls back to
the old substring test rather than being waved through.

Two table tests pin both directions, verified non-vacuous: restoring the old one-line guard
fails them with *"`https://203.0.113.7:8443` was not recognised as production"* and
*"`https://dev.example.com/?note=prod-box` was wrongly treated as production"*. Confirmed
against the release binary, which now refuses.

**The same hole existed in a second place and is closed too.** `FORBIDDEN_HOSTS` in
`crates/tui-do-api/tests/live.rs` guards the live test suite the same way and checked only
the name. That one is arguably worse — a test suite pointed at production writes with nobody
watching.

**Suggested test — a pure table test, no network.** `guard_production` takes a URL and
returns a decision, so it is directly testable:

```rust
// Each of these is production and must be refused without --i-know-this-is-prod.
for url in [
    "https://prod-box.example.net:8443",
    "https://PROD-BOX.example.net:8443",   // case
    "https://prod-box.example.net:8443/",  // trailing slash
    "https://prod-box.example.net",        // no port
    "https://100.x.y.z:8443",                  // the tailnet IP -- FAILS TODAY
] {
    assert!(guard_production(url).is_err(), "{url} was not recognised as production");
}
// And the dev server must still start without the flag.
assert!(guard_production("https://dev-box.example.net:8443").is_ok());
```

The IP row is the one that fails now. Note the fix needs a decision first — whether "what
counts as production" is a hostname list, a resolved address, or an explicit config flag —
because a substring match cannot be made correct.

### ~~BUG-7~~ — FIXED — a panicking effect leaves the screen garbled instead of exiting

`crates/tui-do/src/runtime/terminal.rs:36-40`. The global panic hook restores the terminal
on any thread's panic, but tokio catches a spawned effect's panic at the task boundary and
the process keeps running — raw mode off, alternate screen gone, application still drawing
into a terminal that no longer expects it.

**Confirmed by experiment, 2026-08-31.** A throwaway reproducing the exact structure — a
global hook whose `restore()` is one-shot via `RAW.swap(false, ..)`, and a `tokio::spawn`
whose `JoinHandle` is dropped, as `perform` does:

```
1. spawning an effect that panics, exactly as perform() does
  [hook] restore() ran -- raw mode off, alt screen exited
2. process alive? true | hook ran? true | terminal already restored? true
3. the event loop would now keep drawing into a restored terminal.
4. Drop did nothing -- the one-shot was spent by the panic hook
```

So all four halves hold, including the one nobody had noticed: **the eventual clean exit's
`Drop` is a no-op**, because the panic hook already spent the one-shot.

**Reachability is the open question, and it is lower than the mechanism suggests.** Every
effect currently returns a `Result`, and the workspace denies `unwrap`/`panic` in production
code, so a panic has to come from inside a dependency or from arithmetic overflow in a debug
build. This is a "when something else goes wrong, it goes wrong badly" robustness problem
rather than something reachable from input.

**Suggested test — test the fix, not the panic.** The fix is for `perform` to stop discarding
`JoinHandle`s: join them, or wrap each effect so a panic becomes a message. Then:

```rust
// A test-only effect that panics on purpose.
perform(Effect::__PanicForTest, &store, None, &tx);
let msg = rx.recv().await.expect("a panicking effect must report something");
assert!(matches!(msg, Msg::EffectFailed(_)));
```

Plus a unit test that `restore()` is idempotent *and* that the guard can still restore after
the hook has run — the second half is what is broken today.

**Fixed 2026-11-08. A panicking task now ends the session through the same exit `q` takes.**
Every task the runtime spawns — each effect in `perform`, the sync pass and its event
forwarder, the tick and timer loops, and `xdg-open`'s blocking call — goes through
`spawn_effect` (or `spawn_blocking_effect`), which catches the panic inside the task and
sends its message on a second channel the event loop reads first. The loop returns
`Exit::Fatal`, `run` drops the guard and still runs `flush_on_exit`, and the panic then
reaches stderr through `main`'s ordinary error path, exit code 1. The input thread is a
plain `std::thread` whose panic was just as silent — it would have left an interface with no
keyboard — so it reports the same way. `TerminalGuard::draw` also refuses to draw once the
hook has given the terminal back, which closes the one-frame window between the hook firing
and the loop reading the report.

The report is not a `Msg`. There is nothing for `update` to decide, and a variant would put
a message in `tui-do-ui`'s vocabulary that the interface must never act on, so the runtime
handles it before `update` sees anything. The panic is caught *inside* the task rather than
by a watcher awaiting its `JoinHandle`, because `flush_on_exit` aborts or awaits the running
sync pass through that handle, and aborting a watcher would only have detached the pass.

**On "the guard can still restore after the hook has run":** that half was a misreading. The
guard's `Drop` being a no-op after the hook is correct — the hook already restored, and
nothing re-enters raw mode. What was broken was the loop drawing on, and never exiting.

Tests, each checked to fail with the fix reverted: `a_task_that_panics_reports_it_to_the_loop`
(a plain `tokio::spawn` reports nothing and the five-second wait runs out),
`a_panicked_task_ends_the_loop_through_the_normal_exit` (the loop never returns), and
`after_the_hook_restores_the_terminal_nothing_draws_or_restores_again` in
`runtime/terminal.rs` (the guard draws onto a terminal the hook gave back). A panic on the
render thread itself — in `update` or `view` — is not covered and never was silent: it
unwinds out of `block_on` and ends the process, though without the final flush.

**Found in review: the fix made a panicked push send twice.** A push that panics unwinds
through `Pushing`'s `Drop`, so `is_pushing()` read false and `flush_on_exit` pushed the queue
again — the BUG-3 duplicate, whenever the panic came after the request had gone out. `Drop`
now sets a sticky `Sync::push_interrupted()` when it runs mid-unwind, and `flush_on_exit`
leaves the queue alone when it is set. `a_push_that_panicked_is_not_sent_again_on_the_way_out`
panics a real `push` (polled with no runtime, so its first store read panics) and fails
without the check: the entry comes back with one attempt instead of none.

### ~~BUG-8~~ — FIXED — `tui-do add --offline` swallows a real configuration error

`crates/tui-do/src/runtime/mod.rs:743, 852-855`. `--offline` discards the `build_sync`
diagnostic, so an unreadable `token_file`, or one pointing at a directory, prints nothing —
while the same config without `--offline` prints a clear error. The "the next run will send
it" reassurance is then false, because the next run cannot authenticate either.

**Fixed.** `--offline` now reports the diagnostic instead of discarding it:
`Queued, but not syncing later either: {problem}`. `--offline` means "do not send it now",
not "do not tell me sending is broken".

### ~~BUG-9~~ — FIXED — `truncate` and `wrap` split graphemes

`crates/tui-do-ui/src/rows.rs`, `truncate` and `wrap`. *As filed:* both operated per-`char`,
not per-grapheme (the crate did not declare `unicode-segmentation`), so a flag or ZWJ emoji sequence can be cut
mid-glyph and the cell corrupted. No panic — `unicode-width` keeps the arithmetic sound —
but the display is wrong.

**Suggested test — pure, deterministic, no dependency needed to write it.** Only to fix it:

```rust
// A ZWJ family and a regional-indicator flag are each one grapheme, several chars.
let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";   // one glyph
let flag = "\u{1F1EC}\u{1F1E7}";                                // one glyph
for text in [format!("{family} tail"), format!("{flag} tail")] {
    for width in 1..=6 {
        let cut = truncate(&text, width);
        assert!(display_width(&cut) <= width);
        // The real assertion: never end part-way through a sequence.
        assert!(!cut.ends_with('\u{200D}'), "cut on a zero-width joiner: {cut:?}");
        assert!(!ends_with_lone_regional_indicator(&cut), "split a flag: {cut:?}");
    }
}
```

The same table against `wrap`. Fixing it means taking `unicode-segmentation` and iterating
graphemes rather than `char`s — which is the decision, since it is a new dependency.

**Fixed.** It was not a new dependency after all: `unicode-segmentation` 1.13.3 was already
in `Cargo.lock` by way of crossterm, so declaring it directly added one line to the lock
and nothing to the build. `truncate` and `wrap`'s long-word break now both cut through one
helper, `take_graphemes`, which measures each grapheme with `UnicodeWidthStr::width`. A
word whose first glyph is wider than the column now becomes `…` instead of pushing blank
rows. Three table tests — over a ZWJ family, a flag, a combining mark, a mix of all three, and
a word of four flags, across widths 1 to 6 — assert the width, no trailing ZWJ or lone regional indicator, and
that every line is whole graphemes of the input. All three failed on the old code.

The sweep for other display cuts found none — everything goes through `truncate`/`wrap`. It
did find text *input* still counting per `char`, which is filed as BUG-26.

### ~~BUG-10~~ — FIXED — a percent-width column can collapse to width 1

`crates/tui-do-ui/src/rows.rs:81-88`. `measure()`'s percentage path has no floor. A config
producing a wrap-enabled column of width 1, combined with unspaced CJK text, makes `wrap()`'s
long-word-break loop emit blank rows and drop the title entirely, leaving only `…`.

**Fixed.** The percentage path now floors at `natural_min(spec.column)`, which the
non-percent path already used as its default — so the two agree rather than leaving the
percentage to round itself away to nothing.

### ~~BUG-11~~ — NOT REPRODUCIBLE — the edit form can focus a field that is off-screen

`crates/tui-do-ui/src/view.rs:1211-1289`. `edit_body` has no scroll or windowing logic,
unlike every other multi-row modal. On a short terminal, `Tab` moves focus to a field that
has been clipped away, and the user types into it with no visual feedback at all — caret
placement is silently skipped when `y >= area.bottom()`.

**Driven on the handheld on 2026-09-06 and it did not reproduce**: the edit screen worked
with no issues. That is the device this was filed against, on the grounds that a small
screen is where it would stop being theoretical.

**Not fixed — bounded.** Nothing changed in the code, so the description above is still
accurate; what was wrong was the assumption that a real terminal gets short enough to
reach it. The modal is content-sized — `EditField::ALL.len() + EDIT_DESCRIPTION_LINES + 3`,
which is **13 rows** — and measured at 100 columns it renders every field down to 12 rows.
At 9 rows `Project` and `Labels` fall below the border and are unreachable, which is the
filed behaviour, at a height no hardware here produces.

So it is real below 12 rows and unreachable above. Left open rather than closed outright
because the absence of windowing is still a difference from every other multi-row modal,
and the fix — if the day comes that something renders in a 9-row pane — is the windowing
those modals already have.

### ~~BUG-12~~ — FIXED — the local-day rule is broken in the backdate check

`crates/tui-do-ui/src/update.rs:1694`. `apply_edit`'s day-changed check calls `.date_naive()`
directly on the UTC due-date instant instead of converting into `model.now.timezone()` first.
`rows::relative_date` does convert, which is the correct pattern. At positive UTC offsets a
genuine local-day backdate can look unchanged in UTC, suppressing the "that date has passed"
warning. This is a narrower instance of the exact bug `CLAUDE.md` says the predecessor had.

**Fixed.** The `day` closure now converts with `.with_timezone(&model.now.timezone())`
before `.date_naive()`, matching `rows::relative_date`.

### ~~BUG-13~~ — PARTLY FIXED — a dead error classifier disagrees with the live one

`crates/tui-do-api/src/error.rs:193`. `ApiError::is_retryable()` is dead code whose doc
comment claims the sync engine uses it. The engine actually reimplements the classification
as `is_permanent()` (`sync/mod.rs:901`), and the two **disagree on 401** — and on 429 and
`Deserialize`. Harmless today because nothing calls it; a landmine for whoever refactors
next and reasonably assumes the shared-looking helper is the shared one.

**Partly fixed, deliberately.** The doc comment was the landmine — it claimed the sync
engine used this — so it now states plainly that it does not, names `sync::is_permanent` as
the real decision, spells out that the two disagree on 401 and `Deserialize`, and points at
BUG-4. **Collapsing them into one is not done**, because which classification is correct
*is* BUG-4, and that is an open decision.

### ~~BUG-14~~ — FIXED — a rolled-back `DeleteTask` can resurrect a phantom label row

**Fixed.** `upsert_label` now writes a provisional label (id < 0) only while a
`CreateLabel` for it is still queued, and `labels::attach_label` (used by `upsert_task`,
an attach, and a detach's rollback) adds the `task_labels` row only when it did. `UpdateTask`
had the same hole, since its rollback is also `upsert_task(before)`, and so did a
`DetachLabel` queued after the create was gone (an undo built from a stale copy). `Store::queue`
now inserts each outbox row before applying it, so a create passes its own check. The
lookup filters on `subject_kind = 'label'`; `a_queued_task_create_does_not_pass_for_a_label_create`
pins that, and `a_provisional_label_still_being_created_survives_a_rolled_back_delete`
pins that the guard does not over-delete.


`crates/tui-do-core/src/sync/mod.rs:938-953` with `outbox.rs:401-402`. `references()`
deliberately excludes `DeleteTask` from a failed `CreateLabel`'s blast radius — correct for
the wire, since a delete sends no body — but a queued `DeleteTask.before.labels` can still
carry the provisional label id. If that delete is later undone or rejected, its rollback
calls `upsert_task(before)` and recreates a `labels` row at a stale negative id that the
`CreateLabel` rollback already deleted. The result never settles and never syncs. The code's
own comment flags this as a known gap; the reviewer confirmed a concrete reachable sequence
and that no test covers it.

**Suggested test — a store-level sequence test, fully deterministic.** No server needed for
the assertion that matters:

```rust
// 1. create a label -> provisional id -1, and attach it to a task
let create = store.queue(Mutation::CreateLabel { label: provisional }).await?;
store.queue(Mutation::AttachLabel { task: TaskId(1), label: provisional.clone() }).await?;
// 2. delete that task -- `before` carries the provisional label
let delete = store.queue(Mutation::DeleteTask { before: task_carrying_label }).await?;
// 3. the create is rejected: its rollback deletes label -1
store.roll_back(create.id).await?;
// 4. the delete is rejected too, or undone: its rollback re-writes `before`
store.roll_back(delete.id).await?;

// The assertion: no label row with a negative id may survive a rollback of its create.
let orphans = store.labels_with_negative_ids().await?;
assert!(orphans.is_empty(), "a provisional label was resurrected: {orphans:?}");
```

If `labels_with_negative_ids` does not exist, the same check is one `SELECT id FROM labels
WHERE id < 0` in a test helper. The row it finds will never settle and never sync, which is
what makes it a phantom rather than merely stale.

### ~~BUG-20~~ — FIXED — a date typed across a DST boundary lands on the wrong day

**Fixed 2026-11-08, with no new runtime dependency.** The decision below was taken the
cheap way: not `chrono-tz` plus `iana-time-zone`, but `tui_do_core::Zone`, an enum of
`Local` and `Fixed(FixedOffset)` that implements `TimeZone` by delegating to
`chrono::Local` or the offset. `runtime::now()` stamps `Zone::Local`, and `Model.now`,
`Msg::Tick`, `last_sync`, `past_due_note`, `relative_date` and `Theme::due` all take
`ZonedTime` (`DateTime<Zone>`); tests pin `Zone::Fixed` through `zone::pinned`. Its
offset type carries the variant, because `DateTime<Tz>` rebuilds the zone from the
offset alone and a bare `FixedOffset` would hand `now.timezone()` back without rules.
`chrono::Local` parses `TZ` and `/etc/localtime` itself (chrono 0.4.45's
`offset/local/unix.rs`; `iana-time-zone` is already in the tree through chrono's `clock`
feature and is only its fallback for naming the zone), so the musl binary needs nothing
extra. `chrono-tz` is a dev-dependency of `tui-do-core` and drives the four rows of the
table below in `quickadd::dates::tests::across_dst`, plus a skipped hour, Cuba's skipped
midnight under `START_TIME`, and an ambiguous hour; all eight failed with `now` reduced to
a fixed offset and pass with real rules. Those cover the parser, which was always generic,
so they passed before the fix as well. What proves the wiring is `tests/zone.rs`, which
re-runs itself with `TZ=EST5EDT,M3.2.0,M11.1.0` and puts the same six cases through a
clock built the way `runtime::now()` builds it. All six fail when that clock is reduced to
a fixed offset.

**That test found a second defect, in chrono rather than here.** For an ambiguous hour
chrono's POSIX-rule code returns the *later* instant first, and `chrono::Local` uses that
code for every date past the last transition stored in the zone file. On this machine that
is every future date, under `TZ=America/New_York` as much as under the rule string. So
`to_utc`, which took the first slot as "earlier", resolved `due 2027-11-07 at 1:30am` to
01:30 EST. It compares the two instants now.

`crates/tui-do-core/src/quickadd/dates.rs:575` (`to_utc`), with the cause at
`crates/tui-do/src/runtime/mod.rs:58`:

```rust
fn now() -> chrono::DateTime<chrono::FixedOffset> {
    chrono::Local::now().fixed_offset()
}
```

`fixed_offset()` freezes *today's* UTC offset and throws the zone's rules away. `to_utc` then
resolves every date the user types in that one offset:

```rust
let zone = now.timezone();
match zone.from_local_datetime(&naive) { … }
```

For a `FixedOffset` there is nothing to decide, so the `Ambiguous` and `None` arms below it —
written for exactly this problem, and correct — are **unreachable**. A date six months out is
resolved at an offset that will not be in force when it arrives.

Because `DUE_TIME` is `23:59` and `START_TIME` is `00:00`, both sit against a day boundary,
so a one-hour error crosses it. Measured 2026-09-13 by driving `find` with a pinned `now`
and rendering the result at the offset genuinely in force on the target date:

| typed in | field | asked for | shown where DST is real | |
|---|---|---|---|---|
| winter (−05:00) | due | 2027-07-04 | **2027-07-05 00:59** | **a day late** |
| summer (−04:00) | due | 2027-02-24 | 2027-02-24 22:59 | right day, an hour early |
| winter (−05:00) | start | 2027-07-04 | 2027-07-04 01:00 | right day, an hour late |
| summer (−04:00) | start | 2027-02-24 | **2027-02-23 23:00** | **a day early** |

The two that survive do so by luck of direction, not by being right: the hour is wrong in all
four.

**Who sees the wrong day.** Anything that applies real zone rules — the Vikunja web UI, which
uses the browser's IANA zone; and tui-do itself once the clock crosses the boundary, because
`now()` is re-stamped every run. So a task can read as due the 4th all winter and the 5th all
summer without anyone touching it.

**Why the suite cannot see it.** `dates.rs`'s tests pin `now` to a `FixedOffset` and render
the result back through `now().timezone()` — the same fixed offset. That round-trip is
self-consistent by construction and returns the day the user asked for no matter how wrong
the stored instant is. `a_local_date_is_converted_not_relabelled` is a good test of the cria
bug it was written for and structurally blind to this one.

**Suggested test — deterministic, and it needs no new dependency to *expose*.** Render at the
offset actually in force on the target date rather than at `now`'s:

```rust
let winter = FixedOffset::west_opt(5 * 3600).unwrap()
    .with_ymd_and_hms(2027, 1, 15, 10, 0, 0).unwrap();
let matched = find(&split("due 2027-07-04"), &winter).into_iter().next().unwrap();

// EDT, -04:00, is what that zone is on 2027-07-04.
let in_force = FixedOffset::west_opt(4 * 3600).unwrap();
assert_eq!(
    matched.at.with_timezone(&in_force).format("%Y-%m-%d").to_string(),
    "2027-07-04",
    "a July date typed in January must still be a July date",
);
```

It fails today with `2027-07-05`. Add the `start` mirror, which fails in the other direction.

**The fix is a decision, which is why this is not merely mechanical.** `to_utc` is already
generic over `Tz` and already handles the ambiguous and skipped hours correctly; it is
starved of a zone that has any. Making it right means carrying a real zone —
`chrono-tz` plus `iana-time-zone` to discover it — from `runtime::now()` through `Model.now`,
which today is deliberately a `FixedOffset` so that `tui-do-ui` stays pure and needs no zone
database. That is a new dependency in the render path and a change to the type the whole
interface reads the clock through, weighed against a defect that only bites across a DST
boundary.

**Severity: Important, not Critical.** It writes a wrong date to the server silently, and a
task moving a day on its own is the kind of thing a user blames themselves for. But it needs
a date on the far side of a boundary, it is off by one day rather than arbitrarily, and
nothing is lost — the task exists and is editable.

Related: this is the same family as the fixed `BUG-12` (the local-day rule in the backdate
check) and as CLAUDE.md's note on `Model.now`, which records replacing `Utc::now()` with
`Local::now()`. That change was right and is not what this is: the offset is now correct for
*today* and still wrong for any day on the other side of a transition.

### ~~BUG-17~~ — FIXED — archiving the project you are viewing wedges the sidebar

`crates/tui-do-ui/src/update.rs:827` (movement) and `Msg::ProjectsLoaded` (the cause), with
`crates/tui-do-ui/src/sidebar.rs:98` (the filter).

**Found in use on 2026-08-31**, on the first day of driving it: five tasks added to
`Retirement` in the web UI, `R` in tui-do, navigate into the project, archive it in the web
UI, `R` again. The project left the sidebar — and then:

- the breadcrumb still read `Retirement › List`, naming a project that appeared nowhere;
- its five tasks were still listed, with no way back to them after navigating away;
- **the sidebar's arrow keys stopped working entirely**, with no way out but `g p` or a
  restart. Confirmed live: `g p` restored navigation.

**Two faults, one cause.** `sidebar::rows` filters archived projects out of the tree, but
nothing re-checked `sidebar.selected` after a pull. Movement then did:

```rust
let Some(current) = targets.iter().position(|t| *t == model.sidebar.selected) else {
    return Vec::new();          // <- every arrow key, forever
};
```

A selection naming a row that is no longer drawn returned without moving.

**Note this only became visible today.** Before the BUG-15 fix those five tasks were deleted
on the pull, so the stranded scope had nothing in it and the wedge was harder to notice.
Fixing the data loss surfaced the navigation bug behind it.

**Fixed in two places.** `settle_sidebar_selection` runs on every `ProjectsLoaded`: if the
selected project is no longer in the tree it falls back to All Tasks and toasts *"Retirement
was archived or removed elsewhere — showing all tasks"* — it happened on another machine and
nothing on screen would otherwise explain it. And movement now starts from the top rather
than returning, so the keyboard stays alive even if the model and the tree ever disagree
again.

Two tests, both verified non-vacuous: `a_project_archived_elsewhere_does_not_strand_the_sidebar`
drives the reported sequence, and `the_sidebar_arrows_never_dead_end` forces the wedged state
directly.

### ~~BUG-16~~ — FIXED — an error you must act on is truncated with no way to read the rest

**Fixed 2026-09-01, and the filing named the wrong surface.** Read the correction below
before trusting anything else in this entry.

`crates/tui-do-ui/src/view.rs:498` — `let text = rows::truncate(&toast.text, area.width);`

The status line is one row and a toast is cut to fit it. There is no wrapping, no scrollback
and no second surface, so a message longer than the terminal is simply unreadable.

**Found in use on 2026-08-31**, setting up a new machine. The toast was:

```
⚠ offline — not authorized: missing, malf…
```

The full text is Vikunja's own: *"not authorized: missing, malformed, expired or otherwise
invalid token provided"* — about a third of it visible. The cause turned out to be a token
copied from the production instance instead of dev, which is well-formed and simply unknown
to the other server. Nothing in the visible third could have led anybody there.

**Why it matters more than it looks.** Toasts carry the failures a user has to act on —
a rejected write, a credential that does not work, a queue that is stuck. Those are exactly
the messages that are long, and exactly the ones where the tail carries the diagnosis.

**Suggested fix.** Any of: wrap a toast onto a second row when it does not fit and the
terminal has room; keep the last error somewhere `?` or a key can show in full; or shorten
what tui-do prepends so more of the server's own words survive. The first is probably
right — the status line already knows the width, and an error is worth a row.

**Worth considering alongside it:** a `401` toast could name the server it was talking to.
*"not authorized against dev-box.example.net"* would have made the wrong-instance
token obvious immediately, in fewer characters than the message it replaces.

**Suggested test.** Drive it: make the toast longer than the terminal is wide.

1. Set `server.token_file` to a file containing a token from a *different* Vikunja instance,
   or any 43-character string beginning `tk_`.
2. Start `tui-do` in an 80-column terminal and press `R`.

**Pass:** the whole message is readable, whether by wrapping or by a key that shows it.
**Fail:** it ends in `…` and the rest is unreachable.

#### The correction — this entry named a surface that was not the one failing

The fix was taken on 2026-09-01 and immediately found that **`view.rs:498` is not where the
quoted message was cut.** The string in this entry — `⚠ offline — not authorized: missing,
malf…` — carries the `⚠ offline — ` prefix, and that prefix appears in exactly one place:
`view.rs:157`, the header's **sync indicator**, which truncates to a hardcoded **30
columns** rather than to the terminal width.

Worse, `update::on_sync`'s `SyncEvent::Failed` arm set the header indicator and **raised no
toast at all**. So the full message reached *no* surface. Fixing the status line alone would
have left the reported symptom exactly as it was, and the bug would have been closed on a
green test suite.

Both halves are now fixed:

- **The status line grows upward.** A toast that does not fit takes up to three rows,
  drawn over the bottom of the list via `view::toast_area`. It grows *upward* rather than
  shortening the list because `model.list.offset` is chosen in `update` and would not hear
  about a shrunken window — the selected task would slide off screen for as long as the
  toast lived. The column headings and at least one task row are always left visible.
  Three rows is 240 columns at 80 and 135 at a phone terminal's 45.
- **A sync failure raises a toast**, carrying the server's words in full — but only when
  those words *change*. The timer keeps retrying while a box is offline and every pass
  fails identically; re-raising each time would park a three-row toast over the list and
  the key hints until the network came back. "Still offline" is the indicator's job.

Tests: `a_long_message_wraps_rather_than_losing_its_tail` and
`a_toast_never_swallows_the_list_it_is_reporting_on` in `tui-do-ui/tests/render.rs`,
`a_sync_failure_says_the_whole_thing_somewhere` and
`the_same_failure_twice_does_not_reopen_the_toast` in `tests/update.rs`. The clamp test was
checked by breaking the clamp and watching it fail, not only by watching it pass.

The old test `a_long_message_is_cut_to_the_line_rather_than_corrupting_it` asserted the
truncation, so it *passed* throughout the bug's life. It has been replaced rather than
added to: a test that pins the broken behaviour is worse than no test, because it argues
against the fix.

**Not done:** naming the server in a `401`, suggested above. It needs the base URL threaded
into `ApiError::from_status`, which every test constructing one would have to follow. Still
worth doing; now merely an improvement rather than the difference between diagnosable and
not.

**The general lesson, which is this document's own:** the entry was written from the code
and the symptom was matched to the nearest plausible line. The prefix in the quoted string
was the evidence that would have settled it, and it was sitting in the entry the whole time.
Grep the *exact string a user saw* before naming the line that produced it.

### ~~BUG-15~~ — CONFIRMED AND FIXED — tasks in archived projects were deleted on every full pull

`crates/tui-do-core/src/sync/mod.rs:831-866`. **This is the one finding nobody could
settle, and it is the highest-value thing to check next**, because it is the same shape as a
bug that already destroyed data once.

The archived-projects fix covers `GET /projects` only. Nobody has measured whether an
unfiltered `GET /tasks` includes tasks belonging to an *archived* project. If it does not,
`retain_tasks` deletes them locally on every `Reach::Full` pull — silently, repeatedly.
`an_archived_project_and_its_tasks_survive_a_pull` mocks the server's answer rather than
observing it, so it proves the handling and not the premise.

**MEASURED 2026-08-31. The answer was yes, and it was real data loss.**

Driven by hand: a project archived in the web UI lost all four of its tasks from the local
store on the next `R`. The server still had them.

| | |
|---|---|
| server, `GET /projects/31/tasks` | **4 tasks** — 3880, 3881, 3882, 3883 |
| local store, project 31 | **0 tasks** |
| unfiltered `GET /tasks` | 3,879 tasks over 78 pages, **none of the four** |

So the listing that feeds `keep` is *incomplete* with respect to archived projects, and
`retain_tasks` read absence as deletion. Every full pull did it again, silently.

**This is the second half of a bug whose first half was already fixed.** Passing
`is_archived=true` to `GET /projects` made the archived *projects* survive a pull. Their
tasks went on being deleted underneath them, because the tasks listing has the same gap and
nobody checked it. The note in this file said the fix "covers `/projects` only" — it did,
and that was the bug.

**Fixed** by teaching both of `retain_tasks`'s delete paths that a task in an archived
project is never deleted here, whatever the listing said — the same reasoning that stops
`Reach::Incremental` retaining at all: a listing that *cannot* name a task is not evidence
the task is gone.

Two tests, both verified non-vacuous against the unguarded query:
`an_archived_projects_tasks_are_not_deleted_by_a_listing_that_omits_them` and
`the_same_holds_when_the_retain_names_projects`. The pre-existing
`an_archived_project_and_its_tasks_survive_a_pull` did not catch this because it **mocks**
the server's answer rather than observing it — it proved the handling and not the premise.

**Two things this does not do**, both smaller and both open:

- **It does not bring back what is already gone.** Nothing fetches an archived project's
  tasks — the global listing omits them and the pull does not ask per project — so a store
  that has lost them stays that way, and a fresh install never sees them at all. They are
  safe on the server. Fetching them needs a per-project pull for archived projects.
- **Editing a task in an archived project fails with `412`**, which is how this was noticed:
  *"update_task rejected: 412 This project is archived."* The server is right to refuse, and
  `is_permanent` correctly rolls the edit back — but the toast reads as a sync failure rather
  than "this project is archived", and the user loses what they typed with no warning that
  it could never have been saved.

### ~~BUG-18~~ — FIXED — an edit that is safely queued is announced as an error

`crates/tui-do-ui/src/update.rs:313-333`. `SyncEvent::Failed` becomes
`Toast::error(message)` carrying the raw transport error — *"could not reach the Vikunja
server at https://…"*. That is the same `Toast::error` a `Rejected` uses, and `Rejected` is
the case where the edit **has been rolled back and is gone**. So the two outcomes a user
most needs to tell apart look identical:

| what happened | what the edit is | what the toast says |
|---|---|---|
| `Rejected` | rolled back, lost | an error |
| `Failed` (offline) | **queued, safe, will retry** | an error |

**The type already knows the reassuring half and the toast throws it away.**
`SyncEvent::Failed`'s own doc comment at `sync/mod.rs:266` reads *"A pass could not
complete. Queued changes are still queued."* None of that reaches the user.

**Found on 2026-09-05, driving GA bar item 4, and it produced a false bug report** — "priority
cannot be set when offline". It could be set. Every press was queued with correct
before/after and written to the local store, and all four landed on the server the moment
the queue drained. Two things combined to hide it: the `default` layout has no `Pri`
column, so the list showed no change; and this toast then said, in red, that something had
gone wrong.

That matters more than a normal cosmetic finding because of *which* claim it undermines.
`PLAN.md`'s non-negotiable manual check #1 is that tui-do "accepts edits into the outbox,
and never freezes — that's the whole thesis of the rewrite." The mechanism did exactly
that. The message defeated it, and the person driving the check concluded the feature was
broken. Same family as BUG-16, and the same cost: human time and a wrong diagnosis.

**Fixed 2026-09-05**, test-first. With work queued the toast is a `Warning` reading
*"3 queued — will retry"* followed by the whole transport message; with nothing queued
it is unchanged, because there is then nothing to reassure anyone about and an expired
token is simply bad news. `a_failure_with_work_queued_says_the_work_is_safe` failed on
the level before the change; `a_failure_with_nothing_queued_is_still_an_error` passed
throughout and stops the fix muffling everything. BUG-16's two regression tests still
pass — the diagnosis is still readable in full, which is why it trails the reassurance
rather than being replaced by it.

**The original fix note, kept because it was right:** When a push fails and its entries
remain queued, say so — *"3 changes queued — cannot reach the server, will retry"* — and
keep the raw transport detail for the status line, which already carries it. Distinguish it
from `Rejected` in severity too: nothing was lost, so an error is the wrong register.

**Suggested test.** `update` is pure, so this is a unit test:

```rust
// Failed must not be phrased as a loss, and must say the edits are still queued.
let effects = update(&mut model, Msg::Sync(SyncEvent::Failed {
    phase: Phase::Push,
    message: "could not reach the Vikunja server at https://10.255.255.1:8443".into(),
}));
let toast = model.status.toast.expect("the user is owed a message");
assert_ne!(toast.level, ToastLevel::Error, "nothing was lost; error is the wrong register");
assert!(toast.text.contains("queued"), "must say the edits are safe: {:?}", toast.text);
```

Plus one asserting `Rejected` still *is* an error, so the two never collapse into one voice.

### ~~SEC-1~~ — FIXED — the store was readable by every account on the machine

Found by the 2026-09-05 `md/ruflo-audit` pass — the one finding in it that was new, and it
was verified before it was believed: `755` on `~/.local/share/tui-do/` and `644` on
`tui-do.db`, `-wal` and `-shm`. That is every task title, every description and every queued
mutation, readable by any unprivileged account or unconfined service on the box.

**The argument is the inconsistency, not the mode.** `config::write_private` sets `0o600` at
creation and `restrict_to_owner` tightens afterwards, and the API token gets both. The
database got neither: `open_blocking` called `create_dir_all` and `Connection::open`, each at
the process umask. The codebase already knew how; the store just never asked.

**The directory is the durable half, and the audit's own remediation got this wrong.** It
proposed `options.mode(0o600)` on database creation, which is not implementable —
`rusqlite::Connection::open` takes a path, not `OpenOptions` — and a mode on the database
file alone would not have held anyway, because **SQLite recreates `-wal` and `-shm` itself,
at umask, on every open**. Only a directory no other account can traverse survives that.

**Fixed 2026-09-05**, test-first, reusing `restrict_to_owner` rather than growing a second
way to do it: the parent directory is tightened immediately after `create_dir_all`, and the
database and its two sidecars afterwards as belt and braces — which also tightens a store an
older version left permissive. `the_store_is_not_readable_by_other_accounts` failed with
`0o055` on the directory before the change, and asserts every entry in the directory rather
than only the database, so restricting the file alone would not satisfy it.

### ~~SEC-2~~ — FIXED — Minor — `tui-do add` never said the API token is readable by other accounts

Filed beside SEC-1 rather than under Minor because this is where anyone looking for a
credential finding will look. **It is a missing warning, not an exposure tui-do creates**:
`write_private` still writes `0o600` at creation and `restrict_to_owner` still tightens the
config directory. What is unreported is a token that arrived on the box by some other
route — `scp`, a dotfile repo, a restore — which is exactly how every host in the fleet
gets one.

**Two mechanisms exist and neither reaches a `tui-do add` user.**

`Config::exposed_credential_files` is the visible one, and its own doc comment says why it
returns a `Vec` instead of logging: *"a warning the user never sees is not a warning."* It
has exactly one caller — `runtime/mod.rs:121`, on the path that starts the interface. The
`Command::Add` arm of `main` loads the config, guards production, and goes straight to
`runtime::add`. It never asks.

`read_token_file`'s `tracing::warn!` is the other, and it is off unless asked for:
`init_logging` returns `None` when `TUI_DO_LOG` is unset, so no subscriber is installed at
all. Set it and the line goes to a *file*, deliberately — the interface owns the terminal
and a log line written into the alternate screen corrupts the frame. Neither of those
reasons applies to `tui-do add`, which never enters the alternate screen and has a perfectly
good stderr.

So a host driven entirely through `tui-do add` never learns. That is not a hypothetical
shape: it is what the README's "Using it from an agent" section recommends, and it is the
whole of the rc hardware check.

**Found 2026-09-06 installing `v1.0.0-rc.1` on `arm-host-1`.** The token was copied with `scp`,
which without `-p` creates the destination under the *receiving* account's umask rather than
carrying `0o600` across. `tui-do add` then ran, reached the server, printed `Sent.` and said
nothing about the mode. The `chmod 600` that fixed it was done by hand, from memory, because
nothing in the tool would have raised it.

**A second, smaller thing in the same line.** `runtime/mod.rs:121` takes `.first()` of the
returned `Vec`. Two files can be exposed at once — a permissive config carrying an inline
`server.token`, and a permissive `token_file` — and only one is ever shown. Being second in
line behind `credential_problem` is commented and deliberate; discarding the rest of the
list is not obviously either way.

**Fixed 2026-09-06**, test-first, reusing the existing helper rather than growing a second
way to decide what counts as exposed. `report_exposed_credentials` in `main.rs` prints every
entry to **stderr** — not just the first, which is all a toast can carry — and `run_add`
calls it after the production guard. `Sent.` stays alone on stdout, so anything reading that
output is unaffected. `the_add_path_says_when_a_credential_file_is_readable_by_others` fails
to compile against the tree before the change and asserts both halves: a `0o644` token file
is named with its remedy, and a `0o600` one produces no output at all.

**The `.first()` in `runtime/mod.rs:121` is left alone, deliberately.** A toast is one line
and a startup that stacks two of them buries the one that matters; the interface has always
been the place where an exposure is noticed casually rather than acted on. The add path is
now the one that reports the full list, which is the right split — it is also the path a
script or an agent runs, where the output is read rather than glanced at.

### ~~SEC-3~~ — FIXED — Medium — a project title could carry an escape sequence into the terminal

Found 2026-09-06 by the first full `/security-review` pass, which is GA bar item 1. Filed
beside the other two because it is the same shape as SEC-2 — the interface path is guarded
and the `tui-do add` path is not.

**The interface is safe and that is why this hid.** Everything drawn in the TUI goes through
ratatui, which skips zero-width graphemes, and a C0 control measures zero width — so a title
carrying an ESC renders harmlessly inside the app. `run_add` (`main.rs:280`) never touches
`runtime/terminal.rs`, so it never enters raw mode or the alternate screen: it prints with
`println!` to a terminal in normal mode, with nothing between the bytes and the emulator.

Three sites printed a project title verbatim: `runtime/mod.rs:864`, the ambiguous-project
variant at `:858`, and the `did you mean +[{full}]?` suggestion at `:834` — which prints the
*whole* title after matching only its first word. ESC survives the entire path unaltered: it
is legal in JSON as `\u001b`, `serde_json` decodes it to a raw byte, and `store/projects.rs`
binds and reads `title` as a plain SQLite TEXT value. The only `is_control` call in the
workspace was `tui-do-ui/src/urls.rs:102`, scanning for URL terminators, unrelated.

**The obvious reading of this is wrong, and worth writing down.** `+Name` resolves through
`matches_by_name` (`tui-do-ui/src/update.rs:1077`), which requires
`title.eq_ignore_ascii_case(name.trim())` — so the title printed back is the user's own text
modulo ASCII case. That path alone would make this a non-finding, and the first reviewer's
write-up rested on it.

What makes it reachable is `project_for` (`tui-do-ui/src/update.rs:1930`). The CLI always
passes `showing: None`, so with no `+project` and no configured default it falls through to
`real().find(|p| p.title.eq_ignore_ascii_case("inbox")).or_else(|| real().next())` — the
first real project in store order — and prints **its** title. A bare
`tui-do add "buy milk"` names a project the user never typed. `+#12` resolves by id and does
the same.

**Impact is OSC 52.** On a shared Vikunja instance, a project shared onto the reader's
account arrives through `GET /projects` into their store. `\x1b]52;c;<base64>\x07` then
writes the sender's chosen text into the reader's clipboard on any terminal that honours
clipboard writes — the Omarchy stack included — ready for their next paste into a shell. A
newline in a title forges a whole line of output that reads as tui-do's own, which is how
`Sent.` gets spoofed. **The `CSI 21 t` title-report-echo escalation was investigated and
dropped**: it is off by default in xterm and unimplemented in most modern emulators.

**A second candidate was raised and disproved.** Server error messages reaching the
`println!`s at `:586` and `:918` — `ApiError`'s `Display` does interpolate the server's
`message` verbatim (`tui-do-api/src/error.rs:59`), and the 200-character truncation in
`ErrorBody::parse` genuinely applies only to the non-JSON branch. But that text never gets
there. `Sync::push_with` absorbs every server failure into its report: `deliver` returns
`Result<Result<(), ApiError>>`, the inner error is consumed by the `is_already_done` /
`is_permanent` / defer arms, and every `?` in that function is on a store call. The `Err`
surfacing at those two lines can only be `CoreError::Store` or `CoreError::Encoding` —
local, not server text. `SyncEvent::Rejected`'s message only ever reaches the TUI, where
ratatui filters it.

**Fixed 2026-09-06**, test-first. Two pure helpers in `runtime/mod.rs`: `printable` replaces
every control character with U+FFFD, and `project_label` names the project through it. Both
print sites route through `project_label`, and `longer_project` returns a printable title,
so the suggestion is covered at its source rather than at its call site.

**`\n` and `\t` go too**, unlike the generic form of this filter. Every caller interpolates
into the middle of a sentence where neither is legitimate, and a newline is what forges the
extra line of output. `a_suggested_project_title_cannot_carry_an_escape_sequence` failed
against the tree before the change with the raw ESC in its message;
`a_title_keeps_everything_that_is_not_a_control_character` pins the other side, because
mangling `Café ☕ — 日本語` would be its own bug — the filter is C0, DEL and C1, not
"anything unusual".

### ~~DEP-1~~ — FIXED — the only live advisory was against a dependency nothing used

`RUSTSEC-2024-0395`: `chrono-english` is unmaintained. It was the sole failing job in CI and
the last thing between the workspace and a green `cargo-deny`.

**The fix was deletion, not migration.** The 2026-09-05 audit recommended moving to the
maintained fork `interim`, which would have added a dependency to replace one that was never
called. `chrono-english` appeared in exactly two places — the workspace manifest and
`tui-do-core`'s — and in no line of Rust anywhere: no `chrono_english`, no
`parse_date_string`, no `Dialect`.

It is a leftover from the design this project set out to replace. `quickadd/dates.rs` says
so in its own opening comment: cria "hands `tomorrow about the invoice` to a natural-language
date parser and takes whatever comes back", where tui-do matches phrases against a known
vocabulary. The custom parser was written, and the crate it displaced stayed in the manifest.

**Removed 2026-09-05.** `chrono-english` and its own dependency `scanlex` leave the lockfile,
703 tests pass unchanged, clippy is clean. No behaviour changed, so **B1–B9 did not need
re-driving** — which they would have, and against a live server, had this actually been a
parser swap.

**The lesson for the next advisory:** ask whether the crate is *used* before deciding how to
replace it. The advisory was real, the severity assessment was right, and the recommended
remedy would have left the tree larger than deleting four lines did.

### ~~BUG-19~~ — FIXED — Critical — a retried task create makes a second task

**Found by driving `md/MANUAL-CHECKS2.md` H2 on 2026-09-06**, the reconnect check that does
*not* change the URL — and it was nearly passed. The two tasks looked right until the last
two rows were compared: same title, one carrying the priority and label, one carrying
nothing.

Dev ids **3915** and **3916**, `Whiskey (used to taste good!)`, created six seconds apart.

**The sequence**, which is an ordinary reconnect and not a contrived one:

1. `docker pause` on the dev container. `a` creates a task; the create queues against a
   provisional id.
2. The push fires and hangs inside the frozen container. The client times out — a transport
   error, correctly **not** permanent — so the entry is deferred with `attempts = 1`.
3. Priority and a label are set. Both queue *behind* the create, blocked by subject.
4. `docker unpause`. The server thaws and **finishes the request it was holding** → task
   **3915**, whose response nobody is listening for any more.
5. `R` retries the create → task **3916**. The store adopts 3916, so the priority and the
   label replay onto it, landing inside the same second — which is why `created == updated`
   on 3916 and why only it carries them.
6. **3915 is an orphan**: on the server, belonging to nobody, invisible locally until the
   next full pull drags it back.

**Root cause — `sync/mod.rs:631`.** `Mutation::CreateTask` called `create_task`
unconditionally. No `is_failing()` gate, no read-before-write, no reconcile of any kind —
where `Mutation::CreateLabel`, forty lines below, has all three and twenty lines of comment
about this exact hazard. **The protection was built for labels and never extended to
tasks**, and the entry here *was* failing, so the label-shaped guard would have caught it.

**This is not BUG-3, and BUG-3's write-up is why it survived.** That entry said the reconcile
was "gated on `is_failing()`, which is false at zero attempts, [so] it is skipped" — which
describes a guard that does not exist on the task path. The 2026-09-01 handoff caught the
error ("`CreateTask` had **no** replay guard at all") and the correction never reached the
code. BUG-3's fix closed the *quit* path by never producing the replay; a lost response and
a legitimate retry are a different trigger and were left undefended.

**Fixed 2026-09-06**, test-first, by giving the task path the label path's shape:
`Client::tasks_named` plus `Sync::create_or_adopt`. Three things narrow what may be adopted,
and the third is the one the label path does not need:

- **byte-exact title**, not the case fold `labels_named` uses — a retry re-sends identical
  bytes, and folding would only widen this to titles somebody else wrote;
- **the same project**;
- **the local store has never heard of it.** Our own lost create is by construction a task
  this box has no row for, because it still holds the provisional id. Anything the store can
  already name is older than this attempt. Without this, a todo list holding "water the
  plants" from last month would have the new one silently merged into it, taking the
  priority and labels queued behind the create with it.

A store failure means that third check cannot be made, so nothing is adopted and the create
proceeds: a duplicate is visible and deletable, a wrong adoption is neither.

Three tests. `a_retried_task_create_adopts_the_one_the_lost_response_made` failed before the
change by going straight to `PUT`; `..._whose_read_finds_nothing_still_creates_it` stops the
read swallowing a real create; and `..._does_not_adopt_a_task_the_store_already_knows` was
**verified non-vacuous** — removing only the store check fails it with *"the new task was
swallowed by the one that was already there"* while the other two still pass.

**Still open, unchanged from BUG-3:** SIGKILL. Nothing runs on SIGKILL and the reconcile only
arms once an attempt has been recorded, so a create killed mid-flight can still be re-sent on
the next launch. Closing that needs the outbox to record "handed to the server" durably.

---

### ~~BUG-21~~ — FIXED — the status line's queued count is stale for the whole of a long drain

`crates/tui-do-ui/src/update.rs:295` (`SyncEvent::Pushed`) and
`crates/tui-do-core/src/sync/mod.rs:440-530` (the drain loop).

`model.status.queued` is refreshed from exactly two places: `Effect::LoadPending`, which
`apply` emits on every edit, and `SyncEvent::Pushed`/`Finished`, which fire when a push
pass **ends**. Inside the drain loop the only `emit` is `SyncEvent::Rejected` — **a
successfully pushed entry produces no event at all.** So nothing reports progress while a
pass is running.

**Measured 2026-09-13** during the drain torture test: the count climbed to **1781** as
the key was held (each press emitting `LoadPending`), then sat frozen at 1781 for the
entire 268-second drain while the real depth fell to zero. The user reported the queue as
"not draining"; it was draining perfectly at 6.3 entries/s.

**Why it has never been seen:** `Pushed`'s own comment says *"a push can be the whole
pass, so this is where sending ends"*, which is true and harmless when a pass is a handful
of entries and completes in well under a second. The design assumes a short pass. At 1,781
entries the assumption breaks and the interface lies for five minutes.

**Severity: cosmetic, but badly so.** No data is at risk. What is at risk is the user's
judgement — a frozen counter during a long operation reads as a hang, and the honest
response to a hang is to kill the process, which is the one thing that would actually
cost work.

**The fix is a progress event.** The drain loop already has the entry count in hand each
iteration; emitting a `SyncEvent::Progress { remaining }` (or simply reusing
`LoadPending`) every N entries would close it. N should not be 1 — that is 1,781 extra
messages through the event loop for no benefit.

**Fixed 2026-11-08**, test-first. The drain emits `SyncEvent::Sending { remaining }` — its
own variant, because `Progress` counts rows a pull has stored, which go up — at most once
per `sync::PROGRESS_EVERY` (250 ms), timed from the start of the pass, so the one-entry
push after an edit emits nothing extra. Reusing `LoadPending` was rejected: it would put a
store read on the runtime for every tick, when the drain already holds the count. The
interface sets `queued` from it, clamps `failing` to fit inside it, and shows
`sending, 1203 queued`; `Pushed` still reloads the true figures from the store at the end.
`a_long_drain_reports_what_is_left_as_it_goes` failed before the emit with no events at
all; `a_fast_drain_is_throttled_to_far_fewer_events_than_entries` pins the throttle.

---

### ~~BUG-22~~ — FIXED — a reload racing a write re-shows an already-queued task, so auto-repeat queues it twice

`crates/tui-do-ui/src/update.rs:2296` (`apply_locally`), and the runtime's spawned
`Effect::Apply`/reload pair.

`apply_locally` removes a task from the visible list **synchronously** when it is marked
done and the view hides done tasks, precisely so the cursor advances rather than jumping
to the top. That works. What does not hold is the assumption that the row stays gone: a
reload issued by an *earlier* task's write can read the store **before this task's write
has committed**, and its answer still carries this task as `done = 0`. The row reappears
under the cursor, and a held key presses it again.

**Measured 2026-09-13**, holding `d` over 1,767 tasks:

| | |
|---|---|
| distinct task ids written | 1,767 |
| `POST /tasks/{id}` requests | **1,784** |
| tasks written twice | **17 (0.96 %)** |
| where | clustered in ids **2082–2118** — one burst, not scattered |

The clustering is the tell: this is not a steady background rate but a single window in
which one reload overtook a run of writes.

**It was harmless here, and that was luck.** Both entries carried `done = true`, so the
second write was idempotent and the end state is exactly correct — 1,767 changed, server
reads 0 open / 1,831 done. But `d` is `Action::ToggleDone`, and the mutation is built from
whatever `selected_task()` says *at press time*. Had the reload arrived after the write
instead of before it, the second press would have read `done = true` and queued
`done = false`, **silently un-doing the user's work on 17 tasks** with nothing in the
interface to show it.

**Related to BUG-2 but not the same defect.** BUG-2 is two writes to one task taking their
`outbox.id`s out of order. This is one task being legitimately pressed twice because the
interface showed it as unedited. Fixing BUG-2's spawn ordering does not fix this; what
fixes this is either a reload that cannot regress a locally-applied edit, or a per-task
guard that suppresses a duplicate mutation while one is already queued for the same
subject and field.

**`CLAUDE.md` already knows this race exists** — the `tui-do-smoke` note says the harness
defers a push until the reload it races has landed, and that getting the order wrong "is
not cosmetic". This is that race, reached from the UI side, with a consequence nobody had
named.

**Fixed 2026-11-08** by the first road: a load can no longer regress an edit the model has
drawn. Each `Effect::Apply` carries a `WriteSeq`, and the runtime answers `Msg::Written` or
`Msg::WriteFailed` naming it once `store.queue` returns. The model keeps every drawn edit in
`Model::unconfirmed` (`tui_do_ui::Overlay`) and lays them back over each task load in the
order they were made, through the same `overlay::land` that `apply_locally` uses. An edit is
forgotten once a load issued *after* its acknowledgement answers — the `QueryId` was already
a load generation — because that load read a store which held it; a failed write is
forgotten at once. The replay is idempotent: a create is recognised by id, or before its id
is known by a provisional row with its title and project; a create the current query would
not return (`Query::admits`, the store's filter applied to one task) is not put back at all,
so a quick-add into another project is drawn as it is made and gone on the first load, as
before; an update replaces only a row the load returned; and only the newest update to a
task is laid on, so `d` then `u` does not lose the row.

**There is no cap on the overlay, by decision.** An entry leaves when its write fails or when
a load issued after its acknowledgement answers, and the runtime sends that reload
immediately. Only repeatedly failing task loads keep entries alive, and then the list is
already frozen under a `StoreFailed` banner and the cost is one mutation per edit made in
that time. Dropping an unacknowledged entry early brings this bug back for that task, so a
cap would trade a small, user-sized amount of memory for a correctness bug.

Serialising the writes in the runtime was ruled out: it orders the writes, but a reload can
still be issued between two keypresses and overtake the second. Ten tests in
`crates/tui-do-ui/tests/update.rs`: four fail with the replay switched off, and the create,
undo and filtered-create cases each fail with their own guard removed.
`crates/tui-do-smoke/tests/held_done.rs` drives it end to end with `Harness::hold_writes`
and counts one `POST` per task; with the replay off it fails with
`the reload put ["second"] back on screen`.

---

### ~~BUG-23~~ — FIXED — a sustained stream of local writes starves the push, and `flush_on_exit`'s grace reports "still sending" when nothing is

`crates/tui-do-core/src/store/mod.rs` (the `Arc<Mutex<Connection>>`),
`crates/tui-do-core/src/sync/mod.rs:459` (the drain loop's `pending()` re-read), and
`crates/tui-do/src/runtime/mod.rs:520` (`flush_on_exit`).

**Measured 2026-09-13**, holding `d` on `x1-omarchy` against dev. The seven entries that
reached the server before the user quit are spaced like this:

```
23:15:20.216  task 2040
23:15:20.456  task 2045      +0.2s
23:15:23.320  task 2065      +2.9s
23:15:38.280  task 2075     +15.0s   <- key held across this whole window
23:15:38.394  task 2076      +0.1s
23:15:38.501  task 2079      +0.1s
23:15:38.629  task 2082      +0.1s
```

**Fifteen seconds with no requests at all while the key was down, then four in 350 ms
after release.** The push runs at roughly **7 % of its unloaded rate** under auto-repeat
(0.39/s against ~9/s).

The same thing is visible in the full drain run and was missed there: ~1,776 presses over
a 74-second hold produced a peak outbox depth of 1,781, so **nothing meaningful drained
while the key was held**. The 6.3 entries/s measured in that run is entirely post-release.

**The likely mechanism is the one BUG-2 already names.** The store is an
`Arc<Mutex<Connection>>`, and `std::sync::Mutex` offers no fairness guarantee. A
continuous stream of write acquisitions — one per keypress, ~24/s under auto-repeat — can
lock the push's `pending()` read out indefinitely. This is the same unfairness BUG-2
exploits to reorder two writes, producing a different and larger symptom.

**The consequence at exit.** `flush_on_exit` gives an in-flight push a five-second grace
(`FLUSH_TICK * FLUSH_DOTS`) and then prints *"Still sending; leaving the rest queued for
next time."* With 353 entries queued, needing ~56 s at the measured rate, that grace can
only ever expire. Worse, **the grace window was itself idle — zero requests in five
seconds** — so the message describes a push that was not sending.

**No data is at risk and the conservative behaviour is right.** The 353 entries survived
the exit and drained on the next launch as 353 POSTs for 353 distinct ids, zero
duplicates, server and store agreeing exactly. Re-pushing instead would risk a duplicate
task, which is the worse failure. **This is a throughput and honesty bug, not a
correctness one.**

**One part is deliberately left unexplained rather than guessed at.** By the time the
grace was running the key had been released, so UI contention does not account for the
idle five seconds. The last line in the process's life is the POST at
`23:15:38.628919`; nothing follows. What the push was blocked on is not established.

**How to test it.** Do not sample the race. Drive the store directly: issue writes in a
tight loop from one task while a second task calls `pending()` in a loop, and assert the
reader's completions per second stays above some floor. It fails today. A fair lock, or a
dedicated reader path that does not contend with the writer, makes it deterministic.

**Fixed 2026-11-08, and the diagnosis above was wrong about the cause.** A probe against a
file-backed store — 3,877 tasks, outbox depths 0, 353 and 1,781, on a heavily loaded box —
measured each read the loop makes:

| op | depth 0 | 353 | 1,781 |
|---|---|---|---|
| `Store::pending(None)`, which the drain re-read before **every** entry | 0.16 ms | 6.7 ms | 23.7 ms |
| `Store::tasks(done = false)`, the reload issued after **every** keypress | 530 ms | 330 ms | 190 ms |
| `project_task_counts` | 4.6 | 1.3 | 1.5 |
| `queue_health` | 0.1 | 0.2 | 2.6 |

and, with a 24/s keypress loop for 5 s against a task looping `pending()`: **33.6 reads/s
with writes alone, 1.2 reads/s with each press's reload set.** So it is **saturation, not
mutex fairness**: one full-list reload per press is more lock time than a second holds, and
the push barely gets a turn. The mutex was left alone.

**The idle grace is probably the backlog, and that is inferred rather than observed on the
original run.** The probe, re-run with spawned reloads, had **182** still queued on the lock
when the key came up, and they took **18.8 s** to clear — so the push's reads at quit waited
behind seconds of reloads that had already been asked for. That fits a five-second grace
with no requests in it; the original process's lock was never inspected.

**What is fixed, 2026-11-08:** the drain's quadratic re-read, the backlog of reloads left
on the lock when the key comes up, and the quit message. **What is not:** the push while a
key is *held*, which is filed as **BUG-28** below. Three changes:

- **Reloads are coalesced** (`runtime/coalesce.rs`). Each of the five reads `Msg::Reload`
  asks for runs at most once at a time, with the newest request waiting behind it; anything
  asked for while one waits replaces it. A running read answers under its own query id, and
  only the one that starts later carries a newer one — which BUG-22's overlay depends on,
  because it trusts a load for a write only if the load's id is newer than the id in force
  when the write landed. Reloads queued at key-up: **182 → 3**, cleared in 0.45 s.
- **The drain no longer re-reads every payload.** It keeps the queue's shape — id, subject,
  backoff, from `Store::queued_after` — asks only for ids newer than the last it saw, and
  parses a payload when it is about to send it (`Store::entry`), or when a blocked label
  makes the scan ask `references` (`Store::mutations`). A settle or a rejection marks what
  it holds stale and the next look re-reads the shape, so `retarget`/`retarget_label`
  rewrites are always read after they land. Against an instant mock, 1,781 queued entries:
  **107 → 2,482 entries/s, 1,586,871 → 1,781 payload parses.**
- **Quitting says which it gave up on**: "Still sending" when a request is on the wire,
  "Waiting to send" when the push is between requests.

**What this left** was the starvation the title names, while the key is held: one
coalesced task-list read is always running, and the push still got about 1.4 sends a
second. That was filed as BUG-28 and is **fixed there, 2026-11-08, against the ~30
sends/s threshold decided when BUG-28 was filed**: the read is now four statements rather
than ~5,800 and holds the lock for 25 ms rather than 141 ms. **A held key still costs the
push most of its throughput**, now 97-182/s against 624/s idle with 3,000 queued, which is
about 15-30 % of the rate with no reloads. Under the threshold, not gone.

Tests: `a_drain_parses_each_payload_once_however_deep_the_queue` asserts 60 parses for 60
entries (the old drain made 1,830); `an_entry_queued_mid_drain_goes_out_in_the_same_pass`
holds the first request in the mock, queues an entry, and asserts all three go out in one
pass; `requests_made_during_a_read_become_one_read_with_the_newest` holds a read on a
`Notify`, issues fifty more, and asserts exactly two reads ran, the first under its own id
and the second under the newest; `a_read_that_panics_does_not_leave_its_kind_running`
pins the gate's reset. The gates belong to one runtime, on its `LoopTx`.

---

### ~~BUG-24~~ — FIXED — a decimal number in prose is silently eaten as a date, and sets a due date nobody asked for

`crates/tui-do-core/src/quickadd/dates.rs`, reached from `tui-do add` and from `a` in the
interface.

Quick-add accepts `D.M` as a date — `27.8` is 27 August, which is an ordinary European
form and is right to support. What is wrong is that **nothing distinguishes a date from a
decimal number in a sentence**, so any `N.M` where `M` parses as a month is removed from
the title and turned into a due date, with no report of either.

**Measured 2026-09-14 against dev**, four strings through `tui-do add --offline`:

| typed | title stored | due date set |
|---|---|---|
| `llvm 1.6 GB and rust 432 MB` | `llvm GB and rust 432 MB` | **2027-06-01** |
| `costs 2.5 hours of work` | `costs hours of work` | **2027-05-02** |
| `ratio was 16.9 percent` | `ratio was percent` | **2026-09-16** |
| `budget is 3.50 for this` | unchanged | none — `50` is not a month |

Two separate harms, and the second is the worse one. **The title loses characters the user
typed** — "1.6 GB" becomes "GB" — and **a due date appears that was never asked for**,
nearly two years out in the first two rows, because a date that has passed rolls forward to
next year.

**Both are silent.** `tui-do add` prints `Added "<title>" to Inbox` and then `Sent.`, and
says nothing about having parsed a date at all. The user's only clue is that the echoed
title is not what they typed, which is exactly the thing a person skims past. The
2026-09-13 handoff already recorded the near-miss version of this — *"`tui-do add` prints
the parsed title, which told us the date parsed, and said nothing about what it parsed
to"* — and this is a step worse: here it does not even say that a date was parsed.

**Found by accident**, trying to put a test plan containing "llvm 1.6 GB" into a task, which
is how BUG-20 was found too. Both are quick-add date bugs found by using real prose rather
than test fixtures, which says something about the fixtures.

**How to fix it is a decision, not a mechanical change**, and it should not be taken here:

1. **Require a word boundary that a decimal does not have.** `27.8` alone is a date;
   `1.6 GB` is not, because a unit follows. Cheap, and it is a heuristic that will be wrong
   sometimes in both directions.
2. **Only treat `D.M` as a date where a date is expected** — after `due`, `start`, or at the
   end of the line. This is the narrowest rule and probably the right one; it keeps the
   European form working where someone is deliberately writing a date.
3. **Drop the `D.M` form.** `27/08/26`, `27aug26` and `2026-08-27` all still work. Simplest,
   and it removes a form somebody may be relying on.

**Regardless of which, report what was parsed.** `Added "…" to Inbox` should say
`due 1 June 2027` when it set one. That is a one-line change, it is worth doing on its own,
and it would have made this bug self-reporting rather than something found two years of
due-date later.

**How to test it.** Table-driven over the four strings above, asserting both halves — the
title is unchanged and no due date is set — because a fix that stops setting the date while
still eating the text would pass a weaker test.

**Fixed 2026-11-08. Decided by the user: keyword-only** — option 2 without the
"end of the line" half. **It was wider than the four strings above.** Measured against
the code before the fix, *any* bare pair or triple of numbers joined by `.`, `/` or `-` was
taken, anywhere in the line — fractions, ranges and version numbers as well as decimals:

| typed | title kept | due set |
|---|---|---|
| `llvm 1.6 GB` | `llvm GB` | 2027-06-01 |
| `costs 2.5 hours` | `costs hours` | 2027-05-02 |
| `add 1/2 cup sugar` | `add cup sugar` | 2027-02-01 |
| `takes 3-5 days` | `takes days` | 2027-05-03 |
| `score 10-12` | `score` | 2026-12-10 |
| `room 4.12` | `room` | 2026-12-04 |
| `ratio 16.9` | `ratio` | 2027-09-16 |
| `upgrade to 2.6.10` | `upgrade to` | 2010-06-02, in the past |
| `bump to 1.2.3` | `bump to` | 2003-02-01 |

The rule now: **a date written in digits alone, with no four-digit year** (`27.8`, `27/08`,
`27-8`, `1.2.3`, `27.08.26`), is a date only after `due`, `start`, `starts`, `starting` or
`start:`. Anywhere else it stays in the title. So does a dotted one that leads with a
four-digit year (`2026.1.5`), which is a version number's shape — decided in review, since
an ISO date uses dashes. Any other four-digit year (`2026-08-27`, `27/08/2026`,
`27.8.2026`), a month name (`27aug`, `aug 27`, `27 aug 2026`) and words (`tomorrow`,
`in 3 days`) are unambiguous and still work anywhere. The spaced all-digit form (`1 2 3`)
falls under the same rule. The keyword is decisive in the other direction too: `due 2.5
hours` is due 2 May, title `hours`. `dates::Keyword` carries the decision from `find` down to
`literal_date` and the spaced three-part form. A field that holds nothing but a date — the
edit form's Due, the `d` prompt — goes through the new `quickadd::parse_due`, which treats
the keyword as given, so `27.8` typed there still works. The interface's live highlighting
reads `Parsed.tokens` from the same `parse`, so it cannot disagree with what is stored.

**`tui-do add` now names what it parsed**: `Added "call mom" to Inbox, due Fri 27 Aug 2027`,
with `, starts …` the same way and `at HH:MM` only when the time is not the field's default
(`DateField::default_time`), read in the clock's own `Zone` — the one the parser resolved
in — so a date across a daylight-saving change is echoed on its own day, with no stray
` at 23:00` (`runtime::dates_suffix`). Tests: `a_number_in_prose_is_not_a_date` asserts
title unchanged, no due, no start and no token over every row above plus the original four;
it failed on the old code. `a_bare_numeric_date_after_a_keyword_still_parses`,
`an_unambiguous_date_needs_no_keyword`, `a_due_field_reads_a_bare_numeric_date`,
`the_add_line_says_which_dates_were_set` and
`a_date_across_daylight_saving_is_echoed_on_its_own_day` cover the rest.

### ~~BUG-25~~ — FIXED — starting with stdin not a terminal hangs forever, with the terminal held in raw mode

`crates/tui-do/src/runtime/terminal.rs` (`TerminalGuard::take`) and
`crates/tui-do/src/runtime/mod.rs` (`spawn_input`).

**Nothing checks that stdin is a terminal before the interface starts.** Grepping the whole
of `crates/tui-do/src` for `is_terminal`, `IsTerminal` and `isatty` finds *nothing* outside
the new `login.rs`. So `tui-do < /dev/null`, `tui-do < file`, `echo x | tui-do`, or tui-do
launched from a script or unit file all reach `TerminalGuard::take`, which succeeds —
raw mode and the alternate screen only need **stdout** — and the interface comes up against
an stdin that can never deliver a keystroke.

**There is then no way out from that terminal.** Raw mode clears `ISIG`, so Ctrl-C, Ctrl-\
and Ctrl-Z are delivered as bytes rather than signals — and the process is not reading bytes
from the keyboard anyway, because its stdin is elsewhere. The user has to open a second
terminal and kill the process, and is then left with a terminal still in raw mode on the
alternate screen unless they know to run `reset`.

**Why it never ends on its own.** `spawn_input`'s thread answers a `poll`/`read` error with
a bare `return` — the thread exits and the sender it held is dropped, but `tx` is also held
by the tick thread and by `run`, so the channel never closes. The event loop's
`while let Some(msg) = rx.recv().await` goes on receiving ticks forever, redrawing a screen
nobody can interact with.

**Found on `sw-mba`, 2026-09-14**, from a diagnostic command this project's own session
handed over — `tui-do < /dev/null` — which froze the user's terminal and needed a `pkill`
from a second window. It reproduces anywhere.

**Two defects, and the second is the more general one:**

1. **No TTY check at startup.** The fix is a few lines: if `std::io::stdin().is_terminal()`
   is false, refuse before taking the terminal, with a message saying so. `login.rs` already
   does exactly this check for the opposite reason — it *supports* a non-TTY stdin
   deliberately — so the idiom is already in the tree.
2. **The input thread dies silently on any error.** `Err(_) => return` discards the error
   and tells nobody. A transient read failure therefore ends input **permanently** while the
   interface carries on drawing, which presents to the user as "my keyboard stopped working"
   with no message and no log line. It should at minimum send a `Msg` that toasts, and
   should arguably end the session — an interface that cannot be typed at is not one the
   user can quit.

**How to test it.** The TTY check is a unit test on the predicate rather than on the
runtime: the runtime's own wiring is what the manual checks cover. Drive the real thing once
by hand, from a second terminal, and confirm the process exits on its own rather than
needing a kill.

**Worth knowing about the Homebrew formula.** Its `test do` block runs
`shell_output("#{bin}/tui-do 2>&1", 1)` and asserts the output mentions `config.yaml`. That
passes today only because the test box has no config; on a box that *has* one, `brew test`
would start the interface under a non-TTY stdin and hit this. The formula's test is resting
on an assumption it does not state.

**Fixed 2026-11-08, as two commits.** `start` in `main.rs` now refuses to build the runtime
unless stdin *and* stdout are terminals, and says which is not, pointing at `tui-do add`. It
runs after the config loads, so a first run with no config still gets the `config.yaml`
advice whatever it is attached to, and before the store, the panic hook or raw mode, so a
refusal leaves nothing behind. A poll or read error in the input thread now ends the session
through BUG-7's exit: the fatal channel carries a `Fatal` enum, `InputLost` beside
`Panicked`, and `run` still drops the guard and flushes. The Homebrew test needs no change:
with no config it fails exactly as before, and on a box with one it now gets a clean refusal
and exit code 1 instead of a hang.

Tests, each checked to fail before the fix:
`the_interface_starts_only_with_a_terminal_at_both_ends` (the four combinations),
`an_input_error_ends_the_loop_through_the_normal_exit` (the loop timed out), and
`tests/no_terminal.rs`, which runs the built binary with stdin on `/dev/null` and a scratch
config and store. Where the test runner has no controlling terminal, the unfixed binary
cannot hang -- raw mode fails outright -- so that test failed on the message instead; under `script`'s pty the
unfixed binary hung until `timeout` killed it after 5s, and the fixed one exits 1 at once.
`read_input` takes its event source as a closure so the error path can be reached without
breaking the test runner's terminal.

### ~~BUG-26~~ — FIXED — text input moves and deletes per `char`, so a cursor can land inside a glyph

Found 2026-11-08 by the BUG-9 sweep, which fixed display and left input alone on purpose.
The edit field counts its cursor in `char`s: `modal.rs:35` starts it at
`value.chars().count()`, and `modal.rs:132,137` (`len`, `byte_offset`) move and delete one
`char` at a time. So Backspace after a flag removes half of it and leaves a lone regional
indicator, and Left/Right step into a ZWJ sequence. The caret is drawn from the same count
(`view.rs:1210,1331`), and the edit box's own wrap in `rows.rs` `edit_layout` breaks and maps
caret offsets per `char`, so it can split a glyph across lines exactly as `wrap` did. The
picker caret (`view.rs:954`) uses `chars().count()` where it wants display width, so it sits
in the wrong column after wide or combining input.

Not data loss in the common case — the stored title is whatever the field holds — but a
deleted half-flag *is* stored. The fix is the same as BUG-9's: step by
`grapheme_indices`, measure with `UnicodeWidthStr`. `help_column_width` (`view.rs:792`) also
counts `chars()` rather than width; harmless while the help text is ASCII.

**How to test it.** Pure `Input` tests: a field holding `a🇬🇧b`, Backspace from the end twice,
must leave `a`; Left from the end twice must put the cursor before the flag, never inside.

**Fixed.** `TextInput`'s cursor is now a byte offset that always sits on a grapheme
boundary. Backspace, Delete, Left and Right step one grapheme through `grapheme_indices`,
and the caret column is `TextInput::caret_column`, the display width of the text before
the cursor. `edit_layout` wraps per grapheme, takes the same byte offset, and no longer
pushes a blank row ahead of a glyph wider than the box. Review found the boundary
did not hold after a merging insert: a base typed in front of a combining mark, or a
regional indicator in front of a flag, joins what follows and left the cursor inside the
cluster, where `edit_layout` dropped the caret to (0,0). An insert now snaps forward to
the end of the cluster it lands in.

Fixing it found two more sites than the entry named. `place_cursor` (the search, date
and quick-add prompts, and the fuzzy picker) used the char count directly as a *column*, so
its caret was wrong after any wide character, not only after a split glyph. And the field
behind `view.rs:954` is the priority field, not the fuzzy picker: its caret now uses display
width, and its Backspace was `typed.pop()`, one `char` — unreachable in practice, since only digits get in, but it now
takes a grapheme like every other field. The fuzzy picker's query is a `TextInput`, so it
was fixed with the field. `help_column_width` measures display width now too. Eight new
tests (Backspace and Left over a flag, ZWJ family, combining mark, `日本` caret column,
picker rub-out, flag wrap, caret mapping); all eight failed on the old code.

### ~~BUG-27~~ — FIXED — an undo can queue a label change naming a provisional id no server issued

**Fixed.** The diagnosis below held step for step: the five UI sequences it suggested failed before the
fix. A rejection of a provisional label now runs `update::forget_label`, which drops from
both stacks every entry that *sends* the id (`Mutation::wire_label`, the same test
`sync::references` now asks) and strips it from every task an entry *carries*
(`Mutation::strip_label`), so undoing an unrelated edit or a delete still works. An
`UpdateTask` left changing nothing is dropped. The pool, the rows on screen, an open edit
form (its `before` and its labels field), the label form and the label picker lose it
too, since the reload has not answered yet; review found the edit form's field, where a
save still resolved `next` to `-1`. As a backstop `Store::queue` refuses an attach or
detach naming a provisional label whose `CreateLabel` is gone (`CoreError::Refused`,
shown as a store toast). **That is a semver break:** `CoreError` gained the variant and
became `#[non_exhaustive]`, so the next `tui-do-core` publish must be `2.0.0` (recorded
in `md/TODO.md`). The server's answer to `label_id: -1` is still **not measured**; the
fix makes the request unreachable rather than handling it.

`crates/tui-do-ui/src/update.rs:148` (`on_rejected`'s undo-stack prune), with
`sync/mod.rs` `is_already_done` and `is_permanent`. Found while fixing BUG-14; diagnosed,
not fixed, and the server's answer is **not measured**.

When a `CreateLabel` is rejected, the UI drops undo and redo entries whose subject is
that label. An attach's inverse is a `DetachLabel` whose subject is the *task*, so it
survives the prune still naming label `-1`. The store no longer writes a phantom row for
it (BUG-14's guard), but the entry is still queued and goes on the wire:

1. Create label `L` (provisional `-1`) and attach it to task `T`. The undo stack holds
   `DetachLabel { T, -1 }`.
2. The create is rejected. The store discards it and the attach (`references`); the UI
   prunes `Subject::Label(-1)` only, so the detach stays on the stack.
3. `u` queues `DetachLabel { T, -1 }` and sends `DELETE /tasks/T/labels/-1`. The redo
   stack now holds `AttachLabel { T, -1 }`.
4. Redo queues that attach and sends `PUT /tasks/T/labels` with `label_id: -1`.

The likely answers are a `404` (code `8002`, "label does not exist") or a `403`. For the
detach in step 3 either one matches an `is_already_done` arm, so it is completed
silently: wrong but harmless, since nothing changes beyond an undo toast for a change that never happened. For the
attach in step 4, neither matches an arm (only `400`/`8001` does), so it is a permanent
rejection, and the discard takes **every queued entry for `T`**, including unrelated
edits. That is the same failure CLAUDE.md records for an attach sent ahead of its create.
Undoing a delete of a task that carried `-1` reaches the same attach: the inverse
`CreateTask` is split into `AttachLabel` entries.

**Suggested test — a UI-level sequence, deterministic.** Feed `update` a `CreateLabel`
plus `AttachLabel`, then a `SyncEvent::Rejected` for `Subject::Label(-1)`, then `Action::Undo` and
`Action::Redo`. Assert that no effect queues a mutation naming a negative label id whose
create is no longer on the stack. A fix is probably to prune by `references` as the sync
engine does, not by subject alone, but that is a decision for whoever takes it.

---

### ~~BUG-28~~ — FIXED — while a key is held, a task-list read is always running and the push gets ~1.4 sends a second

`crates/tui-do-core/src/store/tasks.rs` (`Store::tasks`) and
`crates/tui-do/src/runtime/coalesce.rs`. What BUG-23 left behind, filed 2026-11-08.

**Fixed 2026-11-08 by the first candidate below; see the end of this entry.** BUG-23 coalesced the reloads, so at most one task-list read runs
and at most one waits behind it. Under a held key that is still a read running back to
back for as long as the key is down: every press asks for one, and the one waiting starts
the instant the last one lands. The store is one connection behind a mutex, so the push
gets a turn only between them.

**What one read costs.** `Store::tasks` reads the rows in one query and then, for each
task, its labels, assignees and reminders in three more (`labels_for`, `assignees_for`,
`reminders_for`). The open list is about 1,935 of the 3,877 tasks on dev, so one read is
**about 5,800 queries**, measured at 120-530 ms on a loaded box.

**Measured, 2026-11-08,** with a probe on a file-backed store: 3,877 tasks, 353 entries
queued, 24 presses a second for 5 s, against an instant mock, load average above 30.

| reloads | push, entries sent per second |
|---|---|
| none | **95** |
| one per press, uncoalesced, old drain | 1.6 |
| coalesced, old drain | 4.0 |
| coalesced, new drain (what ships) | **1.4** |

The last three are within that box's noise of each other. Coalescing fixed the backlog —
182 reloads queued at key-up became 3 — and did nothing for the rate while the key is down.

**No data is at risk.** Everything queued drains within seconds of the key coming up, at
the full rate. What is lost is the queue draining *while* someone works through a long run
of edits, and the status line counting up rather than down.

**Two candidate fixes, not yet chosen:**

- **Make the read cheap.** Batch the three child reads into one `IN (...)` query each over
  the ids just read, so a task-list read is four queries rather than ~5,800. This shortens
  every read the interface makes, not just these.
- **Ask for fewer reads under sustained input.** Hold a waiting reload until the push has
  had a turn, or until some minimum time has passed since the last one landed, so reloads
  hold at most a fraction of each second. Cheaper to write, and the list lags the keyboard
  by that much.

**Suggested test, deterministic.** Do not time it. Give the coalescer a read that waits on a
barrier, so a task-list read is "always running" by construction, and keep a request
waiting behind it as a held key does. Queue one outbox entry against a mock that counts
requests, start a push, then release the barrier exactly once per push request. Assert the
push sends its entry while a reload is still waiting — today it can only get the lock
between two reads. For the first fix the store-level version is enough: count the
statements one `Store::tasks` call prepares (a hook like `payload_decodes`, behind
`test-hooks`) and assert it does not grow with the number of tasks.

**Fixed 2026-11-08: the read is cheap now, and that was enough.** `Store::tasks` and
`Store::task` both fill a task's children through `fill_children` in
`crates/tui-do-core/src/store/tasks.rs`. It reads each child table once for every task
just read, `WHERE task_id IN (SELECT value FROM json_each(?1))` with the ids as one JSON
array, so there is one parameter at any count and SQLite's variable limit never comes into
it, then hands the rows out to their tasks in memory. A task-list read is **four
statements**, whatever the number of tasks. Each task's children keep the order the
per-task reads gave: labels by title ignoring case, assignees by username ignoring case,
reminders by instant then period. **The old tie order was planner-dependent:** for titles
or usernames equal ignoring case, the per-task queries named no tie-break, and they came
out in id order only because of how SQLite planned them. The batched queries now break the
tie by `id`, which makes that order explicit. The mutex and the single connection are
unchanged.

**Measured 2026-11-08** with a throwaway probe built the way BUG-23's was: a file-backed
store of 3,877 tasks with up to three labels (of 40), two assignees (of 10) and two
reminders each, 1,939 of them open, and 353 deletes queued against an instant mock. Old and
new were built in release and run in turns, three rounds, on one box, load average 6-14
from other builds:

| | before | after |
|---|---|---|
| statements per open-list read | 5,818 (1 + 3 × 1,939) | **4** |
| `Store::tasks(done = false, limit 10,000)`, median of 10 | 141-156 ms | **25-26 ms** |
| task-list reads completed in the 5 s hold | 32-36 | 121-122 (one per press, near enough) |
| push with 24 presses a second, each with a coalesced reload, 5 s | 12.5-15.1 sends/s (63-77 sent) | **94.9 sends/s — all 475 queued sent** |
| push with no reloads, same load | 94.9 sends/s — all 475 sent | 94.9 sends/s — all 475 sent |

With 353 queued the new code runs out of entries, so 94.9 is a floor, the same floor
the no-reload run hits. With 3,000 queued, so nothing runs out, the new code sent
**97-182 a second with the key held**, against 624 with no reloads at all. The "before"
column is 9-11× better than the 1.4 sends/s this entry was filed with, from a box under
less load. Both columns were measured under the same load, so compare them with each other.

**What "fixed" means here.** This is fixed against the ~30 sends/s threshold decided when
BUG-28 was filed. **A held key still costs the push most of its throughput**, now
97-182/s against 624/s idle, so with a key down the push runs at about 15-30 % of its
unloaded rate. The queue now goes down while the key is held instead of piling up, which
is what the threshold was for. It does not mean reloads no longer cost the push anything.

**The second candidate, a minimum interval between task-list reloads, was not built.**
It was to go in only if the push still got under ~30 sends a second with the key held,
and it gets roughly 100-180. Leaving it out keeps the coalesce gate as BUG-23 wrote it,
and the list keeps up with the keyboard. It is still the lever to reach for if the
remaining 70-85 % ever matters.

Tests, in `store::tasks::tests::batched`:
`a_batched_read_assembles_every_task_as_the_per_task_reads_did` keeps the old per-task
reads as a reference and checks every task, through 18 filter-and-sort pairs and through
`Store::task`, over a store with none, one and many children per task, three labels whose
titles differ only in case, two usernames that differ only in case, and two reminders at one
instant. Giving the label tie-break the opposite direction makes it fail.
`a_task_list_read_runs_one_statement_per_table_however_many_tasks` counts statements with
rusqlite's `trace_v2`, enabled through a `trace` feature on the dev-dependency only, and
expects 4 for 3 tasks and for 400. Put back the per-task loop and it reads 10.

### ~~BUG-29~~ — FIXED — a date mid-sentence is cut out of the title, leaving it unreadable

`crates/tui-do-core/src/quickadd/mod.rs` (`parse`), reached from `tui-do add` and from `a`
in the interface.

**Found by the user in real use, 2026-11-08**, on the freshly installed build. `a`, then:

| typed | title stored | due set |
|---|---|---|
| `I can't wait to goto the Azores on March 10, 2027. Is that the date?` | `I can't wait to goto the Azores on Is that the date?` | 2027-03-10 23:59, correct |

Quick-add removed every recognised date phrase from the title wherever it stood. Here it
stood mid-sentence, so the title kept a dangling `on`, and the sentence's full stop went
with it, because `dates::find` matches whole words and `2027.` is one. It predates BUG-24
and the other fixes of that day: `parse` pushed every date range into `consumed`, and
`words::remove_ranges` cut them all.

**Decided by the user: strip only at the end.** A date is still read and set wherever it
is, and still produces its token. It leaves the title only when nothing meaningful follows
it; otherwise it stays exactly as typed, with its `due` or `start` and its punctuation.
The rule is one helper, `quickadd::ends_the_line`: after the date's last byte there may be
whitespace, ASCII punctuation (and `… – — ’ ” »`), and text inside a range that is being
removed anyway — a `*label`, `+project`, `@user`, valid `!N`, a repeat phrase, or a later
date that itself qualified. A letter or digit anywhere else keeps the date, so `fix it
tomorrow !9` keeps `tomorrow`, since `!9` is not a priority and stays in the title.

- **Punctuation.** What the date's own last word carries goes with it, as before:
  `call mom tomorrow.` becomes `call mom`. Punctuation before the date belongs to the
  text before it and stays: `Is it booked? tomorrow` becomes `Is it booked?`.
- **Two dates.** Judged last to first, so `start monday due friday` at the end loses both
  (each is followed only by the other), and `start monday on the report due friday` keeps
  the first, loses the second, and sets both.
- **Highlighting.** The interface's `a` prompt does not colour spans; it shows a summary
  built from the same `Parsed` (`due Tomorrow`), so a date kept in the title is still named
  there and the user can see it was read.
- Fields that hold only a date (`parse_due`: the edit form's Due, the `d` prompt) do not
  go through this and are unchanged.
- **Emoji count as text.** Only whitespace and the punctuation above may follow, so
  `tomorrow 🎉` keeps the date in the title, as `tomorrow café` does.

**Known limitation, accepted.** Text *before* a stripped date is never touched, so
`see you on March 10, 2027.` becomes `see you on`. Dropping a trailing preposition
automatically would break titles where it is part of the phrase, such as
`turn the heating on tomorrow`, which would become `turn the heating`.

**Tests.** `a_date_mid_sentence_stays_in_the_title` (the user's sentence, `tomorrow buy
milk`, `meet on aug 27 at the cafe`, `Call Bob due tomorrow about the invoice`) and
`two_dates_are_each_judged_by_what_follows_them` failed on the old code;
`a_date_at_the_end_still_comes_out` failed on its `!9`, `café` and `🎉` rows and passed
the rest, which pin what must not change, including a quoted and a bracketed project
after the date (`+"Home Improvement"`, `+[Home Improvement]`). `the_add_prompt_still_shows_a_date_kept_in_the_title` in
`tui-do-ui/tests/render.rs` guards the summary. Two older tests relied on mid-line
stripping and were changed: `dates_come_out_of_the_title` is now
`a_date_at_the_end_comes_out_of_the_title` with the date moved to the end, and
`the_keyword_is_decisive_even_before_a_decimal` now expects `due 2.5 hours` to keep its
title, with `hours due 2.5` added for the stripped half. Both still assert the date.

### ~~BUG-31~~ — FIXED — SIGTERM or SIGHUP leaves the terminal in raw mode

`crates/tui-do/src/runtime/terminal.rs` (`TerminalGuard`), and every entry point that takes
the terminal: the full interface, and item 12's inline `tui-do add` prompt.

Found 2026-11-08 reviewing item 12 step 2. Nothing in `crates/tui-do/src` installs a signal
handler. The terminal is given back by the guard's `Drop` and by BUG-7's panic hook, and
neither runs when the process is ended by a signal: SIGTERM's default action terminates
without unwinding, and so does SIGHUP. Ctrl-C does not reach this — raw mode turns it into a
keystroke the interface handles — but closing the terminal window, `kill <pid>`, a systemd
stop, or an SSH connection dropping all do.

**What the user sees.** The shell they return to (if the terminal survives, as with `kill`
from another pane or a tmux/tuios session) has no echo, no line editing, and — for the full
interface — the alternate screen still up. The only way out is `reset`. Not data loss: the
store is SQLite in WAL mode and a killed process leaves it consistent, and the outbox is
committed before anything is sent. But the push in flight is cut off exactly as BUG-3 warns,
and `flush_on_exit` never runs, so queued changes wait for the next launch.

**Likely fix, not yet decided.** Handle SIGTERM, SIGHUP and SIGQUIT in the runtime (tokio's
`signal::unix` is already a dependency) by sending the same quit the `q` key does, so the
normal exit path restores the terminal and runs `flush_on_exit` under its grace. A second
signal while exiting should restore the terminal and leave immediately. SIGHUP needs care:
the terminal is gone, so writing escape sequences to it can fail and must not block.

**How to test it.** Spawn the binary under a pty (as BUG-25's manual check did with
`script`), send SIGTERM, and assert the process exits within a bound and the pty's termios
has `ECHO` and `ICANON` restored. The quit-on-signal wiring itself is a unit test on the
runtime's event loop with an injected signal stream.

**Fixed 2026-11-08, as the likely fix described.** `runtime/signals.rs` installs tokio
handlers for the three signals before the terminal is taken and forwards each as a
`Signal` on a channel. In the interface it is a third channel beside BUG-7's `msg` and
`fatal` on `LoopTx`, read first in the event loop, which returns `Exit::Signalled` -- not a
`Msg`, for the reason `Fatal` is not one: `update` has nothing to decide. `run` then does
what it does after `q`: gives the terminal back and runs `flush_on_exit`, so a push in
flight gets its grace and a push that panicked is still not sent twice. The process then
exits with `128 + signal` (143, 129, 131), which is what a shell reports for a process the
signal killed.

- **A signal during the flush** ends the wait and exits at once with its own code: a
  second signal, or the first after `q` (or a panic, or lost input) began the exit.
- **SIGHUP** releases the guard on a thread of its own and waits at most 250 ms for it, so
  a terminal that is gone cannot hold the exit, and the flush writes to a sink rather than
  stdout. Its writes all ignore errors now, because `println!` panics on a failed write.
  The restore is still attempted, since a `kill -HUP` from another pane leaves the terminal
  alive. The in-flight push still gets its grace, silently.
- **The inline `tui-do add` prompt** gets the same handlers on `add`'s runtime and checks
  for a signal before every poll, so it notices one within 100 ms. Nothing is queued at
  that point, so it restores the terminal and exits. `ask_for_task` now takes the
  runtime's handle, which is the one change in `main.rs`.
- **`--edit` installs nothing.** Raw mode is never on around the editor, which owns the
  terminal and shares tui-do's process group, so a hangup reaches it directly. A signal
  there ends tui-do as before, losing only the temporary file's removal.

Once installed, tokio's handlers stay for the life of the process. So when nobody is
listening any more (after the prompt, or after `run` returns), the listener exits the
process with the signal's code, as the default action would have.

**Where a push in flight can still be cut off.** The fix gives a running push its grace
on the first signal, but three paths still end the process mid-request:

1. **A second signal during the flush**, after a signal began the exit.
2. **One signal during the flush after `q`**, a panic or lost input began it. The flush
   is waiting, and the one signal is the user saying "now".
3. **One signal during `tui-do add`'s own push, after its prompt has returned.** The
   prompt's receiver is gone by then, so the listener exits on the spot (`signals.rs`,
   `listen`), and the push `add` is making is cut off with it.

Each is the BUG-3 class: the entry stays queued, and if the request had already reached
the server the next launch sends it again, which for a `CreateTask` makes a second task
(filed as **BUG-33**). None of them is new. Before this fix the signal's default action
cut off every one of these pushes, and on the first signal rather than the second; `kill
-9` still does. The comments on `flush_unless_signalled` and `signals::listen` say the
same.

**Found on the way:** `TerminalGuard::take` and `inline` switched raw mode on before setting
up the backend, and an error there returned with no guard to undo it. The inline prompt
hits this on any terminal that does not answer its cursor query, which is how `script` with
no emulator first showed it. Both now give the terminal back on that error.

Tests, each checked to fail before its fix: `tests/pty.rs` runs the built binary under
`script` with a scratch config and store, waits for raw mode, signals it, and reads
`stty -a` on the same pty afterwards.
`sigterm_ends_the_interface_and_gives_the_terminal_back`,
`sighup_and_sigquit_end_the_interface_with_their_own_codes` and
`sigterm_ends_the_add_prompt_and_gives_the_terminal_back` assert the exit code within 5 s
and `echo` and `icanon` back on; on the old code each exited with the right code and left
`-echo -icanon`. `a_prompt_that_cannot_find_its_cursor_gives_the_terminal_back` failed the
same way before the take fix. Each skips with a notice where there is no `script`. In the
runtime, `a_signal_ends_the_loop_through_the_normal_exit_and_still_flushes` injects a
signal into the event loop and sees the flush report on the queued create, and
`a_second_signal_stops_the_flush_waiting` holds the push on a server that accepts and never
answers and needs the second signal to return inside 2 s (it timed out with the signal arm
disabled). `a_signal_ends_the_prompt_between_keys` covers the prompt, including that it
writes nothing more after SIGHUP.

### ~~BUG-32~~ — FIXED — a single-line field longer than its box cannot be scrolled

Reported by the user in real use, 2026-11-08: pressing `e` on a task whose title is longer
than the field showed the title cut with `…`, and moving the caret right did not scroll.
What lay past the edge could be neither read nor edited where it was.

**No single-line field scrolled.** Two shapes, eight sites, seven of them in
`crates/tui-do-ui/src/view.rs`:

- **Cut and clamped.** `edit_body` drew `rows::truncate(input.value(), width)` and put the
  caret at `input.caret_column().min(width)`, so past the edge the caret sat on the `…`
  and stayed there however far it moved. `label_edit_body` (the label rename form, `C-e`)
  was the same code.
- **Drawn whole, caret dropped.** `input_line` and `place_cursor` drew the whole value and
  placed the caret only if it was left of the area's right edge. On the status line that
  is the search `/`, the due prompt `D` and the quick-add prompt `a`, where `fit` cut the
  value at the right-hand hints and a caret past them vanished. In a box it is the label
  form's query and the fuzzy picker's query, where the value ran into the border. The
  eighth is the interactive `tui-do add` line from item 12 (`runtime/prompt.rs` `render`),
  which arrived while this was being fixed and had the same code.

The priority field (`p`) draws `typed` the old way and was left alone: it only ever holds
one digit. The description is multi-line and already windowed: `edit_layout` keeps the
caret's row among the four it shows, and its column never passes the box.

**The fix.** One pure helper, `rows::input_window(value, cursor, width)`, returns the text
to draw and the caret's column. The whole value is shown when it fits. Otherwise a window
is shown that always holds the caret, with a `…` on each side that hides text, the markers
counted in the width. It goes per grapheme with `UnicodeWidthStr`, so a flag or a ZWJ
sequence is never cut, and a wide glyph that does not fit at the right edge leaves its
column blank rather than half drawn. Below about four columns there is no room for markers
and the caret's glyph together, so the markers go.

**The window is caret-anchored and stateless, by the user's choice, to keep Rule 1.** It
starts at the beginning while the caret fits there, and otherwise ends at the caret, which
sits on the last text column. It is worked out from the cursor alone on every frame. A
stable window, one that holds still while the caret moves back through it, was built
first. It needed the last start remembered, and since the width is known only while
drawing, the view wrote it into a `Cell` in `TextInput`. Review flagged that as a view
changing state, which Rule 1 gives to `update` alone, and the user chose the stateless
window over it. The cost is that walking left from the end moves the text one column at a
time instead of moving the caret. One rule keeps the jitter down: a scrolled window keeps
the cell after the text for the caret, so the first step back from the end does not shift
the text.

All eight sites go through it, the three status-line prompts through one `prompt_line`
helper. The task form and the label rename form use it for the focused field only; an
unfocused one still shows its start, cut with `…`.

**Tests.** Nine table tests in `rows.rs` (`input_window_tests`): a value that fits,
including one exactly as wide as the field; the caret at the end, start and middle of a
120-character value; the caret walked across it, and the step back from the end; typing at
the end; a CJK value at every width from 0 to 12 and every caret position; a flag and a ZWJ
family at the edge, at every width and caret; and widths 0 to 3. Every case asserts the
shown width is within the field, the caret is inside the window on the cell its offset
says, both cuts fall on grapheme boundaries, and the markers match what is hidden. Two
render tests in `tests/render.rs` drive it through `update` and a `TestBackend`: `e` on a
120-character title in a 60-column terminal, End, Home and a full walk right, and a long `/`
query with the caret checked after every key. A third, in `runtime/prompt.rs`, types a
100-character line into the 70-column `tui-do add` prompt and checks End and Home. All
three failed on the old code: the title test and the add test could not see the end of the
line, and the search test lost the caret.

### ~~BUG-33~~ — FIXED 2026-11-10 — a create cut off mid-request is sent again on the next launch, and can make a second task

**The fix, option 1 of the three below.** Schema v6 adds `outbox.sent_at`, and
`Sync::deliver` writes it through `Store::mark_sent` before a `CreateTask` or `CreateLabel`
goes on the wire. `OutboxEntry::may_have_been_sent` is `is_failing() || sent_at.is_some()`,
and both creates' read-before-retry are gated on it. The entry in hand is the copy read
before the mark, so a first attempt still makes no search. The created-window check in
step 2 was not added: the three existing checks are unchanged, and a skewed clock would
only turn an adoption into a duplicate. Step 3 was not needed: every way an entry is
answered deletes its row, and a deferral bumps `attempts`, which arms the read anyway. The
label read is weaker than the task one, which checks the local row: it adopts any exact
title, so a kill before the `PUT` landed can now adopt another box's same-titled label.
That is the trade the `CreateLabel` arm already documents for a connect failure, reached
one more way. **Widened 2026-11-10, from review:** a pull between the lost answer and the
retry stores the server's copy, which the "no local row" check then read as someone
else's, so the paused-server case still duplicated. A known task is now adopted when the
server made it after the entry was queued (less the two-minute skew allowance) and nothing
is queued against it (`Sync::made_after_queueing`). A database at v6 is refused by v1.1.0 and older,
as every migration is.

`crates/tui-do-core/src/sync/mod.rs`: `Sync::create_or_adopt` (~812) and its gate,
`OutboxEntry::is_failing` in `store/outbox.rs` (~496). The `CreateLabel` arm (~889) has the
same gate.

Found 2026-11-08 reviewing the BUG-31 fix. Diagnosis only; nothing here is fixed.

**The mechanism.** Vikunja has no idempotency key, and `PUT /projects/{id}/tasks` answers
`201` and a second task to a body it has already seen. Since BUG-19, a `CreateTask` reads
before it writes: `create_or_adopt` asks `GET /tasks?s=<title>` and adopts an exact match in
the same project that the local store has never heard of. That is the same defence
`CreateLabel` has (CLAUDE.md, "A `CreateLabel` that has already failed reads before it
writes"). **But both are gated on `entry.is_failing()`, which is `attempts > 0`**, and
`attempts` only goes up when a failure is *recorded* (`outbox.rs` ~1135, after the request
has answered or timed out). A process that ends mid-request records nothing. On the next
launch the entry still has `attempts = 0`, looks exactly like a create that was never
tried, skips the read, and creates the task a second time.

The comment on `Sync::pushing` (~323) still says "`CreateTask` has no read-before-retry the
way `CreateLabel` does". That was true before BUG-19 and is stale now. What is missing is
not the read; it is the record that the request may have gone out.

**What reaches it.** Anything that ends the process between the request leaving and its
answer being stored:

- `kill -9`, an OOM kill, or anything else that cannot be caught;
- power loss or a kernel panic mid-push;
- BUG-31's second signal during `flush_on_exit` (or one signal during the flush after `q`),
  which the fix deliberately lets end the process at once;
- a signal during `tui-do add`'s own push after its inline prompt has returned, where the
  listener exits on the spot; and `tui-do add 'text'`, which installs no handler, so any
  SIGTERM or SIGHUP during its push.

The window is one round trip, so the usual cause is a slow or stalled server. BUG-3 and
BUG-19 were both reproduced that way, with dev's container paused. Labels have the same
gap: a `CreateLabel` cut off the same way comes back with `attempts = 0` and makes a second
label.

**The fix space, not yet decided.** Make "may have been sent" a fact the store holds before
the request goes out, not one inferred afterwards from a failure:

1. Before sending a create, mark its entry **sent, unconfirmed** in the same store (a new
   column, or `attempts` bumped before the request instead of after the failure; the
   column is cleaner, because `attempts` also drives the backoff and the status line's
   failing count).
2. Gate `create_or_adopt`, and the `CreateLabel` read, on that mark as well as on
   `is_failing()`. The adoption's three checks already rule out stealing another task:
   exact title, same project, and no local row. A **created window** could be added as a
   fourth, matching only tasks the server created after the mark was set (with the same
   two-minute allowance `LAST_PULL` uses for clock skew), which narrows the case of another
   box creating the same title at the same moment.
3. Clear the mark when the answer is stored.

The cost is one store write per create before every send, and a search request on the
first retry of anything that was cut off. Neither is on the render thread.

**Suggested test, deterministic.** In `tui-do-core`'s sync tests, against wiremock: queue a
`CreateTask`; mount `PUT /projects/1/tasks` with a long delay; start `push` and wait until
`received_requests()` shows the `PUT` (the request has reached the server); then drop the
push future, which is what a kill leaves behind in the store. Mount a second answer, a
`201`, plus `GET /tasks` with `s=<title>` returning the task the first request "created",
and push again. Today the second push sends a second `PUT` and nothing calls the search;
the fix must send no second `PUT` and adopt the found task's id. A second case with no
match on the server must still create, so the gate does not turn into "never retry".

### ~~BUG-34~~ — FIXED 2026-11-09 — `@user` is parsed, promised and never assigned

`crates/tui-do-ui/src/update.rs`: `build_task` (~1237). Found 2026-11-09 by the `tui-do add`
smoke test (1,193 lines against dev).

**Fixed.** `Store::users` returns the users the store has seen with their ids, the model
holds them (`Msg::UsersLoaded(Vec<User>)`), and `quickadd_task` resolves each `@name`
against them, exact case first and then ignoring case, each user once. `build_task` puts
them in the body, which a create honours: measured on dev, a `PUT` with one assignee reads
back with it, a non-member answers `403`/`7003` and an unknown id `404`/`1005`, both now
reported by BUG-35's fix. A name the store has never seen is left off and said, by
`tui-do add`, its dry run and the interface's toast. Re-run against dev: all 75 `@demo` lines
assigned, all 27 `@nobody` lines reported. `tests/add_server.rs` checks the body the binary
sends; it and the interface test fail with the assignees dropped again.

`quickadd` reads `@demo`, takes it out of the title, and `--dry-run` reports it
(`Parsed: title "smoke" · @demo`). Then `build_task` builds the `Task` from the title,
project, priority, dates, labels and repeat, and **never reads `parsed.assignees`**: no code
outside the parser and the echo touches that field, and it has been so since the parser was
added (`a0deffb`). All 137 smoke lines naming a user created a task with no assignees,
including `@demo` assigning the token's own account; `GET /tasks/{id}` and
`/tasks/{id}/assignees` both answer empty. The interface's `a` goes through the same
`build_task`, so it has the same gap.

It is silent in every direction: the word leaves the title, the dry run and the echo name the
assignee, `Sent.` is printed, and the server has nobody.

**The fix needs a user id, not a name.** `Task.assignees` is `Vec<User>` and the server wants
ids. `Store::usernames` knows only the names it has seen as creators and assignees, so an
unknown name must be reported the way an unknown label is ("No user called @nobody — left
off"), not sent. And assignees travel in the task body (CLAUDE.md, "Assignees travel in the
task body"), so a create that carries them needs no extra endpoint, but needs measuring:
whether `PUT /projects/{id}/tasks` honours `assignees` on create is not yet known.

**Suggested test, deterministic.** `quick_add` of `x @alice`, with a store that knows alice
as user 3, must build a task whose `assignees` is `[User { id: 3, .. }]`; with no alice
known, it must build none and report the name. A live test: create with one assignee, read
it back.

### ~~BUG-35~~ — FIXED 2026-11-09 — a create the server rejects is reported as `Sent.`, exit 0

`crates/tui-do/src/runtime/mod.rs`: `add` (~1486), `PushReport::is_complete` in
`tui-do-core/src/sync/mod.rs` (~147). Found by the same smoke test.

**Fixed** both ways the entry proposed. `add` listens to the push's events, and
`push_report` follows this add's own entries through adoption, so an `AttachLabel`
retargeted to the created task's real id is still recognised as this add's. A refused
`CreateTask` of its own exits 1 with the server's message ("the server refused it, so it was
not added: …") instead of `Sent.`. A refused label or attach of its own leaves the task
created and is said, exit 0, because a script that retried on an error would add the task
twice. A refusal of an older queued entry is said and does not fail this add. And
`Parsed::server_refusal` turns down a title over `TITLE_MAX_CHARS` (1,000 characters,
counted as the server counts them) or a repeat over `REPEAT_MAX_SECONDS` before anything is
queued, in `tui-do add`, its `--dry-run` and the interface's `a` alike.
`crates/tui-do/tests/add_server.rs` runs the binary against wiremock, and two of its tests
fail on the old code; `push_report` has a unit test for each of the four cases.

`is_complete` is `deferred == 0`. A rejected entry is not deferred: it is rolled back and
dropped, so a push whose only entry was refused reports complete and `tui-do add` prints
`Added "…" to Inbox` and `Sent.` and exits 0, while the task exists nowhere: the server
refused it and the rollback removed the local row. Fifteen smoke lines did this, with the
server's reasons measured directly:

| line | server's answer |
|---|---|
| a title over 1,000 characters | `412`, code `2002`, "The task title may be at most 1000 characters long." |
| `every 1000 years` (and anything over 10 years) | `400`, code `4029`, "The task repeat interval must be between 0 and 315360000 seconds (10 years)." |

For a script or an agent this is the worst shape: success, and nothing. `--dry-run` says
`Would add` to both, so the dry run cannot catch it either.

**The fix has two halves.** `tui-do add` must count `report.rejected` and say what the server
said, exiting non-zero ("Rejected by the server: …"). And the parser should refuse what the
server is known to refuse, so `--dry-run` catches it before anything is queued: a title over
1,000 characters, and a repeat over 315,360,000 seconds.

**Suggested test, deterministic.** A wiremock `PUT` answering `412` with code `2002`: `add`
must exit non-zero and print the message, and must not print `Sent.`.

### ~~BUG-36~~ — FIXED 2026-12-24 — several processes sending at once make duplicate tasks

Five `tui-do add` at the same moment left 17 to 25 tasks on the server, and only one copy of
each kept its label. The drain reads an entry, sends it and settles it, and `RUNNING` stops a
second drain only inside one process, so each `add` sent the whole queue.

**The fix:** `Store::push_turn` (`store/turn.rs`). `Sync::push_with` takes an exclusive lock
on `tui-do.db.push-lock` before it reads the queue, and waits up to 30 seconds for it. The
drain was written for one pass at a time (`sync/queue.rs`), so claiming entries one by one
would have broken its ordering; this keeps that assumption true instead. The kernel frees the
lock when its holder exits, so a crash needs no expiry. A filesystem that cannot lock sends
without it, as before. An older tui-do running beside a new one takes no lock.

A create can now be sent by a process other than the one that queued it, so its refusal is
kept in `sync_state` (`refused_create`) for `tui-do add` to report. A refused *label* sent by
another process is not reported by the `add` that queued it.

Tests: `two_processes_pushing_one_store_send_a_create_once`,
`five_adds_at_once_make_five_tasks`,
`a_refusal_heard_by_another_process_is_still_an_error`.

### ~~BUG-37~~ — FIXED 2026-12-24 — a new user is told the keys have changed

The notice was owed to any store that had synced, which a new one has by its second launch.
A store that has never synced is now marked as not owed it. Someone who installed 1.2.0 to
1.2.2 fresh and never dismissed the notice still sees it until they do.

### ~~BUG-38~~ — FIXED 2026-12-24 — a failed change can wait out the whole sync interval

A failed entry's backoff starts at five seconds, and nothing looked again when it ended. An
interface opened inside it skipped the entry at startup and left it for the next timer pass,
five minutes by default, unless `r` was pressed. The sync timer now looks every five seconds
for a failed entry that has come due and pushes. The backoff itself is unchanged.

### ~~BUG-39~~ — FIXED 2026-12-24 — the x86-64 release crashes on processors without AVX2

v1.1.0 to v1.2.2 die with "Illegal instruction" on `add` and in the interface. v1.0.2 runs.
Between them GitHub's `ubuntu-latest` moved from 24.04 to 26.04, whose runners install
Ubuntu's `amd64v3` packages, and that GCC compiles C for AVX2 by default. The release job's
log shows `musl-tools_1.2.5-3build1_amd64v3.deb`.

**The fix:** the x86-64 leg builds on `ubuntu-24.04`, and `scripts/check-baseline-cpu.sh`
runs the result on an emulated processor without AVX before it is published. The check fails
v1.2.2 and passes v1.0.2. **Proven by v1.2.3:** its
published download runs on the machine where v1.2.2 stopped with "Illegal instruction".

### ~~BUG-40~~ — FIXED 2026-12-24 — Shift-Tab does nothing in a real terminal

It is bound to "focus the previous pane", but a terminal sends `BackTab` with Shift set and
the key table has it without, so it never matched. The unit tests built the event without
Shift. Found while driving the Due soon view through tmux; v1.2.3 has it too.

## Minor

- ~~**Found driving the key remap on dev, 2026-11-09:** `t`, `U`, `C-r`, `U` in quick
  succession toasted "saved over a change made elsewhere … (done_at)".~~ **Fixed
  2026-11-10.** The cause was as suspected: the server stamps its own `done_at`, so an
  undo's `before` never matched it. `Task::merge_onto` now takes the user's `done_at`
  without reporting a collision on it; a real disagreement shows on `done`. Test:
  `an_undo_of_a_done_is_not_a_collision_on_the_servers_done_at`. **Refined the same day,
  from review:** that let this box's later stamp replace another box's completion time.
  `done_at` now follows `done`, and keeps the server's stamp whenever the server agrees
  about `done` (`two_boxes_marking_a_task_done_keep_the_first_completion_time`).
- **Found by the 2026-11-09 `tui-do add` smoke test**, all confirmed against dev, all six fixed 2026-11-10:
  - ~~An unknown `*label` takes its text out of the title and is then left off, so the words
    are lost: `**bold** _md_` is saved as `_md_`, `*needs review` as `review`. It is warned
    about, but the task is already queued and re-running adds a second one.~~
    **Fixed 2026-11-10** — a label left off is re-read as text (`quickadd::parse_keeping`),
    so its words stay in the title as typed, in `tui-do add`, its dry run and the interface.
    **Widened 2026-11-10, from review:** an unknown `@user` keeps its words too
    (`quickadd::parse_kept`), a line that is only an unknown label is added with it as the
    title instead of "Nothing to add", and `as typed best:` reads the line back with the
    same names kept, so it is no longer dropped whenever one was left off.
  - ~~`*Urgent` attaches `urgent` when both exist: the case-insensitive match takes the first
    and ignores an exact one.~~ **Fixed 2026-11-10** — labels and projects match exactly
    first and ignore case only when nothing does, as `@user` already did.
  - ~~`due 0001-01-01` and `due 9999-12-31` are reported by the dry run and the echo, and the
    server ends up with no due date: the first is Go's zero time, which means unset, and the
    second is year 10000 in UTC once 23:59 local is converted.~~ **Fixed 2026-11-10** —
    `Parsed::server_refusal` refuses a due or start date outside the years 2 to 9999 in UTC,
    so `tui-do add`, its dry run and the interface all refuse it before anything is queued.
    The edit form's Due field and the `d` prompt share the check since 2026-11-10
    (`quickadd::date_refusal`): `d` refuses, and the form keeps the old date and says why.
  - ~~The `Would add`/`Added` lines print the title raw, ESC and BEL included, where the
    `Parsed` line already passes it through `printable`.~~ **Fixed 2026-11-10** — the title,
    the created and unknown label names and the "no project called" error all go through
    `printable` now.
  - ~~A title starting with `--` (`tui-do add -- '--dry-run x'`) gets a best form that is not
    copy-safe: pasted back, it reads as the flag.~~ **Fixed 2026-11-10** — a best form
    starting with `-` is printed after `-- `, in a real add and a dry run.
  - ~~`-d 'text\n'` loses its trailing newline and `--description-file` turns CRLF into LF;
    the help says both are stored exactly as given (the server keeps `\r\n` when sent it).~~
    **Fixed 2026-11-10** — `-d` is checked by `description::check` and kept byte for byte.
    A file keeps both rules, which the design in `md/TODO.md` chose (a file or heredoc
    always ends in a newline); its help now names the CRLF rule too. **Decided 2026-11-10:**
    a file's CRLF stays converted, for files written in Windows editors under WSL.
- **Found by the 2026-11-10 whole-repo review**, not yet fixed:
  - `crates/tui-do-ui/src/markdown.rs` (`redraw_prefixes`, 1.2.2) — the swap of the ASCII
    list and quote prefixes for `•` and `│` cannot tell html2text's prefix from content
    that starts a line with `* ` or `| `: a plain-text table row or a `| grep` line has its
    `|` drawn as `│`, and a wrapped `a * b` can show `• b`. On screen only; the stored text
    is untouched. A fix needs html2text to say which columns it added.
  - `crates/tui-do-ui/src/urls.rs:38-40` — a bare URL inside Markdown emphasis keeps the
    emphasis: `**https://x.com**` opens `https://x.com**`, `_https://x.com_` keeps the
    underscore, and `(see https://x.com/a.)` keeps the full stop because `balance` runs after
    the trailing-punctuation trim. `o` then opens or copies the wrong address.
  - `crates/tui-do-ui/src/markdown.rs` (`contains_matching_pair`) — a Markdown description
    that mentions an HTML block-tag pair, such as a fenced `html` example or prose saying
    "close `<li>` with `</li>`", is routed to the HTML parser: single-line breaks are lost
    and `<String>` is deleted.
- `crates/tui-do-api/src/models/task.rs:296` — `Task::repeats()` may over-report for
  `RepeatMode::FromCurrentDate` with `repeat_after == 0`. Cosmetic badge only, unverified.
- `crates/tui-do-ui/src/theme.rs:248` — `Theme::label` paints a background, the one exception
  to the theme's documented "foregrounds and selections only" rule. Probably deliberate,
  worth confirming and commenting.
- `draw_sidebar` rebuilds the whole project tree every frame before windowing, where the task
  list windows first. Asymmetric; low impact at realistic project counts.
- `crates/tui-do-ui/src/update.rs` — `rows::fit` is computed on every action regardless of
  relevance. Bounded, so wasted work rather than a scaling problem.
- A rejected write drops undo/redo history for *every* prior entry on that task, not only the
  failed one. Looks like a documented deliberate trade rather than an oversight.
- The 120-second clock-skew margin on the incremental watermark is a guess, where
  `GET /info`'s `Date` header would give the real offset for free. Bounded by the timer's
  periodic Full pass.
- ~~`LAST_RECONCILE` is written and never read.~~ **Fixed** — kept (the distinction it
  carries is real and documented in `CLAUDE.md`) but its doc comment now says plainly that
  nothing in production reads it and what it is for.
- ~~`Store::pending`'s comment claims an SQL backoff filter that is not in the query.~~
  **Fixed** — and the comment was worse than stale: implementing what it described would
  **break** `r`/`R`, which pass `Backoff::Ignore` precisely to retry entries still inside
  their backoff. The comment now says the query is deliberately unfiltered and why.
- ~~`RUNNING` is never cleared on panic or abort.~~ **Not reachable, checked 2026-11-10:**
  the only abort is in `flush_on_exit`, which then pushes directly rather than through
  `spawn_sync`, and the process ends; a panicking pass ends the interface (BUG-7). A guard
  would matter only if a pass is ever aborted while the interface keeps running.
- A two-atomic seam in the sync trigger can drop an `Asked` force.
- ~~A 4xx from `labels_named` rejects the create it was there to protect.~~ **Fixed
  2026-11-10**, for `tasks_named` too: `sync::searched` reads a refused search as "nothing
  found" and the create goes ahead. BUG-33's fix runs this search more often.
- The concurrent projects fan-out feeds a cascading retain. **Read 2026-11-10:** the risk is
  offset paging, not the concurrency. A project deleted elsewhere between page 1 and page 2
  shifts the next one across the boundary, so it is missing from the listing and
  `retain_projects` removes it and its tasks locally. Rows with queued entries are spared
  and the next full pull restores the rest, so it is a wrong picture until then, not lost
  data. Only one page of projects exists at realistic counts, which never reaches the
  fan-out. Tasks page the same way. A fix wants a design: Vikunja offers no cursor.
- ~~`crates/tui-do-api/src/secret.rs:118` carries an `#[allow(dead_code)]` in production
  code.~~ **Not a defect, checked 2026-11-10:** it is inside `mod tests`, on a struct read
  only through its derived `Debug`, and the comment above it says so.
- ~~`enum Screen` is vestigial: one variant, no use outside `model.rs`.~~ **Kept, decided
  2026-11-10.** `CLAUDE.md` Rule 2 names it as where screen state goes, so a second screen
  is a variant rather than a `show_x` bool, and deleting it would break `tui-do-ui`'s
  public API for nothing a user sees.
- "Which modals hold a label" is an unnamed concept re-derived across five exhaustive
  `match modal` sites in `update.rs`.

---

## Fixed in 1.2.2 — the whole-repo review of 2026-11-10

Seven read-only reviews covered every crate in full; six fix branches, each test-first, were
merged into 1.2.2. Kept here as one list because each item is small and was found the same
day; the commits carry the detail.

**Data:**
- Every edit to a task with a relative reminder was refused (`400`/`4022`) and rolled back:
  `TaskReminder` dropped `relative_to`. Stored from schema v7 (see `CLAUDE.md`).
- A task's cover image was cleared by any edit: `cover_image_attachment_id` was not on `Task`.
- Descriptions with a bulleted list or a quote rendered blank in release builds and panicked
  in debug: html2text sized the `•`/`│` prefixes by bytes. ASCII prefixes are drawn, then
  replaced; deep nesting no longer fails, and a render error falls back to plain text.
- `U` straight after `n` deleted nothing and `C-r` then duplicated the task: the undo named
  id 0. A key on a task the store has not named yet is refused with a toast.
- `p`, `d`, `l`, `m` and Space applied to whatever was selected when they closed, and `l`
  could detach another task's labels. They carry the task they were opened on.
- The edit form swapped a label for another with the same title, and a label with a comma
  in its title broke every save on its task.
- A rejected label rename discarded every queued attach and detach of that label, and a
  failing one held them back on every task. Only a pending `CreateLabel` does either now.
- A task deleted before its create was sent came back until the next full pull.
- An entry queued mid-pass survived its create's rejection and restored a phantom.
- A quick-add `*label` or `@user` left off inside a date or repeat phrase was deleted from
  the title; `sun`, `sat` and `wed` were read as weekdays.
- `tui-do login --config other.yaml` overwrote the token file the main config reads.
- Dates at or before 1900 read as unset, so the next edit cleared them on the server.

**Behaviour:**
- Quitting said `Sent.` when the server had refused the change; a second push could run
  beside the quit flush.
- A pull overwrote a queued label rename on screen, and a write's answer could overwrite an
  edit queued after it (now one transaction).
- An entry held back for its label did not hold back its own task.
- `in N hours` resolved to today at 23:59; `start:monday at 9am` stayed in the title; an
  earlier `every` cancelled the real repeat; Feb 29 in a non-leap year was ignored; a
  name kept trailing punctuation; a skipped 23:xx hour wrapped to the same morning.
- With wrapping on, the selection could scroll off screen; tabs misplaced the caret; a
  deletion could leave the cursor inside a merged glyph; the edit form hid the focused
  field on short terminals; preview scrolling had no end; 1-2 row terminals lost the prompt.
- Enter on a narrow terminal focused an undrawn preview; undo of a repeating task's done did
  nothing; an undo that removed another row moved the cursor; the palette hid the labels
  command outside the list.
- `o` could stop `q` exiting while the browser ran, and shared tui-do's process group.
- Saving the config tightened the permissions of the folder it sat in.
- The login prompt left raw mode on after a signal, and printed the user name unfiltered.
- `Retry-After` was ignored on a 5xx; transport errors printed the search text in the URL;
  a `null` page body failed; redirects turned a `POST` into a `GET` reported as success.

**From the review of the 1.2.2 branch itself:** redo of a repeating task's done sent the
predicted dates and moved it twice; a create whose store write failed left an undo stuck on
id 0; a dialog opened on a new row before the store named it said "That task is gone"; a
`Retry-After: 0` on a 5xx disabled the backoff; a `dev.yaml` from an older login kept
sharing `config.yaml`'s token file; an opener reported its exit when the browser closed;
the preview rendered a description twice a frame; the pending-label check was prepared
anew for every label in a pull. Its claim that core and ui 2.0.0 were already on
crates.io was checked and is wrong: crates.io has only 1.0.1.

## Structure: where the code is hard to troubleshoot

The question asked was whether tui-do has drifted back toward what it was built to replace —
the predecessor's 790-line `run_ui` with a 46-branch `if app.show_X` chain over a ~100-field
god struct.

**It has not.** `Model` is 21 fields grouped into six sub-structs with three independently
meaningful bools and no bool/`Option` pairings. `Modal` is an 11-variant enum behind a
`ModalView` trait dispatched through a 13-line `as_view_mut`. `ConfirmLabelsState` uses an
explicit `enum Waiting` rather than a bool, citing rule 2 by name. **The state shape is
better than the rule requires.**

Twelve production functions exceed 100 lines. Length alone is not the finding — a flat
`match` over 30 delegating arms is long and trivial to follow, and splitting it would hurt.
Four are genuine problems:

### 1. `sync::push_with` — `sync/mod.rs:380`, 134 lines — the worst debugging surface

Two jobs interleaved: **eligibility selection** (four independent exclusion criteria, plus
the side effect that a not-due entry inserts itself into two of those same sets while being
skipped) and **outcome settlement** (three arms, one with a cross-subject cascade discard).

This matters more than its size. The selection predicate is the single most-corrected piece
of logic in the project — `CLAUDE.md` documents it being wrong **twice**, and both were found
live rather than by a test, because the predicate has no name, no signature and no test of
its own. It exists only as a `continue`-chain inside a loop that also performs I/O. You
cannot unit-test "is this entry eligible" today without a store and a server.

**Suggested split** — the candidate loop needs no `&self` and touches no I/O:

```rust
enum Eligible { Send(OutboxEntry), Blocks(Subject), None }
fn next_eligible(
    pending: &[OutboxEntry],
    attempted: &HashSet<i64>,
    blocked: &HashSet<Subject>,
    blocked_labels: &HashSet<LabelId>,
    backoff: Backoff,
    now: DateTime<Utc>,
) -> Eligible
```

`push_with` then reads: fetch pending, ask `next_eligible`, record what it blocks, deliver,
settle — and the predicate becomes testable against a hand-built `Vec<OutboxEntry>`, which is
exactly the shape of both historical bugs.

### 2. `runtime::add` — `runtime/mod.rs:726`, 148 lines

Five jobs, of which roughly 100 lines are error-prose construction and a six-branch console
report. Linear, so defensible in kind, but "the CLI printed the wrong thing" and "the CLI
queued the wrong thing" are debugged in one body with no seam. Extract
`resolve_or_explain(...) -> Result<Built>` and `report(...)`; `add` drops to ~50 lines.

### 3. `update::apply_edit` — `update.rs:1598`, 142 lines

Parse, validate, diff labels, compute a backdate warning, queue up to three mutations,
compose the toast. It is a pipeline and the `notes` accumulator is a deliberate design, but
it is the only function in the UI crate doing parsing *and* validation *and* mutation-building
in one body — and its second `resolve_labels` call needs a nine-line comment explaining why
it is not a duplicate. Extract `draft_into_task(draft, model) -> (Task, Vec<String>)`.

### ~~4.~~ DONE — `update::on_sync` (`update.rs:164`) and `update::update` (`update.rs:32`)

Both were clean flat dispatches spoiled by one obese arm each: `SyncEvent::Rejected` was ~60
lines doing four jobs, and `Msg::LabelsLoaded` was ~78 of `update`'s 127.

**Done.** Hoisted verbatim — no logic changed, every comment carried across — into
`on_rejected` and `absorb_labels`. Both callers are now one line, and the measurements moved:

| | before | after |
|---|---|---|
| `fn update` | 127 | **70** |
| `fn on_sync` | 134 | **73** |

Neither exceeds 100 lines any more, so the count of over-100-line functions is 12 → 10.

### Explicitly fine, do not "fix"

**`fn act` at 397 lines is not the pattern rule 2 warns about.** It is 38 exhaustive,
mutually independent arms with compiler-enforced coverage and 56 lines of comment — the
structural opposite of an unchecked `if app.show_X` chain. Splitting it would add indirection
and buy no seam. The same verdict applies to `apply_locally`, `perform`, `transmit`, `cell`,
`upsert_task` and `into_migration`: long because the domain genuinely has that many cases.

`update.rs` at 2,543 lines is navigationally large but internally well decomposed — 64
functions averaging ~40 lines.

---

## Already known, recorded elsewhere

`md/MANUAL-CHECKS2.md` has a **"What is known to be wrong, and is not being fixed yet"**
section listing seven deliberate issues found on 2026-08-29 and judged at the time — the
`Esc`-then-`l` duplicate-create window, ASCII-only case folding, a retry adopting another
box's label, `C-n` being unable to type a space, and others. Those are not repeated here.
Note that **BUG-14 above is the confirmed, reachable form of one of them.**

## A correction to this document's own method

The first pass at measuring function length over-counted `client.rs:947 fn resolve` as 198
lines; it is 41 and does one job. A reviewer caught it independently. The other twelve
measurements were correct. Anything in this file derived from a script rather than from
reading is worth re-checking before acting on it.
