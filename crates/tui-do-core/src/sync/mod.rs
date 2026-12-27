//! The sync engine: the only thing in tui-do that talks to the server.
//!
//! It runs in two directions and they are deliberately separate calls.
//! [`Sync::push`] drains the outbox, oldest entry first. [`Sync::pull`] refreshes the
//! store from the server. [`Sync::once`] does the first and then the second, which is
//! the order that matters: sending local changes before reading means the answer already
//! contains them, instead of arriving stale and having to be skipped.
//!
//! Nothing here decides *when* to run. The effect runtime owns the timer, because a
//! sync engine with its own loop inside it is a second scheduler to reason about and
//! the one thing this architecture is trying to avoid is code that decides for itself
//! when to block.
//!
//! # A failed push blocks one subject rather than the whole queue
//!
//! Entries are ordered, and later ones assume earlier ones landed -- an edit to a task
//! the server has not been told about yet cannot be sent. That is a contract *within* a
//! subject, though, and not between subjects, which have no causal relationship. So a
//! transient failure blocks its own subject and the drain carries on; only a *rejection*
//! removes an entry, and it takes everything queued behind it for the same subject with
//! it, because those changes were built on a state the server has refused to have.
//!
//! One dependency crosses subjects and both paths have to know it: an `AttachLabel` built
//! on a `CreateLabel` has the *task* as its subject and carries the provisional label id
//! by value. A subject filter cannot see it, so [`references`] answers for it -- on the
//! rejection path, which discards it, and on the blocking path, which holds it back until
//! the label exists.
//!
//! # One entry is one request
//!
//! Every queued mutation maps to a single call, which is what makes a retry safe. An
//! entry that took two -- create the task, then attach its label -- could have the first
//! land and the second fail, and replaying it would create the task twice. The splitting
//! happens where the entries are written, in [`crate::store::Mutation::decompose`], so
//! that this loop never has to ask what has already happened.
//!
//! # What counts as permanent
//!
//! A 4xx is the server's considered answer and retrying it will get the same one, so the
//! change is rolled back and the user is told. Everything else -- a dropped connection,
//! a rate limit, a 5xx, an unparseable response -- keeps the entry. That last case is a
//! judgment call: a response we could not read may mean the write *did* land, so a retry
//! risks a duplicate. A duplicate task is an annoyance and a lost one is a bug report, so
//! the entry stays.

mod queue;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use tui_do_api::models::{Label, LabelId, ProjectId, Task, TaskComment, TaskId};
use tui_do_api::{ApiError, Client, Expand, TaskQuery};

use crate::error::Result;
use crate::store::{
    is_provisional_label, refused_create, Mutation, OutboxEntry, Store, Subject, CURRENT_USER,
    LAST_PULL, LAST_RECONCILE, PAGE_CAP,
};
use queue::DrainQueue;

/// How far back an incremental pull reaches beyond the watermark.
///
/// The watermark is stamped from *this* machine's clock and compared against the
/// server's `updated` column, so the two disagreeing by a few seconds is enough to drop
/// a task that changed in the gap — silently, and permanently, because the next pull
/// asks from an even later point. Reaching back re-fetches a handful of tasks that were
/// already stored, which costs one page and changes nothing: an upsert of a row that is
/// already right is a no-op.
const CLOCK_SKEW_MARGIN_SECONDS: i64 = 120;

/// Which direction a pass is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Sending queued local changes.
    Push,
    /// Reading the server's state into the store.
    Pull,
}

/// How much of the server a pull asks for.
///
/// The two differ in exactly one way that matters, and it is not speed: only a
/// [`Reach::Full`] pull can tell that something was *deleted*. A filtered listing names
/// what changed, and a task removed on another client changes nothing it could name — so
/// an incremental pull must not run the retain step, and the rows it leaves behind are
/// the price of not fetching seventy-eight pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    /// Every task the user can see, and delete every local row the listing did not
    /// mention. What startup and the timer ask for.
    #[default]
    Full,
    /// Only tasks the server says changed since the watermark, and delete nothing.
    ///
    /// Falls back to [`Self::Full`] when there is no watermark to ask from, which is
    /// every first run.
    Incremental,
}

/// Whether a pass waits out a failed entry's backoff.
///
/// A failed entry is retried on a schedule that retreats from five seconds to fifteen
/// minutes, which is right for a server that is down and wrong for a user who has just
/// fixed their network. Pressing `r` is information the program has no other way to
/// receive — they know something changed, and the queue does not — so a pass the user
/// asked for tries everything, and one that merely came round on a timer does not.
///
/// Measured on 2026-08-30 driving `md/MANUAL-CHECKS2.md` F7: a create that failed while
/// the address was unroutable came due fourteen seconds after the startup pass had looked
/// at it, so nothing tried again for five minutes, with the status line saying `failing`
/// and no key that would do anything about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backoff {
    /// Skip an entry until its `next_attempt_at`. The timer, startup, and the push that
    /// follows a write of its own.
    #[default]
    Respect,
    /// Try every entry, however recently it failed. What `r` and `R` mean.
    Ignore,
}

/// Which collection a pull is working through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Projects and their metadata.
    Projects,
    /// Labels.
    Labels,
    /// Tasks, which is the paginated one.
    Tasks,
}

/// What a push did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PushReport {
    /// Entries the server accepted.
    pub sent: usize,
    /// Entries the server refused, which have been rolled back.
    pub rejected: usize,
    /// Entries left queued for another attempt.
    pub deferred: usize,
}

impl PushReport {
    /// Whether anything is still waiting to be sent.
    #[must_use]
    pub fn is_complete(self) -> bool {
        self.deferred == 0
    }
}

/// What a pull did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PullReport {
    /// Projects stored.
    pub projects: usize,
    /// Labels stored.
    pub labels: usize,
    /// Tasks stored.
    pub tasks: usize,
    /// Tasks left alone because they have unsent local changes.
    pub skipped: usize,
    /// The oldest `updated` among the tasks this pull skipped, if any.
    ///
    /// The watermark is held back to this, so the next incremental pull asks for them
    /// again once the queued change has settled.
    pub oldest_skipped: Option<jiff::Timestamp>,
    /// Rows removed because the server no longer has them.
    pub removed: usize,
    /// Which kind of pull this was, so the interface can say so.
    ///
    /// Worth reporting rather than inferring: "`r` did not remove the task I deleted in
    /// the browser" is a reasonable thing to be confused by, and the answer is which
    /// pass ran.
    pub reach: Reach,
}

/// What a full pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// The push half.
    pub push: PushReport,
    /// The pull half.
    pub pull: PullReport,
}

/// Something worth telling the UI about.
///
/// The effect runtime turns these into `Msg`s. They are a plain enum rather than a
/// callback so that the engine has no idea a UI exists.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncEvent {
    /// A pass began.
    Started(Phase),

    /// A pull is working through a collection.
    Progress {
        /// Which collection.
        stage: Stage,
        /// How many rows have been stored so far.
        stored: usize,
        /// How many pages there are, when the server said.
        pages: Option<u32>,
    },

    /// A push is working through the outbox.
    ///
    /// A variant of its own rather than another [`Self::Progress`]: that one counts rows
    /// *stored* by a pull, which go up, and this counts entries still to send, which go
    /// down. Throttled to one per quarter second, so a pass shorter than that emits
    /// none and [`Self::Pushed`] remains the word on how it ended.
    Sending {
        /// How many entries were queued when the drain picked its next one -- blocked
        /// and backed-off entries included, which is what "queued" means everywhere else.
        remaining: usize,
    },

    /// A queued edit was written over a change someone else had already made.
    ///
    /// Only for a *true* collision: the user changed a field, and so had another client
    /// since this box last pulled. The user's value wins -- refusing it would lose what
    /// they just typed, and they are the one sitting there -- but overwriting someone
    /// silently is how a fleet loses work nobody can account for.
    ///
    /// A [`Subject`] rather than a `TaskId` because a label is overwritable on exactly
    /// the same terms: `POST /labels/{id}` replaces the label from the body, there is no
    /// conditional write to ask for, and two boxes renaming one label collide the way two
    /// boxes renaming one task do.
    Overwrote {
        /// What was written.
        subject: Subject,
        /// The names of the fields whose concurrent change was overwritten.
        fields: Vec<String>,
    },

    /// A full pull found these tasks gone from the server, and removed them here.
    Vanished {
        /// What they were called.
        titles: Vec<String>,
    },

    /// The server refused this comment, and [`Self::Rejected`] follows to say why. The
    /// rollback took the store's only copy of what the user wrote.
    CommentRefused {
        /// The task it was for.
        task: TaskId,
        /// The comment, as the HTML that was sent.
        comment: String,
    },

    /// The server refused a queued change, which has been rolled back.
    ///
    /// The only event the user must be shown: their edit has just disappeared from the
    /// screen and they are owed an explanation.
    Rejected {
        /// What the change was about.
        subject: Subject,
        /// What the change was, as [`Mutation::kind`] spells it.
        kind: String,
        /// What the server said.
        message: String,
    },

    /// The server accepted a create and named the thing it created.
    ///
    /// A created task or label carries a provisional, negative id until the server
    /// answers, and the store swaps it for the real one. Anything still holding the
    /// provisional id is then holding an id no server has ever seen: an edit made against
    /// it is sent as `POST /tasks/-14` and comes back `404 This task does not exist`. The
    /// interface is one such holder — its list, its selection and its undo stack — so the
    /// swap has to be told, not inferred from a later pull that a push-only pass never
    /// runs.
    ///
    /// A label has *more* holders than a task, which is why the two ids are a
    /// [`Subject`] rather than a `TaskId`: a label id sits on every task carrying that
    /// label, in the filter the user is looking at, in the undo stack — and, most easily
    /// missed, in an open `Modal::Labels`, which is drawn from a list it read before the
    /// server had named anything.
    ///
    /// Both fields are the same kind. A `Task` provisional is never answered by a `Label`
    /// assignment; a receiver may match the pair and ignore a mismatch.
    Adopted {
        /// What the thing was called locally.
        provisional: Subject,
        /// What the server called it.
        assigned: Subject,
    },

    /// The push half finished, whether or not a pull follows.
    ///
    /// Separate from [`Self::Finished`] because a push can be asked for on its own — an
    /// edit wants its one request sent, not seventy-eight pages fetched — and without
    /// this the interface would have no way to learn that the sending it was told about
    /// had ended.
    Pushed(PushReport),

    /// A pass finished.
    Finished(SyncReport),

    /// A pass could not complete. Queued changes are still queued.
    Failed {
        /// Which half failed.
        phase: Phase,
        /// What went wrong.
        message: String,
    },
}

/// What the server did with one entry.
enum Sent {
    /// A task was created, and this is the server's copy of it.
    Created(Box<Task>),
    /// A task was updated, and this is the server's copy of it.
    Updated(Box<Task>),
    /// A label was created, and this is the server's copy of it.
    ///
    /// Which may be the copy an *earlier* attempt of the same entry created: a retry
    /// reads before it writes, and what it finds is settled exactly as a fresh create is.
    LabelCreated(Box<Label>),
    /// A label was renamed or recoloured, and this is the server's copy of it.
    LabelUpdated(Box<Label>),
    /// A comment was posted, and this is the server's copy of it.
    Commented(Box<TaskComment>),
    /// It landed and there is nothing to store.
    Done,
}

/// Reconciles the local store with a Vikunja server.
#[derive(Debug, Clone)]
pub struct Sync {
    client: Client,
    store: Store,
    events: Option<UnboundedSender<SyncEvent>>,
    /// Whether a push is between its first request and its last.
    ///
    /// Read by the runtime when the user quits. Aborting a pass mid-*pull* is harmless --
    /// whole pages have been applied and the retain has not run, so the store is a little
    /// stale and the next pull fixes it. Aborting mid-*push* is not: the request may
    /// already have reached the server, and re-sending its entry creates the task a second
    /// time. Vikunja has no idempotency key. Both creates read before they retry, armed by
    /// a mark stored before the request leaves (BUG-19, BUG-33), but that read can adopt
    /// another box's same-titled task, so not sending twice is still the better defence.
    ///
    /// Reproduced by hand on 2026-08-31 with the dev container paused: two tasks, ids 3889
    /// and 3891, both `Bug #3 - pause container test`.
    pushing: Arc<AtomicBool>,
    /// Whether a push has ever ended by panicking. Set once, never cleared.
    ///
    /// A panicking push unwinds through [`Pushing`]'s `Drop`, so [`Sync::pushing`] reads
    /// false afterwards -- exactly as if the push had finished. It did not, and its last
    /// request may already have reached the server, so the runtime must not send the
    /// queue again on the way out (BUG-7, and the BUG-3 duplicate it would reopen).
    interrupted: Arc<AtomicBool>,
    /// The least time between two [`SyncEvent::Sending`]s. [`PROGRESS_EVERY`] unless a
    /// test asks for less.
    progress_every: Duration,
    /// Whether a request is on the wire right now, as opposed to the push reading or
    /// writing the store between two of them. Read by the runtime only to word what it
    /// prints when it gives up waiting at quit (BUG-23).
    requesting: Arc<AtomicBool>,
}

/// How often a push reports what is left.
///
/// BUG-21: a drain of 1,781 entries took 268 seconds, and with no event between `Started`
/// and `Pushed` the status line held 1781 the whole way. One event per entry would be as
/// many extra messages through the event loop as there are entries; a quarter second is
/// faster than anyone reads a counter.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How long a push waits for another process to finish its own.
///
/// Longer than one request may take, and bounded because a holder can be suspended rather
/// than gone. What is left stays queued.
const PUSH_TURN_PATIENCE: Duration = Duration::from_secs(30);

/// Holds [`Sync::pushing`] true for as long as it lives.
///
/// A plain `store(false)` at the end of `push_with` would never run when the task is
/// aborted -- and an aborted push is the whole reason the flag exists. Dropping is the one
/// thing that still happens.
struct Pushing<'a> {
    running: &'a AtomicBool,
    interrupted: &'a AtomicBool,
}

impl<'a> Pushing<'a> {
    fn armed(running: &'a AtomicBool, interrupted: &'a AtomicBool) -> Self {
        running.store(true, Ordering::SeqCst);
        Self {
            running,
            interrupted,
        }
    }
}

impl Drop for Pushing<'_> {
    fn drop(&mut self) {
        // Dropped mid-unwind means the push panicked, possibly after a request went out.
        if std::thread::panicking() {
            self.interrupted.store(true, Ordering::SeqCst);
        }
        self.running.store(false, Ordering::SeqCst);
    }
}

/// Holds a flag true for as long as it lives.
struct Flag<'a>(&'a AtomicBool);

impl<'a> Flag<'a> {
    fn raised(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::SeqCst);
        Self(flag)
    }
}

impl Drop for Flag<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Sync {
    /// Whether a push is mid-flight right now.
    ///
    /// The runtime asks this before deciding whether to abort a pass at quit. See
    /// [`Sync::pushing`].
    #[must_use]
    pub fn is_pushing(&self) -> bool {
        self.pushing.load(Ordering::SeqCst)
    }

    /// Whether a push has a request on the wire right now, rather than being between
    /// two of them. See [`Sync::requesting`].
    #[must_use]
    pub fn is_requesting(&self) -> bool {
        self.requesting.load(Ordering::SeqCst)
    }

    /// Whether a push has ended by panicking, so its last request may have been sent
    /// without its entry being settled. See [`Sync::interrupted`].
    #[must_use]
    pub fn push_interrupted(&self) -> bool {
        self.interrupted.load(Ordering::SeqCst)
    }

    /// Build an engine over a client and a store.
    #[must_use]
    pub fn new(client: Client, store: Store) -> Self {
        Self {
            client,
            store,
            events: None,
            pushing: Arc::new(AtomicBool::new(false)),
            interrupted: Arc::new(AtomicBool::new(false)),
            progress_every: PROGRESS_EVERY,
            requesting: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Report push progress at most once per `interval` rather than every 250 ms.
    ///
    /// For tests: a mock answers in microseconds, so proving the drain reports anything
    /// at all needs an interval shorter than the drain.
    #[doc(hidden)]
    #[must_use]
    pub fn with_progress_every(mut self, interval: Duration) -> Self {
        self.progress_every = interval;
        self
    }

    /// Report progress to `events`.
    ///
    /// Optional so a test, or a one-shot CLI command, can run a pass without wiring up a
    /// channel to drain.
    #[must_use]
    pub fn with_events(mut self, events: UnboundedSender<SyncEvent>) -> Self {
        self.events = Some(events);
        self
    }

    /// Push, then pull everything.
    ///
    /// A push failure does not skip the pull: the server still has news, and the queue
    /// keeps what could not be sent.
    ///
    /// # Errors
    /// Whatever the pull returns. A push failure is reported as an event and in the
    /// report rather than as an error, because the queue surviving *is* the handling.
    pub async fn once(&self) -> Result<SyncReport> {
        self.pass(Reach::Full, Backoff::Respect).await
    }

    /// Push, then pull only what changed.
    ///
    /// What `r` asks for, and what the runtime's timer runs between its hourly full
    /// pulls. Measured against dev: an unfiltered pull is 78 pages and 15
    /// seconds, and the same instance filtered to three days of changes is one page.
    ///
    /// # Errors
    /// As [`Self::once`].
    pub async fn delta(&self) -> Result<SyncReport> {
        self.pass(Reach::Incremental, Backoff::Respect).await
    }

    /// A pass the user asked for, which retries everything queued.
    ///
    /// The one caller is a keystroke — `r` with [`Reach::Incremental`], `R` with
    /// [`Reach::Full`]. Startup calls [`Self::once`], and the timer calls
    /// [`Self::delta`] or, hourly, [`Self::once`] instead, so a server
    /// that is genuinely down still gets the retreating schedule rather than a request
    /// every five minutes.
    ///
    /// # Errors
    /// As [`Self::once`].
    pub async fn asked(&self, reach: Reach) -> Result<SyncReport> {
        self.pass(reach, Backoff::Ignore).await
    }

    async fn pass(&self, reach: Reach, backoff: Backoff) -> Result<SyncReport> {
        let push = self.push_with(backoff).await?;
        let pull = self.pull_with(reach).await?;
        let report = SyncReport { push, pull };
        self.emit(SyncEvent::Finished(report));
        Ok(report)
    }

    /// Drain the outbox, oldest entry first.
    ///
    /// # Errors
    /// [`crate::CoreError::Store`] if the queue itself cannot be read or written. A
    /// server failure is not an error here: it is recorded against the entry, which
    /// stays queued.
    pub async fn push(&self) -> Result<PushReport> {
        self.push_with(Backoff::Respect).await
    }

    /// [`Self::push`], told whether to wait out a failed entry's backoff.
    ///
    /// # Errors
    /// As [`Self::push`].
    pub async fn push_with(&self, backoff: Backoff) -> Result<PushReport> {
        self.emit(SyncEvent::Started(Phase::Push));
        // Before `pushing` is raised, so quitting while waiting reads as "not sending",
        // and before the queue is read, so nothing another process settled is in it.
        let Some(_turn) = self.store.push_turn(PUSH_TURN_PATIENCE).await? else {
            let report = PushReport {
                deferred: usize::try_from(self.store.pending_count().await?).unwrap_or(0),
                ..PushReport::default()
            };
            self.emit(SyncEvent::Pushed(report));
            return Ok(report);
        };
        // Cleared by `Drop` as well as on the way out, so an *aborted* push still says it
        // is no longer running. The flag exists to be read at quit time, and quitting is
        // exactly when this future gets dropped.
        let _pushing = Pushing::armed(&self.pushing, &self.interrupted);
        let mut report = PushReport::default();
        // Ordering is a contract *per task*: two edits to one task must arrive in the
        // order they were made, or the server ends in a state the queue never described.
        // Two edits to *different* tasks have no such relationship. Stopping the whole
        // queue at the first failure honoured the contract by giving up far more than it
        // required -- one unreachable task, or one entry the server keeps 500ing on,
        // held back every other change the user had made. On a fleet, where a box may
        // carry a long backlog, that is the difference between one stuck task and a box
        // that has stopped syncing.
        let mut blocked: std::collections::HashSet<Subject> = std::collections::HashSet::new();
        // Blocking by subject is not enough for a deferred `CreateLabel`, for exactly the
        // reason a *rejected* one is not: an `AttachLabel` built on it has the **task** as
        // its subject, so a same-subject filter cannot see it, it is still due, and it
        // goes out on this same pass naming a label id no server has ever issued -- which
        // the server answers 404 or 403, which is a 4xx, which discards the attach *and
        // every other entry sharing that task's subject*, including an unrelated edit the
        // user made in the meantime. The create then succeeds, leaving a label attached to
        // nothing and a task edit that reverted on screen with no message of its own. The
        // design note this outgrew said "the queue is strictly ordered and a failure stops
        // it, so the attach cannot outrun the create" -- true until the drain moved to
        // per-subject blocking.
        let mut blocked_labels: std::collections::HashSet<LabelId> =
            std::collections::HashSet::new();
        // Guards against an entry that survives its own successful send, which would
        // otherwise spin this loop against the server forever.
        let mut attempted: std::collections::HashSet<i64> = std::collections::HashSet::new();
        let now = jiff::Timestamp::now();
        // Measured from the start of the pass, so a push that finishes inside one
        // interval -- the one-entry push after an edit -- reports nothing extra.
        let mut reported = Instant::now();

        // The queue's shape, refreshed by id rather than re-read whole (BUG-23). See
        // `queue.rs` for why only this loop can make it stale.
        let mut queue = DrainQueue::new();

        loop {
            queue.refresh(&self.store).await?;
            if reported.elapsed() >= self.progress_every {
                reported = Instant::now();
                self.emit(SyncEvent::Sending {
                    remaining: queue.len(),
                });
            }
            if !blocked_labels.is_empty() {
                queue
                    .carry(&self.store, |queued| {
                        !attempted.contains(&queued.id) && !blocked.contains(&queued.subject)
                    })
                    .await?;
            }
            let candidate = queue.next_candidate(|queued, mutation| {
                let subject = queued.subject;
                if attempted.contains(&queued.id) || blocked.contains(&subject) {
                    return false;
                }
                if mutation.is_some_and(|mutation| {
                    blocked_labels
                        .iter()
                        .any(|label| references(mutation, *label))
                }) {
                    // Held back by its label, and so in the way of its own task exactly as
                    // a deferred entry is: otherwise a `DeleteTask` queued behind this
                    // attach overtakes it, and the attach follows it to a task the server
                    // no longer has.
                    blocked.insert(subject);
                    return false;
                }
                if backoff == Backoff::Respect && !queued.is_due(now) {
                    // Not attempted on this pass, and just as much in the way as one that
                    // was: an entry inside its backoff is an entry the server has not been
                    // told about, so everything that depends on it waits with it. Without
                    // this, the very next pass after a `CreateLabel` was deferred -- any
                    // edit triggers one, and the floor is five seconds -- would skip the
                    // create as not due and send the attach behind it, which is the whole
                    // failure the two sets above exist to prevent, reached a pass later.
                    blocked.insert(subject);
                    // Only an id still waiting to be defined. The row holds no payload, but
                    // a provisional label id is one only a queued `CreateLabel` can settle,
                    // so it stands in for the kind. A real label's rename in its backoff
                    // leaves the id as valid as it ever was.
                    if let Subject::Label(id) = subject {
                        if is_provisional_label(id) {
                            blocked_labels.insert(id);
                        }
                    }
                    return false;
                }
                true
            });
            let Some(id) = candidate else {
                break;
            };
            // Read now, after whatever settled earlier in this pass has rewritten it.
            let Some(entry) = self.store.entry(id).await? else {
                tracing::warn!(id, "a queued entry vanished before it was sent");
                queue.forget(id);
                continue;
            };
            // A label blocked during this scan was not in the queue's parsed payloads
            // yet, so the one in hand is the first chance to see that this entry sends it.
            if blocked_labels
                .iter()
                .any(|label| references(&entry.mutation, *label))
            {
                // As in the scan: what waits for its label waits in front of its task.
                blocked.insert(entry.mutation.subject());
                queue.keep(entry.id, entry.mutation);
                continue;
            }
            attempted.insert(entry.id);

            match self.deliver(&entry).await? {
                Ok(()) => {
                    report.sent += 1;
                    queue.forget(entry.id);
                    // A settle rewrites what was queued behind a create.
                    if entry.mutation.is_create() {
                        queue.mark_stale();
                    }
                }
                Err(error) if is_already_done(&entry.mutation, &error) => {
                    // The server has nothing to do because it is already in the state
                    // this entry asked for. Rolling back would undo the user's intent to
                    // report success at it.
                    tracing::debug!(kind = entry.mutation.kind(), "already in that state");
                    self.store.complete(entry.id).await?;
                    report.sent += 1;
                    queue.forget(entry.id);
                }
                Err(error) if is_permanent(&error) => {
                    let subject = entry.mutation.subject();
                    let message = error.to_string();
                    // Everything queued behind this for the same task was built on a
                    // state the server has refused to have, so it goes too. A rejected
                    // `CreateLabel` needs one thing more: an `AttachLabel` built on it
                    // has the *task* as its subject, not the label, so it survives a
                    // same-subject filter and would ask the server to attach an id it
                    // never issued. `references` finds those without widening the
                    // discard for a rejected task, whose blast radius stays exactly the
                    // entries that share its subject.
                    //
                    // Only for a create. A refused *rename* of a real label says nothing
                    // about attaching that label elsewhere: the id is as valid as it was,
                    // and widening on any `Subject::Label` took every queued attach and
                    // detach of it, on every task, down with the rename.
                    //
                    // The whole queue is read here, payloads and all, because the
                    // rollback needs every doomed entry's mutation. A rejection is rare,
                    // and `seen()` keeps the set to what this pass had already looked at,
                    // as the snapshot it used to take before every entry did.
                    let created_label = match &entry.mutation {
                        Mutation::CreateLabel { label } => Some(label.id),
                        _ => None,
                    };
                    let doomed: Vec<OutboxEntry> = self
                        .store
                        .pending(None)
                        .await?
                        .into_iter()
                        .filter(|queued| {
                            // A comment stands apart from the task's edits: neither one
                            // being refused says anything about the other. Only a refused
                            // task create takes its comments with it.
                            if queued.id != entry.id
                                && (matches!(entry.mutation, Mutation::AddComment { .. })
                                    || (matches!(queued.mutation, Mutation::AddComment { .. })
                                        && !matches!(entry.mutation, Mutation::CreateTask { .. })))
                            {
                                return false;
                            }
                            // A refused create's id will never be issued, so what names it
                            // goes however recently it was queued. An edit made while the
                            // create was on the wire otherwise went out against the
                            // provisional id, and its rollback put back a phantom.
                            (queued.id <= queue.seen() || entry.mutation.is_create())
                                && (queued.mutation.subject() == subject
                                    || created_label
                                        .is_some_and(|id| references(&queued.mutation, id)))
                        })
                        .collect();
                    report.rejected += doomed.len();
                    if matches!(entry.mutation, Mutation::CreateTask { .. }) {
                        self.store
                            .set_state(&refused_create(subject), message.clone())
                            .await?;
                    }
                    self.store.discard_all(doomed).await?;
                    queue.mark_stale();
                    tracing::warn!(%subject, error = %message, "the server refused a queued change");
                    if let Mutation::AddComment { task, comment } = &entry.mutation {
                        self.emit(SyncEvent::CommentRefused {
                            task: *task,
                            comment: comment.comment.clone(),
                        });
                    }
                    self.emit(SyncEvent::Rejected {
                        subject,
                        kind: entry.mutation.kind().to_string(),
                        message,
                    });
                }
                Err(error) => {
                    // Block this task and move on to the next one. Anything else queued
                    // for the same task stays behind it, which is the part of the
                    // ordering that actually matters.
                    let subject = entry.mutation.subject();
                    let message = error.to_string();
                    self.store
                        .defer(entry.id, message.clone(), error.retry_after())
                        .await?;
                    blocked.insert(subject);
                    // And, for a label, everything that would *send* the id this entry
                    // was going to define -- which is not the same set as everything
                    // sharing its subject. See the note where `blocked_labels` is
                    // declared. Only for a create: a failing rename of a real label
                    // defines nothing, and blocking its id held back that label's
                    // attaches and detaches on every unrelated task.
                    if let Mutation::CreateLabel { label } = &entry.mutation {
                        blocked_labels.insert(label.id);
                    }
                    tracing::debug!(%subject, error = %message, "deferring this task's queue");
                    self.emit(SyncEvent::Failed {
                        phase: Phase::Push,
                        message,
                    });
                }
            }
        }

        // Whatever is still in the queue when the drain runs out of eligible entries:
        // blocked tasks, entries still inside their backoff, and anything behind them.
        report.deferred = usize::try_from(self.store.pending_count().await?).unwrap_or(0);
        self.emit(SyncEvent::Pushed(report));
        Ok(report)
    }

    /// Send one entry and settle it in the store.
    ///
    /// The two failure kinds are kept apart in the signature: the outer `Err` is a local
    /// store failure, which is a real error and ends the pass, while the inner one is
    /// the server's answer, which the caller weighs against [`is_permanent`].
    async fn deliver(&self, entry: &OutboxEntry) -> Result<std::result::Result<(), ApiError>> {
        if entry.mutation.is_create() {
            // Before the request, because a process that dies waiting for the answer
            // stores nothing after it. `entry` is the copy read before this mark, so it
            // is the *next* attempt that sees it and reads before it writes (BUG-33).
            self.store.mark_sent(entry.id).await?;
        }
        let sent = {
            // Cleared by `Drop`, so an aborted push does not leave it set.
            let _requesting = Flag::raised(&self.requesting);
            self.transmit(entry).await
        };
        let outcome = match sent {
            Ok(outcome) => outcome,
            Err(error) => return Ok(Err(error)),
        };

        match (outcome, &entry.mutation) {
            (Sent::Created(assigned), Mutation::CreateTask { task }) => {
                let (provisional, named) = (task.id, assigned.id);
                self.store
                    .settle_create(entry.id, provisional, *assigned)
                    .await?;
                // After the store has swapped the id, never before: an interface that
                // renumbered first and then met a store failure would be pointing at a
                // row that does not exist.
                self.emit(SyncEvent::Adopted {
                    provisional: Subject::Task(provisional),
                    assigned: Subject::Task(named),
                });
            }
            (Sent::LabelCreated(assigned), Mutation::CreateLabel { label }) => {
                let (provisional, named) = (label.id, assigned.id);
                self.store
                    .settle_create_label(entry.id, provisional, *assigned)
                    .await?;
                // As above: the store first, then the news. A label has more holders than
                // a task -- every task carrying it, the filter, an open label modal --
                // and all of them are downstream of the row actually existing.
                self.emit(SyncEvent::Adopted {
                    provisional: Subject::Label(provisional),
                    assigned: Subject::Label(named),
                });
            }
            (Sent::Updated(updated), Mutation::UpdateTask { .. }) => {
                self.store.complete(entry.id).await?;
                // The server fills in `updated`, `index` and `identifier`, so its answer
                // is worth keeping -- but only once nothing else is queued for this
                // task, or storing it would briefly undo an edit already made.
                //
                // Asked and written in one transaction. As two calls, an edit queued
                // between the check and the write was overwritten on screen by this
                // answer, which predates it. A pull's write already makes the check
                // inside its transaction, and this is the same question.
                self.store.upsert_tasks_from_server(vec![*updated]).await?;
            }
            (Sent::LabelUpdated(updated), Mutation::UpdateLabel { .. }) => {
                self.store.complete(entry.id).await?;
                // Worth keeping for the same reason the task answer is, and with the same
                // guard. The answer carries the *merged* label -- including whatever
                // fields another box changed that this edit did not touch -- so storing
                // it is how the user's picker learns about the colour someone else set,
                // instead of waiting for the next pull. And only once nothing else is
                // queued for this label, or the first of two renames would put its title
                // back over the second. One transaction, as for a task.
                self.store.upsert_labels_from_server(vec![*updated]).await?;
            }
            (Sent::Commented(assigned), Mutation::AddComment { task, comment }) => {
                self.store
                    .settle_comment(entry.id, *task, comment.id, *assigned)
                    .await?;
            }
            _ => self.store.complete(entry.id).await?,
        }
        Ok(Ok(()))
    }

    /// Create the task, unless this box has already created it and lost the answer.
    ///
    /// `PUT /projects/{id}/tasks` says nothing about whether it has seen this body before:
    /// it answers `201` and a second task. So a create that has already failed once looks
    /// before it writes, exactly as [`Mutation::CreateLabel`] does and for the same reason.
    /// The task path simply never had it — BUG-3 fixed the *quit* that produced a replay
    /// and left the replay itself undefended.
    ///
    /// **Confirmed by driving it, 2026-09-06.** Dev's container was paused mid-create; the
    /// client timed out; unpausing let the frozen request finish and make the task; the
    /// retry made it again. Ids 3915 and 3916, six seconds apart, identical titles — 3916
    /// adopted and carrying the priority and label queued behind it, 3915 left on the
    /// server belonging to nobody.
    ///
    /// **Gated on an earlier attempt having possibly reached the server**: a recorded
    /// failure, or a request marked as sent whose answer was never stored, which is what
    /// a process killed mid-request leaves (BUG-33). A first attempt has nothing of its
    /// own to find and everything it could adopt belongs to somebody else.
    ///
    /// **Three things narrow what may be adopted**, and each rules out a way of stealing a
    /// task that is not ours:
    ///
    /// - the title matches byte for byte (`Client::tasks_named`), because a retry re-sends
    ///   the same bytes;
    /// - the project matches, because the same title in another project is another task;
    /// - **the local store has never heard of it, or heard of it only after this create was
    ///   queued.** Our own lost create has no row here unless a pull stored it before the
    ///   retry, which the pull in the same pass does; so a known task is still ours when the
    ///   server made it after the entry was queued and nothing is queued against it. Anything
    ///   older is someone else's, and adopting it would quietly merge a new task into it.
    ///
    /// A store failure means the third check cannot be made, so nothing is adopted and the
    /// create goes ahead: a duplicate is visible and deletable, a wrong adoption is
    /// neither. That is the same fail-safe direction `Client::labels_named` documents.
    async fn create_or_adopt(
        &self,
        entry: &OutboxEntry,
        task: &Task,
    ) -> std::result::Result<Task, ApiError> {
        if entry.may_have_been_sent() {
            for candidate in searched(self.client.tasks_named(&task.title).await)? {
                if candidate.project_id != task.project_id {
                    continue;
                }
                match self.store.task(candidate.id).await {
                    Ok(None) => {
                        tracing::warn!(
                            id = candidate.id.get(),
                            title = %task.title,
                            "adopting the task a lost response already created"
                        );
                        return Ok(candidate);
                    }
                    // Known here, but possibly only because a pull stored it between the
                    // lost answer and this retry -- the pull in the same pass does exactly
                    // that. Ours if the server made it after this create was queued and
                    // nothing of this box's is queued against it.
                    Ok(Some(_)) if self.made_after_queueing(entry, &candidate).await => {
                        tracing::warn!(
                            id = candidate.id.get(),
                            title = %task.title,
                            "adopting the task a lost response already created, which a pull had stored"
                        );
                        return Ok(candidate);
                    }
                    Ok(Some(_)) => continue,
                    Err(error) => {
                        tracing::warn!(
                            id = candidate.id.get(),
                            %error,
                            "cannot tell whether this task is ours; creating rather than adopting"
                        );
                        break;
                    }
                }
            }
        }
        self.client.create_task(task.project_id, task).await
    }

    /// Whether `candidate`, a task the store already holds, is the one `entry` itself made.
    ///
    /// The server's `created` must fall after the entry was queued, less the same clock-skew
    /// allowance the incremental pull uses, and nothing may be queued against the candidate:
    /// a task this box has edited is one it knew before, not the answer it lost. Anything
    /// unreadable answers no, so the create goes ahead -- a duplicate is visible and
    /// deletable, a wrong adoption is neither.
    async fn made_after_queueing(&self, entry: &OutboxEntry, candidate: &Task) -> bool {
        let Some(made) = candidate.created.get() else {
            return false;
        };
        let since = entry.created - jiff::SignedDuration::from_secs(CLOCK_SKEW_MARGIN_SECONDS);
        made >= since && matches!(self.store.is_pending(candidate.id).await, Ok(false))
    }

    /// Make the request, and nothing else.
    async fn transmit(&self, entry: &OutboxEntry) -> std::result::Result<Sent, ApiError> {
        Ok(match &entry.mutation {
            Mutation::CreateTask { task } => {
                Sent::Created(Box::new(self.create_or_adopt(entry, task).await?))
            }
            Mutation::UpdateTask { before, after } => {
                // Read the server's current copy and replay the user's edit onto it,
                // rather than sending a task that may have been read minutes ago.
                //
                // Vikunja replaces the task from the body and has no conditional write --
                // no version, no ETag -- so a stale body reverts whatever another box
                // changed in the meantime. With a fleet of machines against one server
                // that is the ordinary case, not a race. This does not make concurrent
                // editing safe; it narrows the window from "since this box last pulled"
                // to one request.
                //
                // A 404 here means the task was deleted elsewhere. That is a 4xx, so
                // `is_permanent` treats it as final and the optimistic write rolls back
                // with a toast -- which is the right answer: there is nothing to update.
                let current = self.client.task(after.id).await?;
                let merged = after.merge_onto(before, current);
                if !merged.collisions.is_empty() {
                    self.emit(SyncEvent::Overwrote {
                        subject: Subject::Task(after.id),
                        fields: merged.collisions.iter().map(|f| (*f).to_string()).collect(),
                    });
                }
                let updated = self.client.update_task(&merged.task).await?;
                Sent::Updated(Box::new(with_labels(updated, &merged.task)))
            }
            Mutation::DeleteTask { before } => {
                self.client.delete_task(before.id).await?;
                Sent::Done
            }
            Mutation::AttachLabel { task, label } => {
                self.client.add_label_to_task(*task, label.id).await?;
                Sent::Done
            }
            Mutation::DetachLabel { task, label } => {
                self.client.remove_label_from_task(*task, label.id).await?;
                Sent::Done
            }
            Mutation::CreateLabel { label } => {
                // A create that has already failed once reads before it writes. Titles
                // are not unique and `PUT /labels` ignores the body's id, so a replayed
                // create answers `201` and a *second* label, with nothing in the response
                // to tell it from the first -- `is_already_done` has nothing to match on
                // and deliberately has no arm for this. Measured on dev 2026-08-29:
                // creating `tui-do probe alpha` twice answered `201` twice with two
                // different ids, and `0` and `-7` in the body both came back
                // server-assigned.
                //
                // Gated on an earlier attempt having possibly reached the server -- a
                // recorded failure, or a send marked before a process died waiting for
                // its answer (BUG-33) -- rather than done always, because a *first*
                // attempt has no earlier attempt of its own to find: everything it could
                // adopt belongs to somebody else.
                //
                // The gate narrows that, it does not close it. A retry whose first
                // attempt never reached the server -- a connect timeout, a DNS failure --
                // is indistinguishable here from one whose response was lost, and it will
                // adopt another box's same-titled label and quietly discard the
                // `hex_color` the user queued with theirs. The trade is deliberate: a
                // duplicate the user can see is worse than a colour they can re-pick, and
                // nothing can tell the two retries apart without a unique constraint the
                // server does not have. So this protects against *our own* replay, and
                // only mostly.
                if entry.may_have_been_sent() {
                    let existing = searched(self.client.labels_named(&label.title).await)?;
                    if existing.len() > 1 {
                        // Titles are not unique, so the server may hold several exact
                        // matches -- one per lost response, plus anything another box
                        // made. Its listing order is undefined, so which one is adopted
                        // is not deterministic and the rest are orphaned where nobody is
                        // looking. Say so somewhere a log can find it.
                        tracing::warn!(
                            title = %label.title,
                            found = existing.len(),
                            "several labels share this title; adopting the first listed and leaving the rest"
                        );
                    }
                    if let Some(existing) = existing.into_iter().next() {
                        return Ok(Sent::LabelCreated(Box::new(existing)));
                    }
                }
                Sent::LabelCreated(Box::new(self.client.create_label(label).await?))
            }
            Mutation::UpdateLabel { before, after } => {
                // Read, merge, write -- the same as `UpdateTask` and for the same
                // reasons. A partial body clears what it omits (measured on dev
                // 2026-08-29: a `POST /labels/12` carrying only `title` cleared
                // `hex_color` to ""), so a write must carry the whole label; and Vikunja
                // offers no conditional write, so a whole label assembled from what this
                // box last saw reverts whatever another box changed since. With a fleet
                // against one server that is the ordinary case, not a race.
                //
                // A 404 here means the label was deleted elsewhere, and
                // `is_already_done` treats that as the outcome the entry wanted rather
                // than as a rejection to roll back.
                let current = self.client.label(after.id).await?;
                let merged = after.merge_onto(before, current);
                if !merged.collisions.is_empty() {
                    self.emit(SyncEvent::Overwrote {
                        subject: Subject::Label(after.id),
                        fields: merged.collisions.iter().map(|f| (*f).to_string()).collect(),
                    });
                }
                Sent::LabelUpdated(Box::new(self.client.update_label(&merged.label).await?))
            }
            Mutation::AddComment { task, comment } => Sent::Commented(Box::new(
                self.comment_or_adopt(entry, *task, comment).await?,
            )),
        })
    }

    /// Post the comment, unless an earlier attempt already did and its answer was lost.
    ///
    /// An earlier attempt's is the one with this text, by this user, made since the entry
    /// was queued, that the store does not hold.
    async fn comment_or_adopt(
        &self,
        entry: &OutboxEntry,
        task: TaskId,
        comment: &TaskComment,
    ) -> std::result::Result<TaskComment, ApiError> {
        if entry.may_have_been_sent() {
            let since = entry.created - jiff::SignedDuration::from_secs(CLOCK_SKEW_MARGIN_SECONDS);
            let me = self.client.current_user().await?.id;
            let held = match self.store.task(task).await {
                Ok(held) => held.map(|task| task.comments).unwrap_or_default(),
                Err(error) => {
                    tracing::warn!(%error, "cannot tell which comments are known; posting");
                    return self
                        .client
                        .create_comment(task, comment.comment.as_str())
                        .await;
                }
            };
            let thread = match self.client.task_comments(task).await {
                // The token has just said whose it is, so this is a missing permission and
                // not a dead token. The create below meets it too, and says so.
                Err(ApiError::Unauthorized { .. }) => Vec::new(),
                other => searched(other)?,
            };
            let found = thread.into_iter().find(|posted| {
                posted.comment == comment.comment
                    && posted.author.as_ref().is_some_and(|author| author.id == me)
                    && posted.created.get().is_some_and(|made| made >= since)
                    && !held.iter().any(|known| known.id == posted.id)
            });
            if let Some(found) = found {
                return Ok(found);
            }
        }
        let posted = self
            .client
            .create_comment(task, comment.comment.as_str())
            .await;
        // Vikunja answers 401 both for a dead token and for one that was never given this
        // permission. The first is worth waiting out; the second would hold the task's other
        // changes back for good. A token that can still say who it belongs to is the second.
        if matches!(posted, Err(ApiError::Unauthorized { .. }))
            && self.client.current_user().await.is_ok()
        {
            return Err(ApiError::Forbidden {
                code: None,
                message: "your API token lacks the tasks_comments permission".to_string(),
            });
        }
        posted
    }

    /// Fetch the whole thread of each task the listing gave only part of.
    ///
    /// A listing carries a task's first 50 comments, so without this the newest are the ones
    /// missing.
    async fn complete_threads(&self, tasks: &mut [Task]) -> Result<()> {
        for task in tasks {
            let given = i64::try_from(task.comments.len()).unwrap_or(i64::MAX);
            if task.comment_count.is_none_or(|count| count <= given) {
                continue;
            }
            match self.client.task_comments(task.id).await {
                Ok(comments) => task.comments = comments,
                // Not allowed, or deleted since the listing. The first 50 will have to do.
                Err(error)
                    if is_permanent(&error) || matches!(error, ApiError::Unauthorized { .. }) =>
                {
                    tracing::warn!(task = task.id.get(), %error, "cannot read every comment");
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    /// Refresh the store from the server.
    ///
    /// Tasks with unsent local changes are left alone, and so are tasks the server has
    /// never seen: a task created offline must survive the pull that happens the moment
    /// the connection comes back.
    ///
    /// # Errors
    /// Any API failure, or [`crate::CoreError::Store`] if the store cannot be written.
    /// A pull is all-or-nothing about its own bookkeeping: [`crate::store::LAST_PULL`]
    /// only moves when every stage finished.
    pub async fn pull(&self) -> Result<PullReport> {
        self.pull_with(Reach::Full).await
    }

    /// Refresh the store from the server, reaching as far as `reach` says.
    ///
    /// # Errors
    /// As [`Self::pull`].
    pub async fn pull_with(&self, reach: Reach) -> Result<PullReport> {
        self.emit(SyncEvent::Started(Phase::Pull));
        // Stamped *before* the requests, not after. A task edited while the pages were
        // being fetched may or may not have landed in one of them, and a watermark taken
        // at the end would put it in the past of a pull that never saw it -- so the next
        // incremental pull would skip it and it would be wrong until a full one ran.
        let started = jiff::Timestamp::now();
        let mut report = PullReport::default();

        match self.pull_inner(reach, &mut report).await {
            Ok(()) => {
                // A task the pull *saw* but did not store -- because a local change was
                // still queued for it -- has to stay inside the next pull's window, or
                // the server's version of it is lost until someone edits it again. Its
                // `updated` is already behind `started`, so advancing to `started` would
                // put it in the past of a pull that deliberately ignored it.
                //
                // Clamped rather than simply not advanced: an outbox entry that never
                // settles would otherwise freeze the watermark for good, and there is no
                // dead-letter to rescue it.
                let watermark = report
                    .oldest_skipped
                    .map_or(started, |oldest| oldest.min(started));
                self.store
                    .set_state(LAST_PULL, watermark.to_string())
                    .await?;
                // `LAST_RECONCILE` is not clamped: a skipped task was still *named* by
                // the listing, so the retain step saw it and the claim "nothing else is
                // gone" holds as of `started`.
                if report.reach == Reach::Full {
                    self.store
                        .set_state(LAST_RECONCILE, started.to_string())
                        .await?;
                }
                Ok(report)
            }
            Err(error) => {
                self.emit(SyncEvent::Failed {
                    phase: Phase::Pull,
                    message: error.to_string(),
                });
                Err(error)
            }
        }
    }

    /// Pull the project and label lists, and nothing else.
    ///
    /// The two collections a name has to resolve against, and the only two that are cheap
    /// — one request each, where the task listing is seventy-eight pages against a real
    /// instance. `tui-do add` uses this when a `+project` or `*label` matches nothing it
    /// has cached, which is the difference between working on a machine that has never
    /// synced and refusing to.
    ///
    /// # Errors
    /// Whatever the server or the store returns.
    pub async fn pull_lists(&self) -> Result<PullReport> {
        let mut report = PullReport::default();

        let projects = self.client.all_projects().await?;
        let project_ids: Vec<ProjectId> = projects.iter().map(|project| project.id).collect();
        report.projects = self.store.upsert_projects(projects).await?;
        report.removed += self.store.retain_projects(project_ids).await?;
        self.emit(SyncEvent::Progress {
            stage: Stage::Projects,
            stored: report.projects,
            pages: None,
        });

        let labels = self.client.all_labels().await?;
        let label_ids = labels.iter().map(|label| label.id).collect();
        report.labels = self.store.upsert_labels_from_server(labels).await?;
        report.removed += self.store.retain_labels(label_ids).await?;
        self.emit(SyncEvent::Progress {
            stage: Stage::Labels,
            stored: report.labels,
            pages: None,
        });

        Ok(report)
    }

    async fn pull_inner(&self, reach: Reach, report: &mut PullReport) -> Result<()> {
        // The page cap comes from the server, never from a constant. Reading it also
        // teaches the client's paginators what to ask for.
        let info = self.client.info().await?;
        self.store
            .set_state(PAGE_CAP, self.client.page_size().to_string())
            .await?;
        tracing::debug!(version = %info.version, cap = self.client.page_size(), "server info");

        let user = self.client.current_user().await?;
        self.store
            .set_state(CURRENT_USER, user.id.to_string())
            .await?;

        let lists = self.pull_lists().await?;
        report.projects = lists.projects;
        report.labels = lists.labels;
        report.removed += lists.removed;

        // An incremental pull with no watermark is a full one: there is nothing to ask
        // "since" and "since the epoch" is every task anyway. Decided here rather than
        // at the call site so that the report says what actually happened.
        let since = match reach {
            Reach::Full => None,
            Reach::Incremental => self.store.last_pull().await?,
        };
        report.reach = if since.is_some() {
            Reach::Incremental
        } else {
            Reach::Full
        };

        // Unfiltered: every task the user can see, done ones included -- confirmed on
        // dev, where the listing returned the same 1,942 done tasks that `done = true`
        // does. A view would not do: a project's default List view filters
        // `done = false`, so pulling through one would make every completed task look
        // deleted to the retain step below.
        //
        // The filtered form asks the same question of a narrower window. It is the same
        // collection endpoint, so the same reasoning about done tasks holds.
        let query = match since {
            None => TaskQuery::new(),
            Some(watermark) => {
                let from = watermark - jiff::SignedDuration::from_secs(CLOCK_SKEW_MARGIN_SECONDS);
                let from = from.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
                tracing::debug!(%from, "pulling only what changed");
                TaskQuery::new().filter(format!("updated > '{from}'"))
            }
        };
        let with_comments = query
            .clone()
            .expand(Expand::Comments)
            .expand(Expand::CommentCount);
        let mut pager = self.client.tasks(&with_comments)?;
        let mut next = match pager.next_page().await {
            // Vikunja 2.8 refuses the whole listing to a token without the comment
            // permission. The token is good, `current_user` above having answered, so the
            // tasks are still to be had without their comments.
            Err(error)
                if is_permanent(&error) || matches!(error, ApiError::Unauthorized { .. }) =>
            {
                tracing::warn!(%error, "cannot read comments; pulling tasks without them");
                pager = self.client.tasks(&query)?;
                pager.next_page().await?
            }
            first => first?,
        };
        let mut seen: Vec<TaskId> = Vec::new();
        while let Some(mut page) = next {
            self.complete_threads(&mut page.items).await?;
            seen.extend(page.items.iter().map(|task| task.id));
            let applied = self.store.upsert_tasks_from_server(page.items).await?;
            report.tasks += applied.stored;
            report.skipped += applied.skipped;
            if let Some(oldest) = applied.oldest_skipped {
                report.oldest_skipped = Some(
                    report
                        .oldest_skipped
                        .map_or(oldest, |seen| seen.min(oldest)),
                );
            }
            self.emit(SyncEvent::Progress {
                stage: Stage::Tasks,
                stored: report.tasks,
                pages: pager.total_pages(),
            });
            next = pager.next_page().await?;
        }
        // Only a full listing may delete. `seen` from a filtered one names what changed,
        // and every unchanged task in the store is absent from it -- retaining against
        // that list would erase all but the last few days of the user's tasks. This is
        // the whole cost of an incremental pull and the reason `R` exists.
        if report.reach == Reach::Full {
            let titles = self.store.retain_tasks(Vec::new(), seen).await?;
            report.removed += titles.len();
            if !titles.is_empty() {
                self.emit(SyncEvent::Vanished { titles });
            }
        }

        Ok(())
    }

    /// Fetch and store one project's views.
    ///
    /// Separate from [`Sync::pull`] on purpose: views come from their own endpoint, one
    /// request per project, and a pull that fetched them for all thirty projects on the
    /// dev instance would spend thirty requests on data only the project currently on
    /// screen needs.
    ///
    /// # Errors
    /// Any API failure, or [`crate::CoreError::Store`].
    pub async fn pull_project_views(&self, project: ProjectId) -> Result<usize> {
        let views = self.client.project_views(project).await?;
        let count = views.len();
        self.store.set_project_views(project, views).await?;
        Ok(count)
    }

    /// Send an event, if anyone is listening.
    ///
    /// A closed channel means the UI is gone, which is not this engine's problem.
    fn emit(&self, event: SyncEvent) {
        if let Some(events) = &self.events {
            let _ = events.send(event);
        }
    }
}

/// Whether the server has given its final answer.
///
/// 4xx only. A rate limit, a 5xx, a dropped connection or an unreadable body all leave
/// the entry queued -- see the module note on why the unreadable one goes this way.
///
/// **Two 4xx are not answers at all.** `408 Request Timeout` and `425 Too Early` are what
/// a reverse proxy in front of Vikunja says when it gave up waiting or thinks we were
/// early -- neither is Vikunja deciding anything about the request. Treating them as final
/// rolled the user's edit back and toasted "the server refused" over a question nobody had
/// answered, and dev reaches Vikunja directly while prod is the deployment likely to sit
/// behind a proxy: the one that loses work is the one carrying the real tasks.
///
/// `Forbidden` stays permanent deliberately. A detach the server has already honoured
/// answers `403`, and [`is_already_done`] catches that before this is asked.
fn is_permanent(error: &ApiError) -> bool {
    match error {
        ApiError::Rejected {
            status: 408 | 425, ..
        } => false,
        ApiError::Rejected { .. } | ApiError::Forbidden { .. } => true,
        _ => false,
    }
}

/// The answer to a create's read-before-retry, with a refusal read as "nothing found".
///
/// A 4xx on the search is the server's last word about the *search*, not about the
/// create it guards, and passing it up rolled the user's task or label back. Creating
/// instead risks a duplicate, which is visible and deletable, where a rollback loses what
/// they typed. A transport failure or a 5xx still defers, because the create would
/// likely meet the same thing.
fn searched<T>(
    found: std::result::Result<Vec<T>, ApiError>,
) -> std::result::Result<Vec<T>, ApiError> {
    match found {
        Err(error) if is_permanent(&error) => {
            tracing::warn!(%error, "the search before a retried create was refused; creating");
            Ok(Vec::new())
        }
        other => other,
    }
}

/// Whether this mutation would send an id that a `CreateLabel` was going to define.
///
/// A `CreateLabel` that did not land is the one case where "everything queued for the
/// same subject" is not enough: an `AttachLabel` built on it has the *task* as its
/// subject and carries the label by value, so a subject filter cannot see it -- and
/// sending it means asking the server to attach a label id it has never issued.
/// The answer is [`Mutation::wire_label`], which is exhaustive over [`Mutation`] so a new
/// variant fails to compile there rather than silently answering "does not reference
/// this label". The interface's undo prune asks the same question (BUG-27).
///
/// **Both halves of [`Sync::push`] ask this, and for one reason.** A *rejected* create
/// discards those entries; a *deferred* one blocks them until the create has been retried.
/// Only the rejection path was wired up at first, so a create that took a 500, a 429 or a
/// timeout still let its attach go out on the same pass: the attach was a different
/// subject, was still due, and named a phantom id. The server's 404 or 403 is a 4xx, so
/// the attach was then rejected *permanently* -- taking every other entry for that task
/// with it, including edits that had nothing to do with the label -- while the create
/// eventually succeeded, leaving a label attached to nothing.
///
/// Answers `false` for `CreateTask` and `UpdateTask` even though both carry a `labels`
/// field that can genuinely hold the rejected id -- `UpdateTask.after.labels` reliably
/// does, whenever the edit queued behind the attach touches a task that already carries
/// the provisional label, because `Mutation::decompose` copies `before.labels` onto
/// `after.labels` for exactly that case. It is reachable, not academic. What makes it
/// safe to ignore is the wire, not the shape: `CLAUDE.md` records, measured, that a task
/// body's `labels` field is ignored by the server, so an `UpdateTask` naming a phantom id
/// there asks the server for nothing invalid. Discarding it anyway would destroy a title,
/// a due date, whatever the user actually edited -- for a field that was never going to
/// be sent. `CreateTask` is `false` for the same wire reason, and in addition never
/// carries a live label by the time it reaches the queue: `decompose` splits any labels
/// off into their own `AttachLabel` entries before a `CreateTask` is ever stored.
fn references(mutation: &Mutation, label: LabelId) -> bool {
    // A queued `DeleteTask.before` can also carry the rejected label -- and
    // `retarget_label` swaps it there too, for the same reason. `false` for it is still
    // right for what this function actually guards (the wire): a delete sends no body.
    // Rolling one back re-runs `upsert_task(before)` locally, and that used to resurrect
    // the label row the `CreateLabel` rollback had just deleted (BUG-14, and the same
    // through `UpdateTask`). The store closes it instead: `upsert_label` writes a
    // provisional label only while its `CreateLabel` is still queued.
    mutation.wire_label() == Some(label)
}

/// Whether a refusal means the server had already done what was asked.
///
/// Deleting a task another device deleted first answers `404`, and both halves of a label
/// change have an equivalent. Each is the outcome the entry wanted. Treating them as
/// rejections would roll the change back — resurrecting a task the user deliberately
/// deleted, or putting back a label they took off while telling them it failed.
///
/// The shapes are **measured against the dev instance, not inferred**, because the spec
/// describes none of them:
///
/// | asked | answered | when |
/// |---|---|---|
/// | delete a task that is already gone | `404` | 2026-08-24 |
/// | attach a label that is already attached | `400`, Vikunja code `8001`, "This label already exists on the task." | 2026-08-24 |
/// | detach a label that is already detached | **`403 Forbidden`**, with no code and no message beyond "Forbidden" | 2026-08-24 |
/// | rename a label that is already gone | `404`, Vikunja code `8002`, "This label does not exist." | 2026-08-29 |
/// | delete a label that is already gone | `404`, code `8002`, the same | 2026-08-29 |
///
/// The rename is the one a fleet actually produces: box A deletes a label, box B's queued
/// rename replays against it. Without the arm the `404` is a 4xx like any other, so the
/// rename rolls back — putting the old title on a local row for a label the server no
/// longer has, and toasting an error about it. The delete row is measured and recorded
/// here for the `DeleteLabel` that does not exist yet; there is deliberately no arm for a
/// mutation that cannot be queued.
///
/// **Why that swallow is safe where the one below is not.** Two properties, neither of
/// which the detach's `403` has. It keys on Vikunja's code rather than a bare status, so a
/// permission failure and an unrelated `404` both still reject
/// (`a_different_404_on_a_label_rename_is_still_a_rejection` pins that). And the local row
/// it leaves behind is corrected by **any** pull, not only a full one: `retain_labels` runs
/// inside [`Sync::pull_lists`], which `pull_inner` calls unconditionally for both reaches,
/// so labels are outside the [`Reach`] delete-safety restriction entirely.
///
/// The detach's `403` is the surprise, and it is why this function exists in this shape:
/// the obvious reading of "already detached" is `404`, and a client that assumes it undoes
/// a detach the user asked for every time a retry replays.
///
/// Treating *any* `403` on a detach as "already done" does swallow a genuine permission
/// failure, and that is the deliberate trade: the label is then still on the server's
/// copy, so the next pull puts it back — the user sees the label return, which is the
/// truth. The alternative rolls back a detach the server has already honoured, which
/// leaves the local row wrong and shows an error for something that worked.
///
/// Deliberately narrow otherwise. A `404` creating a task means the *project* is gone,
/// which is a real rejection, and a `404` updating one means the task is gone, which the
/// user should hear about.
///
/// That last case looks like it contradicts the rename arm — both are "the thing I was
/// editing is gone", answered opposite ways — and it does not, because what is lost
/// differs. A swallowed task update discards the user's *work*: a description they typed,
/// a due date they set, gone with nothing on screen to say so. A swallowed rename discards
/// a *name*, on a label that no longer exists to wear it; the label is what the user would
/// have to be told about, and the next pull tells them by removing it. Silence costs a
/// sentence in one case and a paragraph of writing in the other. Do not "fix" either of
/// these to match the other without deciding that question again.
///
/// `CreateLabel` has no arm here and will never get one. Measured on dev 2026-08-29:
/// creating the same title twice answers `201` twice with two different ids, so a replayed
/// create *succeeds* and there is no error to match on — the duplicate is invisible from
/// here. What guards it instead is a read: [`Sync::transmit`] asks
/// [`tui_do_api::Client::labels_named`] what exists before an entry that has already
/// failed writes again.
fn is_already_done(mutation: &Mutation, error: &ApiError) -> bool {
    /// Vikunja's code for "this label already exists on the task".
    const LABEL_ALREADY_ATTACHED: i64 = 8001;

    /// Vikunja's code for "this label does not exist".
    const LABEL_GONE: i64 = 8002;

    matches!(
        (mutation, error),
        (
            Mutation::DeleteTask { .. } | Mutation::DetachLabel { .. },
            ApiError::Rejected { status: 404, .. },
        ) | (Mutation::DetachLabel { .. }, ApiError::Forbidden { .. })
            | (
                Mutation::AttachLabel { .. },
                ApiError::Rejected {
                    status: 400,
                    code: Some(LABEL_ALREADY_ATTACHED),
                    ..
                },
            )
            // Keyed on the code, not on the status alone -- unlike the task delete above,
            // where a 404 can only mean the task. A rename reads before it writes, so a
            // 404 here could come from either request, and a 404 that means something
            // else is a real rejection the user should hear about.
            | (
                Mutation::UpdateLabel { .. },
                ApiError::Rejected {
                    status: 404,
                    code: Some(LABEL_GONE),
                    ..
                },
            )
    )
}

/// Carry the labels an edit intended onto the server's answer.
///
/// Written when the server was believed not to echo labels in a task write's response.
/// Measured since, against dev: **it does** — a write that carried one label answered
/// with one label, matching the task. So this is belt and braces rather than the load
/// -bearing step it was documented as.
///
/// It stays because the measurement is one shape of one write, and the failure it guards
/// against is silent: an answer stored verbatim that dropped labels would leave the local
/// row wrong until the next pull, and the labels it restores are by construction the ones
/// the server just confirmed. `decompose` leaves an `UpdateTask` carrying the labels it is
/// *not* changing; anything it is changing has its own entry, and the caller only stores
/// this answer once none are left queued.
fn with_labels(mut task: Task, intended: &Task) -> Task {
    task.labels = intended.labels.clone();
    task
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected(status: u16) -> ApiError {
        ApiError::Rejected {
            status,
            code: None,
            message: String::new(),
        }
    }

    /// A timeout is the server declining to say, and the entry must stay queued.
    ///
    /// `408` comes from a reverse proxy in front of Vikunja rather than from Vikunja, and
    /// `425` says "you were early" -- neither decided anything about the request, so
    /// rolling the user's edit back discards work over a question nobody answered.
    #[test]
    fn a_timeout_is_not_the_servers_final_answer() {
        for status in [408, 425] {
            assert!(
                !is_permanent(&rejected(status)),
                "{status} decided nothing, so the edit must stay queued"
            );
        }
    }

    /// A redirect is a misconfigured URL, not a refusal, so the edit stays queued until
    /// the config is fixed rather than being rolled back.
    #[test]
    fn a_redirect_is_not_the_servers_final_answer() {
        assert!(!is_permanent(&ApiError::Redirected {
            status: 301,
            location: "https://vikunja.example/api/v1/tasks/1".into(),
        }));
    }

    /// The refusals that *are* final still are, including the 403 that reaches here.
    ///
    /// `Forbidden` is deliberately permanent: a detach the server has already honoured
    /// answers `403`, and `is_already_done` catches that case before this one is asked.
    #[test]
    fn a_refusal_is_the_servers_final_answer() {
        for status in [400, 404, 422] {
            assert!(is_permanent(&rejected(status)), "{status} is a refusal");
        }
        assert!(is_permanent(&ApiError::Forbidden {
            code: None,
            message: String::new(),
        }));
    }
}
