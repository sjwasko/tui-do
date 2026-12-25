//! Everything that can happen, as data.
//!
//! A `Msg` is the only way the outside world reaches the model. The effect runtime turns
//! terminal events, store answers and [`tui_do_core::SyncEvent`]s into these; `update`
//! turns them into state changes and [`crate::Effect`]s. Nothing else crosses the line.

use crossterm::event::KeyEvent;
use tui_do_core::models::{Label, Project, Task, TaskId, User};
use tui_do_core::store::{ProjectCounts, QueueHealth};
use tui_do_core::SyncEvent;
use tui_do_core::ZonedTime;

use crate::overlay::WriteSeq;
use crate::query::QueryId;

/// Something that happened.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Msg {
    /// A key was pressed.
    Key(KeyEvent),

    /// Text was pasted.
    Paste(String),

    /// The terminal was resized, to these columns and rows.
    Resize(u16, u16),

    /// The clock advanced.
    ///
    /// Carries the time rather than reading it, because `update` is pure: "two minutes
    /// ago" and "overdue" are decisions about now, and now has to arrive from outside.
    Tick(ZonedTime),

    /// The store answered a task query.
    TasksLoaded {
        /// Which query this answers. A stale id is dropped.
        id: QueryId,
        /// The rows, already ordered by the store.
        tasks: Vec<Task>,
    },

    /// The store answered with the project list.
    ProjectsLoaded(Vec<Project>),

    /// The store answered with the label list.
    LabelsLoaded(Vec<Label>),

    /// The store answered with the users it has seen.
    UsersLoaded(Vec<User>),

    /// The store answered with per-project task counts.
    CountsLoaded(ProjectCounts),

    /// How many changes the outbox is still holding.
    PendingLoaded(QueueHealth),

    /// Something changed underneath the model; read it all again.
    ///
    /// Sent by the runtime after a write lands, so the list shows what was actually
    /// stored rather than what the model optimistically drew.
    Reload,

    /// A store read failed. The interface stays usable and says so.
    StoreFailed(String),

    /// The store assigned this id to the task the user just created.
    ///
    /// The interface cannot work this out for itself: a provisional id comes from the
    /// store's own counter, inside the transaction that queues the create. Without being
    /// told, the optimistic row carries the placeholder `TaskId(0)`, the reload that
    /// follows cannot find it, and the selection falls back to the first row -- so the
    /// next keystroke acts on a task the user never chose.
    ///
    /// Sent before [`Self::Written`] for the same `write`.
    TaskCreated {
        /// The write that created it.
        write: WriteSeq,
        /// The id the store gave it.
        id: TaskId,
    },

    /// The store now holds this write.
    ///
    /// Not yet proof that the list shows it: a load already in flight may have read the
    /// store first. The next load issued after this one is.
    Written(WriteSeq),

    /// The store refused this write, in words for the user.
    ///
    /// The model drew it already; it stops drawing it, and the reload that follows shows
    /// what was actually stored.
    WriteFailed {
        /// The write that failed.
        write: WriteSeq,
        /// What went wrong.
        message: String,
    },

    /// An effect the runtime performed could not be done, in words for the user.
    ///
    /// Distinct from [`Self::StoreFailed`], which is a banner about the data being stale.
    /// This is a toast about one action the user just asked for -- opening a link on a box
    /// with no handler for it, say -- and nothing about the interface is wrong afterwards.
    EffectFailed(String),

    /// The user's editor closed, and the file held this.
    Composed {
        /// The first line.
        title: String,
        /// Everything below it.
        description: String,
    },

    /// The sync engine reported something.
    Sync(SyncEvent),
}
