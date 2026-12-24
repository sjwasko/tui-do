//! Tasks and the types that hang off them.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::datetime::Timestamp;
use super::ids::{AttachmentId, CommentId, LabelId, ProjectId, TaskId};
use super::label::Label;
use super::user::User;

/// A task.
///
/// Field presence varies by endpoint: a task from a list endpoint carries labels and
/// assignees but no comments, while `GET /tasks/{id}` fills in more. Every field is
/// therefore `#[serde(default)]` — an absent field means "not requested", not "empty".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Task {
    /// Server-assigned identifier.
    #[serde(default)]
    pub id: TaskId,

    /// The project this task belongs to.
    #[serde(default)]
    pub project_id: ProjectId,

    /// Task title.
    #[serde(default)]
    pub title: String,

    /// Longer description. Vikunja's web editor stores HTML here, so this is not
    /// necessarily plain text or Markdown — see the renderer in `tui-do-ui`.
    #[serde(default)]
    pub description: String,

    /// Whether the task is complete.
    #[serde(default)]
    pub done: bool,

    /// When it was completed. Unset while `done` is false.
    #[serde(default)]
    pub done_at: Timestamp,

    /// Priority from 1 (low) to 5 (DO NOW); `0` means unset.
    #[serde(default)]
    pub priority: i64,

    /// Per-project sequence number, the `42` in `WORK-42`.
    #[serde(default)]
    pub index: i64,

    /// Human-readable identifier such as `WORK-42`. Empty when the project has no prefix.
    #[serde(default)]
    pub identifier: String,

    /// Whether the current user has favourited it.
    #[serde(default)]
    pub is_favorite: bool,

    /// Completion percentage, 0.0 to 1.0.
    ///
    /// Note the scale: Vikunja stores a fraction, not a percentage, despite the name.
    #[serde(default)]
    pub percent_done: f64,

    /// Manual sort position. Always `0` unless the task was fetched through a view
    /// endpoint, because positions are stored per view.
    #[serde(default)]
    pub position: f64,

    /// When the task is due.
    #[serde(default)]
    pub due_date: Timestamp,

    /// When work should begin.
    #[serde(default)]
    pub start_date: Timestamp,

    /// When work should finish.
    #[serde(default)]
    pub end_date: Timestamp,

    /// Repeat interval in seconds; `0` when the task does not repeat.
    #[serde(default)]
    pub repeat_after: i64,

    /// How the repeat interval is applied.
    #[serde(default)]
    pub repeat_mode: RepeatMode,

    /// Colour override as six hex digits, without a leading `#`.
    #[serde(default)]
    pub hex_color: String,

    /// Labels attached to the task.
    #[serde(default, deserialize_with = "crate::models::nullable::null_as_default")]
    pub labels: Vec<Label>,

    /// Users assigned to the task.
    ///
    /// List endpoints populate this, verified against dev — so an empty list means
    /// nobody is assigned, not that the endpoint declined to say. That is what makes it
    /// safe to pass a listed task straight back to `update_task`, which replaces the
    /// task from the body and would otherwise unassign everyone.
    #[serde(default, deserialize_with = "crate::models::nullable::null_as_default")]
    pub assignees: Vec<User>,

    /// Who created it.
    #[serde(default)]
    pub created_by: Option<User>,

    /// Reminders set on the task.
    #[serde(default, deserialize_with = "crate::models::nullable::null_as_default")]
    pub reminders: Vec<TaskReminder>,

    /// Attachments. Only populated by endpoints that return a full task.
    #[serde(default, deserialize_with = "crate::models::nullable::null_as_default")]
    pub attachments: Vec<TaskAttachment>,

    /// The attachment shown as the task's cover image; `0` when there is none.
    ///
    /// Carried although nothing here displays it, because the update body replaces it:
    /// measured on dev 2026-11-10, a `POST /tasks/{id}` that omitted it answered `200`
    /// and reset a cover of attachment 6 to 0. The listing carries it, so a task pulled
    /// into the store and written back keeps it.
    #[serde(default)]
    pub cover_image_attachment_id: AttachmentId,

    /// Comments, at most the first 50. Only populated when a listing asks for them.
    #[serde(default, deserialize_with = "crate::models::nullable::null_as_default")]
    pub comments: Vec<TaskComment>,

    /// Number of comments, or `None` when the server did not say.
    ///
    /// Vikunja 1.0 and 2.0 accept a listing that asks for comments and answer without them,
    /// so `None` is what tells "no comments" from "not told".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<i64>,

    /// Related tasks, grouped by how they relate.
    #[serde(default, deserialize_with = "crate::models::nullable::null_as_default")]
    pub related_tasks: HashMap<RelationKind, Vec<Task>>,

    /// The bucket this task sits in, when fetched through a Kanban view.
    #[serde(default)]
    pub bucket_id: i64,

    /// When it was created.
    #[serde(default)]
    pub created: Timestamp,

    /// When it was last modified.
    #[serde(default)]
    pub updated: Timestamp,
}

/// The result of merging a local edit onto the server's current copy of a task.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    /// The task to send.
    pub task: Task,

    /// Fields the user changed that someone else had also changed since. The user's
    /// value wins — that is their intent, and refusing it loses what they just typed —
    /// but they are owed the news that they wrote over somebody.
    pub collisions: Vec<&'static str>,
}

impl Task {
    /// Replay a local edit onto the server's current copy.
    ///
    /// Vikunja replaces a task from the request body and offers no concurrency control:
    /// no version, no ETag, and `updated` is server-set and unwritable. Measured on dev,
    /// a `POST /tasks/{id}` carrying only an id and a title cleared the description,
    /// priority and due date. So a write must send every field, and sending a copy read
    /// minutes ago reverts whatever anyone else changed in between — which for a fleet of
    /// boxes against one server is not an edge case but the ordinary Tuesday.
    ///
    /// This is a three-way merge. `before` is what the task looked like when the user
    /// started editing, `self` is what they want it to look like, and `server` is what is
    /// there now. A field the user did not touch keeps the server's value; a field they
    /// did keeps theirs. It does not make concurrent editing safe — nothing can, without
    /// a conditional write — but it narrows the window from "since this box last pulled"
    /// to the round trip of one request.
    ///
    /// `server` is destructured exhaustively on purpose: adding a field to [`Task`] then
    /// fails to compile here rather than silently defaulting to the server's value, which
    /// is how a field quietly becomes uneditable.
    #[must_use]
    pub fn merge_onto(&self, before: &Self, server: Self) -> Merged {
        let after = self;
        let mut collisions: Vec<&'static str> = Vec::new();

        let Self {
            id,
            project_id,
            title,
            description,
            done,
            done_at,
            priority,
            index,
            identifier,
            is_favorite,
            percent_done,
            position,
            due_date,
            start_date,
            end_date,
            repeat_after,
            repeat_mode,
            hex_color,
            labels,
            assignees,
            created_by,
            reminders,
            attachments,
            cover_image_attachment_id,
            comments,
            comment_count,
            related_tasks,
            bucket_id,
            created,
            updated,
        } = server;

        // Each binding above holds the server's value. Take the user's only where they
        // actually changed something; a field the interface never edits has
        // `before == after` and so keeps the server's copy for free -- which is what
        // makes `id`, `updated` and the read-only collections correct without a special
        // case for each.
        macro_rules! merge {
            ($field:ident) => {{
                if before.$field == after.$field {
                    $field
                } else {
                    if $field != before.$field {
                        collisions.push(stringify!($field));
                    }
                    after.$field.clone()
                }
            }};
        }

        // `done_at` follows `done`, and the server's stamp is the true one whenever it
        // agrees about `done`: it stamps the moment it is told, so this box's own stamp
        // never matches, and an undo would read the server's timestamp as someone else's
        // edit. Two boxes marking one task done keep the first completion time, and the
        // disagreement, if any, is reported on `done`.
        let merged_done = merge!(done);
        let done_at = if merged_done == done {
            done_at
        } else {
            after.done_at
        };

        Merged {
            task: Self {
                id: merge!(id),
                project_id: merge!(project_id),
                title: merge!(title),
                description: merge!(description),
                done: merged_done,
                done_at,
                priority: merge!(priority),
                index: merge!(index),
                identifier: merge!(identifier),
                is_favorite: merge!(is_favorite),
                percent_done: merge!(percent_done),
                position: merge!(position),
                due_date: merge!(due_date),
                start_date: merge!(start_date),
                end_date: merge!(end_date),
                repeat_after: merge!(repeat_after),
                repeat_mode: merge!(repeat_mode),
                hex_color: merge!(hex_color),
                labels: merge!(labels),
                assignees: merge!(assignees),
                created_by: merge!(created_by),
                reminders: merge!(reminders),
                attachments: merge!(attachments),
                cover_image_attachment_id: merge!(cover_image_attachment_id),
                comments: merge!(comments),
                comment_count: merge!(comment_count),
                related_tasks: merge!(related_tasks),
                bucket_id: merge!(bucket_id),
                created: merge!(created),
                updated: merge!(updated),
            },
            collisions,
        }
    }

    /// The best available label for this task in a list.
    #[must_use]
    pub fn display_identifier(&self) -> String {
        if self.identifier.is_empty() {
            format!("#{}", self.id)
        } else {
            self.identifier.clone()
        }
    }

    /// Whether a priority was actually set.
    ///
    /// Vikunja uses `0` rather than null for "no priority", so a bare comparison would
    /// treat unset tasks as lower priority than "low".
    #[must_use]
    pub fn has_priority(&self) -> bool {
        self.priority > 0
    }

    /// Whether the task is overdue relative to `now`.
    ///
    /// Completed tasks are never overdue, and a task with no due date cannot be.
    #[must_use]
    pub fn is_overdue(&self, now: jiff::Timestamp) -> bool {
        !self.done && self.due_date.get().is_some_and(|due| due < now)
    }

    /// Whether this task repeats on completion.
    #[must_use]
    pub fn repeats(&self) -> bool {
        self.repeat_after > 0 || self.repeat_mode != RepeatMode::AfterAmount
    }

    /// Take a label off this task, if it carries it.
    pub fn drop_label(&mut self, label: LabelId) {
        self.labels.retain(|held| held.id != label);
    }
}

/// How a repeating task's next occurrence is calculated.
///
/// Serialised as an integer. Note that the spec's *prose* for `repeat_mode` claims the
/// third variant is `3`; the enum declaration and `x-enum-varnames` in the same document
/// both say `2`. The enum is authoritative — the description is wrong upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(from = "i64", into = "i64")]
pub enum RepeatMode {
    /// Repeat after the interval in `repeat_after`.
    #[default]
    AfterAmount,
    /// Repeat monthly, ignoring `repeat_after`.
    Monthly,
    /// Repeat measured from the completion date rather than the previous due date.
    FromCurrentDate,
    /// A mode this client does not know about; preserved so it round-trips unchanged.
    Unknown(i64),
}

impl From<i64> for RepeatMode {
    fn from(value: i64) -> Self {
        match value {
            0 => Self::AfterAmount,
            1 => Self::Monthly,
            2 => Self::FromCurrentDate,
            other => Self::Unknown(other),
        }
    }
}

impl From<RepeatMode> for i64 {
    fn from(value: RepeatMode) -> Self {
        match value {
            RepeatMode::AfterAmount => 0,
            RepeatMode::Monthly => 1,
            RepeatMode::FromCurrentDate => 2,
            RepeatMode::Unknown(other) => other,
        }
    }
}

/// The body `PUT /tasks/{taskID}/relations` takes.
///
/// `task_id` duplicates the path parameter on purpose: Vikunja binds the path first and
/// the JSON body second, so a body that omits it sends `0` and the server looks up task
/// zero. The same binding order that makes `PUT /projects/31/tasks` answer `404` about a
/// project that exists, and that makes `POST /labels/12` carrying `"id": 13` write to
/// label 13. Every body that shadows a path parameter writes the path value into itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRelation {
    /// The task the relation is being added to. Must match the path.
    pub task_id: TaskId,
    /// The task on the other end.
    pub other_task_id: TaskId,
    /// How they relate.
    pub relation_kind: RelationKind,
}

/// How two tasks relate.
///
/// Used as a map key in [`Task::related_tasks`], so it must be a string enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RelationKind {
    /// Relation kind the server did not classify.
    #[default]
    Unknown,
    /// The related task is a child of this one.
    Subtask,
    /// The related task is the parent of this one.
    Parenttask,
    /// Loosely related.
    Related,
    /// This task duplicates the related one.
    DuplicateOf,
    /// The related task duplicates this one.
    Duplicates,
    /// This task blocks the related one.
    Blocking,
    /// This task is blocked by the related one.
    Blocked,
    /// This task comes before the related one.
    Precedes,
    /// This task comes after the related one.
    Follows,
    /// Copied from the related task.
    CopiedFrom,
    /// Copied to the related task.
    CopiedTo,
}

/// A reminder attached to a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskReminder {
    /// When the reminder fires.
    #[serde(default)]
    pub reminder: Timestamp,

    /// Offset in seconds from the anchor date, for relative reminders.
    #[serde(default)]
    pub relative_period: i64,

    /// The date `relative_period` is measured from; `None` for an absolute reminder.
    ///
    /// Not optional on the wire for a relative reminder. Measured on dev 2026-11-10: a
    /// `POST /tasks/{id}` carrying `relative_period: -3600` without it, or with `""` or
    /// `null`, is refused with `400` / 4022 "Please provide what the reminder date is
    /// relative to" -- so dropping it on read made every later edit of the task fail.
    /// The server spells "absolute" as `""` and accepts the key absent, which is how
    /// `None` is sent.
    #[serde(
        default,
        deserialize_with = "ReminderRelation::deserialize_optional",
        skip_serializing_if = "Option::is_none"
    )]
    pub relative_to: Option<ReminderRelation>,
}

/// Which of a task's dates a relative reminder is measured from.
///
/// The spec's `models.ReminderRelation` enum. A value outside it is kept verbatim, so a
/// newer server's relation round-trips rather than failing the page or being dropped.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ReminderRelation {
    /// Relative to `due_date`.
    DueDate,
    /// Relative to `start_date`.
    StartDate,
    /// Relative to `end_date`.
    EndDate,
    /// A relation this client does not know about.
    Other(String),
}

impl ReminderRelation {
    /// The wire spelling.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::DueDate => "due_date",
            Self::StartDate => "start_date",
            Self::EndDate => "end_date",
            Self::Other(other) => other,
        }
    }

    /// Read the wire spelling, where `""` means "no relation".
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "" => None,
            other => Some(Self::from(other.to_string())),
        }
    }

    /// serde adapter: absent, `null` and `""` all mean an absolute reminder.
    fn deserialize_optional<'de, D>(de: D) -> Result<Option<Self>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw: Option<String> = Option::deserialize(de)?;
        Ok(raw.as_deref().and_then(Self::parse))
    }
}

impl From<String> for ReminderRelation {
    fn from(value: String) -> Self {
        match value.as_str() {
            "due_date" => Self::DueDate,
            "start_date" => Self::StartDate,
            "end_date" => Self::EndDate,
            _ => Self::Other(value),
        }
    }
}

impl From<ReminderRelation> for String {
    fn from(value: ReminderRelation) -> Self {
        value.as_str().to_string()
    }
}

/// A file attached to a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskAttachment {
    /// Server-assigned identifier.
    #[serde(default)]
    pub id: AttachmentId,

    /// The task this is attached to.
    #[serde(default)]
    pub task_id: TaskId,

    /// Who uploaded it.
    #[serde(default)]
    pub created_by: Option<User>,

    /// When it was uploaded.
    #[serde(default)]
    pub created: Timestamp,
}

/// A comment on a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskComment {
    /// Server-assigned identifier.
    #[serde(default)]
    pub id: CommentId,

    /// Comment body. HTML, like task descriptions.
    #[serde(default)]
    pub comment: String,

    /// Who wrote it.
    #[serde(default)]
    pub author: Option<User>,

    /// When it was posted.
    #[serde(default)]
    pub created: Timestamp,

    /// When it was last edited.
    #[serde(default)]
    pub updated: Timestamp,
}

/// A Kanban bucket within a project view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Bucket {
    /// Server-assigned identifier.
    #[serde(default)]
    pub id: i64,

    /// Bucket name.
    #[serde(default)]
    pub title: String,

    /// Ordering among the view's buckets.
    #[serde(default)]
    pub position: f64,

    /// Maximum tasks allowed; `0` means unlimited.
    #[serde(default)]
    pub limit: i64,

    /// Number of tasks in the bucket.
    #[serde(default)]
    pub count: i64,

    /// Who created it.
    ///
    /// The whole user, not an id: the spec gives `models.Bucket.created_by` as
    /// `allOf: [user.User]`, so the server sends an object here and an `i64` would fail
    /// to deserialize -- taking the entire buckets response down with it. Latent until
    /// Phase 6 wires `VIEW_BUCKETS`, and invisible to the conformance test, which
    /// compares field *names* against the spec and never their types.
    #[serde(default)]
    pub created_by: Option<User>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn at(y: i16, m: i8, d: i8) -> jiff::Timestamp {
        jiff::tz::TimeZone::UTC
            .to_timestamp(jiff::civil::datetime(y, m, d, 12, 0, 0, 0))
            .expect("valid test timestamp")
    }

    #[test]
    fn unset_priority_is_distinguishable_from_low() {
        let unset = Task::default();
        assert!(!unset.has_priority());
        let low = Task {
            priority: 1,
            ..Task::default()
        };
        assert!(low.has_priority());
    }

    #[test]
    fn overdue_requires_a_due_date_in_the_past_and_an_open_task() {
        let now = at(2026, 8, 24);

        let no_due = Task::default();
        assert!(!no_due.is_overdue(now));

        let past = Task {
            due_date: Some(at(2026, 8, 1)).into(),
            ..Task::default()
        };
        assert!(past.is_overdue(now));

        let future = Task {
            due_date: Some(at(2026, 9, 1)).into(),
            ..Task::default()
        };
        assert!(!future.is_overdue(now));

        let done = Task {
            due_date: Some(at(2026, 8, 1)).into(),
            done: true,
            ..Task::default()
        };
        assert!(!done.is_overdue(now));
    }

    #[test]
    fn a_task_with_no_dates_is_not_ancient() {
        // The regression this guards: Vikunja sends the zero time for unset dates, so
        // naive parsing yields a year-1 due date and every task reads as overdue.
        let json = r#"{
            "id": 1, "title": "no dates",
            "due_date": "0001-01-01T00:00:00Z",
            "start_date": "0001-01-01T00:00:00Z",
            "end_date": "0001-01-01T00:00:00Z"
        }"#;
        let task: Task = serde_json::from_str(json).unwrap();
        assert_eq!(task.due_date.get(), None);
        assert!(!task.is_overdue(at(2026, 8, 24)));
    }

    #[test]
    fn display_identifier_falls_back_to_the_id() {
        let with_prefix = Task {
            identifier: "WORK-42".into(),
            ..Task::default()
        };
        assert_eq!(with_prefix.display_identifier(), "WORK-42");

        let without = Task {
            id: TaskId(42),
            ..Task::default()
        };
        assert_eq!(without.display_identifier(), "#42");
    }

    #[test]
    fn repeat_mode_round_trips_and_tolerates_unknown_values() {
        for raw in [0, 1, 2] {
            let mode: RepeatMode = serde_json::from_str(&raw.to_string()).unwrap();
            assert_eq!(serde_json::to_string(&mode).unwrap(), raw.to_string());
        }
        // An unrecognised mode is preserved rather than silently rewritten to 0, so a
        // round-trip through tui-do does not corrupt a task it does not understand.
        let future: RepeatMode = serde_json::from_str("7").unwrap();
        assert_eq!(future, RepeatMode::Unknown(7));
        assert_eq!(serde_json::to_string(&future).unwrap(), "7");
    }

    #[test]
    fn a_reminders_relation_reads_every_spelling_of_absent_and_keeps_unknown_ones() {
        for raw in [
            r#"{"relative_period": 0}"#,
            r#"{"relative_period": 0, "relative_to": null}"#,
            r#"{"relative_period": 0, "relative_to": ""}"#,
        ] {
            let reminder: TaskReminder = serde_json::from_str(raw).unwrap();
            assert_eq!(reminder.relative_to, None, "{raw}");
            // Sent absent, which the server accepted for an absolute reminder.
            let sent = serde_json::to_value(&reminder).unwrap();
            assert!(sent.get("relative_to").is_none(), "{sent}");
        }
        for (raw, expected) in [
            ("due_date", ReminderRelation::DueDate),
            ("start_date", ReminderRelation::StartDate),
            ("end_date", ReminderRelation::EndDate),
            ("created", ReminderRelation::Other("created".into())),
        ] {
            let json = format!(r#"{{"relative_period": -60, "relative_to": "{raw}"}}"#);
            let reminder: TaskReminder = serde_json::from_str(&json).unwrap();
            assert_eq!(reminder.relative_to, Some(expected));
            let sent = serde_json::to_value(&reminder).unwrap();
            assert_eq!(sent["relative_to"], raw);
        }
    }

    #[test]
    fn related_tasks_deserialize_keyed_by_relation_kind() {
        let json = r#"{
            "id": 1, "title": "parent",
            "related_tasks": {"subtask": [{"id": 2, "title": "child"}]}
        }"#;
        let task: Task = serde_json::from_str(json).unwrap();
        let subtasks = task
            .related_tasks
            .get(&RelationKind::Subtask)
            .expect("subtask relation present");
        assert_eq!(subtasks.len(), 1);
        assert_eq!(subtasks[0].title, "child");
    }

    #[test]
    fn absent_collections_default_to_empty() {
        // List endpoints omit comments and attachments entirely.
        let task: Task = serde_json::from_str(r#"{"id":1,"title":"t"}"#).unwrap();
        assert!(task.labels.is_empty());
        assert!(task.comments.is_empty());
        assert!(task.related_tasks.is_empty());
    }

    #[test]
    fn an_undo_of_a_done_is_not_a_collision_on_the_servers_done_at() {
        // Found driving the key remap on dev, 2026-11-09: `t` then `U` toasted an
        // overwrite of `done_at` with no other client involved. The local done stamps
        // its own `done_at`, the server stamps another, and the undo's `before` carries
        // the local one -- so the server's own timestamp read as someone else's edit.
        let open = Task {
            id: TaskId(7),
            title: "water the plants".into(),
            ..Task::default()
        };
        let done_here = Task {
            done: true,
            done_at: Some(at(2026, 11, 9)).into(),
            ..open.clone()
        };
        let done_there = Task {
            done: true,
            done_at: Some(at(2026, 11, 10)).into(),
            ..open.clone()
        };

        let merged = open.merge_onto(&done_here, done_there);

        assert!(merged.collisions.is_empty(), "{:?}", merged.collisions);
        assert!(!merged.task.done);
        assert_eq!(merged.task.done_at.get(), None);
    }

    #[test]
    fn two_boxes_marking_a_task_done_keep_the_first_completion_time() {
        // Found by the 2026-11-10 review of the fix above: with `done_at` out of the
        // collision check, this box's later stamp replaced the other box's completion
        // time. The server's stamp wins whenever it agrees the task is done.
        let open = Task {
            id: TaskId(7),
            ..Task::default()
        };
        let done_here = Task {
            done: true,
            done_at: Some(at(2026, 11, 10)).into(),
            ..open.clone()
        };
        let done_there = Task {
            done: true,
            done_at: Some(at(2026, 11, 9)).into(),
            ..open.clone()
        };

        let merged = done_here.merge_onto(&open, done_there);

        assert!(merged.task.done);
        assert_eq!(merged.task.done_at.get(), Some(at(2026, 11, 9)));
        assert_eq!(merged.collisions, vec!["done"]);
    }
}
