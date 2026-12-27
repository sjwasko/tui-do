//! The one function that changes anything.
//!
//! `update` is pure and synchronous: it takes a message, mutates the model, and returns
//! the side effects it would like performed. It cannot await, cannot read a clock and
//! cannot touch a store — every one of those arrives as a [`Msg`] and leaves as an
//! [`Effect`]. That is what keeps the render loop from ever blocking.

use crossterm::event::{KeyCode, KeyModifiers};
use tui_do_core::config::{QuickAction, QuickActionKind};
use tui_do_core::models::{Label, LabelId, Project, ProjectId, Task, TaskComment, TaskId, User};
use tui_do_core::quickadd;
use tui_do_core::store::{
    due_soon_before, is_provisional_label, Mutation, ProjectCounts, Subject, TaskSort,
};
use tui_do_core::sync::{Phase, Stage};
use tui_do_core::SyncEvent;
use tui_do_core::ZonedTime;

use crate::effect::Effect;
use crate::geometry::{self, Widths};
use crate::keymap::{resolve, Action, Key, Resolved, KEYMAP};
use crate::modal::{
    split_label_names, Candidate, CommentsState, ConfirmLabelsState, DueState, EditDraft,
    EditState, HelpState, LabelEditState, LabelsState, Modal, Outcome, Pending, Pick, PickerKind,
    PickerState, Prefilled, PriorityState, QuickActionsState, SearchState, Submission, TextInput,
};
use crate::model::{Focus, Model, SyncStatus, Toast, UrlAction};
use crate::msg::Msg;
use crate::overlay::{land, Landed};
use crate::query::{Scope, TASK_LIMIT};
use crate::rows;
use crate::sidebar::{self, SidebarTarget};
use crate::theme::{ColorSet, Mode};
use crate::urls;

/// Apply a message.
pub fn update(model: &mut Model, msg: Msg) -> Vec<Effect> {
    let effects = on_msg(model, msg);
    // The keyboard left the pane that had the whole window, or its task went away.
    if model.panes.zoom != model.zoom() {
        unzoom(model);
    }
    // Or its last task did, and the preview is not drawn without one.
    settle_focus(model);
    settle_description(model);
    effects
}

fn on_msg(model: &mut Model, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Key(event) => match Key::from_event(event) {
            Some(key) => on_key(model, key),
            None => Vec::new(),
        },
        Msg::Paste(text) => on_paste(model, &text),
        Msg::Resize(width, height) => {
            model.size = (width, height);
            settle_focus(model);
            keep_selection_visible(model);
            keep_sidebar_visible(model);
            Vec::new()
        }
        Msg::Tick(now) => {
            // What is overdue changes by the minute and what is due soon at midnight, with
            // nothing written to say so. One small local read a minute keeps both right.
            let minute = |at: &ZonedTime| at.timestamp().as_second().div_euclid(60);
            let new_minute = minute(&now) != minute(&model.now);
            let new_day = now.date() != model.now.date();
            model.now = now;
            // A task that has just become overdue gets a heading, and the rows below move.
            keep_selection_visible(model);
            if let Some(toast) = &mut model.status.toast {
                toast.ticks = toast.ticks.saturating_sub(1);
                if toast.ticks == 0 {
                    model.status.toast = None;
                }
            }
            let mut effects = Vec::new();
            if new_day && model.query.scope == Scope::DueSoon {
                effects.extend(reload_tasks(model));
            }
            if new_minute {
                effects.push(Effect::LoadCounts);
            }
            effects
        }
        Msg::TasksLoaded { id, tasks } => {
            // An answer to a query the user has already moved on from. Dropping it is the
            // whole reason the id exists.
            if id != model.query_id {
                return Vec::new();
            }
            model.data.truncated = tasks.len() as u32 >= TASK_LIMIT;
            // Taken as it stands, an answer read a moment before a later write landed puts
            // that task back as it was -- a row just marked done reappears and a held `t`
            // presses it again (BUG-22). So what this load cannot be trusted with is laid
            // back over it first.
            let mut tasks = tasks;
            model.unconfirmed.replay(id, &mut tasks, &model.query);
            model.data.tasks = tasks;
            model.data.loading = false;
            model.data.error = None;
            if model.selected_index().is_none() {
                model.list.selected = model.data.tasks.first().map(|task| task.id);
                model.list.preview_scroll = 0;
            }
            keep_selection_visible(model);
            Vec::new()
        }
        Msg::ProjectsLoaded(projects) => {
            model.data.projects = projects;
            let effects = settle_sidebar_selection(model);
            keep_sidebar_visible(model);
            effects
        }
        Msg::LabelsLoaded(labels) => absorb_labels(model, labels),
        Msg::UsersLoaded(users) => {
            model.data.users = users;
            Vec::new()
        }
        Msg::CountsLoaded(counts) => {
            model.data.counts = counts;
            Vec::new()
        }
        Msg::PendingLoaded(health) => {
            model.status.queued = health.queued;
            model.status.failing = health.failing;
            model.status.queue_error = health.last_error;
            Vec::new()
        }
        Msg::Reload => reload_everything(model),
        Msg::TaskCreated { write, id } => {
            // Follow the task that was just made, whatever it contained. `apply_locally`
            // selected the placeholder id because that is all it had; this is the store's
            // answer, and it arrives before the reload so `TasksLoaded` finds the row and
            // leaves the selection alone. The drawn copy learns it too, so a replay over a
            // load that already has the row recognises it rather than adding another.
            //
            // The undo and redo stacks learn it here too. `edit` pushed the create's
            // inverse before the store had allocated anything, so it names the placeholder
            // `TaskId(0)` -- and adoption only moves the provisional id to the server's, so
            // an inverse still on `0` deleted nothing on `U` and `C-r` then made a second
            // task. Once this has run, adoption carries it the rest of the way.
            if let Some(drawn) = model.unconfirmed.created(write, id) {
                for stack in [&mut model.undo, &mut model.redo] {
                    name_created(stack, &drawn, id);
                }
                // The row on screen and a dialog opened on it before this arrived hold the
                // placeholder too; left alone, the dialog would answer "That task is gone"
                // about the task just made, until the reload renumbered the row.
                if let Some(row) = model.data.tasks.iter_mut().find(|row| **row == drawn) {
                    row.id = id;
                }
                for modal in &mut model.modals {
                    modal.retarget_task(drawn.id, id);
                }
            }
            model.list.selected = Some(id);
            model.list.preview_scroll = 0;
            Vec::new()
        }
        Msg::Written(write) => {
            model.unconfirmed.stored(write, model.query_id);
            Vec::new()
        }
        Msg::WriteFailed { write, message } => {
            // A create the store never wrote leaves its inverse on the undo stack naming
            // the placeholder `TaskId(0)`, which `U` refuses as still saving -- for good,
            // and with every older entry stuck behind it. It undoes nothing, so it goes.
            if let Some(drawn) = model.unconfirmed.failed(write) {
                for stack in [&mut model.undo, &mut model.redo] {
                    stack.retain(|mutation| !carries_create(mutation, &drawn));
                }
            }
            update(model, Msg::StoreFailed(message))
        }
        Msg::Composed { title, description } => {
            if let Some(Modal::Edit(form)) = model.modals.last_mut() {
                form.title = crate::modal::TextInput::new(title);
                form.description = crate::modal::TextInput::multiline(description);
            }
            Vec::new()
        }
        Msg::EffectFailed(message) => {
            model.toast(Toast::error(message));
            Vec::new()
        }
        Msg::StoreFailed(message) => {
            model.data.loading = false;
            model.data.error = Some(message.clone());
            model.toast(Toast::error(message));
            Vec::new()
        }
        Msg::Sync(event) => on_sync(model, event),
    }
}

/// React to a sync event.
///
/// A finished pass is the only one that reloads: the store has just changed underneath
/// the list, and nothing else would tell the interface about it.
/// A write the server refused: explain it, forget its undo history, and reload.
///
/// Hoisted out of `on_sync`'s `SyncEvent::Rejected` arm, which was roughly 60 of that
/// function's 134 lines and did four separate jobs while every other arm did one. The body
/// is unchanged; the reasoning in the comments is the record of why each job is here.
fn on_rejected(model: &mut Model, subject: Subject, kind: &str, message: &str) -> Vec<Effect> {
    // Cleared before the release below, which toasts. `Model::toast` is a single
    // slot, so what is standing afterwards can only be the release's own note --
    // where without this an unrelated toast left over from a moment ago would be
    // folded into the rejection as though it were about it. Nothing is lost: the
    // message below is set unconditionally.
    model.status.toast = None;
    let released = release_held_labels(model, subject, kind);
    let aside = model.status.toast.take().map(|toast| toast.text);
    // The one event the user must see: their edit has just vanished from the
    // screen and they are owed an explanation.
    //
    // Combined rather than sequential, because the slot is one deep and the two
    // messages are about one event. The rejection has to win -- it is the half
    // the user cannot work out by looking -- but a released submission that went
    // out without its label would then be written and overwritten inside the same
    // update, leaving the task row itself as the only signal it happened.
    let kind = match kind {
        "add_comment" => "comment",
        other => other,
    };
    model.toast(Toast::error(match aside {
        Some(note) => format!("{kind} rejected: {message} — {note}"),
        None => format!("{kind} rejected: {message}"),
    }));
    // An inverse of a change that never happened is not an undo of anything. The
    // store has rolled the row back, so replaying the inverse would queue a write
    // derived from a state the server never held -- `U` after a rejected create
    // asks it to delete an id it has never seen. Drop what named this task from
    // both stacks and leave the rest of the session's history intact.
    // A refused comment took none of the task's edits with it.
    if kind != "comment" {
        model.undo.retain(|mutation| mutation.subject() != subject);
        model.redo.retain(|mutation| mutation.subject() != subject);
    }
    if let Subject::Label(label) = subject {
        if is_provisional_label(label) {
            forget_label(model, label);
        }
    }
    // And it has to actually vanish. The store rolled the row back before this
    // event was emitted, but the screen is drawn from the last query's answer, so
    // without a reload the toast says "rejected" over a row still showing the
    // change. Nothing else reloads in time either: an edit reaches the server via
    // a standalone push, which ends at `Pushed` -- and that returns only
    // `LoadPending`. The next full pass is five minutes away by default, so the
    // contradiction sits on screen until the user presses `r`.
    //
    // The counts go too: a rejected done-toggle changes how many tasks a project
    // is showing as open.
    //
    // The labels go too, and that became reachable when the `l` form learned to
    // create one. The store rolls a rejected `CreateLabel` back, but
    // `model.data.labels` and any open label form still hold the provisional --
    // ticked, because creating is what ticked it -- so the user's next Enter
    // queues an `AttachLabel` for an id the server has never had, which fails in
    // turn. A rejected `UpdateLabel` is the same story with a rename: the store
    // has the old title and both snapshots show the new one.
    //
    // The released work leads, and the reload follows it. A resumed `CreateTask`
    // and the task reload are two effects the runtime spawns on two tasks of its
    // own, so a reload that read the store first would answer without the row the
    // user has just watched appear and blank it until something reloaded again.
    // Spawn order is a head start rather than a guarantee -- `Effect::Apply`
    // sends `Msg::Reload` once its write lands, which is what actually closes the
    // window -- but the wrong order here loses that race every time and this one
    // wins it nearly always.
    let mut effects = released;
    effects.extend(reload_tasks(model));
    effects.push(Effect::LoadCounts);
    effects.push(Effect::LoadLabels);
    effects.push(Effect::LoadPending);
    effects
}

/// Forget a provisional label the store has just discarded, everywhere it is held by id.
///
/// A prune by subject is not enough for a label (BUG-27). An attach's inverse is a
/// `DetachLabel` whose subject is the *task*, so it survived still naming `-1`: `U` then
/// sent `DELETE /tasks/T/labels/-1` and `C-r` a `PUT` with `label_id: -1`, which is a
/// 4xx the drain treats as permanent -- discarding every other entry queued for `T`.
///
/// So two rules, one per shape. An entry that *sends* the id is about the label and is
/// dropped, by the same test `sync::references` uses for the queue. An entry that only
/// *carries* it on a task is still the user's change to everything else, and loses the
/// label instead: undoing a delete re-creates the task, and its labels are split into
/// attaches. An `UpdateTask` left with nothing but the label to change was an undo of
/// that label alone, and goes too.
///
/// Beyond the stacks, everything else that holds it, because the reload the rejection
/// asks for has not answered yet and the store's guard would only turn each of these
/// into a toast nobody can explain:
///
/// * the pool and the rows on screen -- a save resolves label names against the pool,
///   and a delete pushes an inverse built from the row,
/// * an open edit form, in both its `before` (a detach) and its labels field (an attach,
///   by name),
/// * an open label form or label picker, where it could still be ticked or picked.
///
/// Only for a provisional label. A rejected rename of a real label leaves the label on
/// the server, and undoing its attach is still a real undo.
fn forget_label(model: &mut Model, label: LabelId) {
    for stack in [&mut model.undo, &mut model.redo] {
        stack.retain_mut(|mutation| {
            if mutation.wire_label() == Some(label) {
                return false;
            }
            mutation.strip_label(label);
            !matches!(mutation, Mutation::UpdateTask { before, after } if before == after)
        });
    }
    // Its title, read before the pool loses it: the edit form holds names, not ids.
    let dead = model
        .data
        .labels
        .iter()
        .chain(model.data.tasks.iter().flat_map(|task| task.labels.iter()))
        .find(|held| held.id == label)
        .cloned();
    model.data.labels.retain(|held| held.id != label);
    for task in &mut model.data.tasks {
        task.drop_label(label);
    }
    for modal in &mut model.modals {
        match modal {
            Modal::Edit(state) => {
                let fallback = Label {
                    id: label,
                    ..Label::default()
                };
                let dead = dead.as_ref().unwrap_or(&fallback);
                let title_still_known = model
                    .data
                    .labels
                    .iter()
                    .any(|held| held.title.eq_ignore_ascii_case(dead.title.trim()));
                state.forget_label(dead, dead.title.is_empty() || title_still_known);
            }
            Modal::Labels(state) => state.forget(label),
            Modal::Picker(state) => state.forget_label(label),
            // `LabelEdit` holds a label to rename, and renaming one that never existed is
            // a `404` that `is_already_done` completes silently. The rest hold no label
            // id, and `ConfirmLabels` is released by `release_held_labels`.
            Modal::LabelEdit(_)
            | Modal::ConfirmLabels(_)
            | Modal::Help(_)
            | Modal::Search(_)
            | Modal::Add(_)
            | Modal::Priority(_)
            | Modal::Due(_)
            | Modal::Comments(_)
            | Modal::QuickActions(_)
            | Modal::KeysChanged(_) => {}
        }
    }
}

/// Take a fresh label list, and tell every modal holding a label about it.
///
/// Hoisted out of `update`'s `Msg::LabelsLoaded` arm, which was 78 of that function's 127
/// lines and the only thing stopping it reading as a flat dispatch. The body is unchanged.
fn absorb_labels(model: &mut Model, labels: Vec<Label>) -> Vec<Effect> {
    model.data.labels = labels;
    // The one place a label form ever learns the id of a label it asked for.
    // `Store::queue` allocates the provisional id inside its own transaction,
    // so the reload it triggers is the only route back — and the form is on
    // screen at exactly this moment, because that is where the label was made.
    // A form left without it shows no tick, so the user's next Enter queues
    // nothing at all for the label they just created.
    //
    // And the route back for a title, which a rename made necessary: both lists
    // hold their own clones, `apply_locally` writes the optimistic new title
    // into them, and the store is what decides whether that title survives. A
    // rejected `UpdateLabel` rolls the row back and reloads *this* -- so without
    // the refresh below the pool says `urgent` while the form the user is still
    // looking at says `critical`, which is the rename they were just told failed.
    // Another box's rename arrives the same way.
    for modal in &mut model.modals {
        match modal {
            Modal::Labels(state) => {
                state.absorb_created(&model.data.labels);
                state.refresh(&model.data.labels);
            }
            Modal::Picker(state) => {
                for candidate in &mut state.candidates {
                    let Pick::Label(id) = candidate.pick else {
                        continue;
                    };
                    if let Some(known) = model.data.labels.iter().find(|label| label.id == id) {
                        candidate.title.clone_from(&known.title);
                    }
                }
            }
            // The other half of the same gap, from the other surface that
            // creates a label: this one is holding a whole submission until the
            // labels it named exist, and this snapshot is where it finds out
            // they do. `resume_confirmed` below is what then runs it.
            Modal::ConfirmLabels(state) => state.absorb_created(&model.data.labels),
            // Two that hold a label and are deliberately left as they are:
            // `LabelEdit`'s copy is the `before` half of a three-way merge and
            // its fields are what the user is part-way through typing, so a
            // refresh would overwrite them -- a rename that landed underneath is
            // what `Label::merge_onto` is for, and it toasts. `Edit` holds label
            // *names* the user typed, which are theirs until they save. The rest
            // hold no label at all.
            Modal::LabelEdit(_)
            | Modal::Help(_)
            | Modal::Search(_)
            | Modal::Add(_)
            | Modal::Edit(_)
            | Modal::Priority(_)
            | Modal::Due(_)
            | Modal::Comments(_)
            | Modal::QuickActions(_)
            | Modal::KeysChanged(_) => {}
        }
    }
    resume_confirmed(model)
}

fn on_sync(model: &mut Model, event: SyncEvent) -> Vec<Effect> {
    match event {
        SyncEvent::Started(phase) => {
            model.status.sync = SyncStatus::Working {
                detail: match phase {
                    Phase::Push => sending(model.status.queued),
                    Phase::Pull => "fetching".to_string(),
                },
            };
            Vec::new()
        }
        SyncEvent::Progress { stage, stored, .. } => {
            let detail = match stage {
                Stage::Projects => format!("{stored} projects"),
                Stage::Labels => format!("{stored} labels"),
                // A full pull stores done tasks too, so its count runs to every task ever
                // made -- 3,952 against 178 open in the author's store, 2026-11-09 -- and on its
                // own reads as a wrong number. The open figure is the store's from before
                // this pass, which is the one the sidebar is already showing.
                Stage::Tasks => match open_tasks(&model.data.counts) {
                    0 => format!("{stored} tasks"),
                    open => format!("{stored} tasks ({open} open)"),
                },
            };
            model.status.sync = SyncStatus::Working { detail };
            Vec::new()
        }
        SyncEvent::Sending { remaining } => {
            // BUG-21. Without this the count moved only when a pass ended, and a long
            // drain held its starting number the whole way down -- which reads as a hang.
            // `failing` is not in the event; clamping keeps "(3 failing)" from outliving
            // a queue of two, and `Pushed` reloads the true figure from the store.
            model.status.queued = remaining;
            model.status.failing = model.status.failing.min(remaining);
            model.status.sync = SyncStatus::Working {
                detail: sending(remaining),
            };
            Vec::new()
        }
        SyncEvent::Overwrote { subject, fields } => {
            // The write went through -- the user's value is what the server holds now --
            // so there is nothing to roll back and nothing to reload. What is owed is the
            // news, because on a fleet the person who loses the edit is on another box
            // and will never otherwise know why their change evaporated.
            //
            // Named, now that a label can collide too. `(title)` alone reads as being
            // about the task on screen, and a label is a thing shared by every task that
            // carries it -- "you overwrote somebody on a label" is a different piece of
            // news from "you overwrote somebody on this task", and the user cannot act on
            // either without knowing which.
            let what = fields.join(", ");
            model.toast(Toast::warning(format!(
                "saved over a change made elsewhere to {} ({what})",
                names(model, subject)
            )));
            Vec::new()
        }
        SyncEvent::Vanished { titles } => {
            // Otherwise the rows are simply not there after the reload, which looks like
            // tui-do lost them.
            if let Some(first) = titles.first() {
                let first = truncated(first);
                model.toast(Toast::warning(match titles.len() - 1 {
                    0 => format!("\"{first}\" was deleted elsewhere"),
                    1 => format!("\"{first}\" and 1 more task were deleted elsewhere"),
                    more => format!("\"{first}\" and {more} more tasks were deleted elsewhere"),
                }));
            }
            Vec::new()
        }
        SyncEvent::CommentRefused { task, comment } => {
            let typed = comment
                .trim_start_matches("<p>")
                .trim_end_matches("</p>")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&");
            match model.modals.last_mut() {
                Some(Modal::Comments(state))
                    if state.task == task && state.input.value().is_empty() =>
                {
                    state.input = TextInput::new(typed);
                }
                _ => model.refused_comments.push((task, typed)),
            }
            Vec::new()
        }
        SyncEvent::Rejected {
            subject,
            kind,
            message,
        } => on_rejected(model, subject, &kind, &message),
        SyncEvent::Adopted {
            provisional,
            assigned,
        } => adopt(model, provisional, assigned),
        SyncEvent::Pushed(report) => {
            // A push can be the whole pass, so this is where "sending" ends. `last_sync`
            // is deliberately not stamped: nothing was fetched, and "synced just now"
            // would be a claim about the server's state that this pass never checked.
            model.status.sync = SyncStatus::Idle;
            // The report is what this pass deferred; the store is what is actually
            // queued. They differ whenever something else shares the outbox -- `tui-do
            // add` in another terminal, or a second interface -- so the report paints
            // immediately and the store corrects it.
            model.status.queued = report.deferred;
            vec![Effect::LoadPending]
        }
        SyncEvent::Finished(report) => {
            model.status.sync = SyncStatus::Idle;
            model.status.last_sync = Some(model.now.clone());
            model.status.queued = report.push.deferred;
            reload_everything(model)
        }
        SyncEvent::Failed { message, .. } => {
            // BUG-16's other half. The header indicator has room for about thirty columns
            // of this and was the *only* place it appeared, so the tail -- which is where
            // the diagnosis lives -- reached nobody. "not authorized: missing, malformed,
            // expired or otherwise invalid token provided" arrived as "missing, malf…"
            // and cost two misdiagnoses in two days. The status line has room for it.
            //
            // Only when the words change, though. The timer keeps trying while a box is
            // offline and every pass fails identically; re-raising each time would park a
            // three-row toast over the list and the key hints until the network came
            // back. Saying "still offline" is the indicator's job, and it does it.
            let news = !matches!(
                &model.status.sync,
                SyncStatus::Failed { message: seen } if *seen == message
            );
            if news {
                // BUG-18. `Toast::error` is the register a *rejection* uses, and a
                // rejection has thrown the user's edit away. A pass that could not reach
                // the server has thrown nothing away -- the entries are in the outbox and
                // go when the network comes back -- so said in the same voice the two are
                // indistinguishable. On 2026-09-05 that cost a false bug report during
                // the offline check itself: four priority presses were queued, stored and
                // later landed intact, and this toast said, in red, that something had
                // gone wrong.
                //
                // The reassurance leads and the diagnosis follows, because BUG-16 is the
                // record of what it costs when the diagnosis is not readable in full.
                // With nothing queued there is nothing to reassure anyone about, and an
                // unreachable server or an expired token is simply bad news.
                model.status.toast = Some(if model.status.queued > 0 {
                    Toast::warning(format!(
                        "{} queued — will retry. {message}",
                        model.status.queued
                    ))
                } else {
                    Toast::error(message.clone())
                });
            }
            model.status.sync = SyncStatus::Failed { message };
            Vec::new()
        }
    }
}

/// What the indicator says while a push is draining `queued` entries.
///
/// "queued" rather than "left": an entry that is blocked or inside its backoff stays in
/// the count, so a drain can stop short of zero, and "3 left" would then promise sends
/// that this pass is not going to make.
fn sending(queued: usize) -> String {
    if queued == 0 {
        "sending".to_string()
    } else {
        format!("sending, {queued} queued")
    }
}

/// Route a key press.
fn on_key(model: &mut Model, key: Key) -> Vec<Effect> {
    // Quit reaches through a modal. Nothing else does.
    if key == Key::ctrl('c') {
        return quit(model);
    }

    // Shift with an arrow, because `<` and `>` are text in a form.
    if key.mods == KeyModifiers::SHIFT && matches!(model.modals.last(), Some(Modal::Edit(_))) {
        match key.code {
            KeyCode::Right => return resize_edit(model, 10, 0),
            KeyCode::Left => return resize_edit(model, -10, 0),
            KeyCode::Down => return resize_edit(model, 0, 2),
            KeyCode::Up => return resize_edit(model, 0, -2),
            _ => {}
        }
    }
    let (form, lines) = model.panes.widths.edit_size(model.size);
    if let Some(Modal::Edit(state)) = model.modals.last_mut() {
        let page = isize::try_from(lines).unwrap_or(1);
        let by = match key.code {
            KeyCode::Up => -1,
            KeyCode::Down => 1,
            KeyCode::PageUp => -page,
            KeyCode::PageDown => page,
            _ => 0,
        };
        if by != 0 && state.current().is_multiline() {
            state
                .current()
                .move_rows(by, geometry::edit_text_width(form));
            return Vec::new();
        }
    }

    if let Some(modal) = model.modals.last_mut() {
        return match modal.handle(key) {
            Outcome::Consumed => {
                let most = crate::view::comments_max_scroll(model);
                if let Some(Modal::Comments(state)) = model.modals.last_mut() {
                    state.up = state.up.min(most);
                }
                Vec::new()
            }
            Outcome::Dismiss => {
                model.modals.pop();
                Vec::new()
            }
            Outcome::Submit(submission) => {
                model.modals.pop();
                on_submit(model, submission)
            }
            // Applied without closing. The re-query is safe to fire on every keystroke
            // precisely because of `QueryId`: answers to the text the user has already
            // typed past are dropped rather than raced into the list.
            Outcome::Update(submission) => on_submit(model, submission),
        };
    }

    match resolve(&model.pending, key, model.context()) {
        Resolved::Pending => {
            model.pending.push(key);
            Vec::new()
        }
        Resolved::Unbound => {
            model.pending.clear();
            Vec::new()
        }
        Resolved::Action(action) => {
            model.pending.clear();
            act(model, action)
        }
    }
}

/// Type pasted text into whatever box is open, as one line unless the field holds several.
///
/// With no box open it goes nowhere: as keys, its letters would be commands.
fn on_paste(model: &mut Model, text: &str) -> Vec<Effect> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut effects = Vec::new();
    for c in text.trim_end_matches('\n').chars() {
        let several = match model.modals.last_mut() {
            None => break,
            Some(Modal::Edit(form)) => form.current().is_multiline(),
            Some(_) => false,
        };
        let key = match c {
            '\n' if several => Key::plain(KeyCode::Enter),
            '\n' | '\t' => Key::char(' '),
            c if c.is_control() => continue,
            c => Key::char(c),
        };
        effects.extend(on_key(model, key));
    }
    effects
}

/// Apply what a modal decided.
fn on_submit(model: &mut Model, submission: Submission) -> Vec<Effect> {
    match submission {
        Submission::Search(text) => {
            model.query.search = (!text.trim().is_empty()).then(|| text.trim().to_string());
            reload_tasks(model)
        }
        Submission::Add(text) => add_task(model, &text, Unknown::Ask),
        Submission::Edited(draft) => apply_edit(model, *draft, Unknown::Ask),
        Submission::Compose { title, description } => {
            vec![Effect::OpenEditor { title, description }]
        }
        Submission::Priority { task, value } => set_priority(model, task, value),
        Submission::Due { task, due } => set_due(model, task, &due),
        Submission::Comment { task, text } => add_comment(model, task, &text),
        Submission::Labels { task, chosen } => set_labels(model, task, &chosen),
        Submission::CreateLabel(title) => create_label(model, title),
        Submission::CreateLabels(titles) => create_labels(model, titles),
        Submission::WithoutLabels(pending) => resume(model, *pending),
        Submission::EditLabel(id) => open_label_form(model, id),
        Submission::EditedLabel {
            before,
            title,
            hex_color,
        } => rename_label(model, *before, title, hex_color),
        Submission::QuickAction { task, index } => run_quick_action(model, task, index),
        Submission::DismissKeysNotice => {
            model.toast(Toast::info("Won't show that again — ? lists every key"));
            vec![Effect::DismissKeysNotice]
        }
        Submission::Picked(Pick::Project(id)) => show(model, Scope::Project(id)),
        Submission::Picked(Pick::Label(id)) => show(model, Scope::Label(id)),
        Submission::Picked(Pick::MoveTo { project, task }) => move_task(model, task, project),
        Submission::Picked(Pick::Url(url)) => follow_link(model, url),
        // A command chosen by name does exactly what its key does. One implementation,
        // so the two can never disagree about what "toggle the sidebar" means.
        Submission::Picked(Pick::Command(action)) => act(model, action),
    }
}

/// Perform an action.
fn act(model: &mut Model, action: Action) -> Vec<Effect> {
    // How many tasks are actually on screen, not how many lines there are. With wrapped
    // rows those differ by a factor of three, and a page motion that used lines jumped
    // over two screens of tasks for every one it showed.
    let page = rows::fit(
        &model.data.tasks,
        &rows::measure(model.layout(), model.frames().list_text_width()),
        row_context(model),
        model.list.offset,
        body_height(model),
    ) as isize;
    match action {
        Action::MoveDown => step(model, 1),
        Action::MoveUp => step(model, -1),
        Action::PageDown => step(model, page),
        Action::PageUp => step(model, -page),
        Action::Top => jump(model, true),
        Action::Bottom => jump(model, false),
        Action::FocusNext => {
            cycle_focus(model, true);
            Vec::new()
        }
        Action::FocusPrevious => {
            cycle_focus(model, false);
            Vec::new()
        }
        Action::Back => back(model),
        Action::ExpandOrOpen => expand_or_open(model),
        Action::CollapseOrParent => collapse_or_parent(model),
        Action::OpenProject => {
            let target = model.sidebar.selected;
            select_target(model, target)
        }
        Action::OpenTask => {
            if model.selected_task().is_some() {
                model.panes.preview = crate::model::PaneState::Shown;
                model.focus = Focus::Preview;
                // Asking for the pane does not make room for it. On a narrow terminal it
                // is not drawn, and focus left on it sent `j` and `k` to scroll something
                // nobody could see -- so the keys stay on the list, and the user is told.
                settle_focus(model);
                if !model.preview_showing() {
                    model.toast(Toast::info(no_room(Pane::Preview, model)));
                }
            }
            Vec::new()
        }
        Action::OpenTaskProject => match model.selected_task() {
            Some(task) => {
                let id = task.project_id;
                let title = model
                    .project(id)
                    .map_or_else(|| format!("project #{id}"), |p| p.title.clone());
                if model.query.scope == Scope::Project(id) {
                    model.toast(Toast::info(format!("Already showing {title}")));
                    return Vec::new();
                }
                // The selection is a task id, and `TasksLoaded` keeps an id that is still in
                // the list, so the task stays selected once its project has loaded.
                model.toast(Toast::info(format!("Showing {title}")));
                show(model, Scope::Project(id))
            }
            None => {
                model.toast(Toast::info("No task selected"));
                Vec::new()
            }
        },
        Action::ToggleSidebar => {
            let showing = model.sidebar_showing();
            model.panes.sidebar = model.panes.sidebar.toggled(showing);
            unzoom(model);
            if !showing && !model.sidebar_showing() {
                model.toast(Toast::info(no_room(Pane::Sidebar, model)));
            }
            Vec::new()
        }
        Action::TogglePreview => {
            let showing = model.preview_showing();
            model.panes.preview = model.panes.preview.toggled(showing);
            unzoom(model);
            if !showing && !model.preview_showing() {
                let reason = if model.selected_task().is_none() {
                    "No task selected to preview".to_string()
                } else {
                    no_room(Pane::Preview, model)
                };
                model.toast(Toast::info(reason));
            }
            Vec::new()
        }
        Action::WidenPane => resize_pane(model, true),
        Action::NarrowPane => resize_pane(model, false),
        Action::ZoomPane => {
            zoom_pane(model);
            Vec::new()
        }
        Action::ResetWidths => {
            model.panes.widths = Widths::default();
            unzoom(model);
            model.toast(Toast::info("Ordinary pane widths"));
            vec![Effect::RememberWidths(model.panes.widths)]
        }
        Action::ToggleDoneTasks => {
            model.query.include_done = !model.query.include_done;
            model.toast(Toast::info(if model.query.include_done {
                "Showing completed tasks"
            } else {
                "Hiding completed tasks"
            }));
            reload_tasks(model)
        }
        Action::NextMode => next_mode(model),
        Action::NextColors => next_colors(model),
        Action::NextLayout => switch_layout(model, 1),
        Action::PreviousLayout => switch_layout(model, -1),
        Action::Search => {
            model
                .modals
                .push(Modal::Search(SearchState::new(model.query.search.clone())));
            Vec::new()
        }
        Action::GotoProject => {
            let candidates = model
                .data
                .projects
                .iter()
                .filter(|project| project.id.get() > 0 && !project.is_archived)
                .map(|project| Candidate::new(Pick::Project(project.id), &project.title))
                .collect();
            model.modals.push(Modal::Picker(PickerState::new(
                PickerKind::Project,
                sorted(candidates),
            )));
            Vec::new()
        }
        Action::GotoLabel => {
            let candidates = model
                .data
                .labels
                .iter()
                .map(|label| Candidate::new(Pick::Label(label.id), &label.title))
                .collect();
            model.modals.push(Modal::Picker(PickerState::new(
                PickerKind::Label,
                sorted(candidates),
            )));
            Vec::new()
        }
        Action::AddTask => {
            // What `n` can complete, from what the interface already holds: the same
            // three lists `tui-do add`'s prompt reads from the store.
            let vocabulary = crate::assist::Vocabulary::new(
                &model.data.projects,
                &model.data.labels,
                model.data.users.iter().map(|user| user.username.clone()),
            );
            model
                .modals
                .push(Modal::Add(crate::assist::QuickAddInput::new(vocabulary)));
            Vec::new()
        }
        Action::DeleteTask => match model.selected_task() {
            Some(task) => {
                let before = task.clone();
                // No confirmation, deliberately: a dialog asks the user to predict a
                // mistake, undo lets them recognise one. The caveat is real and goes in
                // the message -- Vikunja has no undelete, so undo re-creates the task
                // and it comes back with a new id.
                model.toast(Toast::warning(format!(
                    "Deleted \"{}\" — U to undo",
                    truncated(&before.title)
                )));
                edit(
                    model,
                    Mutation::DeleteTask {
                        before: Box::new(before),
                    },
                )
            }
            None => nothing_selected(model),
        },
        Action::EditTask => match model.selected_task() {
            Some(task) => {
                // The project's name, not its id: a form showing `12` is a form nobody
                // can edit, and the modal cannot reach the model to look it up itself.
                let project = model
                    .project(task.project_id)
                    .map_or_else(String::new, |project| project.title.clone());
                model.modals.push(Modal::Edit(Box::new(EditState::new(
                    task, &project, &model.now,
                ))));
                Vec::new()
            }
            None => nothing_selected(model),
        },
        Action::ToggleDone => match model.selected_task() {
            Some(task) => {
                let mut after = task.clone();
                after.done = !after.done;
                // Vikunja stamps this itself, but the local row has to look right until
                // the pull confirms it. A *repeating* task is the exception: the server
                // advances its due date instead of marking it done, so the reload after
                // the push is what makes that case true rather than this line.
                after.done_at = if after.done {
                    Some(model.now.timestamp()).into()
                } else {
                    None.into()
                };
                let text = if after.done { "Done" } else { "Not done" };
                let back = undo_of_done(task, &after, model.now.timestamp());
                let mutation = Mutation::UpdateTask {
                    before: Box::new(task.clone()),
                    after: Box::new(after),
                };
                model.toast(Toast::info(text));
                edit_undoing(model, mutation, Some(back))
            }
            None => nothing_selected(model),
        },
        Action::SetPriority => match model.selected_task() {
            Some(task) => {
                model
                    .modals
                    .push(Modal::Priority(PriorityState::new(task.id, task.priority)));
                Vec::new()
            }
            None => nothing_selected(model),
        },
        Action::SetDue => match model.selected_task() {
            Some(task) => {
                let current = quickadd::due_text(task.due_date.get(), &model.now);
                model
                    .modals
                    .push(Modal::Due(DueState::new(task.id, &current)));
                Vec::new()
            }
            None => nothing_selected(model),
        },
        Action::Comments => match model.selected_task() {
            Some(task) => {
                let id = task.id;
                let refused = model.refused_comments.iter().position(|(of, _)| *of == id);
                let typed = refused.map_or("", |at| model.refused_comments[at].1.as_str());
                let state = CommentsState::new(task, typed);
                if let Some(at) = refused {
                    model.refused_comments.remove(at);
                }
                model.modals.push(Modal::Comments(state));
                Vec::new()
            }
            None => nothing_selected(model),
        },
        Action::OpenUrl => match model.selected_task() {
            Some(task) => {
                let links = urls::extract(task);
                match links.len() {
                    // Said plainly rather than silently: `o` on a task with no link
                    // would otherwise look like the key was swallowed.
                    0 => {
                        model.toast(Toast::info("No link in this task"));
                        Vec::new()
                    }
                    // 547 of the store's 576 linked tasks carry exactly one. Asking
                    // "which?" about a list of one is ceremony.
                    1 => match links.into_iter().next() {
                        Some(link) => follow_link(model, link.url),
                        None => Vec::new(),
                    },
                    _ => {
                        let candidates = links
                            .into_iter()
                            .map(|link| {
                                // Matched against the URL, because that is what the user
                                // recognises and types at. A Markdown link's text is
                                // worth showing but is not what they aim with.
                                let hint =
                                    link.label.unwrap_or_else(|| link.source.hint().to_string());
                                Candidate::hinted(Pick::Url(link.url.clone()), &link.url, &hint)
                            })
                            .collect();
                        // Deliberately unsorted: the order links appear in the task is
                        // information -- title first, then down the description -- and
                        // alphabetising a list of URLs destroys it.
                        model
                            .modals
                            .push(Modal::Picker(PickerState::new(PickerKind::Url, candidates)));
                        Vec::new()
                    }
                }
            }
            None => nothing_selected(model),
        },
        Action::MoveTask => match model.selected_task() {
            Some(task) => {
                // Pseudo-projects reject writes, so the ones the server invents -- `-1`
                // Favorites and the rest -- must not be offered as somewhere to move to.
                let current = task.project_id;
                let moving = task.id;
                let candidates = model
                    .data
                    .projects
                    .iter()
                    .filter(|project| project.id.get() > 0 && !project.is_archived)
                    .map(|project| {
                        Candidate::hinted(
                            Pick::MoveTo {
                                project: project.id,
                                task: moving,
                            },
                            &project.title,
                            if project.id == current { "current" } else { "" },
                        )
                    })
                    .collect();
                model.modals.push(Modal::Picker(PickerState::new(
                    PickerKind::MoveProject,
                    sorted(candidates),
                )));
                Vec::new()
            }
            None => nothing_selected(model),
        },
        Action::SetLabels => match model.selected_task() {
            Some(task) => {
                let held: Vec<LabelId> = task.labels.iter().map(|label| label.id).collect();
                // Every label that exists, *plus* any the task carries that the labels
                // table has not caught up with. A pull stores tasks and labels in
                // separate passes, so a task can hold one this list has never seen --
                // and a form that could not show it could not take it off either.
                let mut labels = model.data.labels.clone();
                for label in &task.labels {
                    if !labels.iter().any(|known| known.id == label.id) {
                        labels.push(label.clone());
                    }
                }
                // Opened even with nothing in it. It used to refuse, and say "No labels
                // exist yet" -- an apology for a form that could not be filled. It can
                // be now: an empty box is where the user types a name and presses C-n,
                // which is exactly the case that message was written for.
                model
                    .modals
                    .push(Modal::Labels(LabelsState::new(task.id, labels, held)));
                Vec::new()
            }
            None => nothing_selected(model),
        },
        Action::QuickAction => {
            let Some(task) = model.selected_task().map(|task| task.id) else {
                return nothing_selected(model);
            };
            if model.quick_actions.is_empty() {
                // Named as configuration rather than as a missing feature: the key works,
                // there is simply nothing bound under it yet.
                model.toast(Toast::info(
                    "No quick actions configured — see quick_actions in the config",
                ));
                return Vec::new();
            }
            let rows = model
                .quick_actions
                .iter()
                .map(|action| (action.key, quick_action_doc(&action.kind)))
                .collect();
            model
                .modals
                .push(Modal::QuickActions(QuickActionsState::new(task, rows)));
            Vec::new()
        }
        Action::Undo if model.undo.last().is_some_and(unnamed) => still_saving(model),
        Action::Redo if model.redo.last().is_some_and(unnamed) => still_saving(model),
        Action::Undo => match model.undo.pop() {
            Some(mutation) => {
                // Everything on the undo stack came from `edit`, which only pushes what
                // `inverse()` answered `Some` to -- but the match still has to be
                // exhaustive, so a mutation that cannot be inverted is skipped rather
                // than unwrapped.
                if let Some(back) = mutation.inverse() {
                    model.redo.push(redo_of(back));
                }
                model.toast(Toast::info(undo_text(&mutation)));
                apply(model, mutation)
            }
            None => {
                model.toast(Toast::info("Nothing to undo"));
                Vec::new()
            }
        },
        Action::Redo => match model.redo.pop() {
            Some(mutation) => {
                // A redone done on a repeating task is undone the way the first one was,
                // with the predicted dates, or the second `U` changes nothing.
                let back = match &mutation {
                    Mutation::UpdateTask { before, after }
                        if after.done && !before.done && before.repeats() =>
                    {
                        Some(undo_of_done(before, after, model.now.timestamp()))
                    }
                    other => other.inverse(),
                };
                if let Some(back) = back {
                    model.undo.push(back);
                }
                apply(model, mutation)
            }
            None => {
                model.toast(Toast::info("Nothing to redo"));
                Vec::new()
            }
        },
        Action::SyncNow => {
            model.status.sync = SyncStatus::Working {
                detail: "starting".to_string(),
            };
            // Read the store first, and only then ask the server. Everything `tui-do add`
            // wrote is already local, so it appears on this frame rather than after the
            // pull — which is seventy-eight sequential pages, better than half a minute,
            // and no part of it is needed to show a task the store already has.
            //
            // The pull still runs, and its own reload lands when it finishes. This is
            // the local-first claim applied to the refresh key itself: the cache answers
            // now, the server confirms later.
            // Named at the keystroke, because the difference between the two keys is
            // invisible from the outside until it bites: `r` cannot see a deletion made
            // in another client, and someone watching for one to disappear has no other
            // way to learn that `R` is the key that would.
            model.toast(Toast::info("Syncing changes — R for everything"));
            let mut effects = reload_everything(model);
            effects.push(Effect::SyncNow);
            effects
        }
        Action::SyncFull => {
            model.status.sync = SyncStatus::Working {
                detail: "starting".to_string(),
            };
            // The slow one, asked for deliberately, so it says so: `r` is a second and
            // `R` is fifteen, and a key that looks identical to the fast one while
            // taking fifteen times as long reads as a hang.
            model.toast(Toast::info("Fetching everything"));
            let mut effects = reload_everything(model);
            effects.push(Effect::SyncFull);
            effects
        }
        Action::CommandPalette => {
            // Built from the keymap, in the focused pane's context, so the palette and
            // the help modal list the same things for the same reason.
            //
            // A task command is the exception, offered from every pane while a task is
            // selected: it acts on the selection, which exists whichever pane has focus.
            // That is what lets `:` reach "Add or remove labels" from the sidebar and the
            // preview, where `l` is taken or unbound -- the promise its binding makes.
            let task_selected = model.selected_task().is_some();
            let candidates = KEYMAP
                .iter()
                .filter(|binding| {
                    binding.action.is_command()
                        && (binding.context == crate::keymap::Context::Global
                            || binding.context == model.context()
                            || (task_selected && binding.group == crate::keymap::Group::Task))
                })
                .map(|binding| {
                    Candidate::hinted(
                        Pick::Command(binding.action),
                        binding.doc,
                        binding.keys_display(),
                    )
                })
                .collect();
            model.modals.push(Modal::Picker(PickerState::new(
                PickerKind::Command,
                candidates,
            )));
            Vec::new()
        }
        Action::Help => {
            model.modals.push(Modal::Help(HelpState {
                context: model.context(),
                offset: 0,
            }));
            Vec::new()
        }
        Action::Quit => quit(model),
    }
}

/// Candidates in title order, which is what a picker with nothing typed should show.
fn sorted(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by_key(|candidate| candidate.title.to_lowercase());
    candidates
}

fn next_mode(model: &mut Model) -> Vec<Effect> {
    if !model.theme.has_colour() {
        model.toast(Toast::info(
            "No light or dark mode: this terminal has no color",
        ));
        return Vec::new();
    }
    let mode = model.theme.mode().next();
    model.theme = model.theme.with_mode(mode);
    model.toast(Toast::info(match mode {
        Mode::Terminal => "Terminal colors",
        Mode::Light => "Light mode",
        Mode::Dark => "Dark mode",
    }));
    vec![Effect::RememberMode(mode)]
}

fn next_colors(model: &mut Model) -> Vec<Effect> {
    if !model.theme.has_colour() {
        model.toast(Toast::info("No color sets: this terminal has no color"));
        return Vec::new();
    }
    let colors = model.theme.colors().next();
    model.theme = model.theme.with_colors(colors);
    model.toast(Toast::info(match colors {
        ColorSet::Blue => "Vikunja blue",
        ColorSet::Green => "Soft green",
        ColorSet::Calm => "Calm blue",
    }));
    vec![Effect::RememberColors(colors)]
}

/// Move the focused pane's edge by one step, taking the columns from the task list or
/// giving them to it. The list itself trades with the preview first, then the sidebar.
fn resize_pane(model: &mut Model, wider: bool) -> Vec<Effect> {
    use geometry::{LIST_MIN, PREVIEW_MIN, RESIZE_STEP, SIDEBAR_MIN};

    if model.zoom().is_some() {
        model.toast(Toast::info("Full window: press z z for all panes first"));
        return Vec::new();
    }
    let frames = model.frames();
    let sidebar = frames.sidebar.map(|pane| pane.width);
    let preview = frames.preview.map(|pane| pane.width);
    if sidebar.is_none() && preview.is_none() {
        model.toast(Toast::info("No other pane to trade columns with"));
        return Vec::new();
    }
    let spare = frames.list.width.saturating_sub(LIST_MIN);
    let grown = |width: u16| width + spare.min(RESIZE_STEP);
    let shrunk = |width: u16, min: u16| width.saturating_sub(RESIZE_STEP).max(min);

    let (mut new_sidebar, mut new_preview) = (sidebar, preview);
    match (model.focus, wider) {
        (Focus::Sidebar, true) => new_sidebar = sidebar.map(grown),
        (Focus::Sidebar, false) => new_sidebar = sidebar.map(|w| shrunk(w, SIDEBAR_MIN)),
        (Focus::Preview, true) => new_preview = preview.map(grown),
        (Focus::Preview, false) => new_preview = preview.map(|w| shrunk(w, PREVIEW_MIN)),
        (Focus::List, true) if preview.is_some_and(|w| w > PREVIEW_MIN) => {
            new_preview = preview.map(|w| shrunk(w, PREVIEW_MIN));
        }
        (Focus::List, true) => new_sidebar = sidebar.map(|w| shrunk(w, SIDEBAR_MIN)),
        (Focus::List, false) if preview.is_some() => new_preview = preview.map(grown),
        (Focus::List, false) => new_sidebar = sidebar.map(grown),
    }
    if (new_sidebar, new_preview) == (sidebar, preview) {
        let limit = if wider { "wide" } else { "narrow" };
        model.toast(Toast::info(format!("As {limit} as this pane goes")));
        return Vec::new();
    }

    // A pane that was not touched keeps following the terminal unless it had a width of
    // its own; then it stays as drawn, or a squeezed one would swallow the columns.
    let widths = &mut model.panes.widths;
    if new_sidebar != sidebar || (widths.sidebar.is_some() && sidebar.is_some()) {
        widths.sidebar = new_sidebar;
    }
    if new_preview != preview || (widths.preview.is_some() && preview.is_some()) {
        widths.preview = new_preview;
    }
    let widths = model.panes.widths;
    settle_widths(model);
    vec![Effect::RememberWidths(widths)]
}

/// Keep the description where it was scrolled to, as long as the caret is on screen.
fn settle_description(model: &mut Model) {
    let (form, lines) = model.panes.widths.edit_size(model.size);
    if let Some(Modal::Edit(state)) = model.modals.last_mut() {
        let text = &state.description;
        let rows = rows::edit_rows(text.value(), geometry::edit_text_width(form));
        let caret = rows::caret_row(&rows, text.cursor());
        state.top = rows::edit_top(rows.len(), caret, state.top, lines);
    }
}

/// Resize the edit form, which stays in the middle of the screen.
fn resize_edit(model: &mut Model, columns: i16, lines: i16) -> Vec<Effect> {
    let widths = model.panes.widths;
    let resized = widths.resize_edit(model.size, columns, lines);
    if resized.edit_size(model.size) == widths.edit_size(model.size) {
        let limit = if columns + lines > 0 {
            "large"
        } else {
            "small"
        };
        model.toast(Toast::info(format!("As {limit} as this window goes")));
        return Vec::new();
    }
    model.panes.widths = resized;
    vec![Effect::RememberWidths(resized)]
}

/// Give the focused pane the whole window, or give it back.
fn zoom_pane(model: &mut Model) {
    if model.zoom().is_some() {
        unzoom(model);
        return;
    }
    if !model.sidebar_showing() && !model.preview_showing() {
        model.toast(Toast::info("This pane already has the whole window"));
        return;
    }
    model.panes.zoom = Some(model.focus);
    settle_widths(model);
}

fn unzoom(model: &mut Model) {
    model.panes.zoom = None;
    settle_focus(model);
    settle_widths(model);
}

/// Put both scroll positions right after the panes changed width: titles and descriptions
/// wrap to a different number of lines.
fn settle_widths(model: &mut Model) {
    keep_selection_visible(model);
    let max = crate::view::preview_max_scroll(model);
    model.list.preview_scroll = model.list.preview_scroll.min(max);
}

fn quit(model: &mut Model) -> Vec<Effect> {
    model.running = false;
    vec![Effect::Quit]
}

/// Move the focused pane's cursor by `delta` rows.
fn step(model: &mut Model, delta: isize) -> Vec<Effect> {
    match model.focus {
        Focus::Preview => {
            // Bounded by the content, not by u16: past the last line is an empty pane and
            // as many presses of `k` again to come back from it.
            let max = crate::view::preview_max_scroll(model);
            let scroll = i64::from(model.list.preview_scroll) + delta as i64;
            model.list.preview_scroll = scroll.clamp(0, i64::from(max)) as u16;
            Vec::new()
        }
        Focus::List => {
            let Some(current) = model.selected_index() else {
                return Vec::new();
            };
            let last = model.data.tasks.len().saturating_sub(1);
            let next = (current as isize + delta).clamp(0, last as isize) as usize;
            model.list.selected = model.data.tasks.get(next).map(|task| task.id);
            model.list.preview_scroll = 0;
            keep_selection_visible(model);
            Vec::new()
        }
        Focus::Sidebar => {
            let targets = sidebar::targets(&sidebar::rows(
                &model.data.projects,
                &model.data.counts,
                &model.sidebar,
            ));
            // A selection naming a row that is no longer drawn used to return here, which
            // left every arrow key doing nothing at all and no way out but `g p` or a
            // restart. Moving from the top instead is always better than not moving: the
            // keyboard stays alive even when the model and the tree disagree.
            let current = targets
                .iter()
                .position(|t| *t == model.sidebar.selected)
                .unwrap_or(0);
            let last = targets.len().saturating_sub(1);
            let next = (current as isize + delta).clamp(0, last as isize) as usize;
            match targets.get(next) {
                Some(target) if *target != model.sidebar.selected => select_target(model, *target),
                _ => Vec::new(),
            }
        }
    }
}

/// Jump to the first or last row of the focused pane.
fn jump(model: &mut Model, first: bool) -> Vec<Effect> {
    match model.focus {
        Focus::Preview => {
            model.list.preview_scroll = if first {
                0
            } else {
                crate::view::preview_max_scroll(model)
            };
            Vec::new()
        }
        Focus::List => {
            let task = if first {
                model.data.tasks.first()
            } else {
                model.data.tasks.last()
            };
            model.list.selected = task.map(|task| task.id);
            model.list.preview_scroll = 0;
            keep_selection_visible(model);
            Vec::new()
        }
        Focus::Sidebar => {
            let targets = sidebar::targets(&sidebar::rows(
                &model.data.projects,
                &model.data.counts,
                &model.sidebar,
            ));
            let target = if first {
                targets.first()
            } else {
                targets.last()
            };
            match target {
                Some(target) if *target != model.sidebar.selected => select_target(model, *target),
                _ => Vec::new(),
            }
        }
    }
}

/// Expand a collapsed project, or hand the keyboard to the list.
fn expand_or_open(model: &mut Model) -> Vec<Effect> {
    if let SidebarTarget::Project(id) = model.sidebar.selected {
        if has_children(&model.data.projects, id) && model.sidebar.collapsed.contains(&id) {
            model.sidebar.collapsed.remove(&id);
            // Expanding lengthens the tree under the cursor; collapsing shortens it. Both
            // move every row below, so both have to settle the scroll.
            keep_sidebar_visible(model);
            return Vec::new();
        }
    }
    model.focus = Focus::List;
    Vec::new()
}

/// Collapse an expanded project, or move to its parent.
fn collapse_or_parent(model: &mut Model) -> Vec<Effect> {
    let SidebarTarget::Project(id) = model.sidebar.selected else {
        return Vec::new();
    };
    if has_children(&model.data.projects, id) && !model.sidebar.collapsed.contains(&id) {
        model.sidebar.collapsed.insert(id);
        keep_sidebar_visible(model);
        return Vec::new();
    }
    match sidebar::parent_of(&model.data.projects, id) {
        Some(parent) => select_target(model, SidebarTarget::Project(parent)),
        None => Vec::new(),
    }
}

fn has_children(projects: &[Project], id: ProjectId) -> bool {
    projects
        .iter()
        .any(|project| project.parent_project_id == id && project.id != id)
}

/// Select a sidebar row, which loads it.
///
/// Moving the sidebar cursor shows that project immediately rather than waiting for
/// `Enter`. Racing queries are what [`crate::query::QueryId`] is for.
fn select_target(model: &mut Model, target: SidebarTarget) -> Vec<Effect> {
    model.sidebar.selected = target;
    keep_sidebar_visible(model);
    let scope = match target {
        SidebarTarget::AllTasks => Scope::All,
        SidebarTarget::DueSoon => Scope::DueSoon,
        SidebarTarget::Favorites => Scope::Favorites,
        SidebarTarget::Project(id) => Scope::Project(id),
    };
    show(model, scope)
}

/// Show a scope, remembering it for next launch.
fn show(model: &mut Model, scope: Scope) -> Vec<Effect> {
    model.query.scope = scope;
    model.sidebar.selected = match scope {
        Scope::Project(id) => SidebarTarget::Project(id),
        Scope::DueSoon => SidebarTarget::DueSoon,
        Scope::Favorites => SidebarTarget::Favorites,
        Scope::All => SidebarTarget::AllTasks,
        // A label filter is not a place in the tree; leave the highlight where it was.
        Scope::Label(_) => model.sidebar.selected,
    };
    let mut effects = reload_tasks(model);
    effects.push(Effect::RememberProject(match scope {
        Scope::Project(id) => Some(id),
        _ => None,
    }));
    effects
}

/// Move to the next or previous column layout.
fn switch_layout(model: &mut Model, delta: isize) -> Vec<Effect> {
    if model.layouts.len() < 2 {
        return Vec::new();
    }
    let count = model.layouts.len() as isize;
    model.layout_ix = ((model.layout_ix as isize + delta).rem_euclid(count)) as usize;
    // The layout owns the sort order, so switching layout re-queries rather than
    // re-sorting in place -- the store's idea of "dateless tasks last" is the only one.
    model.query.sort = crate::query::sort_for(model.layout());
    let layout = model.layout();
    let text = match &layout.description {
        Some(description) => format!("{}: {description}", layout.name),
        None => layout.name.clone(),
    };
    model.toast(Toast::info(text));
    reload_tasks(model)
}

/// Ask for the current query again under a fresh id.
fn reload_tasks(model: &mut Model) -> Vec<Effect> {
    model.query_id = model.query_id.next();
    model.data.loading = true;
    let due_soon = model.query.scope == Scope::DueSoon;
    model.query.due_before = due_soon.then(|| due_soon_before(&model.now));
    vec![Effect::LoadTasks {
        id: model.query_id,
        filter: model.query.filter(),
        // Soonest first whatever the layout sorts by: that order is what the list is for.
        sort: if due_soon {
            TaskSort::default()
        } else {
            model.query.sort
        },
    }]
}

/// Everything the interface reads, for a first paint or after a sync.
/// Open tasks across every project, as the store last counted them.
fn open_tasks(counts: &ProjectCounts) -> i64 {
    counts.by_project.values().map(|count| count.open).sum()
}

pub fn reload_everything(model: &mut Model) -> Vec<Effect> {
    let mut effects = reload_tasks(model);
    effects.push(Effect::LoadProjects);
    effects.push(Effect::LoadLabels);
    effects.push(Effect::LoadUsers);
    effects.push(Effect::LoadCounts);
    effects.push(Effect::LoadPending);
    effects
}

/// A task built from quick-add text, and what could not be honoured.
#[derive(Debug, Clone, PartialEq)]
pub struct QuickAdd {
    /// The task itself.
    pub task: Task,
    /// Labels named that do not exist.
    ///
    /// Reported rather than created, because the caller decides what that means: the
    /// interface stops and asks (see [`ConfirmLabelsState`]), since the pool is global to
    /// every project and a typo in a task line would pollute completion everywhere.
    pub unknown_labels: Vec<String>,
    /// Users named that the store has never seen, and so cannot be assigned.
    ///
    /// Left off and said, never sent: the server assigns by id, and a name nothing here
    /// can turn into one would otherwise vanish silently (BUG-34).
    pub unknown_users: Vec<String>,
    /// More than one project answers to the name that was used.
    ///
    /// Not hypothetical: the dev instance has three projects called `Inbox` — a
    /// pseudo-project, an empty one, and the real one — so `+Inbox` genuinely does not
    /// identify a project, and picking one silently puts tasks somewhere the user is not
    /// looking.
    pub ambiguous_project: bool,
}

impl QuickAdd {
    /// Put every unknown label's text back in the title, exactly as it was typed, for a
    /// task that is going to be added without them.
    ///
    /// `text` and `now` must be what the task was parsed from. Without this the words
    /// were lost: the parser takes a `*label` out of the title, and a label left off then
    /// leaves nothing behind, so `*needs review` was saved as `review`. Returns the line
    /// read that way, which is what the task now is, for a caller that says it back or
    /// checks it against the server's limits.
    pub fn keep_unknown_labels(&mut self, text: &str, now: &ZonedTime) -> quickadd::Parsed {
        let parsed = quickadd::parse_keeping(text, now, &self.unknown_labels);
        self.task.title.clone_from(&parsed.title);
        parsed
    }

    /// What is being left off and so kept as text: the unknown users always, and the
    /// unknown labels unless they are about to be created (`creating_labels`).
    #[must_use]
    pub fn left_off(&self, creating_labels: bool) -> quickadd::Kept<'_> {
        quickadd::Kept {
            labels: if creating_labels {
                &[]
            } else {
                &self.unknown_labels
            },
            users: &self.unknown_users,
        }
    }

    /// As [`Self::keep_unknown_labels`], for unknown users too: every name left off keeps
    /// its words in the title, as typed. `call @mom about rent` with no user `mom` was
    /// saved as `call about rent`.
    pub fn keep_left_off(
        &mut self,
        text: &str,
        now: &ZonedTime,
        creating_labels: bool,
    ) -> quickadd::Parsed {
        let parsed = quickadd::parse_kept(text, now, self.left_off(creating_labels));
        self.task.title.clone_from(&parsed.title);
        parsed
    }
}

/// Build a task from parsed quick-add text, if a project can be found for it.
///
/// Shared with `tui-do add`, so the same syntax means the same thing from the interface
/// and from a shell.
#[must_use]
pub fn quickadd_task(
    parsed: &quickadd::Parsed,
    projects: &[Project],
    labels: &[Label],
    users: &[User],
    showing: Option<ProjectId>,
    configured: Option<&str>,
) -> Option<QuickAdd> {
    let project = project_for(projects, parsed.project.as_deref(), showing, configured)?;
    let (found, unknown_labels) = resolve_labels(labels, &parsed.labels);
    let (assignees, unknown_users) = resolve_users(users, &parsed.assignees);
    Some(QuickAdd {
        task: build_task(parsed, project, found, assignees),
        unknown_labels,
        unknown_users,
        ambiguous_project: parsed
            .project
            .as_deref()
            .is_some_and(|name| matches_by_name(projects, name).len() > 1),
    })
}

/// Real projects answering to `name`.
///
/// Exactly as typed if any is, so `+Home` beside a `home` is neither ambiguous nor the
/// wrong one; ignoring case otherwise (see [`named`]).
fn matches_by_name<'a>(projects: &'a [Project], name: &str) -> Vec<&'a Project> {
    let real: Vec<&Project> = projects
        .iter()
        .filter(|project| project.id.get() > 0 && !project.is_archived)
        .collect();
    named(&real, name.trim(), |project| &project.title)
        .into_iter()
        .copied()
        .collect()
}

/// The task itself, once the project and labels are settled.
fn build_task(
    parsed: &quickadd::Parsed,
    project: ProjectId,
    labels: Vec<Label>,
    assignees: Vec<User>,
) -> Task {
    let mut task = Task {
        // Vikunja binds the path first and the body second, so a body that leaves this
        // at 0 makes the server look up project 0 and answer 404 about the project you
        // just named. Writing it here is the fix, and it belongs at the point the task
        // is built rather than in the client.
        project_id: project,
        title: parsed.title.clone(),
        priority: parsed.priority.map_or(0, i64::from),
        due_date: parsed.due_date.into(),
        start_date: parsed.start_date.into(),
        labels,
        // In the body, which is how Vikunja takes them on a create: measured on dev
        // 2026-11-09, a `PUT` carrying one assignee read back with it. Before BUG-34 the
        // parsed names were dropped here and every `@user` assigned nobody.
        assignees,
        ..Task::default()
    };
    if let Some(repeat) = parsed.repeat {
        task.repeat_after = repeat.seconds();
        if repeat.is_monthly() {
            task.repeat_mode = tui_do_core::models::RepeatMode::Monthly;
        }
    }
    task
}

/// Change `task` through `change`, and toast `told` when it changed anything.
///
/// Every quick key ends here rather than building its own mutation: the `before`/`after`
/// pair, the "that task has gone" answer and the "that is what it already said" answer are
/// the same three cases each time, and writing them five times is five chances to write
/// one of them differently.
///
/// `task` is the one the dialog was opened on, never the selection as it stands when the
/// dialog closes. A reload under an open dialog can drop that task and move the cursor to
/// the first row, and Enter then changed a task the user had not chosen.
fn change_task(
    model: &mut Model,
    task: TaskId,
    told: impl FnOnce(&Task) -> Toast,
    change: impl FnOnce(&mut Task),
) -> Vec<Effect> {
    let Some(before) = task_named(model, task).cloned() else {
        return task_gone(model);
    };
    let mut after = before.clone();
    change(&mut after);
    if after == before {
        model.toast(Toast::info("Nothing changed"));
        return Vec::new();
    }
    model.toast(told(&after));
    edit(
        model,
        Mutation::UpdateTask {
            before: Box::new(before),
            after: Box::new(after),
        },
    )
}

/// Set `task`'s priority.
fn set_priority(model: &mut Model, task: TaskId, value: i64) -> Vec<Effect> {
    change_task(
        model,
        task,
        |task| {
            Toast::info(if task.priority == 0 {
                "Priority cleared".to_string()
            } else {
                format!(
                    "Priority {} — {}",
                    task.priority,
                    rows::priority_name(task.priority)
                )
            })
        },
        |task| task.priority = value,
    )
}

/// Move `task` into `project`.
fn move_task(model: &mut Model, task: TaskId, project: ProjectId) -> Vec<Effect> {
    let name = model.project(project).map_or_else(
        || format!("#{}", project.get()),
        |project| project.title.clone(),
    );
    change_task(
        model,
        task,
        |_| Toast::info(format!("Moved to {name}")),
        |task| task.project_id = project,
    )
}

/// Set `task`'s due date from `due`, which is empty to clear it.
///
/// Enter on the unchanged prefill keeps the stored instant: re-reading it gives back a
/// day at 23:59, not the time the task had, and was how a prefill in the wrong zone
/// moved a date a day per press (BUG-30).
fn set_due(model: &mut Model, task: TaskId, due: &Prefilled) -> Vec<Effect> {
    let text = due.text();
    if task_named(model, task).is_none() {
        return task_gone(model);
    }
    if due.is_untouched() {
        model.toast(Toast::info("Nothing changed"));
        return Vec::new();
    }
    // Through the quick-add parser, not a date format, so the field understands
    // `tomorrow` and `next friday` -- exactly what the edit form's Due field does.
    let parsed = if text.is_empty() {
        None
    } else {
        match quickadd::parse_due(text, &model.now) {
            Some(due) => {
                if let Some(refusal) = quickadd::date_refusal("due", due) {
                    model.toast(Toast::error(format!("Not set: {refusal}")));
                    return Vec::new();
                }
                Some(due)
            }
            None => {
                model.toast(Toast::error(format!(
                    "{text:?} is not a date tui-do understands"
                )));
                return Vec::new();
            }
        }
    };
    let now = model.now.clone();
    change_task(
        model,
        task,
        move |task| match task.due_date.get() {
            // A date in the past is allowed -- overdue is a real state, and backdating a
            // task you have been carrying is a real thing to want. It is *loud*, though:
            // `2024` where `2026` was meant is a typo the toast would otherwise confirm
            // as though it were what the user asked for.
            Some(due) if due < now.timestamp() => Toast::warning(format!(
                "Due {} — that date has passed",
                rows::relative_date(Some(due), &now)
            )),
            Some(due) => Toast::info(format!("Due {}", rows::relative_date(Some(due), &now))),
            None => Toast::info("Due date cleared".to_string()),
        },
        |task| task.due_date = parsed.into(),
    )
}

/// Add a comment to `task`.
///
/// Sent as HTML, which is what Vikunja stores a comment as: unescaped, the web page would
/// read `a<b` as a tag and drop it.
fn add_comment(model: &mut Model, task: TaskId, text: &str) -> Vec<Effect> {
    if task_named(model, task).is_none() {
        return task_gone(model);
    }
    if let Some(Modal::Comments(state)) = model.modals.last_mut() {
        state.input = TextInput::new("");
        state.up = 0;
    }
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let comment = TaskComment {
        comment: format!("<p>{text}</p>"),
        created: Some(model.now.timestamp()).into(),
        ..TaskComment::default()
    };
    edit(
        model,
        Mutation::AddComment {
            task,
            comment: Box::new(comment),
        },
    )
}

/// Make `chosen`, exactly `chosen`, the labels of `task`.
///
/// `task` is the one the form was opened on. `chosen` is a whole answer, so replayed as a
/// set difference against some other task it would detach every label that task carries.
fn set_labels(model: &mut Model, task: TaskId, chosen: &[LabelId]) -> Vec<Effect> {
    let Some(task) = task_named(model, task).cloned() else {
        return task_gone(model);
    };
    // Labels do not travel in the task body -- they are attached and detached through
    // their own endpoints -- so this is a set difference against what the task holds,
    // never an `UpdateTask` carrying a new list.
    let attach: Vec<Label> = model
        .data
        .labels
        .iter()
        .filter(|label| {
            chosen.contains(&label.id) && !task.labels.iter().any(|held| held.id == label.id)
        })
        .cloned()
        .collect();
    let detach: Vec<Label> = task
        .labels
        .iter()
        .filter(|held| !chosen.contains(&held.id))
        .cloned()
        .collect();

    if attach.is_empty() && detach.is_empty() {
        model.toast(Toast::info("Nothing changed"));
        return Vec::new();
    }
    let told = match (attach.len(), detach.len()) {
        (added, 0) => format!("{added} label{} added", plural(added)),
        (0, removed) => format!("{removed} label{} removed", plural(removed)),
        (added, removed) => format!("{added} added, {removed} removed"),
    };
    model.toast(Toast::info(told));

    let mut effects = Vec::new();
    for label in attach {
        effects.extend(edit(
            model,
            Mutation::AttachLabel {
                task: task.id,
                label: Box::new(label),
            },
        ));
    }
    for label in detach {
        effects.extend(edit(
            model,
            Mutation::DetachLabel {
                task: task.id,
                label: Box::new(label),
            },
        ));
    }
    effects
}

/// Queue the label the `l` form asked for.
///
/// No id: the store allocates the provisional one inside the same transaction that
/// writes the outbox row, and guessing at it here would be guessing at a counter this
/// crate cannot read. A reload is therefore how both `model.data.labels` and the
/// still-open form find out which id the label was given, and `Msg::LabelsLoaded` is
/// where the form ticks it.
///
/// `Effect::LoadLabels` here is the fast path, not the guarantee. The runtime spawns
/// every effect on a task of its own, so this read races `Effect::Apply`'s write and may
/// answer with a snapshot that does not name the label yet. That is harmless rather than
/// lucky: `LabelsState::absorb_created` is keyed on what the form is still waiting for,
/// so an early answer does nothing and the `Msg::Reload` that `Effect::Apply` sends once
/// the write has landed brings a second, correct one. When the write is quick — it
/// usually is — the tick simply appears a message sooner.
///
/// Not on the undo stack, and that is `Mutation::inverse` returning `None` rather than
/// an omission here: undoing a create means deleting a label, and this feature ships no
/// delete because `U` could not honestly reverse *that* — the label would come back with
/// a new id, detached from everything it had been on.
fn create_label(model: &mut Model, title: String) -> Vec<Effect> {
    let label = Label {
        title: title.clone(),
        ..Label::default()
    };
    let mut effects = edit(
        model,
        Mutation::CreateLabel {
            label: Box::new(label),
        },
    );
    model.toast(Toast::info(format!("Created label {}", truncated(&title))));
    effects.push(Effect::LoadLabels);
    effects
}

/// The [`Mutation::kind`] a queued `CreateLabel` reports.
///
/// A short stable name is what that field is for -- it exists so a policy can select by
/// kind without parsing every row -- and it is the only thing in `SyncEvent::Rejected`
/// that says *which* label operation failed. `Subject::Label(id)` names an id neither
/// waiting modal ever learned, so it cannot answer the question.
///
/// A literal, because the event carries a `String` and this crate has no `Mutation` to
/// ask -- so the coupling is asserted instead, by the test named for it in
/// `tests/update.rs`. Rename the kind in the store without it and the release silently
/// stops firing, and every held submission wedges on a rejection.
const CREATE_LABEL: &str = "create_label";

/// End every wait for a label the server has just refused to make, and take the label
/// itself off the form that is holding it.
///
/// Two modals wait on a create, and both wedge if the wait is never ended.
///
/// Gated on the *kind* and not merely on the subject being a label. A rejected rename or
/// delete of some other label is not evidence about a create that is still in flight: it
/// would abandon a wait the server has said nothing about, leaving the user with a label
/// that did get made and a task that does not carry it -- and, because the combined toast
/// above only names what was actually released, no word of it either.
///
/// The `l` form's *key* dies: `awaiting` is what stops a second `C-n` queueing a
/// duplicate while the first create is in flight, so a title left in there makes
/// `creatable` answer `None` for the rest of the form's life and `C-n` silently does
/// nothing. A user whose account cannot create labels would see the key work once and
/// then die with no explanation.
///
/// The question is worse: it is holding a whole task or edit the user has already
/// submitted, and there is no key at all that would release it -- `y` is refused while a
/// create is outstanding, precisely so a second one is not queued. So it gives up and the
/// submission runs without the label, which is the same thing declining would have done.
///
/// *All* of the waits, not only the one that was rejected: a wait is a *title*, the event
/// names an id, and neither modal ever learned the id of anything it is still waiting for
/// -- that is the whole reason both hold titles. With two creates in flight and one
/// rejected, the survivor loses its automatic tick and the held task goes without it,
/// which is the cost of a bounded answer. It is the smaller failure: the reload the caller
/// queues still brings the survivor into `model.data.labels`, so it is on screen and can
/// be attached in a second keystroke, where a dead key and a task nobody can release are
/// neither visible nor recoverable.
///
/// The *forgetting* below is the opposite and is exact, because a label the form already
/// holds is one it has learned the id of. Only the rejected id goes.
fn release_held_labels(model: &mut Model, subject: Subject, kind: &str) -> Vec<Effect> {
    let Subject::Label(rejected) = subject else {
        return Vec::new();
    };
    if kind != CREATE_LABEL {
        return Vec::new();
    }
    for modal in &mut model.modals {
        match modal {
            Modal::Labels(state) => {
                state.awaiting.clear();
                // The id *is* usable here, unlike the wait above: this form learned it
                // from the reload that named the create, and ticked it. The caller's
                // `Effect::LoadLabels` takes the phantom out of `model.data.labels` and
                // cannot take it out of here -- `LabelsState::refresh` rewrites what the
                // form holds and removes nothing -- so it would sit on the list, still
                // ticked, and the next Enter would queue an `AttachLabel` for an id the
                // server has never had.
                state.forget(rejected);
            }
            Modal::ConfirmLabels(state) => state.give_up(),
            // Nothing else waits on a create. Listed rather than wildcarded so a modal
            // that learns to has to come back here and say what a refusal does to it.
            Modal::Help(_)
            | Modal::Search(_)
            | Modal::Add(_)
            | Modal::Picker(_)
            | Modal::Edit(_)
            | Modal::Priority(_)
            | Modal::Due(_)
            | Modal::Comments(_)
            | Modal::LabelEdit(_)
            | Modal::QuickActions(_)
            | Modal::KeysChanged(_) => {}
        }
    }
    resume_confirmed(model)
}

/// Queue every label a task line asked for and does not have.
///
/// One `CreateLabel` each, and they go in *before* the submission that names them: the
/// held task or edit is queued only once [`Msg::LabelsLoaded`] has named them all, so
/// the write that carries a label id can never outrun the write that makes the label.
/// That ordering is what lets `adopt_label` retarget what is queued behind it when the
/// server assigns the real id.
///
/// No ids here, for the reason [`create_label`] gives at length: `Store::queue` allocates
/// the provisional one inside its own transaction, so the reload is the only route back.
fn create_labels(model: &mut Model, titles: Vec<String>) -> Vec<Effect> {
    let mut effects = Vec::new();
    for title in &titles {
        effects.extend(edit(
            model,
            Mutation::CreateLabel {
                label: Box::new(Label {
                    title: title.clone(),
                    ..Label::default()
                }),
            },
        ));
    }
    model.toast(Toast::info(format!(
        "Creating label{} {}",
        plural(titles.len()),
        truncated(&titles.join(", "))
    )));
    effects.push(Effect::LoadLabels);
    effects
}

/// Run a submission that was waiting on an answer about its labels.
///
/// [`Unknown::Report`] on both arms: the question has been asked, and asking it a second
/// time over a label the user declined -- or one the server has just rejected -- would be
/// a loop with no way out of it.
fn resume(model: &mut Model, pending: Pending) -> Vec<Effect> {
    match pending {
        Pending::Add(text) => add_task(model, &text, Unknown::Report),
        Pending::Edit(draft) => apply_edit(model, *draft, Unknown::Report),
    }
}

/// Run a held submission whose labels have all arrived, if one has.
///
/// Called from the two places that can end a wait: the reload that names a created label,
/// and the rejection that says one is never coming. By position rather than off the top of
/// the stack, because nothing stops another modal being opened over the question -- and
/// the answer belongs to the submission that asked it, not to whatever is in front.
fn resume_confirmed(model: &mut Model) -> Vec<Effect> {
    let Some(at) = model
        .modals
        .iter()
        .position(|modal| matches!(modal, Modal::ConfirmLabels(state) if state.ready()))
    else {
        return Vec::new();
    };
    let Modal::ConfirmLabels(state) = model.modals.remove(at) else {
        // Unreachable: `position` matched on the variant. Answered rather than
        // `unwrap`ped because the workspace lints refuse one in production code.
        return Vec::new();
    };
    resume(model, state.pending)
}

/// The label names an edit form's Labels field asks for.
///
/// Read by [`split_label_names`], the inverse of how the form wrote them: a title with a
/// comma in it is quoted, so `"Q1, 2027"` is one label and not two nobody has. Shared by
/// the resolution and the question so the two cannot disagree about what was typed.
fn label_names(field: &str) -> Vec<String> {
    split_label_names(field)
}

/// Open the label form over `id`, from whichever list asked.
///
/// Both surfaces that list labels send this, so the form they open is one form: a label
/// renamed from the `l` ticks and a label renamed from `g a` are the same operation
/// against the same `before`.
///
/// The pool first, then the labels the tasks are carrying.
///
/// Two places, because the `l` form shows both: a pull stores labels and tasks in
/// separate passes, so a task can hold a label `model.data.labels` has not caught up
/// with, and the form lists those too. Offering `C-e` on a row and then refusing it would
/// be a key that dead-ends on whichever rows happen to be in that window.
///
/// It is a window and not a hole: the store reads a task's labels by joining the labels
/// table (`store::labels`), so a label on a task in the list has a row in the store, and
/// only this crate's snapshot of it is behind. The write lands on the same row either
/// way.
fn known_label(model: &Model, id: LabelId) -> Option<Label> {
    model
        .data
        .labels
        .iter()
        .chain(model.data.tasks.iter().flat_map(|task| task.labels.iter()))
        .find(|label| label.id == id)
        .cloned()
}

/// Open the label form over `id`, from whichever list asked.
///
/// Both surfaces that list labels send this, so the form they open is one form: a label
/// renamed from the `l` ticks and a label renamed from `g a` are the same operation
/// against the same `before`.
fn open_label_form(model: &mut Model, id: LabelId) -> Vec<Effect> {
    let Some(label) = known_label(model, id) else {
        // Nowhere on this box at all: a pull that dropped it, or another box's delete
        // landing between the list being drawn and the key being pressed.
        model.toast(Toast::info("That label is no longer here"));
        return Vec::new();
    };
    model
        .modals
        .push(Modal::LabelEdit(LabelEditState::new(label)));
    Vec::new()
}

/// Queue the rename and recolour the label form asked for.
///
/// One `UpdateLabel` carrying both fields, because the write carries the whole label
/// either way: a partial body clears what it omits, so two mutations would be two writes
/// that each undo half of the other, and two rows on the undo stack for one keystroke.
///
/// `before` is the form's own copy, carried through the submission rather than read back
/// out of the pool here. It is the half of a three-way merge that says *what the user
/// started from*, and `Label::merge_onto` decides whether a field is theirs by comparing
/// it with `after` -- so re-reading it would hand the merge a `before` the user never
/// saw. `Msg::LabelsLoaded` lands under an open form on every pull, so that is a live
/// difference, not a race: see the two tests named for it.
///
/// Nothing is queued when neither field moved. The form submits on Enter whether or not
/// anything was typed, and an `UpdateLabel` that changes nothing is still a read, a merge
/// and a write against a server that may have a newer copy -- so "no change" would be a
/// way to overwrite somebody else's rename with the value already on screen.
fn rename_label(model: &mut Model, before: Label, title: String, hex_color: String) -> Vec<Effect> {
    if known_label(model, before.id).is_none() {
        // Gone between opening the form and pressing Enter -- a pull that dropped it, or
        // another box's delete. Queuing against it would name an id this box can no
        // longer show the user anything about.
        model.toast(Toast::info("That label is no longer here"));
        return Vec::new();
    }
    let after = Label {
        title,
        hex_color,
        ..before.clone()
    };
    if after == before {
        return Vec::new();
    }
    let mut effects = edit(
        model,
        Mutation::UpdateLabel {
            before: Box::new(before),
            after: Box::new(after.clone()),
        },
    );
    model.toast(Toast::info(format!(
        "Saved label {}",
        truncated(&after.title)
    )));
    // The labels table has changed under every list that reads it. `apply_locally` has
    // already patched both of the model's own snapshots and any open form, so this is
    // the store catching up rather than the screen waiting on it.
    effects.push(Effect::LoadLabels);
    effects
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// Attach `label` to `task`, or detach it if it is already on.
fn toggle_label(model: &mut Model, task: TaskId, label: &Label) -> Vec<Effect> {
    let Some(task) = task_named(model, task).cloned() else {
        return task_gone(model);
    };
    let held = task.labels.iter().any(|on| on.id == label.id);
    let mutation = if held {
        model.toast(Toast::info(format!("Removed *{}", label.title)));
        Mutation::DetachLabel {
            task: task.id,
            label: Box::new(label.clone()),
        }
    } else {
        model.toast(Toast::info(format!("Added *{}", label.title)));
        Mutation::AttachLabel {
            task: task.id,
            label: Box::new(label.clone()),
        }
    };
    edit(model, mutation)
}

/// What the quick-action menu prints beside a key.
fn quick_action_doc(kind: &QuickActionKind) -> String {
    match kind {
        QuickActionKind::Project(name) => format!("Move to {name}"),
        QuickActionKind::Priority(value) => {
            format!(
                "Priority {value} — {}",
                rows::priority_name(i64::from(*value))
            )
        }
        QuickActionKind::Label(name) => format!("Toggle *{name}"),
    }
}

/// Run the configured quick action at `index`.
///
/// Resolving happens here rather than when the config is read, because a project or a
/// label named in the config may not exist -- and the honest moment to say so is when the
/// key is pressed, not at startup where it would be one more line nobody reads.
fn run_quick_action(model: &mut Model, task: TaskId, index: usize) -> Vec<Effect> {
    let Some(QuickAction { kind, .. }) = model.quick_actions.get(index).cloned() else {
        return Vec::new();
    };
    match kind {
        QuickActionKind::Priority(value) => set_priority(model, task, i64::from(value)),
        QuickActionKind::Project(name) => match resolve_project(&model.data.projects, &name) {
            Some(id) => move_task(model, task, id),
            None => {
                model.toast(Toast::error(format!("No project called {name:?}")));
                Vec::new()
            }
        },
        QuickActionKind::Label(name) => {
            match named(&model.data.labels, name.trim(), |label| &label.title)
                .first()
                .map(|label| (*label).clone())
            {
                Some(label) => toggle_label(model, task, &label),
                None => {
                    model.toast(Toast::error(format!("No label called {name:?}")));
                    Vec::new()
                }
            }
        }
    }
}

/// Turn a filled-in edit form into mutations.
///
/// The form hands over text and nothing else. What a project name, a label list or a date
/// means depends on what the model knows, so it is decided here -- against the same
/// helpers the quick-add prompt uses, so `+Legal` in a new task and `Legal` in this form
/// cannot come to different conclusions.
///
/// The task write and the label changes are separate mutations because the server treats
/// them separately: labels are attached and detached through their own endpoints and a
/// task write ignores the body's `labels`. That means a form that changed both is two or
/// three entries in the undo stack rather than one, which is honest about what was sent.
///
/// The Labels field resolves `*name`s the same way quick-add does, so it asks the same
/// question about one that does not exist: the pool it would be added to is the same
/// global pool, and a typo in this field is as permanent as a typo in a task line.
///
/// Asked *after* the title check and before anything is queued, so an empty title is
/// still refused first — a question about a label the user cannot save anyway is a
/// question that wastes their answer.
fn apply_edit(model: &mut Model, draft: EditDraft, unknown: Unknown) -> Vec<Effect> {
    if draft.title.trim().is_empty() {
        model.toast(Toast::error("A task needs a title"));
        return Vec::new();
    }
    // A label title is a name, not a key, exactly as a project's is below: two labels can
    // both read "urgent". Resolving an untouched field by name answered with whichever
    // came first and swapped it for the one the task held -- attach 12, detach 13 -- on
    // every save of any field. So an untouched field resolves nothing, and the task's own
    // label ids stand.
    let labels_untouched = draft.labels.trim() == draft.labels_was.trim();
    let wanted = if labels_untouched {
        Vec::new()
    } else {
        label_names(&draft.labels)
    };
    let (_, missing) = resolve_labels(&model.data.labels, &wanted);
    if unknown == Unknown::Ask && !missing.is_empty() {
        model
            .modals
            .push(Modal::ConfirmLabels(ConfirmLabelsState::new(
                missing,
                Pending::Edit(Box::new(draft)),
            )));
        return Vec::new();
    }

    let mut notes: Vec<String> = Vec::new();
    let before = *draft.before;
    let mut after = before.clone();

    after.title = draft.title.trim().to_string();
    after.description = draft.description;

    match draft.priority.as_str() {
        "" => after.priority = 0,
        text => match text.parse::<i64>() {
            Ok(value) if (0..=5).contains(&value) => after.priority = value,
            _ => notes.push(format!("{text:?} is not a priority between 0 and 5")),
        },
    }

    // An untouched field keeps the stored instant exactly (BUG-30). Re-reading what the
    // form showed is not the identity -- the field shows a day and the parser answers
    // 23:59 on it -- so it reset the time of day on every save, and with a prefill in
    // the wrong zone moved the date a day as well, whatever field was edited.
    // An empty field clears the date. Anything else goes through the quick-add parser, so
    // the field understands `tomorrow` and `next friday` and not just `24/12/2026`.
    let due = quickadd::parse_due(draft.due.text(), &model.now);
    match retyped(&draft.due, "due", due) {
        Ok(Some(due)) => after.due_date = due.into(),
        Ok(None) => {}
        Err(note) => notes.push(note),
    }
    let start = quickadd::parse_start(draft.start.text(), &model.now);
    match retyped(&draft.start, "start", start) {
        Ok(Some(start)) => after.start_date = start.into(),
        Ok(None) => {}
        Err(note) => notes.push(note),
    }

    // A project name is a label, not a key -- two of them can read "Inbox". Resolving an
    // untouched field by name would answer with whichever one sorts first and move the
    // task there, out of the list the user was looking at, without saying so. So the
    // field only resolves when it was actually retyped; otherwise the id stands.
    if draft.project.eq_ignore_ascii_case(&draft.project_was) {
        // Untouched, so there is nothing to resolve and nothing to say.
    } else if draft.project.is_empty() {
        notes.push("A task needs a project; kept the one it was in".to_string());
    } else {
        match project_for(&model.data.projects, Some(&draft.project), None, None) {
            Some(id) => after.project_id = id,
            None => notes.push(format!("No project called {:?}", draft.project)),
        }
    }

    // The second call over the same `wanted`, and deliberately not a different question:
    // it is the same resolution the check at the top of this function ran, re-run because
    // the answer is needed *here*, after the priority, date and project fields have been
    // parsed, while the question had to be asked *before* any of that so a refused
    // submission does not report three unrelated complaints alongside it. Both calls are
    // pure and read the same pool, so they cannot disagree.
    let (resolved, missing) = if labels_untouched {
        (before.labels.clone(), Vec::new())
    } else {
        resolve_labels(&model.data.labels, &wanted)
    };
    // Reachable only on the resumed run: the first one stopped and asked. What is left
    // here is a label the user declined, or one whose create the server rejected -- in
    // both cases they have already been told, and this says what it cost them.
    if !missing.is_empty() {
        notes.push(format!("No label called {}", missing.join(", ")));
    }

    let mut effects = Vec::new();
    // Labels do not travel in the task body, so they are compared against `before` and
    // sent on their own. `after` keeps them only so the row on screen looks right.
    let attach: Vec<_> = resolved
        .iter()
        .filter(|label| !before.labels.iter().any(|held| held.id == label.id))
        .cloned()
        .collect();
    let detach: Vec<_> = before
        .labels
        .iter()
        .filter(|held| !resolved.iter().any(|label| label.id == held.id))
        .cloned()
        .collect();
    after.labels = resolved;

    // Read before `after` is moved into the mutation. Only when the form *moved* the
    // date: a task that was already overdue and had some other field edited is not
    // something the user just backdated, and warning on every save would train them to
    // ignore the warning that matters. An untouched Due field keeps the instant, so it
    // can never trip this.
    // By day, not by instant, for a retyped field: `2027-03-10` typed over
    // `2027-03-10 at 09:00` moves 09:00 to 23:59 on the same day, which is a change of
    // time and not a backdate.
    // In the user's zone before asking what day it is, the same as
    // [`crate::rows::relative_date`]. "The day changed" is a claim about the calendar the
    // user is living in: for a reader at UTC+10, moving a due date from the 27th to the
    // 26th local is 2026-08-26T14:00Z against 2026-08-25T14:00Z -- different UTC days by
    // luck, but a shift of a few hours either way makes two different local days share
    // one UTC day, and the warning that the date has passed is then never shown.
    let day = |task: &Task| {
        task.due_date
            .get()
            .map(|due| due.to_zoned_datetime(model.now.time_zone().clone()).date())
    };
    let backdated = (day(&after) != day(&before))
        .then(|| past_due_note(after.due_date.get(), &model.now))
        .flatten();

    if after != before {
        effects.extend(edit(
            model,
            Mutation::UpdateTask {
                before: Box::new(before.clone()),
                after: Box::new(after),
            },
        ));
    }
    for label in attach {
        effects.extend(edit(
            model,
            Mutation::AttachLabel {
                task: before.id,
                label: Box::new(label),
            },
        ));
    }
    for label in detach {
        effects.extend(edit(
            model,
            Mutation::DetachLabel {
                task: before.id,
                label: Box::new(label),
            },
        ));
    }

    if effects.is_empty() {
        model.toast(Toast::info("Nothing changed"));
    } else if notes.is_empty() {
        model.toast(match backdated {
            Some(note) => Toast::warning(format!("Saved — {note}")),
            None => Toast::info("Saved"),
        });
    }
    if !notes.is_empty() {
        model.toast(Toast::error(notes.join(" · ")));
    }
    effects
}

/// What a date field asks for, `parsed` being what it reads as: `None` to leave the date
/// alone, `Some(None)` to clear it. An error is why the date was kept.
fn retyped(
    field: &Prefilled,
    name: &str,
    parsed: Option<jiff::Timestamp>,
) -> Result<Option<Option<jiff::Timestamp>>, String> {
    if field.is_untouched() {
        return Ok(None);
    }
    if field.text().is_empty() {
        return Ok(Some(None));
    }
    let Some(at) = parsed else {
        return Err(format!(
            "{:?} is not a date tui-do understands",
            field.text()
        ));
    };
    match quickadd::date_refusal(name, at) {
        Some(refusal) => Err(format!("Not set: {refusal}")),
        None => Ok(Some(Some(at))),
    }
}

/// What an unknown `*label` means at this point in the flow.
///
/// The same submission is run twice — once when it arrives, and again when the question
/// it raised has been answered — and the difference between the two runs is only this.
/// A second code path that built the write without asking would be a second chance to
/// build it differently from the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unknown {
    /// Stop and ask whether to create it. What a submission does when it first arrives.
    Ask,
    /// Leave it off and say so in the toast. What resuming does, so a question that has
    /// been answered is never asked twice — including when the answer was yes and the
    /// create was then rejected, which is the loop this exists to close.
    Report,
}

/// Turn quick-add text into a task, and queue it.
///
/// The parser is `tui-do-core`'s, the same one `tui-do add` uses, so the syntax cannot mean
/// two things depending on where it was typed.
///
/// An unknown `*label` stops here rather than being dropped with a note. Vikunja's label
/// pool is global across every project, so a typo in a task line becomes a permanent
/// entry that pollutes completion everywhere — see [`ConfirmLabelsState`]. Nothing is
/// queued and nothing is put on screen until the question is answered, because a task
/// created first and labelled second would be half done if the answer were no.
fn add_task(model: &mut Model, text: &str, unknown: Unknown) -> Vec<Effect> {
    let parsed = quickadd::parse(text, &model.now);
    // Only a line that names nothing at all is empty: one that is only an unknown label or
    // user keeps those words as its title, so it is judged once they are known.
    if parsed.title.trim().is_empty() && parsed.labels.is_empty() && parsed.assignees.is_empty() {
        model.toast(Toast::info("Nothing to add"));
        return Vec::new();
    }
    // As `tui-do add` does (BUG-35): queued, it would be sent, refused and rolled back.
    if let Some(refusal) = parsed.server_refusal() {
        model.toast(Toast::error(format!("Not added: {refusal}")));
        return Vec::new();
    }

    let showing = match model.query.scope {
        Scope::Project(id) => Some(id),
        _ => None,
    };
    let Some(mut built) = quickadd_task(
        &parsed,
        &model.data.projects,
        &model.data.labels,
        &model.data.users,
        showing,
        model.default_project.as_deref(),
    ) else {
        model.toast(Toast::error(match parsed.project.as_deref() {
            Some(name) => format!("No project called \"{name}\""),
            None => "No project to add to".to_string(),
        }));
        return Vec::new();
    };

    // With no title of its own, an unknown label is the title, not a label to create.
    let untitled = parsed.title.trim().is_empty();
    if unknown == Unknown::Ask && !built.unknown_labels.is_empty() && !untitled {
        model
            .modals
            .push(Modal::ConfirmLabels(ConfirmLabelsState::new(
                built.unknown_labels,
                Pending::Add(text.to_string()),
            )));
        return Vec::new();
    }
    // Left off, so their words stay in the title -- which can take it past the limit.
    if !built.left_off(false).is_empty() {
        let kept = built.keep_left_off(text, &model.now, false);
        if let Some(refusal) = kept.server_refusal() {
            model.toast(Toast::error(format!("Not added: {refusal}")));
            return Vec::new();
        }
    }
    if built.task.title.trim().is_empty() {
        model.toast(Toast::info("Nothing to add"));
        return Vec::new();
    }

    let title = built.task.title.clone();
    let project = model
        .project(built.task.project_id)
        .map_or_else(String::new, |project| project.title.clone());
    // Read before the task is moved into the mutation. A bare date in quick-add is the
    // easiest of the three ways to set one by accident, because nothing was aimed at a
    // date field -- the text simply had a date in it.
    let backdated = past_due_note(built.task.due_date.get(), &model.now);
    let mut effects = edit(
        model,
        Mutation::CreateTask {
            task: Box::new(built.task),
        },
    );

    let mut notes = Vec::new();
    if !built.unknown_labels.is_empty() {
        notes.push(format!(
            "no label called {}",
            built.unknown_labels.join(", ")
        ));
    }
    if !built.unknown_users.is_empty() {
        notes.push(format!("no user called {}", built.unknown_users.join(", ")));
    }
    if built.ambiguous_project {
        notes.push(format!("more than one project is called {project}"));
    }
    notes.extend(backdated);
    model.toast(if notes.is_empty() {
        Toast::info(format!("Added \"{title}\""))
    } else {
        Toast::warning(format!("Added \"{title}\" — {}", notes.join("; ")))
    });
    effects.push(Effect::LoadCounts);
    effects
}

/// Which project a new task belongs to.
///
/// A named project wins; otherwise the one being shown; otherwise the Inbox, which is
/// where Vikunja itself puts a task with nowhere else to go.
fn project_for(
    projects: &[Project],
    named: Option<&str>,
    showing: Option<ProjectId>,
    configured: Option<&str>,
) -> Option<ProjectId> {
    if let Some(name) = named {
        return resolve_project(projects, name);
    }
    if let Some(id) = showing {
        return Some(id);
    }
    // Only once nothing else has said where: what the user is looking at outranks what
    // they configured, or `n` inside a project would file the task somewhere else.
    if let Some(id) = configured.and_then(|spec| resolve_project(projects, spec)) {
        return Some(id);
    }
    let real = || {
        projects
            .iter()
            .filter(|project| project.id.get() > 0 && !project.is_archived)
    };
    real()
        .find(|project| project.title.eq_ignore_ascii_case("inbox"))
        .or_else(|| real().next())
        .map(|project| project.id)
}

/// Find the project a written reference means.
///
/// `#12` names one by id and cannot be ambiguous; anything else is a title, and a title
/// can be worn by more than one project -- Vikunja does not require them to be unique,
/// and this account has two called `Inbox`. `#12` is the way to say which, and it works
/// wherever a project can be written: `tui-do add +#12`, the edit form's project field,
/// and `view.default_project` in the config.
///
/// A reference that looks like an id but names no project falls through to the title
/// match rather than failing, so a project genuinely called `#12` is still reachable.
pub(crate) fn resolve_project(projects: &[Project], spec: &str) -> Option<ProjectId> {
    let spec = spec.trim();
    let real = || {
        projects
            .iter()
            .filter(|project| project.id.get() > 0 && !project.is_archived)
    };
    if let Some(id) = spec.strip_prefix('#').and_then(|n| n.parse::<i64>().ok()) {
        if let Some(project) = real().find(|project| project.id.get() == id) {
            return Some(project.id);
        }
    }
    matches_by_name(projects, spec)
        .first()
        .map(|project| project.id)
}

/// What a date already in the past earns saying, if it is one.
///
/// A past due date is allowed — overdue is a real state, and backdating something you
/// have been carrying is a real thing to want — but it is never confirmed quietly,
/// because `2024` typed where `2026` was meant is indistinguishable from a deliberate
/// backdate the moment it is stored.
///
/// Here rather than at each call site because there are three ways to set a due date —
/// `d`, the edit form and quick-add — and only `d` said it. The other two answered
/// "Saved" and "Added", which is the quiet confirmation this rule exists to prevent.
pub fn past_due_note(due: Option<jiff::Timestamp>, now: &ZonedTime) -> Option<String> {
    let due = due.filter(|due| *due < now.timestamp())?;
    // The date in parentheses rather than leading, because this is appended to a message
    // that already has a subject: "Saved — that date has passed (due Aug 27, 24)". `d`
    // keeps its own phrasing, where the date *is* the subject and leads.
    Some(format!(
        "that date has passed (due {})",
        rows::relative_date(Some(due), now)
    ))
}

/// Match label names against the ones that exist, and report the ones that do not.
///
/// A name is matched exactly first and then ignoring case (see [`named`]). A name is
/// missing only when no title matches it even ignoring case, so `missing` is deduplicated
/// with that fold -- `eq_ignore_ascii_case` on the trimmed name -- and
/// `*waiting *Waiting` is one unresolved name, not two. Without
/// this, two spellings of one typo became two `CreateLabel`s: a title is not unique to
/// Vikunja, so both answer `201` and the pool gets a permanent duplicate, which is exactly
/// the pollution this whole confirmation exists to prevent. First spelling wins, since
/// that is the one already on screen when the question is asked.
fn resolve_labels(known: &[Label], wanted: &[String]) -> (Vec<Label>, Vec<String>) {
    let mut found = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for name in wanted {
        let trimmed = name.trim();
        match named(known, trimmed, |label| &label.title).first() {
            Some(label) => found.push((*label).clone()),
            None => {
                let already_missing = missing
                    .iter()
                    .any(|seen: &String| seen.eq_ignore_ascii_case(trimmed));
                if !already_missing {
                    missing.push(name.clone());
                }
            }
        }
    }
    (found, missing)
}

/// What a typed name means among `items`: every one titled exactly so, or, only when none
/// is, every one titled so ignoring ASCII case.
///
/// Exact first, so `*Urgent` is `Urgent` and not `urgent` when both exist -- the
/// case-insensitive match alone took whichever came first. The fallback keeps `*urgent`
/// reaching `Urgent` when that is the only spelling. `title` is compared untrimmed;
/// `name` is the caller's to trim.
fn named<'a, T>(items: &'a [T], name: &str, title: fn(&T) -> &str) -> Vec<&'a T> {
    let exact: Vec<&T> = items.iter().filter(|item| title(item) == name).collect();
    if !exact.is_empty() {
        return exact;
    }
    items
        .iter()
        .filter(|item| title(item).eq_ignore_ascii_case(name))
        .collect()
}

/// The users `wanted` names, and the names nobody here answers to.
///
/// A username is matched exactly first and then ignoring case, so `@Ada` reaches `Ada`
/// even when `ada` is also a user. Each user is assigned once however often named.
fn resolve_users(known: &[User], wanted: &[String]) -> (Vec<User>, Vec<String>) {
    let mut found: Vec<User> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for name in wanted {
        let trimmed = name.trim();
        let user = named(known, trimmed, |user| &user.username)
            .first()
            .copied();
        match user {
            Some(user) if found.iter().any(|seen| seen.id == user.id) => {}
            Some(user) => found.push(user.clone()),
            None if missing
                .iter()
                .any(|seen| seen.eq_ignore_ascii_case(trimmed)) => {}
            None => missing.push(name.clone()),
        }
    }
    (found, missing)
}

/// Say why a task key did nothing.
///
/// It does nothing for a good reason -- an empty list, or a filter that matched none --
/// but a key press that produces no response at all reads as a broken binding.
/// Open a link, or copy it when this box has nowhere to open it.
///
/// Which of the two is [`Model::url_action`], set once by the runtime at startup. `update`
/// stays pure: it reads a field rather than sniffing the environment, exactly as it does
/// for the theme.
fn follow_link(model: &mut Model, url: String) -> Vec<Effect> {
    // A real URL in this store runs to 700 characters. The toast says enough to recognise
    // which link was taken and no more.
    let shown = rows::truncate(&url, 60);
    match model.url_action {
        UrlAction::Open => {
            model.toast(Toast::info(format!("Opening {shown}")));
            vec![Effect::OpenUrl(url)]
        }
        // Says *why* it copied rather than opened. Without that this reads as the key
        // doing the wrong thing, on the boxes where it is the only useful thing to do.
        UrlAction::Copy => {
            model.toast(Toast::info(format!(
                "Copied {shown} — no display on this box"
            )));
            vec![Effect::CopyToClipboard(url)]
        }
    }
}

fn nothing_selected(model: &mut Model) -> Vec<Effect> {
    model.toast(Toast::info("No task selected"));
    Vec::new()
}

/// The task in the list with this id, if the list still has it.
fn task_named(model: &Model, id: TaskId) -> Option<&Task> {
    model.data.tasks.iter().find(|task| task.id == id)
}

/// Say why a dialog's Enter did nothing: the task it was opened on has left the list.
///
/// Closed rather than redirected. The cursor has moved to some other row by now, and
/// acting on that one is a change to a task the user never chose.
fn task_gone(model: &mut Model) -> Vec<Effect> {
    model.toast(Toast::info("That task is gone"));
    Vec::new()
}

/// What a [`Subject`] is called, for a message the user has to act on.
///
/// The kind always, the title only when this box can honestly supply one: the list is
/// filtered and the label pool is a snapshot, so a subject the model has never loaded --
/// or has since dropped -- has no title here, and inventing one would be worse than the
/// bare noun. The event carries an id and nothing else, which is why this is a lookup and
/// not a field.
fn names(model: &Model, subject: Subject) -> String {
    let found = match subject {
        Subject::Task(id) => model
            .data
            .tasks
            .iter()
            .find(|task| task.id == id)
            .map(|task| task.title.clone()),
        Subject::Label(id) => model
            .data
            .labels
            .iter()
            .find(|label| label.id == id)
            .map(|label| label.title.clone()),
    };
    let kind = subject.kind();
    match found {
        Some(title) => format!("{kind} \"{}\"", truncated(&title)),
        None => format!("a {kind}"),
    }
}

/// A title short enough to sit in a message beside other words.
fn truncated(title: &str) -> String {
    crate::rows::truncate(title, 40)
}

/// Make a change: apply it, and remember how to take it back.
///
/// Every edit goes through here, so the undo stack cannot fall out of step with what was
/// done — and a new edit clears the redo stack, as everywhere else.
fn edit(model: &mut Model, mutation: Mutation) -> Vec<Effect> {
    let back = mutation.inverse();
    edit_undoing(model, mutation, back)
}

/// [`edit`], with the undo given rather than derived, for the one change whose plain
/// inverse would not undo it: see [`undo_of_done`].
fn edit_undoing(model: &mut Model, mutation: Mutation, back: Option<Mutation>) -> Vec<Effect> {
    if unnamed(&mutation) {
        return still_saving(model);
    }
    // A mutation with no inverse -- creating a label -- is simply not remembered, so `U`
    // reaches past it to the last change that can be taken back.
    if let Some(back) = back {
        model.undo.push(back);
    }
    model.redo.clear();
    apply(model, mutation)
}

/// The undo of `t`, which took `before` to `after`.
///
/// For most tasks that is the plain inverse. A *repeating* task marked done is the
/// exception, because the server does not mark it done: it moves its dates on by the
/// interval and leaves it open. The plain inverse says `done: true -> false` with every
/// date equal on both sides, and `Task::merge_onto` takes a field as the user's only where
/// `before != after` -- so it kept the server's moved dates, sent a `done` the server
/// already held, and the undo changed nothing.
///
/// So the undo's `before` carries the dates as the server will have moved them, which
/// makes putting them back the user's change, and the merge sends the old ones. The moved
/// value is a prediction and only has to differ from the old one: it is never sent by the
/// undo, which sends `after`. Reminders move too and are not restored.
fn undo_of_done(before: &Task, after: &Task, now: jiff::Timestamp) -> Mutation {
    let mut moved = after.clone();
    if after.done && !before.done && before.repeats() {
        for date in [
            &mut moved.due_date,
            &mut moved.start_date,
            &mut moved.end_date,
        ] {
            if let Some(at) = date.get() {
                *date = Some(moved_on(at, before, now)).into();
            }
        }
    }
    Mutation::UpdateTask {
        before: Box::new(moved),
        after: Box::new(before.clone()),
    }
}

/// The redo of an undo, which is the undo's inverse -- except for a repeating task's done.
///
/// [`undo_of_done`] carries predicted moved dates as its `before`, so the undo sends the old
/// ones. Inverted, those predictions become the redo's `after` and would be sent with
/// `done: true`, and the server would move the dates on again from there: a weekly task
/// two weeks ahead. A redo is pressing `t` again, so it carries the dates it started from.
fn redo_of(mutation: Mutation) -> Mutation {
    match mutation {
        Mutation::UpdateTask { before, mut after }
            if after.done && !before.done && before.repeats() =>
        {
            after.due_date = before.due_date;
            after.start_date = before.start_date;
            after.end_date = before.end_date;
            Mutation::UpdateTask { before, after }
        }
        other => other,
    }
}

/// Roughly where marking `task` done moves a date of its `at`: a month on, an interval on
/// from now, or an interval on from `at`, by its repeat mode. Never `at` itself.
fn moved_on(at: jiff::Timestamp, task: &Task, now: jiff::Timestamp) -> jiff::Timestamp {
    use tui_do_core::models::RepeatMode;
    let interval = jiff::SignedDuration::from_secs(task.repeat_after.max(1));
    let moved = match task.repeat_mode {
        RepeatMode::Monthly => at
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .checked_add(jiff::Span::new().months(1))
            .map(|moved| moved.timestamp()),
        RepeatMode::FromCurrentDate => now.checked_add(interval),
        RepeatMode::AfterAmount | RepeatMode::Unknown(_) => at.checked_add(interval),
    };
    match moved {
        Ok(moved) if moved != at => moved,
        _ => at - jiff::SignedDuration::from_secs(1),
    }
}

/// Whether `mutation` acts on a task the store has not numbered yet.
///
/// Between Enter in `n` and `Msg::TaskCreated` the new row carries the placeholder
/// `TaskId(0)`, which the store reads as "allocate an id here" and nothing else. A write
/// queued against it names no task anywhere, so it is refused rather than sent. A create
/// is the exception: `0` is exactly what a create is meant to carry.
fn unnamed(mutation: &Mutation) -> bool {
    !matches!(mutation, Mutation::CreateTask { .. })
        && mutation.subject() == Subject::Task(TaskId(0))
}

/// Say why a key aimed at a task still being saved did nothing.
///
/// The window is one local write, so waiting a moment is the whole remedy.
fn still_saving(model: &mut Model) -> Vec<Effect> {
    model.toast(Toast::info("Still saving that task — try again"));
    Vec::new()
}

/// Point the inverse of the create that made `drawn` at the id the store gave it.
///
/// One entry and the oldest that matches, found by the task it carries rather than by the
/// placeholder alone: two creates made before either is numbered both hold `TaskId(0)`,
/// and retargeting every `0` would hand the first one's id to both.
fn name_created(stack: &mut [Mutation], drawn: &Task, id: TaskId) {
    if let Some(mutation) = stack
        .iter_mut()
        .find(|mutation| carries_create(mutation, drawn))
    {
        mutation.retarget(drawn.id, id);
    }
}

/// Whether `mutation` is the inverse (or the redo) of the create that drew `drawn`.
fn carries_create(mutation: &Mutation, drawn: &Task) -> bool {
    match mutation {
        Mutation::DeleteTask { before } => **before == *drawn,
        Mutation::CreateTask { task } => **task == *drawn,
        _ => false,
    }
}

/// Swap a provisional id for the one the server gave it.
///
/// Split by kind because the two id spaces are unrelated: a task id and a label id of the
/// same number name different things, and a single renumbering routine taking both would
/// be one typo away from moving the wrong one. The event carries both sides as a
/// [`Subject`] for exactly that reason, and a mismatched pair — which the engine never
/// emits — is ignored rather than guessed at.
fn adopt(model: &mut Model, provisional: Subject, assigned: Subject) -> Vec<Effect> {
    match (provisional, assigned) {
        (Subject::Task(provisional), Subject::Task(assigned)) => {
            adopt_task(model, provisional, assigned)
        }
        (Subject::Label(provisional), Subject::Label(assigned)) => {
            adopt_label(model, provisional, assigned)
        }
        // A create is answered by a create of the same kind, so a mismatched pair is a
        // bug in the sync engine. Renumbering a label because a task id happened to match
        // would hide it behind whatever it corrupted.
        _ => Vec::new(),
    }
}

/// The task half: the row on screen, the selection, and the undo stack.
///
/// The store has already done this to its own rows and to anything still queued. What is
/// left is everything the interface holds by id, and *all* of it has to move together:
///
/// * the row on screen, so the frame before the reload is not stale,
/// * the selection, which is tracked by id precisely so it survives a reload,
/// * the undo and redo stacks, whose mutations name the task they act on.
///
/// Missing any one of them sends the next edit to `/tasks/-14`, which the server answers
/// `404 This task does not exist` — the task it just created. The undo stack is the one
/// most easily forgotten: a create pushes a delete of the provisional id, so `U` right
/// after creating a task would ask the server to delete something it never had.
fn adopt_task(model: &mut Model, provisional: TaskId, assigned: TaskId) -> Vec<Effect> {
    if let Some(task) = find(&mut model.data.tasks, provisional) {
        task.id = assigned;
    }
    model.unconfirmed.retarget(provisional, assigned);
    if model.list.selected == Some(provisional) {
        model.list.selected = Some(assigned);
    }
    for mutation in model.undo.iter_mut().chain(model.redo.iter_mut()) {
        mutation.retarget(provisional, assigned);
    }
    // Every dialog that changes a task holds the id it was opened on.
    for modal in &mut model.modals {
        modal.retarget_task(provisional, assigned);
    }
    // The store now holds the server's own copy of the row -- its identifier, its index,
    // its created stamp -- which the optimistic one never had.
    reload_tasks(model)
}

/// The label half: two snapshots, the filter, both stacks, and the modal stack.
///
/// The store has already renumbered its own rows, the `task_labels` links and anything
/// still queued. What is left is everything the interface holds by id, and *all* of it has
/// to move together or the next write names `/labels/-1` — a `404` about the label the
/// server has just created.
///
/// A label has more holders than a task, and they are worth naming because missing one is
/// silent:
///
/// * `model.data.labels`, which the picker lists, which `resolve_labels` matches a
///   quick-add `*name` against, and where a colour is looked up,
/// * the `labels` carried on every task in the list, which is a *second* and independent
///   copy — the row chips are drawn from it, and it is the lesson `apply_locally`'s
///   `UpdateLabel` arm already had to learn,
/// * the undo and redo stacks, whose mutations name the label they act on,
/// * [`Scope::Label`], when the list is being filtered by the label just created — a
///   reload against the provisional id answers with nothing at all,
/// * the modal stack, which is the one most easily missed. An open [`Modal::Labels`] is on
///   screen at precisely this moment, because that form is where the label was created: it
///   holds cloned labels and a `chosen` list of ticked ids, and `set_labels` resolves
///   those ids against `model.data.labels` when the user presses Enter. Move one and not
///   the other and the tick the user is looking at queues nothing whatsoever.
///
/// The whole stack rather than its top, and every variant that holds an id rather than the
/// label form alone: a label picker's candidates become the list's filter, and the edit
/// form keeps the task whole as `before`, which is what `apply_edit` computes its attach
/// and detach sets against.
fn adopt_label(model: &mut Model, provisional: LabelId, assigned: LabelId) -> Vec<Effect> {
    let swap = |id: &mut LabelId| {
        if *id == provisional {
            *id = assigned;
        }
    };
    for label in &mut model.data.labels {
        swap(&mut label.id);
    }
    model.unconfirmed.retarget_label(provisional, assigned);
    for task in &mut model.data.tasks {
        for label in &mut task.labels {
            swap(&mut label.id);
        }
    }
    for mutation in model.undo.iter_mut().chain(model.redo.iter_mut()) {
        mutation.retarget_label(provisional, assigned);
    }
    // Before the reload below, which reads the scope to build its filter.
    if model.query.scope == Scope::Label(provisional) {
        model.query.scope = Scope::Label(assigned);
    }
    for modal in &mut model.modals {
        match modal {
            Modal::Labels(state) => {
                for label in &mut state.labels {
                    swap(&mut label.id);
                }
                for id in &mut state.chosen {
                    swap(id);
                }
            }
            Modal::Picker(state) => {
                for candidate in &mut state.candidates {
                    if let Pick::Label(id) = &mut candidate.pick {
                        swap(id);
                    }
                }
            }
            Modal::Edit(state) => {
                for label in &mut state.before.labels {
                    swap(&mut label.id);
                }
            }
            // Reachable, and the worst one to miss: the label form opens over a label it
            // may have created moments earlier -- `C-n` then `C-e` is two keystrokes --
            // and the id it is holding is what its `EditedLabel` names. Left at the
            // provisional, the rename would queue against `/labels/-1`.
            Modal::LabelEdit(state) => swap(&mut state.label.id),
            // The question itself holds titles and never an id -- that is the whole
            // reason it holds titles -- and the names it is waiting on are re-resolved
            // against `model.data.labels`, renumbered above, at the moment it resumes.
            //
            // What it is *sitting on* is another matter, and the one this arm exists for.
            // A held `EditDraft` carries the task whole as `before`, exactly as
            // `Modal::Edit` does above and for the same reason -- it is what `apply_edit`
            // computes its attach and detach sets against. Left at the provisional, the
            // resumed save detaches the label the server has just named and attaches it
            // again under an id that no longer exists. Held quick-add text carries no id
            // at all.
            Modal::ConfirmLabels(state) => {
                if let Pending::Edit(draft) = &mut state.pending {
                    for label in &mut draft.before.labels {
                        swap(&mut label.id);
                    }
                }
            }
            // Nothing else holds a label id: help and the quick-action menu are drawn
            // from the keymap and the config, search and add are text, and the priority
            // and due fields carry one value each. Listed rather than wildcarded so a
            // modal that grows one has to come back here and say so.
            Modal::Help(_)
            | Modal::Search(_)
            | Modal::Add(_)
            | Modal::Priority(_)
            | Modal::Due(_)
            | Modal::Comments(_)
            | Modal::QuickActions(_)
            | Modal::KeysChanged(_) => {}
        }
    }
    // The store now holds the server's own copy of the label -- its identifier, and
    // whatever it made of the colour -- and the task links moved with it, so both
    // snapshots are re-read rather than only patched in place. Not `reload_everything`:
    // no project changed, and a label carries no per-project count.
    let mut effects = reload_tasks(model);
    effects.push(Effect::LoadLabels);
    effects
}

/// Apply a mutation to the model's own copy, and ask for it to be stored and queued.
///
/// The snapshot is changed here rather than waited for: the next frame already shows the
/// tick. `Store::queue` does the durable half in one transaction, and the reload that
/// follows is confirmation, not the mechanism.
fn apply(model: &mut Model, mutation: Mutation) -> Vec<Effect> {
    apply_locally(model, &mutation);
    // Kept until a load is known to show it -- see `Overlay`.
    let write = model.unconfirmed.record(mutation.clone());
    // Asked for rather than incremented: `Effect::Apply` is what writes the outbox row,
    // and counting ahead of it would show a number the store does not agree with if the
    // write fails.
    vec![Effect::Apply { write, mutation }, Effect::LoadPending]
}

/// The optimistic edit, against the list the user is looking at.
fn apply_locally(model: &mut Model, mutation: &Mutation) {
    // The rows themselves are `overlay::land`, which a replay over a load shares. What
    // stays here is what only an edit as it is made does: move the cursor, and reach the
    // label snapshots a load does not replace.
    match land(&mut model.data.tasks, mutation, model.query.include_done) {
        Landed::Inserted(id) => {
            // Selected, so the next key acts on it. The reload puts it in its sorted
            // place and the selection follows it there, which is what tracking the
            // selection by id is for.
            model.list.selected = Some(id);
            model.list.offset = 0;
        }
        // A task marked done leaves a list that is not showing done tasks, and it leaves
        // it *here* rather than on the reload that follows. The reload cannot tell "the
        // selected row left this list" from "this is a different list", so it falls back
        // to the first row -- which sent the cursor to the top of the list on every `d`,
        // where `x` holds its place. Removing it here means the selection moves down
        // one, exactly as a delete does: to the row that slid up into the gap, or the one
        // above if it was last.
        //
        // Only when the row that left *was* the selection, though. An undo or redo can
        // remove some other row -- `U` after a create deletes the new task, wherever the
        // cursor has gone since -- and moving then took the cursor off a task the change
        // never touched.
        Landed::Removed(at) => {
            let tasks = &model.data.tasks;
            let still_here = model
                .list
                .selected
                .is_some_and(|id| tasks.iter().any(|task| task.id == id));
            if !still_here {
                let next = tasks.get(at).or_else(|| tasks.get(at.saturating_sub(1)));
                model.list.selected = next.map(|task| task.id);
            }
        }
        // A rename or a recolour has to reach *two* snapshots, because the model keeps
        // two copies of every label and neither is a view of the other:
        //
        // - the copy carried on each task in the list, which is what the row chips are
        //   drawn from, and
        // - `model.data.labels`, which is what the label picker lists, what
        //   `resolve_labels` matches a quick-add `*name` against, and where a colour is
        //   looked up.
        //
        // Both are written only by a store reload, and `apply` returns `Effect::Apply` and
        // `Effect::LoadPending` -- no labels reload. So an edit that touched only one of
        // them leaves the other showing the old title until something else happens to
        // reload, which for the picker means quick-add still resolving the name the user
        // just renamed away from.
        //
        // Matched on the id, not the title: the title is the thing that just changed. The
        // chips on the rows are `land`'s; the rest are here.
        Landed::Relabelled(after) => {
            for known in &mut model.data.labels {
                if known.id == after.id {
                    *known = after.clone();
                }
            }
            // And a *third* copy, which became reachable the moment a label could be
            // renamed from a list of labels: the form the user pressed the key in is
            // still open underneath, and it holds its own clones. Neither is a view of
            // `model.data.labels` -- the label form has to keep its own, because it also
            // shows labels a task carries that the pool has not caught up with -- so a
            // rename that stopped at the two snapshots above leaves the user reading the
            // old title on the row they just renamed.
            for modal in &mut model.modals {
                match modal {
                    Modal::Labels(state) => {
                        for held in &mut state.labels {
                            if held.id == after.id {
                                *held = after.clone();
                            }
                        }
                    }
                    // The candidate list is rebuilt from `model.data.labels` only when
                    // the picker opens, and `matches` indexes into it, so the title is
                    // rewritten in place rather than the list rebuilt: the highlight
                    // stays on the row the user is looking at, and the next keystroke
                    // refilters against the new title.
                    Modal::Picker(state) => {
                        for candidate in &mut state.candidates {
                            if candidate.pick == Pick::Label(after.id) {
                                candidate.title.clone_from(&after.title);
                            }
                        }
                    }
                    // Two that hold a label and are deliberately left alone, because
                    // modals are exclusive and neither can be on the stack when this
                    // runs:
                    //
                    // * `LabelEdit` is the form that asked, and `Outcome::Submit` pops it
                    //   before `on_submit` is called. Nothing opens a second one over it,
                    //   and `U` is a key the top modal would have eaten.
                    // * `Edit` cannot be underneath a form that renames a label: the two
                    //   surfaces that open one are reached from the task screen, which
                    //   `Edit` covers. Its own `labels` field is *names* the user typed
                    //   anyway, resolved against `model.data.labels` -- rewritten above.
                    // * `ConfirmLabels` is the same story once more removed: the titles
                    //   it is waiting on are matched against the pool, rewritten above,
                    //   and a held `EditDraft` carries a task whose labels `apply_edit`
                    //   reads by *id*, never by title. Its ids do move, which is why
                    //   `adopt_label` has an arm for it and this does not.
                    //
                    // The rest hold no label at all.
                    Modal::ConfirmLabels(_)
                    | Modal::LabelEdit(_)
                    | Modal::Help(_)
                    | Modal::Search(_)
                    | Modal::Add(_)
                    | Modal::Edit(_)
                    | Modal::Priority(_)
                    | Modal::Due(_)
                    | Modal::Comments(_)
                    | Modal::QuickActions(_)
                    | Modal::KeysChanged(_) => {}
                }
            }
        }
        // A label create has nothing to rewrite. A label the server has never seen
        // cannot be on a task in the list, and it is not in `model.data.labels` either --
        // but that is because the create is queued from a screen that reloads, not because
        // anything here reads the store directly. Nothing in this model does; both label
        // snapshots above are written by `Msg::LabelsLoaded`, and rewritten only by the
        // arm above and by `adopt_label`, which renumbers what the server has just named.
        // Every other mutation touches only rows, and `land` has done them.
        Landed::InPlace => {}
    }
    keep_selection_visible(model);
}

fn find(tasks: &mut [Task], id: tui_do_core::models::TaskId) -> Option<&mut Task> {
    tasks.iter_mut().find(|task| task.id == id)
}

/// What an undo just did, in words the user can check against the screen.
fn undo_text(mutation: &Mutation) -> String {
    match mutation {
        Mutation::CreateTask { task } => format!("Undone — restored \"{}\"", task.title),
        Mutation::DeleteTask { before } => format!("Undone — removed \"{}\"", before.title),
        Mutation::UpdateTask { after, .. } => format!("Undone — \"{}\"", after.title),
        Mutation::AttachLabel { label, .. } => format!("Undone — added {}", label.title),
        Mutation::DetachLabel { label, .. } => format!("Undone — removed {}", label.title),
        // Unreachable: a comment has no inverse, so there is never one to undo to.
        Mutation::AddComment { .. } => "Undone — added a comment".to_string(),
        // `after` is where the undo left it, which is the label's title *before* the
        // rename. It needs the noun that the two arms above get for free from their verb:
        // a bare `Undone — urgent` says nothing about what happened to `urgent`, and
        // "reverted" rather than "renamed" because an `UpdateLabel` can be a recolour.
        Mutation::UpdateLabel { after, .. } => format!("Undone — reverted label {}", after.title),
        // Unreachable in practice: `inverse()` returns `None` for a create, so `edit`
        // never pushes one onto the undo stack for `Action::Undo` to pop back out here.
        // Still has to type-check against every `Mutation`, the same as every arm above,
        // and still has to read as a sentence if it ever does surface -- a create on the
        // undo stack is the inverse of a delete, which is the `CreateTask` arm's reading.
        Mutation::CreateLabel { label } => format!("Undone — restored label {}", label.title),
    }
}

/// Why a pane the user just asked for did not appear.
///
/// A toggle that silently does nothing is indistinguishable from a broken keyboard. This
/// is the whole reason `Shown` no longer carries a width rule of its own: the layout is
/// the only thing that knows there is no room, so the layout is what gets asked, and the
/// user gets told.
///
/// And told something they can act on. The sidebar is laid out first, so on a middling
/// terminal it is usually the sidebar — not the width — standing between the user and a
/// preview, and "widen the terminal" would be true but useless advice.
fn no_room(pane: Pane, model: &Model) -> String {
    let (width, height) = model.size;
    let alone = geometry::frames(width, height, false, true, Widths::default());
    if pane == Pane::Preview && alone.preview.is_some() {
        return format!("No room beside the sidebar at {width} columns — hide it with z s");
    }
    format!("No room for the {pane} at {width} columns — widen the terminal")
}

/// Which optional pane a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Sidebar,
    Preview,
}

impl std::fmt::Display for Pane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Sidebar => "sidebar",
            Self::Preview => "preview",
        })
    }
}

/// Back out one level.
///
/// Esc is the key every terminal user reaches for to undo the last narrowing, and until
/// this existed it did nothing at all outside a modal — which reads as the interface
/// being stuck. The ladder is: a modal (handled before this is reached), then a zoomed
/// pane, then focus, then the search filter. Nothing below that, because the next rung down would be quitting,
/// and Esc must never be the key that quits.
fn back(model: &mut Model) -> Vec<Effect> {
    if model.zoom().is_some() {
        unzoom(model);
        return Vec::new();
    }
    if model.focus != Focus::List {
        model.focus = Focus::List;
        return Vec::new();
    }
    if model.query.search.take().is_some() {
        model.toast(Toast::info("Search cleared"));
        return reload_tasks(model);
    }
    Vec::new()
}

/// Move focus to the next visible pane.
fn cycle_focus(model: &mut Model, forward: bool) {
    // The other panes are only there to move to once this one gives the window back.
    unzoom(model);
    let mut panes = vec![Focus::List];
    if model.sidebar_showing() {
        panes.insert(0, Focus::Sidebar);
    }
    if model.preview_showing() {
        panes.push(Focus::Preview);
    }
    let at = panes
        .iter()
        .position(|pane| *pane == model.focus)
        .unwrap_or(0);
    let count = panes.len();
    let next = if forward {
        (at + 1) % count
    } else {
        (at + count - 1) % count
    };
    model.focus = panes.get(next).copied().unwrap_or(Focus::List);
}

/// Move focus off a pane that is no longer showing.
fn settle_focus(model: &mut Model) {
    let stranded = match model.focus {
        Focus::Sidebar => !model.sidebar_showing(),
        Focus::Preview => !model.preview_showing(),
        Focus::List => false,
    };
    if stranded {
        model.focus = Focus::List;
    }
}

/// Scroll the list so the selection is on screen.
/// Scroll the sidebar so the selected row is on screen.
///
/// *This was broken:* the sidebar carried an `offset` from the first day and nothing ever
/// wrote to it, so a tree taller than the pane stopped dead at the bottom edge and the
/// selection walked on into rows nobody could see. The task list had the same fault and
/// was fixed; this is the same fix, and it is simpler because sidebar rows are one line
/// each.
/// Put the sidebar back on a row that exists, when a pull has removed the one it was on.
///
/// A project archived in another client leaves the tree — `sidebar::rows` filters archived
/// projects out — while `sidebar.selected` and `query.scope` go on naming it. The result is
/// a breadcrumb for a project that appears nowhere, a list of its tasks with no way back to
/// them once you leave, and a sidebar whose arrow keys do nothing because the selection
/// cannot be found among the rows.
///
/// Falling back to All Tasks is the honest answer: the project really is gone from the
/// places you could navigate to it, so pretending otherwise strands the cursor. The toast
/// says which project and why, because it happened somewhere else and there is nothing on
/// screen to explain it.
fn settle_sidebar_selection(model: &mut Model) -> Vec<Effect> {
    let SidebarTarget::Project(id) = model.sidebar.selected else {
        return Vec::new();
    };
    let visible = sidebar::rows(&model.data.projects, &model.data.counts, &model.sidebar)
        .iter()
        .any(|row| row.target() == Some(model.sidebar.selected));
    if visible {
        return Vec::new();
    }
    let name = model
        .project(id)
        .map_or_else(|| format!("Project {}", id.get()), |p| p.title.clone());
    model.toast(Toast::warning(format!(
        "{name} was archived or removed elsewhere — showing all tasks"
    )));
    select_target(model, SidebarTarget::AllTasks)
}

fn keep_sidebar_visible(model: &mut Model) {
    let Some(area) = model.frames().sidebar else {
        return;
    };
    let rows = sidebar::rows(&model.data.projects, &model.data.counts, &model.sidebar);
    // One line per row, unlike the task list, where a row wraps to as many as three and
    // the offset has to be measured rather than counted.
    let height = usize::from(geometry::inside(area).height).max(1);
    if let Some(index) = rows
        .iter()
        .position(|row| row.target() == Some(model.sidebar.selected))
    {
        if index < model.sidebar.offset {
            model.sidebar.offset = index;
        } else if index >= model.sidebar.offset + height {
            model.sidebar.offset = index + 1 - height;
        }
    }
    // Unconditionally, and not as an `else`: a tree that shrank -- a collapse, an
    // archive, a pull that dropped a project -- leaves the offset past the end, and a
    // selection that vanished along with it is precisely the case where the branch above
    // has nothing to correct it by. Skipping this was drawing an empty pane over a list
    // that was still there.
    model.sidebar.offset = model.sidebar.offset.min(rows.len().saturating_sub(height));
}

fn keep_selection_visible(model: &mut Model) {
    let Some(index) = model.selected_index() else {
        model.list.offset = 0;
        return;
    };
    if index < model.list.offset {
        model.list.offset = index;
        return;
    }
    // Counting rows as one line each is what broke this: a body with room for eighteen
    // lines holds seven wrapped tasks, so the selection walked off the bottom of a list
    // that had decided it was already showing everything.
    let first = rows::first_visible(
        &model.data.tasks,
        &rows::measure(model.layout(), model.frames().list_text_width()),
        row_context(model),
        index,
        body_height(model),
    );
    if model.list.offset < first {
        model.list.offset = first;
    }
}

/// The lines available to task rows and the date headings among them.
fn body_height(model: &Model) -> u16 {
    model.frames().list_body().height
}

/// What rows are measured with here and drawn with in `view`.
pub(crate) fn row_context(model: &Model) -> rows::RowContext<'_> {
    rows::RowContext {
        projects: &model.data.projects,
        theme: model.theme,
        now: &model.now,
        groups: model.groups(),
    }
}
