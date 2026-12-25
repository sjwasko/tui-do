//! Side effects, described rather than performed.
//!
//! `update` returns these; the effect runtime in the binary crate executes them and sends
//! the results back as [`crate::Msg`]. They carry fully-built `tui-do-core` values so the
//! runtime decides nothing — it looks up no state and makes no choice about what to load.

use tui_do_core::models::ProjectId;
use tui_do_core::store::{Mutation, TaskFilter, TaskSort};

use crate::overlay::WriteSeq;
use crate::query::QueryId;

/// A side effect requested by `update`.
///
/// `Eq` is deliberately absent: a `Mutation` carries a `Task`, and a task carries
/// `percent_done`, which is a float. Tests compare these with `assert_eq!` on
/// `PartialEq`, which is all they need.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Effect {
    /// Read tasks, and answer with [`crate::Msg::TasksLoaded`] carrying `id`.
    LoadTasks {
        /// Correlates the answer with the request that is still current.
        id: QueryId,
        /// What to read.
        filter: TaskFilter,
        /// In what order.
        sort: TaskSort,
    },

    /// Read the project list.
    LoadProjects,

    /// Read the label list.
    LoadLabels,

    /// Read the usernames the store has seen, for `@` completion in the add prompt.
    LoadUsers,

    /// Read per-project task counts for the sidebar.
    LoadCounts,

    /// Read how many changes are still queued, and answer with
    /// [`crate::Msg::PendingLoaded`].
    ///
    /// The outbox is shared: `tui-do add` in another terminal writes to the same one, and
    /// so does a second interface. A count carried forward from the last sync report is
    /// only ever right by luck.
    LoadPending,

    /// Remember the project to open on next launch. `None` means "everything".
    RememberProject(Option<ProjectId>),

    /// Remember light mode, dark mode or neither for the next launch.
    RememberMode(crate::theme::Mode),

    /// Remember the set of colours for the next launch.
    RememberColors(crate::theme::ColorSet),

    /// Remember the pane widths for the next launch.
    RememberWidths(crate::geometry::Widths),

    /// Remember not to show the key-change notice at startup again.
    DismissKeysNotice,

    /// Apply a change locally and queue it for the server.
    ///
    /// One effect for every kind of write, because `Store::queue` already does both
    /// halves in a single transaction. The model has *already* applied it to its own
    /// snapshot by the time this runs — a task list that waits for SQLite before showing
    /// a tick is the lag this project exists to remove.
    ///
    /// Answered with [`crate::Msg::Written`] or [`crate::Msg::WriteFailed`] naming `write`
    /// once the store has answered, then [`crate::Msg::Reload`]. Until a load issued after
    /// that answer comes back, the model lays this edit over whatever loads return: one
    /// issued earlier may have read the store before it held the write.
    Apply {
        /// The model's number for this write, carried back on the answer.
        write: WriteSeq,
        /// What to store and queue.
        mutation: Mutation,
    },

    /// Push, then fetch only what the server says has changed.
    ///
    /// What `r` asks for, and the reason it is not [`Self::SyncFull`]: against the dev
    /// instance a complete listing is seventy-eight pages and fifteen seconds, where the
    /// same pull filtered to what changed is one page. The trade is that it cannot see
    /// a *deletion* — a filtered listing names what changed, and a task removed
    /// elsewhere changes nothing it could name.
    SyncNow,

    /// Push, then fetch everything and remove what the server no longer has.
    ///
    /// What startup and the timer do anyway; `R` is for wanting it before either.
    SyncFull,

    /// Hand this URL to the desktop.
    ///
    /// A subprocess, so it is described here and performed by the runtime -- rule 1. The
    /// choice between this and [`Self::CopyToClipboard`] is already taken by the time it
    /// arrives: `update` reads `Model::url_action`, which the runtime set at startup, so
    /// the runtime still decides nothing.
    OpenUrl(String),

    /// Put this text in the clipboard, and prefer the clipboard of the machine the user
    /// is sitting at over the one tui-do is running on.
    CopyToClipboard(String),

    /// Hand the terminal to the user's editor, on this title and description.
    ///
    /// Answered with [`crate::Msg::Composed`], or [`crate::Msg::EffectFailed`] when the
    /// editor would not start or was told to cancel.
    OpenEditor {
        /// The title, which goes on the first line.
        title: String,
        /// The description, which goes below it.
        description: String,
    },

    /// Leave the application.
    Quit,
}
