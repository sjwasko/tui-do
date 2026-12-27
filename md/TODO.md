# tui-do — what is planned, and what is open

**This is the live backlog. Any session picking up work starts here.**

`PLAN.md` is the foundation plan and is historical — phases 0–5 are done and it does not
describe what comes next. `bugs.md` holds defects. This file holds **intent**: features
agreed, decisions pending, and debt acknowledged. If something is planned and it is not in
this file, it is not planned; add it here rather than leaving it in a chat log or a design
note nobody re-reads.

Keep it honest. An item moves to **Done** when it ships, and a decision moves to a design
note in `md/` when it is taken. Items carry the date they were raised.

Last touched 2026-12-24.

> **Decided 2026-12-24: no more commands for agents. Item 3a is dropped, not deferred.**
> Vikunja's own MCP server is the better way for an agent to read, complete and move tasks,
> and the README now sends people there (<https://vikunja.io/help/mcp/>). `tui-do add` stays.
>
> **Order agreed 2026-12-24:** v1.2.3 fixes BUG-36 to BUG-39. Then **comments** and the
> **Due soon view** (item 16) for v1.3.0.
> Also built for it, 2026-12-24: the due date kept in narrow windows, start date in the edit
> form, a message when a task was deleted elsewhere, item 14's Ctrl-E, and the version on
> screen. Subtasks are proposed for
> v1.4.0. Standalone mode needs a design note first.

> **Decided 2026-11-09: tui-do will not build an MCP server.** Vikunja has released an
> official MCP server upstream, in the main Vikunja codebase. That makes item 3b redundant:
> an agent that wants Vikunja through MCP should use the server's own. Item 3b, the
> `tui-do mcp` subcommand and the planned `crates/tui-do-mcp` crate are dropped, not
> deferred. Much of this file was written assuming they would exist: the road map, items
> 3–6 and 10, the five tiers, and the launch plan. Each of those now has a dated note saying
> what still holds. Where a paragraph still argues from "when the MCP server ships", treat it
> as history. `md/2026-09-08-mcp-server-design.md` is kept as a record and marked
> superseded.

> **Decided 2026-11-09: no keychain on any platform. Item 8 is closed.** Measured on
> `sw-mba`: an ad-hoc-signed binary loses access to its Keychain entry whenever it is
> rebuilt or moved, which means after every `brew upgrade`, and over SSH a rebuilt binary
> can make the entry unreadable to everyone. The token stays in `token_file` at `0600`,
> written by `tui-do login`, on macOS as on Linux. The measurements are under item 8;
> `config::keychain` stays as a seam that answers `Unavailable` everywhere.

## The road map, as of 2026-09-13

Three questions were argued out on 2026-09-13 and their answers are in this file rather
than in a chat log. Read in this order, because each one assumes the last:

| the question | where the answer is |
|---|---|
| **1. Auth** — what are we actually building, and why | item 9, then "The macOS auth goal" |
| **2. The lease** — concurrent agents, identity, scaling | "How this scales — the five tiers" |
| **3. MCP** — how it authenticates, and what breaks at two processes | item 10, with its test design |

**Superseded 2026-11-09: there is no MCP server, so the critical path below no longer
exists.** Question 3 is moot except where item 10 still applies to `tui-do add` running
beside the interface. The paragraph is kept as it was written.

**The critical path is item 3 (the MCP server), and item 10 gates its first write.**
Everything in the launch section is held for item 3 shipping. Items 4–6 follow it. Items
8 and 9 are independent of all of that and are the shortest route to a visibly better
product on macOS. **Which of those to do first is settled in "Where to start" below** —
read that before picking anything up.

A plain-English version of question 1 is in the knowledge base at
`3-developer/tui-do-auth-explainer.md`, and of question 2 at
`md/2026-09-08-mcp-process-model.png` plus the five-tier section below.

---

## Where to start — development priority, set 2026-09-13

**A session picking up work starts here, not at "## Now".** That heading holds items 1 and
2 for historical numbering; item 1 is blocked on upstream and item 2 is done. This section
is the actual order. Items keep their stable numbers — nothing is renumbered, because other
notes cite them — so this says *what order*, not *what number*.

```
  NOW      v1.2.0     the key remap, BUG-33, the add fixes, the hourly full
                      pull. Owed before the tag: see "Owed at the next publish"
           ------------------------------------------------------------
           8(macOS) DROPPED 2026-11-09. Phase A shipped.

  NEXT     lead 2     measure on dev whether a label or assignee change moves
                      a task's `updated`, then guard the upsert on it
           3a         DEFERRED 2026-11-10 -- until someone asks for it
           3b         DROPPED 2026-11-09 -- Vikunja ships its own MCP server

  DECIDED  2026-11-10: BUG-33, the six `tui-do add` findings and the false
           done_at overwrite fixed; CRLF stays converted; WSL left as is;
           enum Screen kept; crates.io from v1.2.0; timer full pull hourly;
           3a deferred. BUG-7, BUG-9 and BUG-20 are fixed.

  DEFER    4 (Kanban), standalone mode, comments, subtasks
```

**Where 10(a) and 10(b) went.** This block used to read `10(a)+(b)` and both are now done,
across the night of 2026-09-13/14. They went first because they were small, certain, and
**silent when wrong** — and because (b) was a real defect *today*, not only under MCP, since
`tui-do add` alongside the open interface has been two processes on one file since Phase 4.
(a) cost no code at all: it was only ever a decision to record, and there is no MCP crate to
record it *in*, so it is written into `md/2026-09-08-mcp-server-design.md` and into BUG-2's
entry instead, where whoever writes the crate will meet it. (b) cost one line and a test that
was demonstrated to fail without it. Both items keep their letters and are struck through
below.

**So the road map now starts at item 9**, which with 8(macOS) is the whole of the stated
macOS goal. What is *not* done is 10(c), 10(e) and 10(f) — and (c) is no longer the free
follow-on this file claimed it was; see the correction under the test design.

**Why 9 and 8 come before the critical path.** They are the whole of the stated macOS goal,
they are unblocked by anything, they carry no open design question, and they are
**finishable** — one or two sessions each, where item 3 is several before anything works at
all. They also improve the first thing a `brew install` user meets, which matters more than
it looks at 27 unique visitors in 14 days: the few people who do arrive should not hit a
`printf`/`chmod` wall. Take **only the macOS half of item 8** — the 53 crates and the second
async runtime are Linux's problem, and Linux mostly cannot use a keychain anyway.

**The judgement call, and it is reversible.** Putting auth before item 3 costs launch time:
the one-shot channels are all held for the MCP server, and the differentiated story is the
agent one, not the TUI one. **Inverting the NOW and NEXT blocks is legitimate** and should be
done without ceremony if launch timing starts to matter more than the macOS experience. The
reason it is written this way round is that a project built in evenings is better served by
what can be *finished* than by what is theoretically highest-value.

**The split below is how 3a survived 3b being dropped on 2026-11-09.** 3a never depended
on 3b. 3b is gone, so the two-doors argument no longer applies: `tui-do list --json` is the
only consumer of the contract.

**Split item 3, which its own design note does not.** §8 is right that the MCP tool result
and `tui-do list --json` are one contract through two doors — but one contract does not mean
one shipment. **3a** is `tui_do_core::agent` plus the CLI read verbs: no rmcp, no new crate,
no protocol layer, useful the day it lands, and it closes the "veans can read and tui-do
cannot" gap on its own. **3b** is the MCP server rendering from that same module. The hazard
§8 warns about is two *serialisations* drifting; shipping one door first creates one contract
with one consumer, then two. This halves the risk of the largest item on the list.

**Note item 3 starts from nothing.** The branch is an ancestor of `main` and the worktree is
stale — rebase it or cut a fresh one before writing in it. *(2026-11-09: the `../tui-do-mcp`
worktree is gone. `origin/feature/mcp-server` still exists on the remotes and carries
nothing, so it can be deleted whenever convenient. 3a should start from a fresh branch.)*

### Why the deferrals, said out loud

- **Kanban (item 4).** Agent-state-as-labels is fine at n=1; build buckets when the global
  label pool actually chafes, which is Tier 4. It is also the question `README.md` asked the
  public, and merging MCP with a label scheme closes it quietly. Ship 3a/3b, see whether
  anyone engages, then decide. *(2026-11-09: there is no 3b, so the MCP half of this no
  longer applies. Kanban stands or falls as an interface feature.)*
- **Standalone mode.** The largest owed item, wants a design note before code, and has one
  unanswered question that determines all the others ("does the outbox stay armed?"). No
  demand signal.
- **Comments and subtasks.** *(Comments: reading and adding built 2026-12-24 on
  `v1.3-comments`, for v1.3.0. Editing and deleting them is not.)* Publicly owed, genuinely not asked for, and `PLAN.md` has
  already reasoned out why deferring loses nothing — `related_tasks` is measured as *not*
  replaced from an update body, so the data survives while they wait.

### The caveat that outranks this whole section

All of it optimises for **a single user with agents**, which is the honest scope today. If
someone else turns up wanting tui-do, their first request will probably not be on this list,
and it should outrank this ordering.

---

## Now

**1. Wait on the OAuth spec PR, then refresh `spec/vikunja.json`.** *(raised 2026-09-08)*
**Unblocked 2026-11-08:** dev and prod are both on Vikunja 2.8.0, and the spec was refreshed
from dev that day — `POST /oauth/authorize` and `POST /oauth/token` are now in
`spec/vikunja.json`. The wait is over; the OAuth work itself has not started.
[`go-vikunja/vikunja#3837`](https://github.com/go-vikunja/vikunja/pull/3837) **merged
2026-09-10** — confirmed against the API on 2026-09-14, not taken from a handoff. It adds
`@Router` annotations for `/oauth/authorize` and `/oauth/token` plus the regenerated
`pkg/swagger` — 126 paths to 128, 521 insertions and no deletions.

**Merging upstream changes nothing locally, and that is the trap this item exists for.**
`cargo xtask fetch-spec` reads `/api/v1/docs.json` from **the dev server**, so the oauth
paths cannot enter `spec/vikunja.json` — and so cannot satisfy Rule 3's conformance test —
until dev runs a build carrying that merge.

**Dev was upgraded 2026-09-14 to `v2.6.0`, matching prod, and it did not unblock this.**
Earlier the same day this entry said what was left was "a deployment, not a wait on a
review". That was wrong, and the upgrade proved it: the refreshed spec still has **126 paths
and no `oauth` path at all**. The arithmetic is the whole answer — the `2.6.0` image was
published **2026-08-31** and the swagger PR merged **2026-09-10**, ten days later. Matching
prod was never going to be enough, because prod is also behind the merge.

**So this is still blocked, and now on a thing neither of us controls: an upstream release
cut after 2026-09-10.** Watch for `2.7.0`, or run an `unstable` image on dev if the wait
becomes the blocker — which would be the first time dev deliberately did *not* match prod,
and is a decision to take rather than drift into.

What the upgrade did carry: one new operation, `DELETE /notifications`, which tui-do does
not call, and one new user field, `pending_email`. `spec/vikunja.json` is refreshed and
`the_spec_is_the_version_we_target` is bumped to `v2.6.0`. The oauth paths cannot enter `spec/vikunja.json`, and so cannot
satisfy Rule 3's conformance test, until dev runs a build carrying that merge. So what is
left here is a **deployment**, not a wait on a review: upgrade dev, then `fetch-spec`. That
is the prerequisite for anything below that touches OAuth — and it is nothing that items 9
and 8 depend on, because the keychain is storage and OAuth is sign-in.

**2. ~~Drive the rest of the interface on macOS.~~ Done 2026-09-13** — see the Done section.
The number stays rather than renumbering: `md/2026-09-08-mcp-server-design.md` and item 5
both cite items by number, and shifting them would break those references silently.

---

## Next — the agent surface

This is where the 2026-09-08 competitive analysis (`md/2026-09-08-veans-competitive-analysis.md`)
lands, and the order matters.

**3. ~~An MCP server, and read verbs with `--json`. One piece of work, not two.~~**
*(raised 2026-09-08; designed, **not started**)*

**The MCP half was dropped on 2026-11-09.** Vikunja now ships an official MCP server
upstream, so a second one in tui-do would duplicate it. There will be no `tui-do mcp`, no
`crates/tui-do-mcp` and no `rmcp` dependency. **What is left is 3a:** `tui-do list` and
`tui-do show` with `--json`, read from the local store. The "veans can read and tui-do
cannot" argument below never depended on MCP and still holds. *Decided 2026-11-10: deferred
until someone asks for it.* Vikunja's MCP server and API cover reading; what 3a adds is
offline reads from the local store, and the JSON shape becomes a public contract the moment
anything depends on it, so it waits for a user to design it for. The rest of this entry is as written. Read "one contract through two
doors" as one door now.
Design taken in `md/2026-09-08-mcp-server-design.md`. `tui-do list` and `tui-do show` are
still the item — today `add` is the entire agent surface, and the real gap against veans is
not quick-add versus flags but that veans can read and tui-do cannot. Answering **from the
local store** is the part veans structurally cannot copy.

**Nothing is built, and this entry used to say otherwise.** Checked 2026-09-13:
`feature/mcp-server` is an *ancestor* of `main` — no commits of its own, six behind — and the
worktree at `../tui-do-mcp` holds the same five crates `main` does, with no
`crates/tui-do-mcp`. Forgejo and GitHub both answer `418d8aa` for that branch, matching
local, so this is not a mirror lagging: the branch genuinely carries nothing. **A GitHub
branch page renders the whole repository at its commit, which is why an empty branch looks
like work** — the "6 behind, 0 ahead" count is the part that says otherwise, and it is worth
knowing before the next branch is judged by eye. The worktree is still the right home for
this; rebase it or cut a fresh branch before writing in it.

**They merged into one item because they are one contract.** An MCP tool result and
`tui-do list --json` are the same promise about the same shape through different doors.
`PLAN.md` and `skills/tui-do/SKILL.md` both flag that shape as undecided and warn that once
something depends on it, it is an API; shipping the two separately means two incompatible
agent-facing contracts and a reconciliation that breaks whichever arrived first. So one
serialisation module — `tui_do_core::agent` — is the single source and both surfaces render
from it.

**It carries the `runtime::add` split with it**, which `bugs.md` §2 already prescribes
independently: MCP speaks JSON-RPC over stdout, and a function that prints six branches of
console report cannot be called from it. That is scope, not a second item.

**4. Kanban buckets.** *(raised 2026-09-08; on the roadmap since Phase 5)*
Promotes from "Vikunja parity" to "the feature that makes the agent story real".

**Two corrections from the 2026-09-08 MCP design, both from `PLAN.md`'s own post-GA
sections.** First, the *write* side is **not** blocked on tui-do rendering a board — *"the
web UI is the display and tui-do is the actuator"*, and the write side alone delivers most
of the value and can ship first. The real blocker is narrower: **`tui-do-api` has no bucket
calls at all**, so this is "a client method, a `Mutation`, and a CLI verb, not a new
subsystem."

Second, **a bucket belongs to a view, not to a project**, and the CLI shape has to make that
unmissable or someone moves a card on a board nobody is looking at. The MCP server therefore
carries a view in its binding from its first commit even though nothing reads it yet, so the
label-to-bucket swap cannot change a launch contract agents have already been configured
with. *(2026-11-09: there is no MCP server, so this binding concern no longer applies. The
point that a bucket belongs to a view still holds for the CLI verb.)*

**5. A review queue.** *(raised 2026-09-08; unblocked early by item 3)*
*(2026-11-09: the `agent:*` status labels came from the MCP design, which is dropped. A
review queue is still a filter over whatever labels agents set, including agents using
Vikunja's own MCP server, but no tui-do work will create those labels any more.)*
A view filtered to work an agent has finished and parked for a human. Item 3's status labels
(`agent:in-review`) give this a filter to read **before** buckets exist, so it no longer
waits on item 4. veans's one good rule
is that the agent never closes its own task — that leaves a sign-off step whose only home
today is a web browser. Highest value per unit of work on this list, and a feature an
agent CLI structurally cannot build.

**6. An agent inbox.** *(raised 2026-09-08)*
A project or label that is an agent's feed: specs and tasks filed to it by a human, picked
up by the agent. Needs nothing new on the wire — a saved filter plus a convention.


**10. Two processes on one store file — what MCP makes ordinary.**
*(raised 2026-09-13; gates the first MCP write, not the MCP design)*

**Re-scoped 2026-11-09: there will be no MCP processes.** The case that remains is the one
this item already called real today: `tui-do add`, including several agents each calling
it, running beside an open interface. (a) and (b) are done. (c) and (f) still apply to that
case. (e) existed only because of MCP and is retired.

Item 3 puts N `tui-do mcp` processes on one SQLite file. Several assumptions in the
codebase hold for one process and stop holding at two. None of this changes the MCP
design; all of it has to be true before an MCP server writes to a real server.

**First, the part that needs no work at all: MCP over stdio has no authentication.** The
client *spawns* `tui-do mcp` as a child process and talks over pipes — no port, no socket,
no handshake. The trust model is "if you can spawn the process, you are the user": the
child inherits the OS account, the environment, the config and the token. So Gemini CLI,
Claude Code and Hermes side by side are **necessarily the same Vikunja user**, and it is
not a choice anyone gets to make. Only a different `TUI_DO_CONFIG` separates them.

That is free today and stops being free with the HTTP daemon, which genuinely cannot tell
who is calling — the MCP spec defines OAuth 2.1 for HTTP transports for exactly that
reason. Worth knowing before the daemon is scoped, not during.

**What actually needs doing, cheapest and most certain first:**

**(a) ~~The MCP crate writes sequentially, by construction.~~ Done 2026-09-13 — a
constraint recorded, not a defect fixed.** The letter stays rather than being reused or
re-lettered, for the same reason item 2 keeps its number: `bugs.md` and
`md/2026-09-13-drain-torture-findings.md` both cite these sub-items by letter, and shifting
them would break those references silently.

**What was actually done, said plainly.** No code was written and **`crates/tui-do-mcp` does
not exist** — the five crates under `crates/` are unchanged — so there was never a defect
here to fix, only a way to build the crate wrong once someone starts.
`md/2026-09-08-mcp-server-design.md` now carries the requirement in three places: §5 makes
the argument, §7 records it as a property of the crate rather than of any one tool (copying
the runtime's `perform` loop as a starting point is the obvious way to get it wrong), and
§10 states it as something a test asserts, in the same shape as that section's existing *"a
test that `done` cannot be sent, which is §2's rule written as an assertion"*. A constraint
nobody can assert is a comment.

**And BUG-2's entry was made honest, which is the other half of what this item asked for.**
It stays **accepted and not fixed** — that decision of 2026-08-31 is not reversed — but it
no longer rests on premises that stopped holding on 2026-09-13. It now says that BUG-22
reproduced its named residual under key auto-repeat (17 of 1,767 tasks, 0.96 %, and a
different mechanism, so the two are related and not merged); that BUG-23 implicates the same
`Arc<Mutex<Connection>>` a second time in a way a *human* reaches today; and that the ~50 ms
floor its acceptance turns on is a fact about humans, so for an MCP caller it is simply gone.
What it stops claiming is that there is no reachable trigger — that stands for the TUI, and
stops standing the day `tui-do mcp` ships without the constraint honoured.

**The argument, kept because it is what the constraint rests on.** `bugs.md` BUG-2 is an
18.3%-at-0µs write-reordering race, accepted and not fixed — and read *why* it was
accepted: "two distinct user actions, which are at least ~50 ms apart". **The whole
acceptance rests on a human being slow.** An agent looping `update_task` has no such floor.
The race lives in the TUI runtime, which `tokio::spawn`s each write; the MCP crate declines
to inherit it by awaiting each `store.queue()` in order. Free, but only because it was taken
as a deliberate decision rather than found later as an accident.

**(b) ~~`Store::write` opens deferred transactions, and should open immediate ones.~~
Done 2026-09-14**, in the same session as (a), which ran across midnight. `Store::write` now
opens `TransactionBehavior::Immediate`, and
`a_write_that_has_already_read_survives_another_connection_committing` — in `store/mod.rs`'s
own test module, because `write` is `pub(crate)` — drives two `Store::open` handles on one
file with the interleaving forced exactly as designed below. **It was demonstrated to catch
the bug rather than assumed to:** with the one line reverted it fails with
`SqliteFailure(DatabaseBusy, extended_code: 517, "database is locked")`, and passes with it
restored. `cargo fmt`, `cargo clippy --workspace --all-targets` and `cargo test --workspace`
are all clean.

**Both of the backlog's assertions were checked rather than trusted, and both hold.**
`write()` is the only transaction site outside `schema.rs` — the four occurrences across
`crates/` are this one, the migration loop at `schema.rs:234`, and two inside schema.rs's own
`#[cfg(test)]` module, with no `SAVEPOINT` and no raw `BEGIN` anywhere. And there are exactly
fifteen production callers, in `labels.rs`, `tasks.rs`, `projects.rs`, `state.rs` and
`outbox.rs`; that they take a `&Transaction<'_>` is not merely true but structurally forced
by `write`'s own bound, and nothing in any closure touches behaviour-sensitive API.

**One correction to the cost argument below, which overreached.** "One page per transaction,
capped at 50" describes the task upsert loop and nothing else: `retain_tasks`
(`sync/mod.rs:978`) is a single transaction over the whole seen set, ~3,900 ids on dev, and
`pull_lists` applies all projects and all labels in one transaction each. The page size is
also the server's reported `max_items_per_page` rather than a hard 50 — 50 is what our server
answers. The conclusion survives, since those writes are small or infrequent; the reason
given for it did not cover them.

**The original entry, kept because it is what the fix rests on.**
`crates/tui-do-core/src/store/mod.rs:208` uses `guard.transaction()` — rusqlite's default,
which is `Deferred`: it takes a read snapshot and upgrades on first write. In WAL, a
transaction whose snapshot has been overtaken answers **`SQLITE_BUSY_SNAPSHOT`**, and
`busy_timeout` does **not** retry that one away — waiting would deadlock, so SQLite returns
at once and the transaction must be rolled back.

Invisible today because the in-process `Arc<Mutex<Connection>>` serialises every write.
Genuinely reachable the moment two processes write. And `Store::queue` is exactly the
hazardous shape: `next_local_id` reads `sync_state` and then writes it, inside the caller's
transaction.

The fix is one line and touches nothing else — `write()` is the only transaction site
outside migrations, and all fifteen callers take a `&Transaction<'_>` and do not care how
it began. Cost is a marginally longer lock hold, bounded because a pull applies **one page
per transaction** and the server caps a page at 50.

**(c) The migration loop reads its version outside the transaction.**
`store/schema.rs:214` reads `PRAGMA user_version` *before* the loop, then applies each
migration in its own deferred transaction. Two processes starting together against an
out-of-date store both decide to apply the same migration.

Checked rather than assumed: there are **zero** `IF NOT EXISTS` in that file (11
`CREATE TABLE`, 3 `ALTER TABLE`, 7 `CREATE INDEX`), so the loser fails **loudly** — and
each migration is one `execute_batch` in one transaction, so it rolls back whole. The
outcome is a confusing startup error, not a partial migration and not corruption. That is
the good version of this bug, and it is still worth closing: read the version inside the
same immediate transaction that applies the migration.

**(d) ~~The lease.~~ Done 2026-12-24 for sending (BUG-36),** as an operating-system file
lock rather than a row with an expiry: `store/turn.rs`. It does not cover pulls, so several
processes still each fetch their own.

The original entry: covered by the diagram and unchanged by any of the above. Worth stating
plainly so the two are not confused: **(b) stops two processes corrupting each other's
database writes; the lease stops two processes duplicating each other's server writes.**
Nothing about a transaction closes the `pending()` → network → `settle` gap, because that
gap contains a round trip.

**It is also a cost argument, and a bigger one than it looks** — four processes pull 312
pages every five minutes and three quarters of that is redundant, because they share the
store they are all filling. The measured numbers are under "The lease is a cost argument
before it is a correctness argument" below.

**(e) Retired 2026-11-09, along with the MCP server it was about.** `tui-do add` exits in
seconds and the interface is long-lived, so neither produces the churn described below.

**(e) Lease churn, which argues the daemon is nearer than it looks.** An MCP stdio server
lives and dies with its client session. Three clients opening and closing all day means the
lease holder changes constantly and every ungraceful exit orphans the lease until it
expires — which pushes the duration *short*, against the requirement that it survive a
78-page full pull. A daemon outlives every client and the tension disappears.

**(f) Cross-process adoption has no path to a running TUI.** When a create is adopted
(`-3` → `812`), `SyncEvent::Adopted` retargets every in-memory holder — the model, the undo
stack, open modals. That is an **in-process** event. An adoption performed by an MCP process
never reaches the open TUI, which goes on holding a provisional id until its next reload.
Same family as the bug the label lifecycle fought hardest over, arriving from a direction
that did not exist when it was designed. Undesigned.

### The drain torture test — driven 2026-09-13

`md/drain-torture-test-plan.md`, with `md/2026-09-13-drain-torture-handoff.md` as the
prompt that precedes it. **Both are deliberately untracked** — `/md/*-plan.md` and
`/md/*-handoff.md` are gitignored, the same rule that keeps the manual checks local. They
live on `sw-x1`.

**It runs in two phases.** Phase zero upgrades `x1-omarchy` from **1.0.0** to **v1.0.2**
by building from git, which tests the README's build-from-source block on a box with no
checkout and an in-place upgrade over an existing binary — neither of which has ever been
driven. Checked rather than assumed: **no migration will run**, because the schema target
is v5 and that store is already at v5, so nobody should later read "upgrade tested" as
covering migrations. Build the **tag**, not `main`: 26 commits separate them and not one
touches `crates/`, so they are the same program today and would silently stop being so.

A bad Microsoft To Do import left **1,767 tasks in a project called `Archive`** with their
completion flag lost — `done = 0`, semantically finished years ago. Marking them done by
holding `d` is a thing the owner actually wants to do, and it is **the largest load this
project's write path has ever seen, by roughly 350x**. Dev is already seeded with the same
pile (project 28, 1,767 open, 64 done — identical to prod), so it can be driven against dev
with nothing to import.

It measures five things at once that are otherwise untested at scale: rule 1 under
sustained write pressure, whether the drain is O(n²) because `pending()` is re-read every
iteration, BUG-2's named residual (auto-repeat on `d`), `flush_on_exit` with a deep queue,
and (b) above under exactly the contention that triggers it.

**The plan names what it cannot see**, which is the part worth keeping: there is **no
tracing in the store layer at all**, so SQLite tail latency — the thing most worth knowing —
is not obtainable without adding code. That gap is itself a finding about the codebase.

**Run 1 was driven on 2026-09-13 and the pile is gone.** Full results, predictions judged
and all raw numbers are in `md/drain-torture-test-plan.md`. Run 2 (`flush_on_exit`) is
still outstanding. What matters to this file:

- **Rule 1 held.** 1,767 writes and 1,767 reloads, and the interface stayed responsive
  throughout with every keystroke instantaneous. That is the strongest evidence the
  architecture has, and it had never been tested above a handful.
- **The drain is O(n²), now measured rather than suspected:**
  `ms_per_entry = 0.0185 × depth + 133.8`. The `pending()` re-read costs **18.5 µs per
  queued row per iteration** — 33 ms/entry at the peak depth of 1,781, and **~11 % of the
  268-second run**. So the candidate-selection split `bugs.md` proposes under *Structure*
  is worth doing and is **not urgent**; it only dominates around 10,000 queued entries.
- **Correctness was perfect.** 1,767 distinct tasks written, all 3,732 requests `200`,
  server ends at 0 open / 1,831 done, zero retries, nothing ever deferred.
- **Two new defects, BUG-21 and BUG-22**, both in `bugs.md`. BUG-22 is BUG-2's named
  residual reproduced: 17 of 1,767 tasks (0.96 %) were pushed twice because a reload
  raced a write and re-showed a row the user had already marked. Harmless here only
  because both writes set `done = true` — `d` is a toggle, and the other resolution of
  the same race silently un-does the user's work.
- **Item 10(b) was not reached.** No `SQLITE_BUSY` at any point, from tui-do or from a
  second process reading the store once a second throughout. That is not evidence the
  hazard is absent — the sampler only ever read — but sustained write pressure from one
  process did not produce it.
- **The plan's own instrumentation had a bug worth remembering:**
  `TUI_DO_LOG=tui_do=trace` does **not** capture the per-request trace, which is emitted
  from `tui_do_api`. `EnvFilter` matches on module-path segments and `tui_do_api` is not a
  child of `tui_do`. All three crate targets are needed.

**Run 2 (`flush_on_exit`) was driven the same day and passes.** Quitting with 353 entries
queued is safe: tui-do declined to re-push, printed *"Still sending; leaving the rest
queued for next time."*, and the queue drained on the next launch as 353 POSTs for 353
distinct ids — zero duplicates, store and server agreeing exactly at 1,407 open / 424 done.

**It also found the most consequential defect of the exercise, BUG-23: the push is starved
by the UI's own writes.** Fifteen seconds passed with *no requests at all* while the key
was held, then four in 350 ms after release — roughly **7 % of the unloaded rate**. Run 1
shows the same shape in hindsight: its 6.3 entries/s was entirely post-release, and
essentially nothing drained during the 74-second hold.

**This changes the argument in (a) above, and it should be read before BUG-2 is dismissed
again.** BUG-2 is accepted on the grounds that its window is sub-50 µs and "the whole
acceptance rests on a human being slow". The unfairness it exploits — `std::sync::Mutex`
with no fairness guarantee, guarding the one `Connection` — turns out to have a second and
much larger consequence that a *human* reaches today, with no agent and no MCP server
involved: a held key stops the outbox draining. The mutex is now implicated in two
defects rather than one, which is a stronger case for fixing it structurally than either
makes alone.

### The test for (b), designed 2026-09-13

**Two `Store` handles on one file, not two processes.** SQLite locks per *connection*, not
per process, so two connections in one test reproduce the multi-process case exactly and
can be driven deterministically. `bugs.md`'s own rule applies — never test a race by
sampling it — so the interleaving is forced rather than hoped for:

```
  connection A                      connection B
  ------------                      ------------
  BEGIN (deferred)
  read sync_state      <- takes the read snapshot
  signal "read done"  ------------>
  sleep 250ms                       BEGIN; write sync_state; COMMIT
                                       (WAL advances past A's snapshot)
  write sync_state     <- SQLITE_BUSY_SNAPSHOT, deterministically
```

`Store::write` takes a caller-supplied closure, so the read, the signal and the write can
all live inside one closure with a channel — no new API and no test hook in production code.

**Before the fix:** A fails with `SQLITE_BUSY_SNAPSHOT` (code 517).
**After:** A holds the write lock from `BEGIN`, B blocks at its own `BEGIN IMMEDIATE` for
~250 ms, and both commit. `busy_timeout` is 5000 ms, so the margin is 20x — the sleep sets
the ordering, it is not a race window.

**One trap, found while designing it and worth writing down:** the obvious version has A
*wait for B to commit* rather than sleeping. That deadlocks after the fix — A holds the
write lock, B blocks at `BEGIN IMMEDIATE`, and A is waiting for a signal B can never send.
A generous sleep is what keeps the test honest in both directions.

**Driven 2026-09-14, and the design held in every particular but one.** The 517 arrives
before the fix and both transactions commit after it, exactly as written. What the design
did not predict is the *order* they commit in: after the fix A holds the write lock from
`BEGIN`, so **B is serialised after A and commits last**, and a first version of the test
that asserted A's value was the one left on disk failed with `left: Some("written by B")`.
The test therefore writes two **different** keys — A takes `LAST_PULL` and B takes
`LAST_RECONCILE` — which is both more honest and a stronger assertion, since it shows the
snapshot is invalidated by any commit on the database rather than only by one to the same
row.

**~~The same shape proves (c) for free.~~ It does not, corrected 2026-09-14** while writing
(b)'s test. The *technique* transfers — two connections on one file, the interleaving forced
by a channel and a generous sleep — but three things differ and together they cost a morning
rather than nothing. `migrate` reads `PRAGMA user_version` in **autocommit**
(`schema.rs:215`), so no read snapshot is held and the loser does not fail with 517 at all:
its first statement is already a write, taking a fresh snapshot, so it fails with a plain
`SQLITE_ERROR` from the re-applied `CREATE TABLE`. `migrate` takes no caller-supplied
closure, so there is no seam to interleave through the way `Store::write` offers one. And
`Store::open` migrates before any handle exists, so (b)'s two-`Store::open` setup cannot be
reused — the test has to drive `schema::migrate` directly on two hand-built connections stood
up one version behind. Still cheap, still worth doing, and no longer free.

### A documentation correction this turned up, true regardless of MCP

`CLAUDE.md` says, under "tui-do is multi-instance":

> the concurrency that matters is **concurrent writers against one server**, not two
> processes on one database file — there is no shared file, and nothing here needs
> cross-process locking.

**The fleet reasoning is right and the sentence overreaches.** `tui-do add` alongside a
running interface has been two processes on one file since Phase 4, whose design note says
so explicitly: *"Safe alongside a running TUI: the store is WAL with a 5s busy timeout, so
the two processes do not fight."* The two statements contradict each other, and the narrow
one is correct. MCP does not create this; it widens it from "two processes you start by
hand, seconds apart" to "four that launch when you open the laptop."

**11. ~~`tui-do add` cannot set a description, and an agent will want one.~~ Done
2026-11-08.** *(raised 2026-09-14)*

**What was decided, and built.** All three questions below were answered "yes, and":

- **Three ways in, one at a time** (clap conflicts): `-d/--description <TEXT>` inline,
  newlines kept; `--description-file <PATH>`, where `-` is stdin, for a heredoc or a pipe;
  and `-e/--edit`, which opens `$VISUAL`, else `$EDITOR`, else `vi` through `sh -c
  '$EDITOR "$@"'` exactly as git does, on a `0600` temporary file that is removed on every
  path out. `--edit` needs a terminal at both ends (the same predicate as BUG-25's), refuses
  `--dry-run` (a description written to be thrown away is lost work), and a non-zero exit
  (`:cq`) queues nothing, not even a `--create-labels` label. The template is git's: an
  empty line to type on, then a `>8` scissors line, then help naming the task and project.
  Everything from the scissors down is dropped, whatever was done to it; above it only
  leading blank lines and blank lines just above the scissors go, so `# Heading` survives.
  A deleted scissors line keeps the whole file and warns. The 64 KiB cap counts the kept
  body, not the help. The title is made printable first, so a newline in it cannot forge a
  scissors line. `--description-file -` with no task text is refused in words,
  since stdin cannot be both the description and step 2's prompt.
- **Stored as given.** No Markdown conversion and no guessing: CRLF becomes LF, one trailing
  newline is dropped, and that is all. *Decided 2026-11-10: CRLF stays converted.* WSL is
  the only Windows route, a file saved in Notepad there ends its lines in CRLF, and
  converting keeps the description the same in the web UI and on every other box. From a file, stdin or the editor only: since
  2026-11-10 `-d` keeps every byte, as its help always said. Invalid UTF-8, a NUL (PostgreSQL rejects one in text)
  or more than **64 KiB** is refused before anything is queued. The cap is ours: the spec
  gives `description` no `maxLength` and Vikunja stores it as long text, so 64 KiB is a
  generous guard against a misnamed file, which every later edit would otherwise re-send.
  Quick-add tokens in the body are text. `tui_do_core::description` holds the rules, so the
  MCP `add_task` (3a) can share them.
- **It prints a count.** `, with a description (3 paragraphs, 1,240 characters)` is appended
  to the `Added` line after the dates, through step 1's shared `Outcome`; a dry run adds
  `Description begins: "…"`, cut to 60 characters and made printable.

The text rides on `Task::description` through the ordinary path; a sync test asserts the
create's `PUT` body carries it verbatim, and the binary's tests read it back out of the
outbox for `-d`, a file, stdin and a real `$EDITOR` under a pty (`script`).

The original entry follows.

Verified rather than assumed: there is no `--description` flag, no quick-add token for one,
and `runtime::add` takes `text`, `offline` and `create_labels` and nothing else. The whole of
what `tui-do add` can express is a title plus the quick-add tokens.

**Found by trying to use it.** A test plan was to be filed as a task with the plan itself as
the description; there is no mechanism, so the 754-character plan went into the *title*
instead — and took BUG-24 (since fixed) with it, silently losing "1.6" and acquiring a due
date in June 2027.

**It matters more for item 3 than for people.** A human has the interface, where `e` edits a
description properly. An MCP `add_task` has nothing: an agent filing a task with a body of
context — a stack trace, a spec, what it tried — is the *ordinary* case for the agent
surface, not an edge one, and `tui_do_core::agent` cannot render what `add` cannot carry.
So this is really a prerequisite of 3a rather than a separate feature.

**Three things to decide, and none is hard:**

- **`--description` alone, or `--description-file` too?** A description is multi-line, and
  `CLAUDE.md`'s "Driving another box by hand" is an essay on what happens to multi-line
  content that is retyped rather than moved. `-` for stdin is the shape that does not make
  the user quote anything.
- **Does the interface's markdown story apply?** Descriptions are Markdown, plain text or
  TipTap HTML on the wire, and `markdown::looks_like_html` already decides which. `add`
  should write what it was given and not guess.
- **What does it print back?** Not the description — it is long by nature. A character count
  is enough, and it is the same "say what you actually did" fix BUG-24 got: `add` now names
  any due or start date it set.

**12. Make `tui-do add` teach its own syntax — dry run, echo, prompt, completion.**
*(raised and agreed 2026-11-08)*
Quick-add is freeform, and freeform is hit or miss: BUG-24 (`1.6 GB` became a date) and
BUG-29 (a date cut out mid-sentence) were both found by a person typing prose and only
noticing afterwards. The fix is to show what the parser understood *before* it is sent, and
to show the best way to have written it *after*, so people and agents both converge on the
optimal form. Modelled on Cisco IOS's `?` and Tab, adapted to a line that may itself
contain a `?`. Four steps, in this order:

1. **Done 2026-11-08.** **`--dry-run`, and a normalised echo.** `tui-do add --dry-run '…'` parses and prints
   exactly what it would create — title, project, labels, assignees, priority, due, start,
   repeat — and queues nothing. Every real add also prints the line rewritten in its
   canonical form (`as typed best: "Call the dentist +Personal *health !3 due 2026-11-12"`),
   so each run shows the optimal phrasing. Small, and useful to agents and people at once.
   *Shipped as `Parsed::summary` and `Parsed::canonical` in `tui_do_core::quickadd` (pure,
   for step 2's preview to reuse), `--dry-run`, and an `as typed best:` line printed only
   when the typed line differs from its canonical form.*
2. **Done 2026-11-08: an interactive `tui-do add`.** The completion and help logic is one
   pure module, `tui-do-ui::assist` (`QuickAddInput`, fed a `Vocabulary` of names), held by
   both the CLI prompt (`crates/tui-do/src/runtime/prompt.rs`, on an inline viewport through
   `TerminalGuard::inline`) and the `a` prompt. `@user` completes from `Store::usernames`,
   which is every creator and assignee the store has seen, and both prompts read that one
   list (`a` through `Effect::LoadUsers`). Neither sends a line whose `+[`, `*[` or `@[` is
   unclosed (`assist::unclosed`). The live preview is `Parsed::summary`, the
   line `--dry-run` prints, and `tui-do add --dry-run` with no text asks and then checks. As planned: with no text and a terminal on both ends, open a one-line
   prompt: a dim placeholder showing the recommended shape that vanishes on the first
   keystroke, and a live preview line that re-parses on every key. **Tab** completes
   `+project`, `*label`, `@user` and date words from the local store (twice lists the
   matches). **`?`** lists what can come next — but only straight after a sigil (`+?`),
   after `due`/`start`, or on an empty line, because titles contain question marks; anywhere
   else it is a literal `?`. **F1** always opens help. The interface's `a` prompt is the same
   `TextInput` and should get the same behaviour. `tui-do add 'text'` is unchanged.
3. **Done 2026-11-08: dynamic shell completion of names** through clap's dynamic completion, so
   `tui-do add Call the VA +Le⇥` completes from the store. Works on unquoted words; quoting
   varies by shell. `?` cannot be made to work in bash/zsh without a key binding the user
   installs, so it is not attempted there.
   *Shipped as `crates/tui-do/src/complete.rs`, on clap_complete 4.6.9's `CompleteEnv` and
   `ArgValueCompleter` (the `unstable-dynamic` feature; no crate upgraded). Enabled with
   `source <(TUI_DO_COMPLETE=bash tui-do)`, the same for zsh, and
   `TUI_DO_COMPLETE=fish tui-do | source`; `TUI_DO_COMPLETE` rather than clap's default
   `COMPLETE`, which is too generic a name to own. The rules are `assist::candidates`, the
   same slots and names as the prompt's Tab, written whole; the store is opened read-only
   through `vocabulary_at`, and a missing one gives no candidates and no file. The static
   `tui-do completions <shell>` is unchanged. The protocol is clap's and marked unstable,
   which is why the README says to generate the script at shell start, not save it.*
4. **Done 2026-11-08 (`--tokens`; `--json` waits for 3a): `--tokens` for agents** — the
   agent's `?`: the real projects, labels and users it may name. Belongs with item 3a's
   `--json` contract rather than ahead of it.
   *Shipped as `tui-do add --tokens` (`runtime::tokens` and `token_listing` in
   `crates/tui-do/src/runtime/mod.rs`): plain text, grouped `projects:`, `labels:`,
   `users:`, one name to a line through `quickadd::name_token` — the same writer
   `Parsed::canonical` uses, so a spaced project reads `+[Life Admin]` — then
   `assist::TOKEN_SYNTAX`, the prompt's general help. Read-only store, no config read, no
   network; an empty store is a valid listing with `(none in the local store)`, and no
   store is the standard "run tui-do once to sync" error, exit 1. **`--json` is not added
   and waits for 3a**: the JSON contract is the open DECIDE above, and a second JSON shape
   shipped ahead of it would be one more thing that contract has to stay compatible with.
   `skills/tui-do/SKILL.md` tells agents to run `--tokens` once, then `--dry-run` per line.*

`skills/tui-do/SKILL.md` points agents at `--dry-run` and the echo since step 1 shipped.

---

**13. ~~Use Vikunja's keys.~~ Done 2026-11-09 on branch `vikunja-keys`.** *(raised and
agreed 2026-11-09)* tui-do's keys followed vim and cria (`md/2026-08-24-1900-tui-design.md`).
The omavikunja panel follows Vikunja's web shortcuts, which left tui-do the only one of the
three where `t`, `u` and `g a` meant something else. Now, wherever Vikunja has a shortcut,
tui-do uses it:

| action | was | now |
|---|---|---|
| mark done | `d` | `t` |
| due date | `D` | `d` |
| add a task | `a` | `n` (omavikunja's key) |
| undo | `u` | `U` (`C-r` redo unchanged) |
| open the task's project, keeping it selected | — | `u` |
| go to a label | `g l` | `g a` |
| show completed tasks | `t` | `z d` |
| delete | `x` | `x` or `Delete` |
| sync changes | `r` | `r` or `F5` |

`g g` stays jump-to-top although Vikunja's `g g` is the Gantt view, which a terminal does not
have. Vikunja's `a` (assign), `r` (related), `s` (favourite) and the `.` copy keys have no
tui-do action yet; `a` is left free for assign.

**A startup notice lists what moved.** `Modal::KeysChanged`, shown only to a store that has
synced before (`LAST_PULL` set), since a fresh install has nothing to unlearn. `o` opens or
copies the release notes, `Enter` continues, and `d` stores `ui.keys_notice_dismissed` so it
never shows again.

---

**14. Text fields can only be typed into: no editor hand-off, no word keys, no real paste.**
*(raised and agreed 2026-11-10, from driving 1.2.0)* Pasting a very long title, then
pressing `e` to move most of it into the description, cannot be done: `TextInput::press`
(`crates/tui-do-ui/src/modal.rs`) knows typing, Backspace, Delete, arrows, Home, End and
Ctrl-U, and nothing else. Ctrl-X arrives and is ignored; Super chords never reach the
terminal application; the terminal's own mouse selection copies only the part of a
scrolled field that is on screen, and cannot cut. The interface does not enable bracketed
paste, so a paste arrives as keystrokes and a pasted newline acts as Enter. Two pieces:

1. *(built 2026-12-24)* **Ctrl-E in the edit form opens the task in `$VISUAL`/`$EDITOR`**, title on the first
   line and description below, the way `tui-do add --edit` does (`runtime::editor`). This
   is the fix for the case that found it, and for long descriptions generally. It is a
   runtime effect, not `tui-do-ui` work: the terminal has to be handed over and taken back.
2. **Readline keys in every `TextInput`:** Ctrl-W (word back), Ctrl-K (to end), Ctrl-A and
   Ctrl-E (start and end, where Ctrl-E is not already the editor), Alt-B and Alt-F (by
   word), each per grapheme as BUG-26 requires. (Bracketed paste, once part of this item,
   came with v1.3.0.)

**15. ~~Replace `chrono`, which is unmaintained.~~** *(done 2026-12-24 on `v1.3-jiff`, for v1.3.0)*
`jiff` took its place. The three published crates change public types, so api, core and ui
go to 3.0.0 with v1.3.0. As it was raised:
RUSTSEC-2026-0543 (`chrono`) and RUSTSEC-2026-0555 (`chrono-tz`, tests only) say nobody
maintains them. Neither is a vulnerability and there is no version to upgrade to, but
`cargo-deny` fails in CI until they are gone or accepted in `deny.toml`. It does not block a
release. `chrono` is in every crate: the API models, the store's timestamps, quick-add's
dates and the local-day rules of BUG-20. So this wants a short design note first: which
library, whether the public types of the published crates change (a major version), and how
the daylight-saving tests carry over.

**16. ~~A Due soon view.~~** *(built 2026-12-24 on `v1.3-jiff`, for v1.3.0; Steve is testing it)*
A built-in sidebar entry beside All tasks and Favorites: open tasks from every project that
are overdue or due within seven days, soonest first, with a count. A `Scope` variant and a
due-before field on `TaskFilter`, read from the local store, so it works offline and changes
nothing on the server. Seven days is fixed; it becomes a setting only if someone wants to
change it. The count turns red when anything is overdue. Test the day boundary at midnight
and across a daylight-saving change (BUG-20).

## Auth and credentials

**17. ~~Light and dark mode.~~** *(built 2026-12-24 on `v1.3-light-dark`, for v1.3.0)*

`z t` goes light, dark, then back to the terminal's own colors, and the choice is remembered
on that machine under `ui.color_mode`. Light and dark fill in the background;
`Theme::paint` does it in one pass over the finished frame. Vikunja uses no `z` keys, so
nothing collides. `tui-do add` keeps the terminal's colors: it draws in the shell's own
screen, not a page of its own.

**18. ~~A clearer screen.~~** *(built 2026-12-24 on `v1.3-light-dark`, for v1.3.0)*

Asked for because the highlight was hard to see: the project name on it was 1.9:1 against the
bar. The screen is now three boxes, the one in use with a heavy border, around a table grouped
by due date. A selected row is one text color on one bar color, and a test holds every text
and background pair in all three color sets to 4.5:1. `z c` changes the set (`ui.color_set`),
in light, dark and terminal mode alike. The view tabs are gone from the header until there is
a second view to show.

The date headings take rows, so `update` counts them through `RowContext::headed`, the same
call the renderer makes. A window always opens with its group's heading, even part way through
the group, so a row's height does not depend on where the scrolling started.

**19. ~~Resizable panes.~~** *(built 2026-12-25 on `v1.3.0-release`, for v1.3.0)*

Asked for because of a pasted table 186 columns wide in a preview that stopped at 60. `>` and
`<` move the focused pane by 5 columns, `z z` gives it the whole window, `z =` resets. Widths
are remembered per machine (`ui.pane_widths`); full window is not.

A width too big for the terminal is squeezed rather than hiding a pane. Resizing by hand while
one is squeezed keeps the squeezed width, or it would take back the columns just given away.
A table drawn in box characters keeps its columns where it fits, and wraps by the word where
it does not.

The edit form resizes too *(2026-12-26)*: Shift with an arrow, 10 columns or 2 description
lines at a time, because `<` and `>` are text in it. Ctrl with an arrow is left free for
moving by a word.

**7. ~~Decide: OAuth first, or keychain first.~~ Decided 2026-09-08: keychain first.**
`tui-do login` is named and shaped now so the OAuth flow lands in it later rather than
displacing it. OAuth is blocked on item 1 merging *and* a server carrying it being deployed,
neither of which is ours to clear; the keychain is blocked on nothing. Recorded in
`md/2026-09-07-credential-storage-design.md`.

**8. Keychain credential storage.** *(raised 2026-09-07 — unblocked 2026-09-08)*

**Closed 2026-11-09: not built, on either platform.** Phase A shipped; Phase B stopped at
its first step, whose measurement is below, and Phases B 2–4 and C will not happen. With
the ad-hoc signature every release carries, the Keychain costs a permission dialog after
every `brew upgrade` and breaks outright over SSH, against a `0600` file that already works.
Buying a Developer ID would not obviously fix it: an identical binary at a new path was also
refused, and Homebrew moves every version. The plan follows as history.

**The macOS plan, agreed 2026-11-09. macOS only; Linux keeps `token_file`.**

- **Phase A — done 2026-11-09 on `sw-x1`**, on branch `macos-phase-a`, with the tap change
  on tap branch `pour-v1.1.0`, neither merged:
  - The Homebrew tap installs the v1.1.0 `aarch64-apple-darwin` release binary instead of
    building from source. It had been pinned at v1.0.1, so `brew` users had no
    `tui-do login`. Its setup message now points at `login`.
  - README and `CLAUDE.md` list macOS (Apple Silicon) as supported.
  - The macOS CI job runs `cargo test --workspace` and gates. **The suite has not yet run
    on macOS since 2026-09-07**, so the first Mac session runs it before either branch
    merges.
- **Phase B — on `sw-mba`:**
  1. **Measure first.** Store a Keychain item from a test binary, rebuild, read it back,
     and see whether macOS asks for access again. Then do the same across a `brew upgrade`.
     This answers whether the $99/year Apple developer membership is needed for a stable
     signature.
     **Measured 2026-11-09 on `sw-mba`, and the answer is that every upgrade loses access.**
     Probe: one `security-framework` program built three times (three ad-hoc CDHashes, as a
     rebuild or `brew upgrade` produces), run over SSH with the login keychain unlocked and
     user interaction disabled, so a would-be dialog shows as an error:
     - The binary that wrote the item reads it silently. A rebuilt binary is refused
       (`-25293`). **So is the identical binary copied to another path** — and Homebrew
       puts every version at a new `Cellar/tui-do/<version>/` path, so even a stable
       signature might not be enough without measuring it.
     - A rebuilt binary's write *succeeds* (`SecItemAdd` → duplicate → `SecItemUpdate`),
       after which **neither binary can read the entry**. A naive "re-run `tui-do login`
       after upgrading" over SSH therefore leaves the entry unreadable to every binary
       until someone approves it at the Mac.
     - A rebuilt binary cannot delete the old entry (`-25244`, invalid attempt to change
       the owner). Apple's `security delete-generic-password` can, over SSH, so a manual
       way back exists.
     - Over SSH with the keychain *locked* (no `security unlock-keychain` first), every call
       fails: writes `-25293`, reads `-25300`. Claude Code's shell is in the same
       `Background` launchd session and sees the same thing. `keychain::read` must map
       `-25293` and `-25308` to `Locked`, not `Failed`.
     Not measured: what a Developer ID-signed binary does across a brew path change, and
     how often the GUI "Always Allow" dialog appears at the Mac (expected: once per upgrade).
     A locked keychain's reads answer `-25300`, the same as "no entry", so any future
     implementation could not tell the two apart over SSH.
  2. **Write `keychain::read`'s macOS arm.** Use `keyring` with only its Apple backend, or
     `security-framework` directly, whichever adds fewer crates; count them against
     `Cargo.lock` first. Map its errors onto the four `Lookup` outcomes. Tests go in
     `keychain.rs`.
  3. **Add `keychain::write`, and make `tui-do login` store the token there by default
     on macOS.** The config then carries no `token_file`. Add `--token-file` to keep the
     file route for people who copy configs between machines. If step 1 shows a prompt on
     every upgrade, revisit the default before release.
  4. **Hand-check on a clean setup.** Clear *both* path families
     (`~/Library/Application Support/tui-do` and the stray Linux-style `~/.config/tui-do`
     and `~/.local/share/tui-do` the old keys script left), then `brew install` → `tui-do
     login` → sync.
- **Phase C:** release v1.2.0, move the tap to it, and repeat the clean-setup check.
**The seam is built, 2026-09-14; the Security.framework calls are not.** Strictly additive,
and the order is **`TUI_DO_API_TOKEN` → keychain → `token_file` → inline** — corrected from
the keychain-first order this entry used to state, for the reasons now in
`md/2026-09-07-credential-storage-design.md`.

**What landed.** `crates/tui-do-core/src/config/keychain.rs` is the platform seam, in the
shape the macOS port proved rather than a trait — a `cfg`-selected function pair, since
`URL_OPENER` is two constants and a `cfg` and Phase 5's `MarkdownRenderer` trait was dropped
for being an abstraction over one implementation. `Config::resolve_token` is the four-source
chain, returning the token, **which source answered**, and any note worth printing once;
`api_token` is now a thin wrapper over it, so the only production call site (`build_sync`)
was the only thing that had to change. Eight tests, clippy clean, 726 passing.

**The four outcomes are the actual design content, and they are implemented.** `Unavailable`,
`Absent` and `Locked` all fall through; only `Failed` stops the search, because quietly
substituting a different credential is how somebody ends up authenticated as the wrong
account. `Locked` is the one that falls through *and says so* — the runtime now surfaces it,
so a locked ring reports "unlock your keyring" instead of "no API token configured", which
is the diagnosis the design note says the user cannot otherwise reach.

**Entries are keyed by server URL**, not by a fixed name: prod and dev are two tokens and a
single `tui-do` entry would hand the wrong one to whichever config was loaded.

**What is left is one function, and it cannot be written here.** `keychain::read` answers
`Unavailable` on both arms today. The macOS arm needs `keyring` (or Security.framework
directly) and the mapping from its errors onto the four outcomes. **This workstation cannot
compile it** — only `x86_64-unknown-linux-gnu` is installed, there is no rustup, and Apple's
SDK is not redistributable, which the release workflow already says. So that arm wants a
session on the Mac, where it can also settle the one unmeasured fact the money question turns
on: whether macOS re-prompts for Keychain access after a rebuild.

**The Linux arm is deliberately not a gap.** 53 net-new crates and a second async runtime,
for a Secret Service that is absent on every headless box in the fleet and locked on most of
the rest. Leaving it `Unavailable` permanently would be a fine outcome.
**Decided 2026-11-09: it stays `Unavailable` permanently.** Linux keeps `token_file` at
`0600`, written by `tui-do login`. Item 8 is now macOS-only.

The original entry follows, because its measurements are what the above rests on.

The musl worry turned out to be the wrong question, measured 2026-09-08: there is no
libsecret in this at all, and `keyring v3.6.3` offers three Linux backends that link three
ways. `async-secret-service` reaches the Secret Service through `zbus`, in pure Rust, and
links **no** C library — where `sync-secret-service` links `libdbus-1` and `libsystemd`, and
`linux-native` is the kernel keyring, which does not survive a reboot and is not what
"keychain" means to a user.

Two things left before code:

- **Confirm the static musl link in a container.** The workstation cannot: gnu target only,
  no `musl-gcc`, no `rustup`, and Docker's daemon is inactive with the user outside the
  `docker` group. Very likely fine — a backend linking no C library has nothing to fail to
  link — but "very likely" is what this note said about OAuth once.
- **Establish whether zbus's default features can be dropped.** `zbus v4.4.0` pulls
  `async-io`/`async-executor`/`blocking` even with keyring's `tokio` feature on, so the
  pure-Rust path currently means **two async runtimes** in the binary and 53 net-new crates
  against the present 412. That may change which backend is worth having.


**9. ~~`tui-do login` — it does not exist, and it is the cheap half of the macOS goal.~~
Built 2026-09-14.** The binary has **four** subcommands now. `crates/tui-do/src/login.rs`
asks for the server, prints and opens Vikunja's API-token page, reads the token without
echoing it, **checks it against `GET /user`**, and only then writes the config and the token
at `0600`. Driven against dev end to end: a good token answers *"Signed in as admin"*, a bad
one is refused with the `other → user` hint and **nothing is written**, and a second login
over a hand-tuned config preserved `interval_seconds: 42` and a quick action. 718 tests pass
and clippy is clean.

**Three decisions taken while building it, each recorded where it belongs rather than only
here.**

**The token source order is `TUI_DO_API_TOKEN`, then keychain, then `token_file`, then
inline** — *not* the keychain-first order
`md/2026-09-07-credential-storage-design.md` decided on 2026-09-08. That note now carries the
correction and the argument: an explicit act beats ambient state, and of the four sources the
environment variable is the only one that is an act rather than a setting. Keychain-first
would have let a stored credential silently beat `TUI_DO_API_TOKEN=tk_x tui-do`, which is the
"silent precedence surprise" that same note forbids. **Item 8 must implement this order**, and
it is the one thing about item 8 that is now fixed rather than open.

**No new dependency.** The hidden input is `crossterm` in raw mode — already in the crate for
the interface — rather than `rpassword`. Bracketed pastes arrive as one `Paste` event and
unbracketed ones as a run of `Char`s, and both are handled, because a pasted token is the
expected input rather than the exotic case.

**The deep link to the token page is unverifiable and is treated as such.**
`/user/settings/api-tokens` is a *front-end* route, and Vikunja's SPA answers the same
`index.html` for every path it owns — which is exactly how the credential note reached a
wrong conclusion about OAuth once. Probing it would prove nothing, so the breadcrumb
*Settings → API tokens* is printed beside the link and the route is documented as unprovable
at the one place it is written down.

**One defect found by driving it, which no test would have caught.** With stdin piped and no
`--url`, the server prompt consumed the piped token as the URL and the token read then hit
end-of-input — so the command failed with *"no token given"* while naming a server nobody
typed. Piped stdin now requires `--url` and says so. **The general lesson is the one the
macOS plan already taught: a green suite is not a driven command.**

**What it did to the README.** The setup section is now `tui-do login`, with the
`printf`/`chmod`/`$EDITOR` dance moved into a collapsed "by hand instead" block rather than
deleted — it is still true, and it is what the command does for you. *"There is no first-run
wizard"* is gone, and the error a first run actually hits (`no config at …`) names the
command instead of describing the YAML to write.

*(raised 2026-09-13)*
Verified rather than assumed at the time: the binary had **three** subcommands — `add`,
`migrate`, `completions`. Item 8 and `md/2026-09-07-credential-storage-design.md` both talked
about `tui-do login` as though it were a place to put things. There was no such place yet.

**Build it for both platforms, decided 2026-09-13.** The first instinct was macOS-only,
since the goal that prompted it is a Mac one. Wrong instinct: the command's job is *writing
the config file for you*, and hand-editing YAML is no more pleasant on a Pi. Same command,
same prompts, same order; only where the token lands differs, which is exactly what the
platform seam in `CLAUDE.md` is for.

```
tui-do login
  ├─ "Server URL?"                    → writes config.yaml for you
  ├─ opens the browser at the server's API-token page
  ├─ you paste the token back (hidden input)
  └─ stores it:  token_file, mode 0600, written right the first time
                 (macOS → Keychain was dropped 2026-11-09; see item 8)
```

**What it is worth is the first-run experience, not the storage.** It deletes the `printf`,
the `chmod`, and the `$EDITOR config.yaml` — which is three of the six steps the README's
"REQUIRED — First time setup" currently asks for, on both platforms. It also gives the
README's honest "there is no first-run wizard" note something to become.

**And it is where OAuth lands later**, without displacing anything: the paste step
disappears and everything the user learned stays true. That was already the argument for
naming it now (item 7); this entry is only recording that naming it is all that has
happened.

---

## The macOS auth goal, and what it actually needs

*(raised 2026-09-13, from a discussion that is not otherwise written down)*

**The goal, in the owner's words:** hand-editing config files and `chmod` from the CLI is
not a Mac-like experience, and making the macOS auth experience Mac-like is the primary
goal of the port from here.

Three clarifications came out of that discussion and are worth keeping, because the notes
above mix them together and that is most of the confusion:

- **"Where the token lives" and "how you got the token" are different questions.** Keychain
  is storage. OAuth is sign-in. The Mac goal is entirely a *storage* problem plus item 9,
  and neither is blocked on the Vikunja spec PR that OAuth waits for.
- **No Apple Developer Program membership is required**, and no third party is involved.
  Keychain access is an ordinary OS API available to unsigned binaries. What the $99/year
  would buy is narrower: a stable code-signing identity, so the Keychain permission prompt
  is not re-asked after every upgrade, and Gatekeeper clearance for a browser-downloaded
  binary — which does not bite while the Homebrew formula builds from source.
  **Unmeasured:** whether the re-prompt actually happens on upgrade. Store an item, rebuild,
  read it back, see whether macOS asks. Cheap, and it is the only fact the money question
  turns on.
- **Split item 8 by platform.** macOS Keychain is always present and always unlocked at
  login, and costs a handful of crates. Linux's Secret Service is frequently *absent*
  (every headless box in the fleet) or *locked*, and costs 53 net-new crates plus a second
  async runtime. Building the macOS half alone delivers the whole stated goal and leaves
  the expensive, unmeasured Linux half unbuilt — possibly permanently, which would be a
  fine outcome.


## How this scales — the five tiers

*(worked out 2026-09-13; the frame items 3–6 and 10 sit inside, not a task of its own)*

**Written for the MCP server, which was dropped on 2026-11-09.** Tier 2's "four agent
processes on one store" was four `tui-do mcp` connectors. Without them, the shared-store
case is `tui-do add` plus the interface, which is short-lived and nowhere near the 312
requests per 5 minutes below. The lease drops from "the only new work" to "not needed
unless something long-lived joins the interface". **The pull-cost leads further down are
independent of MCP and still stand.**

The process model is in **`md/2026-09-08-mcp-process-model.png`**, tracked beside this file.
Read it first — everything below is that diagram extended outwards.

**The lease, in one paragraph.** Several agent processes share one SQLite store on one
machine. A *lease* — a row in `sync_state` naming a process id and an expiry — elects
exactly one of them to be the only one allowed to talk to Vikunja. It is **not** protecting
the database; SQLite already does that with `journal_mode = WAL` and `busy_timeout = 5000`.
It protects the *server*, because the damage it prevents happens on the wire, in the gap
between reading an outbox entry and marking it sent — a gap no database lock covers. Without
it, four processes read the same pending `CreateTask` and four identical tasks land in
Vikunja.

**tui-do already has this mechanism in the wrong place.** `RUNNING`, an `AtomicBool`, stops
two sync passes overlapping *inside one process*. It works perfectly and is invisible to a
second process, because it lives in memory. The lease is that flag moved into the database
where others can see it — a new row, not a new table.

```
  TIER 1  one person, several machines                     WORKS TODAY
  ----------------------------------------
     sw-x1       [store] --+
     x1-omarchy  [store] --+-->  Vikunja  <-- the only shared thing
     sw-pi       [store] --+
     Each machine keeps its own cache. r / R reconciles.

  TIER 2  one person, several agents, one machine          THE ONLY NEW WORK
  -----------------------------------------------
     agent x4  -->  [ one store + LEASE ]  -->  Vikunja
     The lease, and nothing else. Note the open interface is a writer too.

  TIER 3  one person, agents on several machines           FREE
  ----------------------------------------------
     sw-x1       [store + lease] --+
     x1-omarchy  [store + lease] --+-->  Vikunja
     A lease belongs to a FILE, so each machine's is independent. They
     reconcile at the server exactly as two people would. Nothing to build.

  TIER 4  a team                                           NEEDS BOT USERS
  --------------
     Steve  [store + lease] + agents --+
     Alice  [store + lease] + agents --+-->  Vikunja
     Bob    [store + lease] + agents --+
     Architecturally identical to Tier 3, repeated per person.

  TIER 5  enterprise, several teams                        THREE THINGS BREAK
  ---------------------------------
     The same shape again, N times over. See below.
```

**Tier 4's blocker is attribution, not concurrency.** The concurrency was solved in Phase 2
— `Task::merge_onto` already assumes several machines writing to one server. What fails is
*identity*: if an agent acts as its owner, the board says **Steve** filed the task and
nobody in review can tell agent work from human work.

### Identity decides everything else

The two options are not independent of the diagram, because **the store caches what one
user can see**:

```
  OPTION 1 - agents act as YOU         OPTION 2 - each agent is a bot user
  ----------------------------         ----------------------------------
  one Vikunja user                     many Vikunja users
  one API token                        many tokens
  ONE store  <-- shareable!            MANY stores <-- nothing to share
  agents share it -> lease works       each agent syncs alone
  cheap: one sync loop, one cache      N x sync loops, N x 3,877 tasks
                                       on disk, N x server load
```

One identity is what buys the shared store; the shared store is what makes the lease worth
having. Change the identity model and the diagram comes apart. For a single-user homelab,
option 1 is plainly right — which is what `md/2026-09-08-mcp-server-design.md` §9 already
chose, with `AgentIdentity::Bot` written down beside it as the honest, more expensive route.

### The lease is a cost argument before it is a correctness argument

**Measured against the code on 2026-09-13, not estimated.** `spawn_sync_timer`
(`runtime/mod.rs:695`) fires `Pass::Full` every interval, and `Sync::once` — what startup
calls — is `pass(Reach::Full, ..)`. So **every process pulls all 78 pages every five
minutes**, plus another 78 at startup. Not a cheap delta: the whole listing, ~3,877 tasks,
about 15 seconds — **measured at 25.0 s on 2026-09-13**, 78 pages and 83 requests against
a cold store, so the numbers below understate the cost by two thirds.

That is deliberate and should not be "fixed" by shrinking it. **Only a full pull may
delete** — a filtered listing cannot tell "unchanged" from "deleted elsewhere" — and
`CLAUDE.md` records the decision of 2026-08-28: *"Startup and the timer stay full."*

**What that costs at the configuration this is actually for** — three MCP connectors plus
an open interface:

```
   4 processes x 78 pages = 312 requests every 5 minutes
   4 processes x 25s      = 100s of server work per 300s window  (measured)

   |####################|........................................|
   0min               1min                                     5min
   #### Vikunja busy      .... idle

   Busy one minute in every five, re-sending data it already sent.
   Opening the laptop fires all 312 at once.
```

**And at Tier 4/5**, 10 people x 5 agents = 50 processes:

```
   50 x 78 = 3,900 requests / 5 min  ~= 13 req/sec sustained
   50 x 25s = 1250s of work per 300s window  (measured)

   The polling alone exceeds capacity. The server never catches up,
   before anybody does any actual work.
```

**The local file is loaded too, and in the worst possible way.** Each of those pulls writes
~3,877 upserts into the *same* SQLite file, in page-sized transactions. N processes x 78
write transactions per interval, all contending for one write lock — which is precisely
when (b) above loses its snapshot. The two problems feed each other: more pulling means
more writing means more `SQLITE_BUSY_SNAPSHOT`.

**The point that makes this decisive: with a shared store, N-1 of those pulls are pure
waste.** All N processes fetch the same rows into the same file. One pull already serves
everyone.

```
   WITHOUT THE LEASE             WITH THE LEASE

   [proc] 78 pages --+           [proc] 78 pages --+
   [proc] 78 pages --+           [proc]            |
   [proc] 78 pages --+--> DB     [proc]            +--> DB
   [proc] 78 pages --+           [proc]            |
                                                   +
   312 requests                  78 requests
   4 copies of the same data     one copy, shared
```

So the lease is not only a correctness fix for duplicate writes. **It removes three
quarters of the traffic at four processes**, and it does so without giving up the
deletion-detection that makes the pull expensive in the first place. That argument holds at
Tier 2, not only at scale.

### Making the pull cheaper — four leads, two of them easy

*(raised 2026-09-13, from asking why 10-year-old archived tasks are re-read every
five minutes. They are not — see the correction first.)*

**The premise correction, because it changes what to optimise.** Archived projects' tasks
are **not in the listing at all**: measured in BUG-15, an unfiltered `GET /tasks` returned
3,879 tasks across 78 pages and **none** of the four belonging to an archived project. They
cost nothing per pull because they are never fetched — and by the same token a store that
lost them never gets them back, and a fresh install never sees them. What actually fills the
listing is **done tasks: 1,942 of 3,877, half the payload.**

**The rule that rules out the obvious fix.** A filtered listing can never be swept: "absent"
and "did not match the filter" are indistinguishable, which is exactly why
`Reach::Incremental` exists and is forbidden from deleting. Filtering the full pull
reintroduces BUG-15 by hand. **So the lever is frequency, not content.**

**Lead 1 — pull full rarely, incremental often.** *(easy, no new anything)*
The timer runs `Pass::Full` every interval. Run `Incremental` on the timer and `Full` on a
much longer schedule (startup, plus hourly or daily), and the cost drops ~99% — 288 full
sweeps a day becomes one. The honest cost is that a task deleted elsewhere can take up to
that interval to disappear rather than up to five minutes; `R` still forces it. That is a
scheduling change, not a protocol one, and it does not weaken deletion detection — it
reschedules it.

**Lead 2 — stop rewriting rows that did not change.** *(easy, and separate from lead 1)*
`upsert_task` (`store/tasks.rs:448`) is an unconditional
`INSERT ... ON CONFLICT (id) DO UPDATE SET` over **every column**. Nothing compares
`updated` first, so all ~3,877 rows are rewritten on every pull whether or not a character
changed — roughly 1.1 million row writes a day against an idle server. A
`WHERE excluded.updated > tasks.updated` guard skips nearly all of it.

This is the *local* half of the cost and it compounds (b) above: every one of those writes
is contention on the one write lock, which is precisely when a deferred transaction loses
its snapshot. Lead 1 cuts the network cost; lead 2 cuts the disk cost; they are independent.

**Lead 3 — webhooks, unmeasured.** Vikunja has them and nothing here had noticed:
`GET /webhooks/events`, `PUT /projects/{id}/webhooks`, and an account-level
`/user/settings/webhooks`. If a `task.deleted` event exists, deletions could arrive as they
happen instead of being inferred from a sweep.

**The first experiment is one request:** `GET /webhooks/events` against dev, and read the
list. The spec does not enumerate the event names — which is exactly the shape of thing this
project has already got wrong once by reading a document instead of asking the server.

Two caveats that keep it from being a silver bullet, both worth knowing before spending time
on it. A webhook needs somewhere to arrive, and a laptop has no address — less absurd on the
tailnet, where Serve already fronts Vikunja, but a deployment change rather than a code
change. And **push is an optimisation, reconciliation is the guarantee**: a laptop asleep or
offline misses events silently, so a periodic full sweep stays necessary whatever webhooks
do. They make it rare; they do not remove it.

**Lead 4 — a scoped sweep, for completeness.** Fetch `done = false` (≈39 pages rather than
78) and sweep only against local tasks that are also `done = false`. The subtlety that makes
it a design job: a task marked done *elsewhere* also vanishes from that listing and would be
wrongly deleted, so it needs a second cheap lookup to separate "deleted" from "now done".
Possible, not worth doing before leads 1 and 2.

**Revisited 2026-11-09, from "I have 179 active tasks but `R` says nearly 3,900".** The
author's store held 178 open and 3,774 done (3,952 total, ~79 pages). Almost all of it is
history rather than use: 3,584 tasks were created in the May 2026 import and 1,794 were
completed in the November cleanup, against an organic rate of ~50-95 new tasks a month — so
the listing grows by roughly 1,000 tasks, ~20 pages, a year. The progress line now reads
`3952 tasks (178 open)` so the number stops looking wrong. **Lead 1 done 2026-11-10:** the timer pulls incrementally and in full at startup
and then hourly, through `LAST_RECONCILE`. Lead 2 waits on measuring whether attaching a
label or an assignee moves a task's `updated` on dev. **Status before that: none of leads 1-4 was
done** — the timer still runs `Pass::Full` every `interval_seconds` (300), and the upsert
still has no `updated` guard — and none is urgent at this size. Revisit when `R` or the
timer's pass is felt as slow; do lead 1 first, since the timer, not `R`, is what repeats
the full sweep 288 times a day, and lead 4 only after it.

### What actually breaks at Tier 5

1. **Labels are one global pool.** Item 3 stores agent state as `agent:todo`,
   `agent:in-progress`, `agent:in-review`, `agent:scrapped`. Vikunja shares its label pool
   across *every project and every user on the instance*. Fine for one person; at fifty
   teams it is one namespace with no way to scope a workflow. **This is a second and
   stronger argument for item 4** — a bucket belongs to a view, and a view to a project, so
   buckets scope correctly where labels cannot.
2. **Token provisioning.** Hand-minting a token per person and per bot, ticking seven
   permission boxes each time, does not survive fifty people. That is where OAuth stops
   being a convenience and becomes the provisioning mechanism — a different argument for
   item 1 than the one recorded there.
3. **Attribution.** Bot users, per above, at a store and a sync loop each.

### The principle, and the honest limit

**tui-do scales by staying per-person.** Vikunja is the thing that scales to a team and it
already does that job. The temptation at Tier 4 will be to make one tui-do store serve
several people; that is rebuilding Vikunja, badly, on SQLite.

**SQLite shared across processes is a one-machine trick.** Fine for a handful of agents on
one laptop, not a server architecture. The `localhost:7777` daemon in the diagram's
bottom-right is the natural ceiling — one machine, one owner, many agents, one process
holding the store and the network — and at that point the lease is unnecessary because
there is one writer by construction. Item 10(e) argues that ceiling arrives sooner than the
diagram implies.

### Still open

- ~~**How long is the lease?**~~ **No length, 2026-12-24:** the kernel frees a file lock when
  its holder exits. The question as it stood: too short and a full pull (78 pages, **25s measured** against dev) loses it
  mid-sync; too long and a crashed agent blocks the network for that long. The diagram says
  `expires 12:04:30` without naming the interval. Choose it deliberately.
- **An agent that holds the lease and dies mid-send.** The expiry frees the lease, but the
  entry it was sending may or may not have reached Vikunja. That is BUG-19's shape exactly,
  and `Sync::create_or_adopt` exists to handle it — confirm it covers this path rather than
  assuming.

---

## Launch and outreach

**Decided 2026-09-13: spend nothing that can only be spent once.** "Another TUI to-do
client" is a crowded story, made worse by the `gouveags/tui-do` name collision. "An agent
files its own tasks into a self-hosted server and the terminal client picks them up" is a
different story, and it needs item 3 shipped. So the one-shot channels are held.

**Needs a new decision, 2026-11-09.** The plan below held every one-shot channel for an
MCP launch that will not happen, and Vikunja's own MCP server now tells the "agent files
into self-hosted Vikunja" story better than tui-do could. The channels are still unspent.
What they are being held *for* is undecided.

**Held for the MCP launch (item 3):** Show HN, `r/selfhosted`, a `community.vikunja.io`
follow-up, `r/rust`. Spend them together, frame on the agent rather than the TUI, and
pre-empt the name collision in one line — the analysis is in `CLAUDE.md` and it costs a
sentence to own it and a derailed thread not to.

Lead into the README's data-loss warning and the public `bugs.md` rather than softening
them. On those audiences an open defect list reads as credibility.

**Done 2026-09-13:** GitHub topics, homepage, Discussions with a pinned welcome post, and
the social preview card (`docs/demo/social-preview.png`, uploaded by hand — GitHub exposes no
API for it).

**Blocked until 2027-02-24: `rothgar/awesome-tuis`.**
[#890](https://github.com/rothgar/awesome-tuis/pull/890) was **auto-closed by their bot**,
not reviewed by a person: the list requires a repository to be at least **six months old by
first commit**, and tui-do's first commit is `603a331`, 2026-08-24. The branch and the fork
are still there, and the bot says the status table refreshes on reopen or push — so this is
`gh pr reopen 890 --repo rothgar/awesome-tuis` on or after **2027-02-24**, not a rewrite.

Worth knowing before submitting anywhere else: **a minimum age bar is a category of rejection
nothing in the repository can fix.** Check for one before spending the effort, the way
`awesome-selfhosted`'s scope was checked rather than attempted.

**Ruled out:** `awesome-selfhosted`. Its scope is "network services and web applications
which can be hosted on your own server(s)" — tui-do is a client, not a hostable service, so
it does not qualify. Checked rather than attempted.

**Weaker than assumed:** This Week in Rust. Crate of the Week nominations are taken on the
users.rust-lang.org forum rather than on GitHub, and self-nomination is discouraged there.
It needs someone else to nominate, or a blog post to submit instead.

**Left to do by hand:** Terminal Trove (web form, no submission repo exists), and a
Mastodon post.

**The referrers say where the value is**, measured 2026-09-13 and worth re-reading before
the next push: `community.vikunja.io` 40 views / 5 uniques, `github.com` 17/6,
`vikunja.io`'s integrations page 3/3. The forum post did nearly all the work and the
integrations listing sends almost nothing — which is the argument for saving the forum
follow-up for when there is something to say.

Baseline to measure against: **7 stars, 104 views / 27 uniques over 14 days.**

```sh
gh api repos/sjwasko/tui-do/traffic/popular/referrers   # which channel actually worked
```

---

## Announced publicly, and therefore owed

From the launch post on `community.vikunja.io`, 2026-09-07. These were said out loud, so
they are commitments rather than ideas.

| | status |
|---|---|
| macOS port | **done** — `v1.0.1`, plus a Homebrew tap. Item 2 is the remaining honesty gap |
| Agentic AI | `tui-do add` with `--dry-run`/`--tokens` and `skills/tui-do/SKILL.md`. 3a dropped 2026-12-24; the README points to Vikunja's MCP server for the rest. **No MCP server** (decided 2026-11-09) — Vikunja's official one covers that, and a follow-up on the forum should say so |
| Comments | read and add, for v1.3.0; no edit or delete |
| Subtasks | not started |
| WSL support | not started; Windows is currently answered with "use WSL". *Decided 2026-11-10: left as is for v1.2.0.* Untested; the likely gap is `o`, which sees WSLg's display and tries `xdg-open` rather than copying |
| A standalone version, with no Vikunja backend | not started, and the largest of these by far — it means a second source of truth behind the store, and it should get a design note before any code |

---

## Owed at the next publish

- ~~**The key remap (item 13) must ship as `v1.2.0`, or `KEYS_CHANGED_IN` must change.**~~
  **Shipped as v1.2.0, 2026-11-10,** with the notes on its release page. The
  startup notice's `o` links to `releases/tag/v1.2.0`, pinned in
  `crates/tui-do/src/runtime/mod.rs` so someone who skips a release is still sent to the notes
  that explain the change. Those release notes also need a "Keys changed" section at the top,
  because that page is what the notice sends people to. The README already says 1.2.0.

- **Done 2026-11-10: crates.io is published from the `v1.2.2` tag; 1.1.0 through 1.2.1 are skipped.**
  *Decided 2026-11-10, moved from v1.2.0 to v1.2.1 and then to v1.2.2 the same day, as each
  review found more.* crates.io holds 1.0.1. Because `tui-do-core` and `tui-do-ui` 2.0.0
  were never published, every change since the `v1.1.0` tag rides in 2.0.0. `tui-do-api`
  is 2.0.0 too as of 1.2.2 (`ApiError` and `TaskReminder` changed). So the publish is
  `tui-do-api`, `tui-do-core` and `tui-do-ui` at 2.0.0 and `tui-do` at 1.2.2, in the order
  `CLAUDE.md` gives, from a checkout of the tag. Published that way on 2026-11-10 from
  x1-omarchy, with a token scoped to publish-update on `tui-do*`.

---

## Open defects

Tracked in full in `bugs.md`; listed here only so this file is a complete picture.
BUG-7 is fixed. BUG-9 needs a decision, BUG-14 needs a measurement, BUG-2 is accepted and will
not be fixed. None are Critical.

Left alone by the v1.3.0 review, 2026-12-24:

- A date in the last hours of 9999-12-31 becomes 9999-12-30T22:00Z on the server when the task
  is next edited. `jiff` has no later instant.
- A task with more than 50 comments whose thread keeps answering 5xx stops each pull there. The
  next pull tries again.

---

## Documentation debt

- The three structural troubleshooting surfaces in `bugs.md` (`sync::push_with`,
  `runtime::add`, `update::apply_edit`) are still the worst places to debug. ~~**`runtime::add`
  is scheduled**: item 3's branch splits it into `resolve_or_explain` and `report` exactly as
  `bugs.md` §2 prescribes, because an MCP server cannot call a function that writes to the
  stdout it speaks JSON-RPC over.~~ **Unscheduled again 2026-11-09:** the MCP server was what
  forced the split. `bugs.md` §2's case for it stands on its own. The other two are untouched.

---

## Done

- **2026-11-09** — **Item 8 closed: no keychain anywhere.** Phase A shipped and merged:
  the Homebrew tap installs the v1.1.0 Apple Silicon release binary, the README and
  `CLAUDE.md` list macOS as supported, and macOS CI runs and gates on the test suite (975
  passing on `sw-mba`). Phase B's measurement showed every rebuild or `brew upgrade` loses
  Keychain access, so the Keychain was dropped and the token stays in `token_file`.

- **2026-11-09** — **Decided: no MCP server in tui-do.** Vikunja released an official MCP
  server upstream, which makes item 3b redundant. 3b, `tui-do mcp` and `crates/tui-do-mcp`
  are dropped. 3a (`list`/`show --json`) is kept, pending a decision. Item 10(e) is retired.
  The design note is marked superseded.

- **2026-09-14** — **Item 8's seam, and the token-source order.** `config::keychain` is the
  platform seam with its four outcomes implemented, and `Config::resolve_token` is the
  four-source chain that reports which source answered. What is left is `keychain::read`'s
  macOS arm, which this workstation cannot compile. **The half that could be verified here
  was built here and the half that could not was left as one function with a known
  signature** — which is the same split that made the macOS port cheap, applied deliberately
  rather than discovered.

- **2026-09-14** — **Item 9: `tui-do login` exists, on both platforms.** It writes the
  config, stores the token at `0600`, and checks the token against `GET /user` *before*
  writing anything — which turns the project's most confusing failure (a token missing
  `other → user`, which reads like a wrong token rather than an incomplete one) into a
  sentence while the user is still looking at the permission checkboxes. No new dependency;
  the hidden input is `crossterm` in raw mode. The token source order was settled against the
  credential note and **the environment variable stays first**. Driving it found a defect the
  suite could not: piped stdin with no `--url` ate the token as the server URL.

- **2026-09-14** — **Item 10(b): `Store::write` opens an immediate transaction, and the
  deterministic two-connection test exists.** One line of production change, 85 of test.
  Reverting the line makes the test fail with extended code **517**, which is the only reason
  to believe it guards anything — an absent race and a test that cannot see it look identical
  otherwise. Both of the backlog's load-bearing assertions were checked and hold: `write()` is
  the only transaction site outside `schema.rs`, and all fifteen production callers take a
  `&Transaction<'_>` by a bound that makes it structural rather than coincidental. Two things
  the work corrected are recorded above: the cost argument's "one page per transaction"
  covered only the task upsert loop, and 10(c) is **not** proved for free by the same shape.

- **2026-09-13** — **Item 10(a) closed with no code: the MCP crate's sequential-write
  requirement is written down.** It is in `md/2026-09-08-mcp-server-design.md` §5, §7 and
  §10 — the last of those as a test that asserts it — and in `bugs.md` BUG-2, whose
  acceptance was re-argued against BUG-22, BUG-23 and the absence of any ~50 ms floor for an
  agent, and **still holds**. Nothing under `crates/` was touched and `crates/tui-do-mcp`
  still does not exist, which is exactly why this was cheap: a constraint costs nothing while
  the code it constrains is unwritten, and is a retrofit the moment it is not.

- **2026-09-13** — **macOS is driven, and the README's platform claim is backed.** Rendering
  including tmux, keybindings, sync from inside the interface, sleep/wake, and `o`'s copy
  branch over SSH, across Terminal.app and iTerm2. Procedure and results in
  `md/2026-09-08-macos-test-plan.md`; `md/2026-09-07-macos-port.md` §5 no longer sets the
  limit of the port.

  Worth keeping: **OSC 52 works in Terminal.app**, where that plan's §4 predicted it would
  not and said the finding would become a README caveat. It needs none. A prediction written
  down and then measured is the only reason anyone can tell the difference between a caveat
  that is true and one that was inherited from folklore.

- **2026-09-08** — **Vikunja PR #3837 opened**: swagger annotations for the two OAuth 2.0
  endpoints, which are served and were in none of the 126 documented paths. Regenerated
  with `mage generate:swagger-docs`; `mage lint` clean, `gofmt` clean, the package tests
  pass. Two corrections to the drafted annotations came out of reading their source rather
  than assuming: the token endpoint is `@Accept json`, matching upstream's own comment that
  v1 binds JSON and v2 takes the form body (v1 *does* bind a form body — measured — and the
  PR hands them that fact rather than deciding it for them); and authorize's `403` is
  `models.Message`, not `web.HTTPError`, because it comes from `echo.NewHTTPError` with a
  string, which `error_handler.go` wraps as `{"message": …}`. The handoff's fallback import
  path for `web` was also wrong — it is `code.vikunja.io/api/pkg/web` — but `swag` resolved
  the bare `web.HTTPError` through `--parseDependency`, so it was never needed.
- **2026-09-08** — README's first-time setup now covers macOS directly rather than making a
  Mac user translate Linux paths, and both config examples use a relative `token_file`,
  which is portable across platforms and machines.
- **2026-09-08** — **tui-do is listed on Vikunja's External Integrations page.** PR #399,
  invited by kolaente on the announcement thread and merged by him the same day; live at
  `vikunja.io/docs/integrations/`.

  Worth keeping: the first push carried the PR title and body *inside* the file, every
  line indented two spaces, because the entry and the PR metadata were handed over as one
  block and pasted together. kolaente requested changes on it. That is the paste-mangling
  failure in CLAUDE.md's "Driving another box by hand", arriving somewhere that section
  does not cover — a browser textarea rather than a remote terminal. The fix was the same
  one that section already prescribes: build the file and move it, do not retype it.
- **2026-09-08** — the credential note's "OAuth is unavailable" finding corrected: the
  authorization server is live on `v2.5.0`.
- **2026-09-07** — macOS port, `v1.0.1`; crates.io names claimed; the naming question
  against `gouveags/tui-do` settled in favour of keeping it.
