//! The modal stack.
//!
//! A modal is state, not a flag. There is no `show_help_modal: bool` anywhere in tui-do:
//! opening one pushes a variant onto [`crate::Model::modals`] and closing it pops. Illegal
//! combinations — a picker open with no picker state — are unrepresentable rather than
//! merely unlikely.
//!
//! Modals are **exclusive**. The top of the stack receives every key except quit and
//! resize, with no fall-through to the screen underneath, because "sometimes it leaks" is
//! how the predecessor's key handling grew to 790 lines.

use crossterm::event::{KeyCode, KeyModifiers};
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use tui_do_core::models::{Label, LabelId, ProjectId, Task, TaskId};
use tui_do_core::quickadd;
use tui_do_core::ZonedTime;
use unicode_segmentation::UnicodeSegmentation;

use crate::keymap::{help_rows, Action, Context, Key};

/// A single-line text field.
///
/// The cursor is a byte offset into the value that always sits on a grapheme boundary.
/// Bytes, so slicing at it cannot panic on an em dash; graphemes, so Backspace after a
/// flag removes the flag rather than one of its two regional indicators, and Left never
/// stops inside a ZWJ sequence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    value: String,
    cursor: usize,
    multiline: bool,
    /// The column Up and Down aim for, so passing a short line does not lose it.
    column: Option<u16>,
}

impl TextInput {
    /// A field holding `value`, with the cursor at the end.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.len();
        Self {
            value,
            cursor,
            multiline: false,
            column: None,
        }
    }

    /// A field that takes Enter as a newline rather than leaving it to the modal.
    ///
    /// A description is the one task field that is genuinely several lines, and flattening
    /// one because the editor could not hold it would lose the user's text.
    #[must_use]
    pub fn multiline(value: impl Into<String>) -> Self {
        Self {
            multiline: true,
            ..Self::new(value)
        }
    }

    /// Whether Enter belongs to this field.
    #[must_use]
    pub const fn is_multiline(&self) -> bool {
        self.multiline
    }

    /// The text so far.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Where the cursor sits, as a byte offset into [`Self::value`].
    ///
    /// Always on a grapheme boundary, so `&value()[..cursor()]` is the text before the
    /// caret and its display width is the caret's column. It is not a column itself: a
    /// wide or multi-byte character makes the two differ.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// How many cells the text before the cursor occupies: the caret's column within a
    /// single line, before anything the caller draws ahead of the value.
    ///
    /// Display width rather than a count of anything, so `日本` puts the caret four cells
    /// in, not two.
    #[must_use]
    pub fn caret_column(&self) -> u16 {
        crate::rows::display_width(&self.value[..self.cursor])
    }

    /// What a single line `width` columns wide shows of the field, caret included.
    ///
    /// Worked out from the cursor alone; see [`crate::rows::input_window`].
    #[must_use]
    pub fn window(&self, width: u16) -> crate::rows::InputWindow {
        crate::rows::input_window(&self.value, self.cursor, width)
    }

    /// Apply a key press. Returns whether it was one this field acts on.
    ///
    /// Named `press` rather than `handle` so it cannot be confused with the
    /// [`ModalView::handle`] that wraps it — one returns "did I use this key", the other
    /// returns what should happen to the modal.
    pub fn press(&mut self, key: Key) -> bool {
        self.column = None;
        match key.code {
            // Readline's kill-line, and the reason a prefilled field is practical: `D`
            // opens on the date the task already has, and replacing it would otherwise
            // mean ten presses of Backspace before the first useful keystroke.
            KeyCode::Char('u') if key.mods.contains(KeyModifiers::CONTROL) => {
                self.value.clear();
                self.cursor = 0;
                true
            }
            KeyCode::Char(c) if !key.mods.contains(crossterm::event::KeyModifiers::CONTROL) => {
                self.insert(c);
                true
            }
            KeyCode::Enter if self.multiline => {
                self.insert('\n');
                true
            }
            KeyCode::Backspace if self.cursor > 0 => {
                let start = self.previous_boundary();
                self.value.replace_range(start..self.cursor, "");
                self.cursor = start;
                self.snap_forward();
                true
            }
            KeyCode::Delete if self.cursor < self.value.len() => {
                let end = self.next_boundary();
                self.value.replace_range(self.cursor..end, "");
                self.snap_forward();
                true
            }
            KeyCode::Left if self.cursor > 0 => {
                self.cursor = self.previous_boundary();
                true
            }
            KeyCode::Right if self.cursor < self.value.len() => {
                self.cursor = self.next_boundary();
                true
            }
            // The line's own ends, in a field that has lines. Ctrl reaches the text's.
            KeyCode::Home => {
                let whole = !self.multiline || key.mods.contains(KeyModifiers::CONTROL);
                let line = self.value[..self.cursor].rfind('\n').map_or(0, |at| at + 1);
                self.cursor = if whole { 0 } else { line };
                true
            }
            KeyCode::End => {
                let whole = !self.multiline || key.mods.contains(KeyModifiers::CONTROL);
                let line = self.value[self.cursor..].find('\n');
                self.cursor = match line {
                    Some(at) if !whole => self.cursor + at,
                    _ => self.value.len(),
                };
                true
            }
            _ => false,
        }
    }

    /// Move the cursor up or down by `by` rows of a box `width` columns wide.
    pub fn move_rows(&mut self, by: isize, width: u16) {
        let rows = crate::rows::edit_rows(&self.value, width);
        let from = crate::rows::caret_row(&rows, self.cursor);
        let to = from.saturating_add_signed(by).min(rows.len() - 1);
        if to == from {
            return;
        }
        let column = self
            .column
            .unwrap_or_else(|| crate::rows::edit_width(&self.value[rows[from].start..self.cursor]));
        self.column = Some(column);

        // The end of a wrapped row is the start of the next, so stop one short of it.
        let row = rows[to].clone();
        let wrapped = rows.get(to + 1).is_some_and(|next| next.start == row.end);
        let mut used = 0_u16;
        self.cursor = row.start;
        for (at, grapheme) in self.value[row.clone()].grapheme_indices(true) {
            used = used.saturating_add(crate::rows::display_width(grapheme));
            let end = row.start + at + grapheme.len();
            if used > column || (wrapped && end == row.end) {
                break;
            }
            self.cursor = end;
        }
    }

    /// Replace the bytes in `range` with `text` and put the cursor after it.
    ///
    /// For completion, which rewrites the partial word before the cursor. A `range`
    /// that does not fall on character boundaries inside the value changes nothing.
    pub fn replace(&mut self, range: std::ops::Range<usize>, text: &str) {
        if range.start > range.end
            || !self.value.is_char_boundary(range.start)
            || !self.value.is_char_boundary(range.end)
        {
            return;
        }
        self.column = None;
        self.value.replace_range(range.clone(), text);
        self.cursor = range.start + text.len();
        self.snap_forward();
    }

    /// Insert at the cursor and step past what was inserted.
    ///
    /// A combining mark typed after its base joins that grapheme, and the cursor, now at
    /// the end of the cluster, is still on a boundary. The other way round is not: a base
    /// typed in front of a combining mark, or a regional indicator in front of a flag,
    /// merges with what follows, and stepping by `c.len_utf8()` alone would leave the
    /// cursor inside the new cluster. So it snaps forward to that cluster's end.
    fn insert(&mut self, c: char) {
        self.value.insert(self.cursor, c);
        self.cursor += c.len_utf8();
        self.snap_forward();
    }

    /// Move a cursor that an edit left inside a grapheme to that grapheme's end.
    ///
    /// Deletion merges clusters as surely as insertion does: delete the `a` from `🇺a🇸`
    /// and the two regional indicators either side become one flag, with the cursor
    /// between them.
    fn snap_forward(&mut self) {
        if let Some((at, grapheme)) = self
            .value
            .grapheme_indices(true)
            .find(|(at, grapheme)| *at < self.cursor && self.cursor < at + grapheme.len())
        {
            self.cursor = at + grapheme.len();
        }
    }

    /// Where the grapheme before the cursor starts.
    fn previous_boundary(&self) -> usize {
        self.value[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    /// Where the grapheme after the cursor ends.
    fn next_boundary(&self) -> usize {
        self.value[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.value.len(), |grapheme| self.cursor + grapheme.len())
    }
}

/// What choosing a candidate means.
///
/// The payload rather than a bare id, so a command picker cannot submit a project and a
/// project picker cannot submit an action. The alternative -- an `i64` plus the picker's
/// kind to interpret it -- makes that mistake a runtime possibility for no gain.
// Not `Copy`: `Pick::Url` carries the URL by value. Cloning a pick happens once, when a
// picker submits, and paying that is better than the alternative -- an index into the
// task's links, which a reload can invalidate under an open picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Show this project.
    Project(ProjectId),
    /// Filter by this label.
    Label(LabelId),
    /// Run this action, exactly as its key would.
    Command(Action),
    /// Open this link.
    ///
    /// Carries the URL by value rather than an index into the task, because the task can
    /// be reloaded out from under an open picker and an index would then name a different
    /// link -- or none.
    Url(String),
    /// Move `task` into `project`.
    ///
    /// Distinct from [`Pick::Project`], which *shows* one. Both carry a `ProjectId` and
    /// mean opposite things, which is precisely why they are two variants and not one
    /// with a flag beside it.
    ///
    /// The task is the one the picker was opened on, carried rather than read from the
    /// selection when Enter lands: a reload under the open picker can take that task away
    /// and move the cursor to another, which would then be moved instead.
    MoveTo {
        /// Where it goes.
        project: ProjectId,
        /// What goes there.
        task: TaskId,
    },
}

/// One thing a picker can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// What choosing it does.
    pub pick: Pick,
    /// What the user reads and types against.
    pub title: String,
    /// Shown dimmed on the right. The palette puts the key here, so using it by name
    /// teaches the binding.
    pub hint: String,
}

impl Candidate {
    /// A candidate with no hint.
    #[must_use]
    pub fn new(pick: Pick, title: impl Into<String>) -> Self {
        Self {
            pick,
            title: title.into(),
            hint: String::new(),
        }
    }

    /// The same, with a hint on the right.
    #[must_use]
    pub fn hinted(pick: Pick, title: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            pick,
            title: title.into(),
            hint: hint.into(),
        }
    }
}

/// What a picker picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    /// A project to show.
    Project,
    /// A label to filter by.
    Label,
    /// A command to run.
    Command,
    /// A project to move the selected task into.
    MoveProject,
    /// A link to open, when the task holds more than one.
    Url,
}

impl PickerKind {
    /// The modal's title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Project => "Go to project",
            // The only place the picker's `C-e` is ever advertised: it is a modal-local
            // key, so the help modal -- which is rendered from `KEYMAP` -- cannot know
            // about it, and a picker has no footer to put it in.
            Self::Label => "Go to label",
            Self::Command => "Run a command",
            Self::MoveProject => "Move to project",
            Self::Url => "Open which link?",
        }
    }
}

/// Indices of `titles` matching `query`, best match first.
///
/// Shared by every modal that filters as it is typed, so "does this match what I typed"
/// has one answer rather than one per modal. Ties break on the original order, which is
/// what stops the list reshuffling under someone who is still typing.
fn fuzzy_order<'a>(titles: impl Iterator<Item = &'a str>, query: &str) -> Vec<usize> {
    let titles: Vec<&str> = titles.collect();
    if query.is_empty() {
        return (0..titles.len()).collect();
    }
    let matcher = SkimMatcherV2::default();
    let mut scored: Vec<(i64, usize)> = titles
        .iter()
        .enumerate()
        .filter_map(|(index, title)| {
            matcher
                .fuzzy_match(title, query)
                .map(|score| (score, index))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, index)| index).collect()
}

/// A fuzzy picker over a fixed candidate list.
#[derive(Debug, Clone)]
pub struct PickerState {
    /// What is being picked.
    pub kind: PickerKind,
    /// The query typed so far.
    pub input: TextInput,
    /// Everything offered, unfiltered.
    pub candidates: Vec<Candidate>,
    /// Indices into `candidates`, best match first.
    pub matches: Vec<usize>,
    /// Which match is highlighted, as a position in `matches`.
    pub selected: usize,
}

impl PartialEq for PickerState {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.input == other.input
            && self.candidates == other.candidates
            && self.matches == other.matches
            && self.selected == other.selected
    }
}

impl PickerState {
    /// A picker over `candidates`, with nothing typed.
    #[must_use]
    pub fn new(kind: PickerKind, candidates: Vec<Candidate>) -> Self {
        let matches = (0..candidates.len()).collect();
        Self {
            kind,
            input: TextInput::default(),
            candidates,
            matches,
            selected: 0,
        }
    }

    /// The candidate under the cursor.
    #[must_use]
    pub fn current(&self) -> Option<&Candidate> {
        self.matches
            .get(self.selected)
            .and_then(|index| self.candidates.get(*index))
    }

    /// Stop offering a label the store has discarded (BUG-27).
    ///
    /// Picked, it would become the list's filter on an id that names nothing.
    pub fn forget_label(&mut self, label: LabelId) {
        self.candidates
            .retain(|candidate| candidate.pick != Pick::Label(label));
        self.refilter();
    }

    fn refilter(&mut self) {
        self.matches = fuzzy_order(
            self.candidates
                .iter()
                .map(|candidate| candidate.title.as_str()),
            self.input.value(),
        );
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
    }
}

/// An incremental search.
///
/// Holds what the list was filtered by *before* the search opened, because the results
/// update as the user types: without it, `Esc` could only clear the filter, never restore
/// the one they started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchState {
    /// What has been typed.
    pub input: TextInput,
    /// The filter to restore if the search is abandoned.
    pub original: Option<String>,
}

impl SearchState {
    /// A search that starts from `original`, prefilled with it.
    #[must_use]
    pub fn new(original: Option<String>) -> Self {
        Self {
            input: TextInput::new(original.clone().unwrap_or_default()),
            original,
        }
    }
}

/// Help, rendered from the keymap table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HelpState {
    /// Which pane's bindings to include, alongside the global ones.
    pub context: Context,
    /// First visible line, for scrolling.
    pub offset: usize,
}

/// An open modal.
#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    /// The key reference.
    Help(HelpState),
    /// Searching the current list, incrementally.
    Search(SearchState),
    /// Typing a new task in quick-add syntax, with Tab completion and `?` help.
    Add(crate::assist::QuickAddInput),
    /// Choosing a project or a label.
    Picker(PickerState),
    /// Editing every field of one task.
    Edit(Box<EditState>),
    /// Choosing one task's priority.
    Priority(PriorityState),
    /// Typing one task's due date.
    Due(DueState),
    /// Ticking labels on and off one task.
    Labels(LabelsState),
    /// Reading one task's comments and adding to them.
    Comments(CommentsState),
    /// Renaming or recolouring one label.
    LabelEdit(LabelEditState),
    /// Asking whether to make the labels a task line named and the server has not got.
    ConfirmLabels(ConfirmLabelsState),
    /// Waiting for a configured quick-action key.
    QuickActions(QuickActionsState),
    /// The startup notice that the keys changed to match Vikunja's.
    KeysChanged(KeysChangedState),
}

/// What a modal decided about a key.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Handled; nothing else should see it.
    Consumed,
    /// Close me.
    Dismiss,
    /// Close me and do this.
    Submit(Submission),
    /// Do this, but stay open. What makes a search filter as it is typed.
    Update(Submission),
}

/// What a modal asks `update` to do when it closes.
#[derive(Debug, Clone, PartialEq)]
pub enum Submission {
    /// Filter the list by this text. Empty clears the search.
    Search(String),
    /// Do what the chosen candidate says.
    Picked(Pick),
    /// Create a task from this quick-add text.
    Add(String),
    /// Apply this filled-in edit form.
    Edited(Box<EditDraft>),
    /// Open the user's editor on the edit form's title and description. Always an
    /// [`Outcome::Update`]: what the editor saves goes back into the form.
    Compose {
        /// The title field.
        title: String,
        /// The description field.
        description: String,
    },
    /// Set `task`'s priority to `value`, 0 to 5.
    ///
    /// This and the three like it name the task the dialog was opened on, not whichever
    /// is selected when it closes: a reload under an open dialog can take that task away
    /// and move the cursor to another, and the answer belongs to the first.
    Priority {
        /// The task the field was opened on.
        task: TaskId,
        /// The priority chosen.
        value: i64,
    },
    /// Set `task`'s due date from this text. Empty clears it; untouched keeps the
    /// stored instant.
    Due {
        /// The task the field was opened on.
        task: TaskId,
        /// What was typed, against what was prefilled.
        due: Prefilled,
    },
    /// Add this comment to `task`. Always an [`Outcome::Update`]: the box stays open, so
    /// what was sent is seen in the thread.
    Comment {
        /// The task the box was opened on.
        task: TaskId,
        /// What was typed.
        text: String,
    },
    /// Make `chosen`, exactly these, `task`'s labels.
    Labels {
        /// The task the form was opened on.
        task: TaskId,
        /// Every label ticked.
        chosen: Vec<LabelId>,
    },
    /// Create a label with this title. Always an [`Outcome::Update`]: the form that
    /// asked stays open, because the user is part-way through deciding one task's
    /// labels and closing it would throw away every tick they had already made.
    CreateLabel(String),
    /// Open the label form over this label. Always an [`Outcome::Update`], from both
    /// surfaces that list labels: the list the user pressed the key in stays open
    /// underneath, because they are part-way through ticking labels or picking a filter
    /// and a rename is not a reason to throw that away.
    EditLabel(LabelId),
    /// Rename and recolour this label, in one request and one undo step.
    ///
    /// Both fields whether or not both were touched: a partial body clears what it omits,
    /// measured on dev 2026-08-29.
    EditedLabel {
        /// The label as the form opened over it, which becomes the mutation's `before`.
        ///
        /// Carried rather than looked up again, because `Label::merge_onto` decides "did
        /// the user change this field" by comparing `before` with `after` -- so `before`
        /// has to be *what the user started from*, not whatever the pool holds by the
        /// time they press Enter. `Msg::LabelsLoaded` fires on every pull, rename and
        /// rejection, and the open form is deliberately not refreshed from it, so the two
        /// genuinely differ: with a re-read `before`, a colour another box changed while
        /// this form was open reads as *this* user's edit and gets overwritten with a
        /// value they never typed, and an Enter over a rename that landed underneath
        /// queues a write that reverts it.
        before: Box<Label>,
        /// Its new title.
        title: String,
        /// Its new colour: six hex digits, or empty for "the interface picks one".
        hex_color: String,
    },
    /// Run the configured quick action at `index` on `task`.
    QuickAction {
        /// The task the menu was opened on.
        task: TaskId,
        /// Which configured action.
        index: usize,
    },
    /// Do not show the key-change notice again.
    DismissKeysNotice,
    /// Make these labels, and hold the submission that named them until the server has.
    ///
    /// Always an [`Outcome::Update`]: the box that asked stays open, because the
    /// interface never learns the provisional id any other way — `Store::queue` allocates
    /// it inside its own transaction — and the task the user is adding has to carry it.
    ///
    /// Plural where [`Self::CreateLabel`] is singular, and a separate variant rather than
    /// a list: that one is one keystroke in a form the user is still filling in, this one
    /// is every name a single task line asked for, made in one go so the answer is one
    /// question and not one per typo.
    CreateLabels(Vec<String>),
    /// Carry on without the labels that do not exist.
    ///
    /// Carries the held submission because [`Outcome::Submit`] pops the modal before
    /// `update` sees this, so by then there is nowhere left to read it from.
    WithoutLabels(Box<Pending>),
}

/// Which field of the edit form has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    /// The task's title.
    Title,
    /// Its description, which may be several lines.
    Description,
    /// 0 for none, 1 to 5.
    Priority,
    /// Anything the quick-add parser understands: `tomorrow`, `24/12/2026`, `friday`.
    Due,
    /// The same, for the day the task starts.
    Start,
    /// A project name, resolved the way `+project` is.
    Project,
    /// Comma-separated label names, resolved the way `*label` is. A name with a comma in
    /// it is written in double quotes; see [`join_label_names`].
    Labels,
}

impl EditField {
    /// Every field, in the order they are shown and tabbed through.
    pub const ALL: [Self; 7] = [
        Self::Title,
        Self::Description,
        Self::Priority,
        Self::Due,
        Self::Start,
        Self::Project,
        Self::Labels,
    ];

    /// What this field is called on screen.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Description => "Description",
            Self::Priority => "Priority",
            Self::Due => "Due",
            Self::Start => "Start",
            Self::Project => "Project",
            Self::Labels => "Labels",
        }
    }

    fn step(self, forward: bool) -> Self {
        let at = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        let count = Self::ALL.len();
        let next = if forward {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        };
        Self::ALL[next]
    }
}

/// The edit form, over one task.
#[derive(Debug, Clone, PartialEq)]
pub struct EditState {
    /// The task as it was.
    ///
    /// Kept whole rather than by id: it is what the mutation's `before` needs, what a
    /// rejection restores, and -- because assignees travel in the task body and an empty
    /// list clears them -- the only safe thing to build the write from.
    pub before: Box<Task>,
    /// The title field.
    pub title: TextInput,
    /// The description field, which takes Enter as a newline.
    pub description: TextInput,
    /// The first row of the description on screen.
    pub top: usize,
    /// The priority field.
    pub priority: TextInput,
    /// The due-date field.
    pub due: TextInput,
    /// The due date the form was opened with, as text; see [`Prefilled`].
    pub due_prefill: String,
    /// The start-date field.
    pub start: TextInput,
    /// The start date the form was opened with, as text; see [`Prefilled`].
    pub start_prefill: String,
    /// The project field.
    pub project: TextInput,
    /// The project name the form was opened with.
    ///
    /// Two projects can share a title -- dev carries two called "Inbox" -- so resolving
    /// this field by name can land on a different project than the one the task is in.
    /// Keeping what was shown lets `update` tell "untouched" from "retyped", and leave
    /// the id alone in the first case.
    pub project_was: String,
    /// The labels field.
    pub labels: TextInput,
    /// The labels field as the form was opened with it.
    ///
    /// Label titles are not unique either, so resolving an untouched field by name can
    /// answer with a different label of the same title and swap it in. Kept for the same
    /// reason as [`Self::project_was`]: an untouched field keeps the task's label ids.
    pub labels_was: String,
    /// Which field has the keyboard.
    pub focus: EditField,
}

impl EditState {
    /// A form filled in from `task`.
    ///
    /// `project_name` and the label names are passed in rather than looked up, because
    /// the modal cannot reach the model and a form that showed ids would be a form nobody
    /// could edit. `now` is the model's clock, for the zone the due date is shown in.
    #[must_use]
    pub fn new(task: &Task, project_name: &str, now: &ZonedTime) -> Self {
        let labels = join_label_names(task.labels.iter().map(|label| label.title.as_str()));
        let due = quickadd::due_text(task.due_date.get(), now);
        let start = quickadd::start_text(task.start_date.get(), now);
        Self {
            title: TextInput::new(task.title.clone()),
            description: TextInput::multiline(task.description.clone()),
            priority: TextInput::new(task.priority.to_string()),
            due: TextInput::new(due.clone()),
            due_prefill: due,
            start: TextInput::new(start.clone()),
            start_prefill: start,
            project: TextInput::new(project_name.to_string()),
            project_was: project_name.to_string(),
            labels: TextInput::new(labels.clone()),
            labels_was: labels,
            top: 0,
            focus: EditField::Title,
            before: Box::new(task.clone()),
        }
    }

    /// Forget a label the store has discarded (BUG-27), from both halves of the form.
    ///
    /// `before` is what the save computes its detaches against, so a dead label left there
    /// is a `DetachLabel` for it. The labels field is what it computes its attaches from,
    /// by name: while the reload is outstanding the pool still resolves the name to the
    /// dead id, and afterwards it would ask to create a label the server just refused. So
    /// the name goes too -- unless `title_still_known`, when another label carries the
    /// same title (titles are not unique) and the name is the user's choice of that one.
    pub fn forget_label(&mut self, label: &Label, title_still_known: bool) {
        self.before.drop_label(label.id);
        if title_still_known {
            return;
        }
        let names = split_label_names(self.labels.value());
        if names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(label.title.trim()))
        {
            let kept = names
                .iter()
                .map(String::as_str)
                .filter(|name| !name.eq_ignore_ascii_case(label.title.trim()));
            let untouched = self.labels.value() == self.labels_was;
            self.labels = TextInput::new(join_label_names(kept));
            // Still untouched by the user, so still the task's own ids -- which `before`,
            // above, no longer includes the dead one among.
            if untouched {
                self.labels_was = self.labels.value().to_string();
            }
        }
    }

    /// The field with the keyboard.
    pub fn current(&mut self) -> &mut TextInput {
        match self.focus {
            EditField::Title => &mut self.title,
            EditField::Description => &mut self.description,
            EditField::Priority => &mut self.priority,
            EditField::Due => &mut self.due,
            EditField::Start => &mut self.start,
            EditField::Project => &mut self.project,
            EditField::Labels => &mut self.labels,
        }
    }

    /// One field's text, for drawing.
    #[must_use]
    pub fn field(&self, which: EditField) -> &TextInput {
        match which {
            EditField::Title => &self.title,
            EditField::Description => &self.description,
            EditField::Priority => &self.priority,
            EditField::Due => &self.due,
            EditField::Start => &self.start,
            EditField::Project => &self.project,
            EditField::Labels => &self.labels,
        }
    }

    /// What the user typed, for `update` to resolve against the projects and labels it
    /// knows about. The modal deliberately resolves nothing itself.
    #[must_use]
    pub fn draft(&self) -> EditDraft {
        EditDraft {
            before: self.before.clone(),
            title: self.title.value().to_string(),
            description: self.description.value().to_string(),
            priority: self.priority.value().trim().to_string(),
            due: Prefilled::new(self.due.value(), &self.due_prefill),
            start: Prefilled::new(self.start.value(), &self.start_prefill),
            project: self.project.value().trim().to_string(),
            project_was: self.project_was.trim().to_string(),
            labels: self.labels.value().to_string(),
            labels_was: self.labels_was.clone(),
        }
    }
}

/// Write label titles as the edit form's Labels field shows them.
///
/// Comma-separated, and a title is not a word: `Q1, 2027` is one real label. So a title
/// holding a comma or a double quote is written in double quotes, with each quote inside it
/// doubled -- `"Q1, 2027"`, `"say ""hi"""` -- the way a CSV cell is. Every other title is
/// written as it is. [`split_label_names`] reads it back.
pub fn join_label_names<'a>(titles: impl IntoIterator<Item = &'a str>) -> String {
    titles
        .into_iter()
        .map(|title| {
            if title.contains([',', '"']) {
                format!("\"{}\"", title.replace('"', "\"\""))
            } else {
                title.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Read the edit form's Labels field back into titles: the inverse of
/// [`join_label_names`].
///
/// Commas separate, except inside double quotes, where `""` is one quote. Each name is
/// trimmed and an empty one dropped, so a trailing comma is not a label called "". A quote
/// left open runs to the end of the field rather than failing: the field is typed by hand,
/// and the user can see what they wrote.
#[must_use]
pub fn split_label_names(field: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut quoted = false;
    let mut chars = field.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                name.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => names.push(std::mem::take(&mut name)),
            _ => name.push(c),
        }
    }
    names.push(name);
    names
        .into_iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

/// A field's text beside the text it was prefilled with.
///
/// A stored date shows as a day and parses back as an instant, so re-reading a field
/// nobody touched is not the identity: it reset any time of day to 23:59 and, from a
/// prefill in the wrong zone, moved the date a day on every save (BUG-30). `update` asks
/// [`Self::is_untouched`] first and leaves the stored value alone when it is.
///
/// The project field does not use this. Its "untouched" folds case, because retyping
/// `inbox` must not re-resolve a name two projects can share; a date has no such rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefilled {
    /// What the field holds now.
    pub typed: String,
    /// What it was opened with.
    pub prefill: String,
}

impl Prefilled {
    /// `typed`, opened as `prefill`.
    #[must_use]
    pub fn new(typed: &str, prefill: &str) -> Self {
        Self {
            typed: typed.to_string(),
            prefill: prefill.to_string(),
        }
    }

    /// Whether the field still says what it was opened with, ignoring surrounding space.
    #[must_use]
    pub fn is_untouched(&self) -> bool {
        self.text() == self.prefill.trim()
    }

    /// What the field holds, trimmed.
    #[must_use]
    pub fn text(&self) -> &str {
        self.typed.trim()
    }
}

/// A filled-in edit form, before any of it has been understood.
///
/// Every field is still the text the user typed. Resolving a project name, a label list
/// or a date needs the model, and `update` is where the model lives -- so the modal hands
/// over strings and `update` decides what they mean, the same way the quick-add prompt
/// does.
#[derive(Debug, Clone, PartialEq)]
pub struct EditDraft {
    /// The task as it was, for the mutation's `before`.
    pub before: Box<Task>,
    /// The new title.
    pub title: String,
    /// The new description.
    pub description: String,
    /// Priority, as typed.
    pub priority: String,
    /// The due date, as typed and as prefilled.
    pub due: Prefilled,
    /// The start date, as typed and as prefilled.
    pub start: Prefilled,
    /// The project name, as typed.
    pub project: String,
    /// The project name the form was opened with, to tell an untouched field from a
    /// retyped one when two projects share a name.
    pub project_was: String,
    /// The label names, comma-separated and quoted where a name has a comma, as typed.
    pub labels: String,
    /// The label names the form was opened with, to tell an untouched field from an
    /// edited one when two labels share a title.
    pub labels_was: String,
}

impl ModalView for EditState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            // Saving is its own chord because Enter belongs to the description, and a
            // form that saved on Enter could not hold a second line.
            KeyCode::Char('s') if key.mods.contains(KeyModifiers::CONTROL) => {
                Outcome::Submit(Submission::Edited(Box::new(self.draft())))
            }
            KeyCode::Char('e') if key.mods.contains(KeyModifiers::CONTROL) => {
                Outcome::Update(Submission::Compose {
                    title: self.title.value().to_string(),
                    description: self.description.value().to_string(),
                })
            }
            KeyCode::Tab => {
                self.focus = self.focus.step(true);
                Outcome::Consumed
            }
            KeyCode::BackTab => {
                self.focus = self.focus.step(false);
                Outcome::Consumed
            }
            // Enter moves on, except in the one field that is genuinely several lines.
            KeyCode::Enter if !self.current().is_multiline() => {
                self.focus = self.focus.step(true);
                Outcome::Consumed
            }
            // The same hard limit the `p` key has. The form used to take any text here
            // and report "not a priority between 0 and 5" on save, which is a slower and
            // less honest way of saying the field cannot hold it.
            KeyCode::Char(c)
                if self.focus == EditField::Priority
                    && !key.mods.contains(KeyModifiers::CONTROL) =>
            {
                let mut candidate = self.priority.value().to_string();
                candidate.push(c);
                if is_priority_text(&candidate) {
                    self.priority.press(key);
                }
                Outcome::Consumed
            }
            _ => {
                self.current().press(key);
                Outcome::Consumed
            }
        }
    }

    fn title(&self) -> String {
        "Edit task".to_string()
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("Ctrl-S", "save"),
            ("Esc", "cancel"),
            ("Tab", "next"),
            ("Ctrl-E", "editor"),
            ("Shift-arrows", "resize"),
        ]
    }
}

/// The highest priority Vikunja has.
pub const MAX_PRIORITY: i64 = 5;

/// Six hex digits, which is the only colour Vikunja stores.
///
/// Asked through [`crate::theme::parse_hex`] rather than re-spelled here, so the form's
/// idea of a colour and the renderer's cannot come apart -- a colour the form accepted
/// and the chip then drew in the accent fallback would be a lie told in two places.
fn is_hex(text: &str) -> bool {
    crate::theme::parse_hex(text).is_some()
}

/// Whether a priority field may hold `text` — empty, `0`–`5`, or `00`–`05`.
///
/// The field is checked *before* the keystroke lands rather than after, so an invalid
/// priority is never something the form can be holding. That is the difference between a
/// hard limit and an error message: `0005` cannot be typed at all, instead of being typed
/// and then rejected on save.
#[must_use]
pub fn is_priority_text(text: &str) -> bool {
    match text.as_bytes() {
        [] => true,
        [only] => only.is_ascii_digit() && i64::from(only - b'0') <= MAX_PRIORITY,
        // A leading zero is the only two-character form: `05` is five, `55` is nothing.
        [b'0', second] => second.is_ascii_digit() && i64::from(second - b'0') <= MAX_PRIORITY,
        _ => false,
    }
}

/// One task's priority, 0 to 5.
///
/// A field of its own rather than the fuzzy picker every other list uses, because a
/// priority is a number in a fixed range and fuzzy-matching a number is nonsense: `0005`
/// typed into the picker matched no candidate at all, so Enter did nothing and the key
/// read as broken. Here the keystroke is refused instead — only a digit, and only one
/// that leaves a valid priority behind, ever reaches the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriorityState {
    /// The task this field was opened on, which is the one Enter changes.
    pub task: TaskId,
    /// What has been typed. Always empty or a valid priority; never anything else.
    pub typed: String,
    /// The row under the cursor, which is what Enter applies.
    pub selected: i64,
    /// What the task holds now, marked on its row.
    pub current: i64,
}

impl PriorityState {
    /// A field over `task`, whose priority is `current`.
    #[must_use]
    pub fn new(task: TaskId, current: i64) -> Self {
        Self {
            task,
            typed: String::new(),
            selected: current.clamp(0, MAX_PRIORITY),
            current,
        }
    }

    /// Take a digit, if it leaves the field valid. Returns whether it was taken.
    fn digit(&mut self, c: char) -> bool {
        let mut candidate = self.typed.clone();
        candidate.push(c);
        if !c.is_ascii_digit() || !is_priority_text(&candidate) {
            return false;
        }
        // Safe by construction: `is_priority_text` accepted it, so it is one or two
        // digits naming 0 to 5.
        self.selected = i64::from(c as u8 - b'0');
        self.typed = candidate;
        true
    }

    /// Move the highlight, rewriting the field to match so the two cannot disagree.
    fn step(&mut self, delta: i64) {
        self.selected = (self.selected + delta).rem_euclid(MAX_PRIORITY + 1);
        self.typed = self.selected.to_string();
    }
}

impl ModalView for PriorityState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            KeyCode::Enter => Outcome::Submit(Submission::Priority {
                task: self.task,
                value: self.selected,
            }),
            KeyCode::Down | KeyCode::Tab => {
                self.step(1);
                Outcome::Consumed
            }
            KeyCode::Up | KeyCode::BackTab => {
                self.step(-1);
                Outcome::Consumed
            }
            KeyCode::Backspace => {
                // A whole grapheme, like every other field. Only digits reach this one
                // today, but `pop` takes one `char` and would split anything else.
                if let Some((at, _)) = self.typed.grapheme_indices(true).next_back() {
                    self.typed.truncate(at);
                }
                if self.typed.is_empty() {
                    // Emptying the field puts the highlight back where it started, so
                    // Enter after a full rub-out changes nothing rather than setting 0.
                    self.selected = self.current.clamp(0, MAX_PRIORITY);
                }
                Outcome::Consumed
            }
            KeyCode::Char('u') if key.mods.contains(KeyModifiers::CONTROL) => {
                self.typed.clear();
                self.selected = self.current.clamp(0, MAX_PRIORITY);
                Outcome::Consumed
            }
            // Every other key, printable or not, is refused outright. That is what the
            // hard limit means: there is no keystroke that puts a `9` or a `p` in here.
            KeyCode::Char(c) => {
                self.digit(c);
                Outcome::Consumed
            }
            _ => Outcome::Consumed,
        }
    }

    fn title(&self) -> String {
        "Set priority".to_string()
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("0-5", "choose"), ("Enter", "set"), ("Esc", "cancel")]
    }
}

/// One task's due date, being typed.
///
/// A field rather than a picker because a date is not a list: the quick-add parser takes
/// `tomorrow`, `next friday` and `24/12/2026`, and no menu of presets covers what someone
/// will actually want. The status line shows what the parser made of it as it is typed,
/// so the guess is visible before Enter commits to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueState {
    /// The task this field was opened on, which is the one Enter changes.
    pub task: TaskId,
    /// What has been typed. Prefilled with the date the task already has.
    pub input: TextInput,
    /// What the field was prefilled with; see [`Prefilled`].
    pub prefill: String,
}

impl DueState {
    /// A field prefilled with `current`, which is empty when the task has no due date.
    #[must_use]
    pub fn new(task: TaskId, current: &str) -> Self {
        Self {
            task,
            input: TextInput::new(current),
            prefill: current.to_string(),
        }
    }
}

impl ModalView for DueState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            // Deliberately submits an empty field rather than treating it as a cancel:
            // clearing a due date is a thing people want, and Esc is already the way to
            // back out without changing anything.
            KeyCode::Enter => Outcome::Submit(Submission::Due {
                task: self.task,
                due: Prefilled::new(self.input.value(), &self.prefill),
            }),
            _ => {
                self.input.press(key);
                Outcome::Consumed
            }
        }
    }

    fn title(&self) -> String {
        "Due date".to_string()
    }
}

/// One task's comments, with a line to type another into.
///
/// Holds no comments itself: the thread is drawn from the task, so one that arrives with a
/// sync appears in the open box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsState {
    /// The task this box was opened on.
    pub task: TaskId,
    /// What has been typed.
    pub input: TextInput,
    /// How many lines the thread is scrolled up from its newest.
    pub up: u16,
    title: String,
}

impl CommentsState {
    /// The box for one task, showing its newest comment, with `typed` on the line.
    #[must_use]
    pub fn new(task: &Task, typed: &str) -> Self {
        Self {
            task: task.id,
            input: TextInput::new(typed),
            up: 0,
            title: crate::rows::truncate(&task.title, 50),
        }
    }
}

impl ModalView for CommentsState {
    fn handle(&mut self, key: Key) -> Outcome {
        /// Lines moved by PgUp and PgDn.
        const PAGE: u16 = 10;
        match key.code {
            KeyCode::Esc => return Outcome::Dismiss,
            KeyCode::Enter => {
                let text = self.input.value().trim().to_string();
                // `update` empties the line once the comment is taken.
                if !text.is_empty() {
                    return Outcome::Update(Submission::Comment {
                        task: self.task,
                        text,
                    });
                }
            }
            // `update` holds these to what there is to scroll.
            KeyCode::Up => self.up = self.up.saturating_add(1),
            KeyCode::Down => self.up = self.up.saturating_sub(1),
            KeyCode::PageUp => self.up = self.up.saturating_add(PAGE),
            KeyCode::PageDown => self.up = self.up.saturating_sub(PAGE),
            _ => {
                self.input.press(key);
            }
        }
        Outcome::Consumed
    }

    fn title(&self) -> String {
        format!("Comments — {}", self.title)
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("Enter", "send"), ("↑↓", "scroll"), ("Esc", "close")]
    }
}

/// Labels being ticked on and off one task.
///
/// Multi-select, so Enter cannot mean "choose this one" the way it does in a picker: it
/// means "these are the labels now". `chosen` is the whole answer rather than a list of
/// changes, because `update` is what knows the task's labels and can work out the attach
/// and detach sets against them -- the same split the edit form already makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelsState {
    /// The task this form was opened on, which is the one Enter changes.
    pub task: TaskId,
    /// The filter typed so far.
    pub input: TextInput,
    /// Every label that exists, unfiltered.
    pub labels: Vec<Label>,
    /// The ids ticked right now, starting from the ones the task holds.
    pub chosen: Vec<LabelId>,
    /// Indices into `labels`, best match first.
    pub matches: Vec<usize>,
    /// Which match is highlighted, as a position in `matches`.
    pub selected: usize,
    /// Titles this form has asked to create and has not yet seen come back.
    ///
    /// The interface never learns the provisional id a create was given —
    /// `Store::queue` allocates it inside its own transaction — so between the
    /// keystroke and the reload the form has no way to recognise its own label. This
    /// is that gap, written down: it is what [`Self::absorb_created`] matches against,
    /// and what stops [`Self::creatable`] offering the same title twice.
    pub awaiting: Vec<String>,
}

impl LabelsState {
    /// A form for `task` over `labels`, with the task's own `held` already ticked.
    #[must_use]
    pub fn new(task: TaskId, labels: Vec<Label>, held: Vec<LabelId>) -> Self {
        let matches = (0..labels.len()).collect();
        Self {
            task,
            input: TextInput::default(),
            labels,
            chosen: held,
            matches,
            selected: 0,
            awaiting: Vec::new(),
        }
    }

    /// The title this form would create, if the user asked.
    ///
    /// `None` when the box is empty, when a label of that name already exists, or when
    /// this form has already asked for it and is waiting for the reload. Offering a
    /// duplicate is offering to make the pool worse: Vikunja will hold two labels with
    /// one title without complaint, and the pool is global to every project, so the
    /// mistake is everyone's and nobody's to clean up.
    ///
    /// The offer does *not* depend on the filter matching nothing. The filter is fuzzy,
    /// so `next` matches an existing `next steps` — a user who wants a plain `next` is
    /// looking at a non-empty list and still wants the key to work.
    ///
    /// Both comparisons fold **ASCII only**, matching `resolve_labels` and
    /// `Client::labels_named`, so `Über` and `über` read as different titles and each can
    /// be created beside the other. Deliberately in step with the rest of the codebase
    /// rather than right in isolation: an interface that disagreed with the retry path
    /// about what a duplicate is would be worse than one that folds narrowly everywhere.
    #[must_use]
    pub fn creatable(&self) -> Option<&str> {
        let typed = self.input.value().trim();
        if typed.is_empty() {
            return None;
        }
        if self
            .labels
            .iter()
            .any(|label| label.title.eq_ignore_ascii_case(typed))
        {
            return None;
        }
        if self
            .awaiting
            .iter()
            .any(|title| title.eq_ignore_ascii_case(typed))
        {
            return None;
        }
        Some(typed)
    }

    /// Take a fresh label snapshot, adopting and ticking what this form asked to create.
    ///
    /// The form holds its own clone of the label list, and has to: it also shows labels
    /// the task carries that `model.data.labels` has not caught up with. So a reload
    /// does not reach it, and this is how it hears about the label it asked for.
    ///
    /// Deliberately narrow on both counts. Only a title in `awaiting` is taken, because
    /// a background sync reloads labels too and a form that absorbed everything would
    /// reshuffle itself under a user mid-keystroke. And only those are *ticked*, because
    /// ticking is an edit to this task: a label somebody created on another box has no
    /// business landing on it.
    ///
    /// Matched by title rather than by id because the id is precisely what the interface
    /// does not know — `Store::queue` allocates the provisional one inside its own
    /// transaction. Titles are not unique on the server, so what actually holds is
    /// weaker than "one label": this takes the *first* label carrying the title whose id
    /// the form has not got. If a pull lands a same-title label from another box between
    /// the keystroke and the naming reload, that box's id can win and the local
    /// provisional is then never shown here. Same accepted class as two boxes creating
    /// one name at once, which nothing without a server-side unique constraint can fix —
    /// and the wrong id is still a real label with the right title, which the next pull
    /// shows in the list either way.
    ///
    /// Case-insensitive, and **ASCII-only** folding, matching `resolve_labels` and
    /// `Client::labels_named`: `Über` does not match `über`. The whole codebase folds
    /// this way, and moving one site would make the interface disagree with itself about
    /// what counts as a duplicate. All three would have to move together.
    pub fn absorb_created(&mut self, known: &[Label]) {
        if self.awaiting.is_empty() {
            return;
        }
        for label in known {
            if self.labels.iter().any(|held| held.id == label.id) {
                continue;
            }
            let Some(at) = self
                .awaiting
                .iter()
                .position(|title| title.eq_ignore_ascii_case(&label.title))
            else {
                continue;
            };
            self.awaiting.remove(at);
            self.labels.push(label.clone());
            if !self.chosen.contains(&label.id) {
                self.chosen.push(label.id);
            }
        }
        self.refilter();
    }

    /// Take the pool's copy of every label this form already holds.
    ///
    /// The counterpart to [`Self::absorb_created`], and deliberately the opposite shape:
    /// that one *adds* what this form asked for and ticks it, this one only rewrites
    /// labels already on the list and ticks nothing. A label can be renamed from this
    /// form now, and the optimistic new title is written straight into these clones --
    /// so when the store rolls that write back, or another box renames the same label,
    /// the reload has to be able to write it back out again. Without this the pool says
    /// `urgent` while the row the user is looking at says `critical`: the rename they
    /// were just told had failed.
    ///
    /// The order is left alone on purpose. `matches` is fuzzy-ranked by title, so
    /// re-sorting here would reshuffle the list under someone mid-keystroke; the next
    /// key they press refilters against the new titles.
    pub fn refresh(&mut self, known: &[Label]) {
        for held in &mut self.labels {
            if let Some(fresh) = known.iter().find(|label| label.id == held.id) {
                held.clone_from(fresh);
            }
        }
    }

    /// Drop a label the store has taken back, ticked or not.
    ///
    /// The third shape, and the one neither of the two above can be: a rejected
    /// `CreateLabel` is rolled back in the store, and this form is holding the
    /// provisional it ticked the moment it asked for it. [`Self::refresh`] removes
    /// nothing, and widening it to drop whatever the pool does not name would be reading
    /// absence as deletion -- which is also what an early reload says about a label that
    /// is merely still being written. So the removal is driven by the rejection instead,
    /// which names the id and is final.
    ///
    /// Left on the list it is worse than clutter: it is still ticked, so the user's next
    /// Enter queues an `AttachLabel` for an id no server has ever issued, which the
    /// server refuses in turn -- and a refused attach takes the rest of that task's queue
    /// with it.
    pub fn forget(&mut self, label: LabelId) {
        self.labels.retain(|held| held.id != label);
        self.chosen.retain(|held| *held != label);
        self.refilter();
    }

    /// The label under the cursor.
    #[must_use]
    pub fn current(&self) -> Option<&Label> {
        self.matches
            .get(self.selected)
            .and_then(|index| self.labels.get(*index))
    }

    /// Whether `label` is ticked.
    #[must_use]
    pub fn is_chosen(&self, label: LabelId) -> bool {
        self.chosen.contains(&label)
    }

    /// Tick the highlighted label, or untick it.
    fn toggle(&mut self) {
        let Some(id) = self.current().map(|label| label.id) else {
            return;
        };
        match self.chosen.iter().position(|held| *held == id) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(id),
        }
    }

    fn refilter(&mut self) {
        self.matches = fuzzy_order(
            self.labels.iter().map(|label| label.title.as_str()),
            self.input.value(),
        );
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
    }
}

impl ModalView for LabelsState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            KeyCode::Enter => Outcome::Submit(Submission::Labels {
                task: self.task,
                chosen: self.chosen.clone(),
            }),
            // Space toggles rather than typing a space. A label whose title has one in it
            // is still reachable: the filter is fuzzy, so `inprog` finds `in progress`.
            KeyCode::Char(' ') => {
                self.toggle();
                Outcome::Consumed
            }
            // Ctrl-N creates, and Enter above still means "apply the ticks I made". A
            // fast typist filtering to a name that does not exist must not be able to
            // add to a global label pool by reflex, so the two never share a key.
            //
            // Handled here rather than in `KEYMAP`, like Space and Enter above: the
            // modal stack takes every key before the table is consulted, so a row there
            // would be a row the user could not reach. What advertises it is the offer
            // the form draws when — and only when — `creatable` is `Some`.
            KeyCode::Char('n') if key.mods.contains(KeyModifiers::CONTROL) => {
                match self.creatable() {
                    Some(title) => {
                        let title = title.to_string();
                        self.awaiting.push(title.clone());
                        Outcome::Update(Submission::CreateLabel(title))
                    }
                    // Nothing typed, or a label of that name already exists. Consumed
                    // rather than passed to the field, which would ignore it anyway.
                    None => Outcome::Consumed,
                }
            }
            // Ctrl-E edits the highlighted label, the same key the `g l` picker uses --
            // a label edited from here and one edited from there must be the same
            // operation, not two that can drift apart.
            //
            // Handled here rather than in `KEYMAP` for the same reason Ctrl-N is: the
            // modal stack takes every key before the table is consulted, so a row there
            // would be a row nobody could reach. The footer is what advertises it.
            KeyCode::Char('e') if key.mods.contains(KeyModifiers::CONTROL) => {
                match self.current() {
                    Some(label) => Outcome::Update(Submission::EditLabel(label.id)),
                    // Nothing matched the filter, so there is nothing to rename.
                    None => Outcome::Consumed,
                }
            }
            KeyCode::Down | KeyCode::Tab => {
                if !self.matches.is_empty() {
                    self.selected = (self.selected + 1) % self.matches.len();
                }
                Outcome::Consumed
            }
            KeyCode::Up | KeyCode::BackTab => {
                if !self.matches.is_empty() {
                    self.selected = self
                        .selected
                        .checked_sub(1)
                        .unwrap_or(self.matches.len() - 1);
                }
                Outcome::Consumed
            }
            _ => {
                if self.input.press(key) {
                    self.refilter();
                }
                Outcome::Consumed
            }
        }
    }

    fn title(&self) -> String {
        "Labels".to_string()
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("Space", "toggle"), ("Enter", "apply"), ("Esc", "cancel")]
    }
}

/// Which field of the label form has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelField {
    /// The label's text.
    Title,
    /// Its six hex digits, without a leading `#`.
    Colour,
}

impl LabelField {
    /// What this field is called on screen.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Colour => "Color",
        }
    }

    /// The other one. Two fields, so `Tab` and `S-Tab` are the same move.
    #[must_use]
    const fn other(self) -> Self {
        match self {
            Self::Title => Self::Colour,
            Self::Colour => Self::Title,
        }
    }
}

/// Editing one label's title and colour.
///
/// Both at once because they are one `POST /labels/{id}`, one undo step and one row in
/// the queue -- and because a partial body clears what it omits (measured on dev
/// 2026-08-29: a body carrying only `title` cleared `hex_color` to `""`), so the write
/// carries both whether or not the user touched both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelEditState {
    /// The label as it was when the form opened, which becomes the mutation's `before`.
    ///
    /// Kept whole rather than by id for the same reason [`EditState`] keeps its task: it
    /// is the `before` half of a three-way merge, and a `before` assembled later from
    /// whatever the pool holds by then is not what the user started from.
    pub label: Label,
    /// The title being typed.
    pub title: TextInput,
    /// The colour being typed.
    pub hex: TextInput,
    /// Which field has the keyboard.
    pub field: LabelField,
    /// Why the last submission was refused, if it was.
    pub error: Option<String>,
}

impl LabelEditState {
    /// A form over `label`, with both fields filled in from it.
    #[must_use]
    pub fn new(label: Label) -> Self {
        Self {
            title: TextInput::new(label.title.clone()),
            hex: TextInput::new(label.hex_color.clone()),
            label,
            field: LabelField::Title,
            error: None,
        }
    }

    /// The colour as it would go on the wire: a name resolved, or trimmed and without the
    /// leading `#`.
    ///
    /// Vikunja stores six bare hex digits, but `#4287f5` is what a colour picker puts on
    /// the clipboard and [`crate::theme::parse_hex`] already tolerates it -- so the form
    /// takes the hash and drops it rather than refusing a paste for a character the rest
    /// of the codebase ignores.
    ///
    /// A name is resolved *here*, at the one point the field's text becomes a value, so
    /// there is exactly one of them. Everything else in this form asks this question and
    /// gets hex back: the validity check, the live chip beside the field, and the
    /// submission. Resolving it in the submission instead would have left the chip
    /// showing the accent fallback while the user typed a colour that was going to work,
    /// and the validity check calling `blue` a refusal.
    ///
    /// Hex still wins where the two could disagree, which they cannot today -- no colour
    /// name is six hex digits -- but `beaded` and `decade` are the shape of word that
    /// could join the list one day, and they are already valid colours.
    #[must_use]
    pub fn colour(&self) -> &str {
        let typed = self.hex.value().trim();
        let bare = typed.trim_start_matches('#');
        if is_hex(bare) {
            return bare;
        }
        crate::theme::named_colour(typed).unwrap_or(bare)
    }

    /// The title as it would go on the wire.
    #[must_use]
    pub fn typed_title(&self) -> &str {
        self.title.value().trim()
    }

    /// Whether the colour is something Vikunja will take: six hex digits, or empty for
    /// "the interface picks one".
    ///
    /// Asked of [`Self::colour`] and not of the field, so a name that resolved is valid
    /// by the same rule as the hex it resolved to, and an unknown word fails as the word
    /// it is.
    #[must_use]
    pub fn colour_is_valid(&self) -> bool {
        let hex = self.colour();
        hex.is_empty() || is_hex(hex)
    }

    /// Why this form cannot be sent as it stands, if it cannot.
    ///
    /// Refused *here* rather than queued and rejected minutes later, because a server
    /// rejection rolls the whole mutation back -- taking the rename with it, along with
    /// whatever else the user had done in between.
    #[must_use]
    fn refusal(&self) -> Option<String> {
        if self.typed_title().is_empty() {
            // Not measured against the server, and deliberately not left to it: a label
            // with no title is one nobody can find again in any of the three lists that
            // name it, and the only way back would be the id the interface never shows.
            return Some("A label needs a title".to_string());
        }
        if !self.colour_is_valid() {
            return Some("A colour is a name like blue, six hex digits, or empty".to_string());
        }
        None
    }

    /// The field with the keyboard.
    fn current(&mut self) -> &mut TextInput {
        match self.field {
            LabelField::Title => &mut self.title,
            LabelField::Colour => &mut self.hex,
        }
    }

    /// One field's text, for drawing.
    #[must_use]
    pub const fn field(&self, which: LabelField) -> &TextInput {
        match which {
            LabelField::Title => &self.title,
            LabelField::Colour => &self.hex,
        }
    }
}

impl ModalView for LabelEditState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            // Enter saves, unlike the task form, because neither field is multi-line and
            // there is nothing else for it to mean.
            KeyCode::Enter => match self.refusal() {
                Some(why) => {
                    self.error = Some(why);
                    Outcome::Consumed
                }
                None => Outcome::Submit(Submission::EditedLabel {
                    before: Box::new(self.label.clone()),
                    title: self.typed_title().to_string(),
                    hex_color: self.colour().to_string(),
                }),
            },
            KeyCode::Tab | KeyCode::BackTab => {
                self.field = self.field.other();
                Outcome::Consumed
            }
            _ => {
                let typed = self.current().press(key);
                // Re-derived rather than cleared, because the two are not the same thing:
                // the message is about a *field*, and typing in the other one does not
                // fix it. Clearing on any keystroke made a bad colour's message vanish as
                // soon as the user tabbed back to the title and typed, leaving the hint
                // row saying only the generic rule until the next Enter reported the same
                // refusal again. Asked only while one stands, so a half-typed colour is
                // never nagged about before Enter.
                if typed && self.error.is_some() {
                    self.error = self.refusal();
                }
                Outcome::Consumed
            }
        }
    }

    fn title(&self) -> String {
        "Edit label".to_string()
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("Tab", "next"), ("Enter", "save"), ("Esc", "cancel")]
    }
}

/// A submission held open while the user answers a question about labels.
///
/// The text and the draft rather than the mutations they become, because the answer is
/// resumed by running the *same* function again — `add_task` for one, `apply_edit` for
/// the other — with the labels now in the pool. Two paths that built the write twice, one
/// asking and one not, would be two chances to write them differently: exactly the shape
/// this codebase avoids by making `+Legal` in quick-add and `Legal` in the edit form
/// resolve through one helper.
#[derive(Debug, Clone, PartialEq)]
pub enum Pending {
    /// Quick-add text, exactly as it was typed.
    Add(String),
    /// A filled-in edit form.
    Edit(Box<EditDraft>),
}

/// How far the question has got.
///
/// An enum and not a `created: bool` beside a `Vec<String>`, for the reason rule 2 gives:
/// "answered yes, waiting for nothing" and "not answered at all" would otherwise be the
/// same two field values, and only one of them may resume the submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// Nobody has answered yet.
    Asking,
    /// The user said yes. These titles have been queued and have not come back.
    ///
    /// Empty means every one of them has, which is when the held submission runs.
    Creating(Vec<String>),
}

/// Waiting for an answer about labels a submission asked for and the server has not got.
///
/// Everywhere else in the interface the user is looking at a list of labels and asking
/// for a new one. Here they typed a *task*, and Vikunja's label pool is global across
/// every project — so a typo in a task line becomes a permanent entry that pollutes
/// completion everywhere, forever, with nothing in the response to tell it from a label
/// somebody meant. The web UI creates it silently; this asks first, which is the whole
/// point of the modal.
///
/// It holds the submission because the answer has to resume *that* submission and not a
/// re-typed approximation of it, and because the interface has nowhere else to keep it:
/// a field on the model would be the `show_x_modal` shape rule 2 exists to refuse.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmLabelsState {
    /// The names that do not exist yet, in the order they were typed.
    pub unknown: Vec<String>,
    /// The submission the answer resumes.
    pub pending: Pending,
    /// How far the question has got.
    pub waiting: Waiting,
}

impl ConfirmLabelsState {
    /// A question about `unknown`, holding `pending` until it is answered.
    #[must_use]
    pub const fn new(unknown: Vec<String>, pending: Pending) -> Self {
        Self {
            unknown,
            pending,
            waiting: Waiting::Asking,
        }
    }

    /// Whether every label this is waiting for has come back.
    ///
    /// False while the question is still being asked, which is the distinction
    /// [`Waiting`] exists to make: an unanswered question has nothing outstanding either.
    #[must_use]
    pub fn ready(&self) -> bool {
        matches!(&self.waiting, Waiting::Creating(titles) if titles.is_empty())
    }

    /// Take a fresh label snapshot, striking off the titles that have arrived.
    ///
    /// By title, because the id is precisely what the interface never learns —
    /// `Store::queue` allocates the provisional one inside its own transaction — and by
    /// the same **ASCII-only** fold as `resolve_labels`, `LabelsState::absorb_created`
    /// and `Client::labels_named`. All four would have to move together; an interface
    /// that disagreed with the retry path about what counts as the same title would be
    /// worse than one that folds narrowly everywhere.
    ///
    /// A same-title label another box created can satisfy the wait instead of this box's
    /// own. That is the accepted class: the resumed submission then names *a* real label
    /// with the right title, which is what the user asked for, and nothing without a
    /// server-side unique constraint can do better.
    pub fn absorb_created(&mut self, known: &[Label]) {
        let Waiting::Creating(titles) = &mut self.waiting else {
            return;
        };
        titles.retain(|title| {
            !known
                .iter()
                .any(|label| label.title.eq_ignore_ascii_case(title))
        });
    }

    /// Stop waiting for labels that are never coming.
    ///
    /// A rejected create is final — `sync::is_permanent` has already rolled it back — so
    /// a title left outstanding holds the user's task on screen for the life of the
    /// session with no key that would release it. The submission runs without the label
    /// instead, and says so.
    pub fn give_up(&mut self) {
        if let Waiting::Creating(titles) = &mut self.waiting {
            titles.clear();
        }
    }

    /// What the box says it is doing, under the names.
    #[must_use]
    pub fn note(&self) -> &'static str {
        match self.waiting {
            Waiting::Asking => "Labels are shared by every project; typos are forever.",
            Waiting::Creating(_) => "Creating…",
        }
    }
}

impl ModalView for ConfirmLabelsState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            // `y` alone creates, and deliberately not Enter. Enter is the key that
            // *submitted* the quick-add a frame ago, so this box appears directly under
            // a finger that is already on it -- and a second press creating a label in a
            // pool shared by every project is precisely the reflex this whole feature
            // exists to interrupt. It is the same rule the `l` form's `C-n` follows, for
            // the same reason: adding to the global pool never shares a key with
            // anything a fast typist presses without looking.
            KeyCode::Char('y' | 'Y') => match &self.waiting {
                // A label title is not unique, so a second yes would be a second label
                // and nothing in either response could tell them apart afterwards.
                Waiting::Creating(_) => Outcome::Consumed,
                Waiting::Asking => {
                    self.waiting = Waiting::Creating(self.unknown.clone());
                    // An `Update`, not a `Submit`: the box stays up until the reload
                    // names the labels, because the interface never learns the
                    // provisional id any other way and the task has to carry it.
                    Outcome::Update(Submission::CreateLabels(self.unknown.clone()))
                }
            },
            // `n`, Esc and Enter all answer the safe way, which is the answer a key
            // pressed without reading gets. Esc is the odd one: everywhere else it means
            // "back out, changing nothing", and here backing out would throw away the
            // task the user typed -- the prompt that held the text has already closed, so
            // there is nothing to go back *to*. Every key that closes this box therefore
            // keeps their work; only the label is in question.
            //
            // Answerable at any point, including while a create is in flight. That
            // create is already queued and is not recalled -- the label gets made, and
            // the task simply does not carry it -- which is deliberately the *only*
            // outcome available: this is the key that guarantees the box can always be
            // closed, and a version of it that could hang waiting for a server would not
            // be that.
            KeyCode::Char('n' | 'N') | KeyCode::Esc | KeyCode::Enter => {
                Outcome::Submit(Submission::WithoutLabels(Box::new(self.pending.clone())))
            }
            // Every other key is refused rather than passed anywhere. There is no field
            // here to type into, and no third answer to give.
            _ => Outcome::Consumed,
        }
    }

    fn title(&self) -> String {
        let (noun, them) = if self.unknown.len() == 1 {
            ("No such label", "it")
        } else {
            ("No such labels", "them")
        };
        format!("{noun}  —  y creates, n leaves {them} off")
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("y", "create"), ("n", "leave off"), ("Esc", "cancel")]
    }
}

/// The configured quick actions, waiting for one of their keys.
///
/// Holds `(key, description)` pairs rather than the config type, so the modal cannot
/// resolve a project name or a priority itself -- it reports which row was pressed and
/// `update` decides what that row means, the same way every other modal here works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickActionsState {
    /// The task this menu was opened on, which is the one an action changes.
    pub task: TaskId,
    /// One row per configured action: the key that triggers it, and what it does.
    pub rows: Vec<(char, String)>,
}

impl QuickActionsState {
    /// A menu over `rows`, for `task`.
    #[must_use]
    pub fn new(task: TaskId, rows: Vec<(char, String)>) -> Self {
        Self { task, rows }
    }
}

impl ModalView for QuickActionsState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            // Space cancels as well as Esc, so the key that opened this closes it -- which
            // is what a second press of a mode key should do.
            KeyCode::Esc | KeyCode::Char(' ') => Outcome::Dismiss,
            KeyCode::Char(c) => match self.rows.iter().position(|(bound, _)| *bound == c) {
                Some(index) => Outcome::Submit(Submission::QuickAction {
                    task: self.task,
                    index,
                }),
                // Stays open on an unconfigured key. The menu listing every key that *is*
                // configured is on screen, so there is nothing left to explain.
                None => Outcome::Consumed,
            },
            _ => Outcome::Consumed,
        }
    }

    fn title(&self) -> String {
        "Quick actions".to_string()
    }
}

/// The notice shown at startup to someone upgrading past the key change of 2026-11-09,
/// when tui-do's keys were moved onto Vikunja's web shortcuts.
///
/// Shown only to a store that has synced before: someone installing fresh has no old keys
/// to unlearn, and a notice about a change they never saw would only confuse them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysChangedState {
    /// The release notes, opened or copied by `o`.
    pub url: String,
}

impl KeysChangedState {
    /// A notice whose `o` goes to `url`.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    /// The old and new key for each moved action, as the notice lists them.
    #[must_use]
    pub const fn moves() -> &'static [(&'static str, &'static str, &'static str)] {
        &[
            ("Mark done", "d", "t"),
            ("Set the due date", "D", "d"),
            ("Add a task", "a", "n"),
            ("Undo", "u", "U"),
            ("Open the task's project", "", "u"),
            ("Go to a label", "g l", "g a"),
            ("Show completed tasks", "t", "z d"),
        ]
    }
}

impl ModalView for KeysChangedState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            // Stays open: the link is something to read, and closing the notice under it
            // would lose the list of moved keys the user is about to want.
            KeyCode::Char('o') => Outcome::Update(Submission::Picked(Pick::Url(self.url.clone()))),
            KeyCode::Char('d') => Outcome::Submit(Submission::DismissKeysNotice),
            KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' ') => Outcome::Dismiss,
            // Swallowed rather than passed through: the user is reading about keys that
            // moved, and a stray `d` reaching the list is the very surprise this warns of.
            _ => Outcome::Consumed,
        }
    }

    fn title(&self) -> String {
        "Keys have changed".to_string()
    }
}

/// Behaviour every modal has.
///
/// The trait exists so the modal stack does not care which variant is on top, and so a
/// new modal is a type plus one match arm rather than a branch in a key dispatcher.
pub trait ModalView {
    /// React to a key.
    fn handle(&mut self, key: Key) -> Outcome;

    /// The title drawn in the border.
    fn title(&self) -> String;

    /// The keys that work here, for the footer: the key, then what it does.
    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("Esc", "close")]
    }
}

impl ModalView for HelpState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                // Bounded by the content, so the last press cannot scroll the text off
                // the top and leave the reader staring at an empty box.
                let last = help_rows(self.context).len().saturating_sub(1);
                self.offset = (self.offset + 1).min(last);
                Outcome::Consumed
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.offset = self.offset.saturating_sub(1);
                Outcome::Consumed
            }
            // Any other key dismisses: a help screen you have to learn to close is a
            // poor joke to play on someone who just pressed `?`.
            _ => Outcome::Dismiss,
        }
    }

    fn title(&self) -> String {
        "Keys".to_string()
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("j/k", "scroll"), ("Esc", "close")]
    }
}

impl ModalView for crate::assist::QuickAddInput {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            // Held while a bracket is open, with the reason shown above the prompt.
            KeyCode::Enter => match self.submit() {
                Some(text) => Outcome::Submit(Submission::Add(text)),
                None => Outcome::Consumed,
            },
            _ => {
                self.press(key);
                Outcome::Consumed
            }
        }
    }

    fn title(&self) -> String {
        "Add a task".to_string()
    }
}

impl ModalView for SearchState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            // Abandoning restores what was showing before, which is not the same as
            // clearing: a search opened over an existing filter has one to go back to.
            KeyCode::Esc => Outcome::Submit(Submission::Search(
                self.original.clone().unwrap_or_default(),
            )),
            // The results are already filtered; Enter just gets the prompt out of the way.
            KeyCode::Enter => Outcome::Dismiss,
            _ => {
                if self.input.press(key) {
                    Outcome::Update(Submission::Search(self.input.value().to_string()))
                } else {
                    Outcome::Consumed
                }
            }
        }
    }

    fn title(&self) -> String {
        "Search".to_string()
    }
}

impl ModalView for PickerState {
    fn handle(&mut self, key: Key) -> Outcome {
        match key.code {
            KeyCode::Esc => Outcome::Dismiss,
            KeyCode::Enter => match self.current() {
                Some(candidate) => Outcome::Submit(Submission::Picked(candidate.pick.clone())),
                // Nothing matched what they typed; closing silently would look like the
                // key was swallowed.
                None => Outcome::Consumed,
            },
            // The second surface that lists labels, on the same key as the first. Only
            // over a label: there is nothing behind a project or a command for this form
            // to edit, and `Pick` is what says which is which.
            //
            // Modal-local like the label form's, and named in the footer.
            KeyCode::Char('e') if key.mods.contains(KeyModifiers::CONTROL) => {
                match self.current().map(|candidate| &candidate.pick) {
                    Some(Pick::Label(id)) => Outcome::Update(Submission::EditLabel(*id)),
                    _ => Outcome::Consumed,
                }
            }
            KeyCode::Down | KeyCode::Tab => {
                if !self.matches.is_empty() {
                    self.selected = (self.selected + 1) % self.matches.len();
                }
                Outcome::Consumed
            }
            KeyCode::Up | KeyCode::BackTab => {
                if !self.matches.is_empty() {
                    self.selected = self
                        .selected
                        .checked_sub(1)
                        .unwrap_or(self.matches.len() - 1);
                }
                Outcome::Consumed
            }
            _ => {
                if self.input.press(key) {
                    self.refilter();
                }
                Outcome::Consumed
            }
        }
    }

    fn title(&self) -> String {
        self.kind.title().to_string()
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        if self.kind == PickerKind::Label {
            &[("Enter", "choose"), ("Esc", "cancel"), ("Ctrl-E", "edit")]
        } else {
            &[("Enter", "choose"), ("Esc", "cancel")]
        }
    }
}

impl Modal {
    /// The modal as its behaviour.
    pub fn as_view_mut(&mut self) -> &mut dyn ModalView {
        match self {
            Self::Help(state) => state,
            Self::Search(state) => state,
            Self::Add(state) => state,
            Self::Picker(state) => state,
            Self::Edit(state) => state.as_mut(),
            Self::Priority(state) => state,
            Self::Due(state) => state,
            Self::Labels(state) => state,
            Self::Comments(state) => state,
            Self::LabelEdit(state) => state,
            Self::ConfirmLabels(state) => state,
            Self::QuickActions(state) => state,
            Self::KeysChanged(state) => state,
        }
    }

    /// React to a key.
    ///
    /// A letter held with Ctrl or Alt is not that letter. Esc and then a letter arrive as
    /// Alt and the letter when they come quickly or over a slow connection, so without this
    /// one that meant to close a box was typed into it, and Ctrl-Y answered yes.
    pub fn handle(&mut self, key: Key) -> Outcome {
        if let KeyCode::Char(c) = key.code {
            let no_chords = matches!(
                self,
                Self::Help(_)
                    | Self::ConfirmLabels(_)
                    | Self::QuickActions(_)
                    | Self::KeysChanged(_)
            );
            // Every chord a box answers to: clear, save, edit and new.
            let named = key.mods == KeyModifiers::CONTROL && "usen".contains(c) && !no_chords;
            if key
                .mods
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                && !named
            {
                return Outcome::Consumed;
            }
        }
        self.as_view_mut().handle(key)
    }

    /// Point a dialog that acts on task `from` at `to`, because the server has just given
    /// a provisional task its real id.
    ///
    /// Every dialog that changes a task holds the id it was opened on, so a dialog left
    /// on the provisional id would find its task gone on Enter.
    pub fn retarget_task(&mut self, from: TaskId, to: TaskId) {
        let swap = |id: &mut TaskId| {
            if *id == from {
                *id = to;
            }
        };
        match self {
            Self::Priority(state) => swap(&mut state.task),
            Self::Due(state) => swap(&mut state.task),
            Self::Labels(state) => swap(&mut state.task),
            Self::Comments(state) => swap(&mut state.task),
            Self::QuickActions(state) => swap(&mut state.task),
            Self::Edit(state) => swap(&mut state.before.id),
            Self::ConfirmLabels(state) => {
                if let Pending::Edit(draft) = &mut state.pending {
                    swap(&mut draft.before.id);
                }
            }
            Self::Picker(state) => {
                for candidate in &mut state.candidates {
                    if let Pick::MoveTo { task, .. } = &mut candidate.pick {
                        swap(task);
                    }
                }
            }
            // Nothing else names a task.
            Self::Help(_)
            | Self::Search(_)
            | Self::Add(_)
            | Self::LabelEdit(_)
            | Self::KeysChanged(_) => {}
        }
    }

    /// The title drawn in the border.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Edit(state) => state.title(),
            Self::Help(state) => state.title(),
            Self::Search(state) => state.title(),
            Self::Add(state) => state.title(),
            Self::Picker(state) => state.title(),
            Self::Priority(state) => state.title(),
            Self::Due(state) => state.title(),
            Self::Labels(state) => state.title(),
            Self::Comments(state) => state.title(),
            Self::LabelEdit(state) => state.title(),
            Self::ConfirmLabels(state) => state.title(),
            Self::QuickActions(state) => state.title(),
            Self::KeysChanged(state) => state.title(),
        }
    }

    /// The keys that work in this modal, for the footer.
    #[must_use]
    pub fn keys(&self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Edit(state) => state.keys(),
            Self::Help(state) => state.keys(),
            Self::Search(state) => state.keys(),
            Self::Add(state) => state.keys(),
            Self::Picker(state) => state.keys(),
            Self::Priority(state) => state.keys(),
            Self::Due(state) => state.keys(),
            Self::Labels(state) => state.keys(),
            Self::Comments(state) => state.keys(),
            Self::LabelEdit(state) => state.keys(),
            Self::ConfirmLabels(state) => state.keys(),
            Self::QuickActions(state) => state.keys(),
            Self::KeysChanged(state) => state.keys(),
        }
    }

    /// What the footer calls being in this modal.
    #[must_use]
    pub const fn chip(&self) -> &'static str {
        match self {
            Self::Edit(_) => "EDIT",
            Self::Help(_) => "HELP",
            Self::Search(_) => "SEARCH",
            Self::Add(_) => "ADD",
            Self::Picker(_) => "PICK",
            Self::Priority(_) => "PRIORITY",
            Self::Due(_) => "DUE",
            Self::Labels(_) => "LABELS",
            Self::Comments(_) => "COMMENTS",
            Self::LabelEdit(_) => "LABEL",
            Self::ConfirmLabels(_) => "CONFIRM",
            Self::QuickActions(_) => "QUICK",
            Self::KeysChanged(_) => "NEWS",
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn key(c: char) -> Key {
        Key::char(c)
    }

    #[test]
    fn label_names_with_commas_and_quotes_survive_the_field() {
        let titles = ["Q1, 2027", "urgent", "say \"hi\"", "a,b"];
        let field = join_label_names(titles);
        assert_eq!(field, r#""Q1, 2027", urgent, "say ""hi""", "a,b""#);
        assert_eq!(split_label_names(&field), titles);
    }

    #[test]
    fn plain_label_names_read_as_they_always_did() {
        assert_eq!(join_label_names(["urgent", "next"]), "urgent, next");
        assert_eq!(split_label_names(" urgent ,next,, "), ["urgent", "next"]);
        // An unclosed quote runs to the end rather than losing what was typed.
        assert_eq!(split_label_names("\"Q1, 2027"), ["Q1, 2027"]);
    }

    fn code(code: KeyCode) -> Key {
        Key::plain(code)
    }

    #[test]
    fn typing_and_editing_move_the_cursor_by_graphemes_not_bytes() {
        let mut input = TextInput::default();
        for c in "café".chars() {
            input.press(Key::char(c));
        }
        assert_eq!(input.value(), "café");
        assert_eq!(input.cursor(), "café".len(), "a byte offset, at the end");

        input.press(code(KeyCode::Left));
        input.press(code(KeyCode::Backspace));
        assert_eq!(input.value(), "caé");
    }

    fn typed(text: &str) -> TextInput {
        let mut input = TextInput::default();
        for c in text.chars() {
            input.press(Key::char(c));
        }
        input
    }

    const FLAG: &str = "\u{1F1EC}\u{1F1E7}";
    const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";

    #[test]
    fn backspace_after_a_flag_removes_the_whole_flag() {
        let mut input = typed(&format!("a{FLAG}b"));
        input.press(code(KeyCode::Backspace));
        input.press(code(KeyCode::Backspace));
        assert_eq!(input.value(), "a", "not `a` plus a lone regional indicator");
    }

    #[test]
    fn left_never_stops_inside_a_flag() {
        let mut input = typed(&format!("a{FLAG}b"));
        input.press(code(KeyCode::Left));
        assert_eq!(input.cursor(), 1 + FLAG.len(), "just before `b`");
        input.press(code(KeyCode::Left));
        assert_eq!(input.cursor(), 1, "just after `a`");
        input.press(code(KeyCode::Right));
        assert_eq!(input.cursor(), 1 + FLAG.len());
    }

    #[test]
    fn a_deletion_that_merges_two_graphemes_leaves_the_cursor_on_a_boundary() {
        // `🇺a🇸`: delete the `a` and the two regional indicators become one flag, with the
        // cursor four bytes in -- between its halves, where BUG-26 says it never sits.
        let on_boundary = |input: &TextInput| {
            input
                .value()
                .grapheme_indices(true)
                .map(|(at, _)| at)
                .chain(std::iter::once(input.value().len()))
                .any(|at| at == input.cursor())
        };
        let mut input = typed("🇺a🇸");
        input.press(code(KeyCode::Left));
        input.press(code(KeyCode::Backspace));
        assert_eq!(input.value(), "🇺🇸");
        assert!(on_boundary(&input), "cursor at byte {}", input.cursor());

        let mut input = typed("🇺a🇸");
        input.press(code(KeyCode::Left));
        input.press(code(KeyCode::Left));
        input.press(code(KeyCode::Delete));
        assert_eq!(input.value(), "🇺🇸");
        assert!(on_boundary(&input), "cursor at byte {}", input.cursor());
        // And the field still behaves: the flag is one step and one deletion.
        input.press(code(KeyCode::Backspace));
        assert!(on_boundary(&input), "cursor at byte {}", input.cursor());
        assert_eq!(input.value(), "");
    }

    #[test]
    fn a_zwj_family_is_one_step_for_backspace_and_delete() {
        let mut input = typed(FAMILY);
        input.press(code(KeyCode::Backspace));
        assert_eq!(input.value(), "");

        let mut input = typed(&format!("{FAMILY}x"));
        input.press(code(KeyCode::Home));
        input.press(code(KeyCode::Delete));
        assert_eq!(input.value(), "x");
        assert_eq!(input.cursor(), 0);
    }

    #[test]
    fn a_combining_mark_is_one_step_with_its_base() {
        // Typed as two keystrokes, base then mark: the cursor follows the mark, so it is
        // still at the end of the cluster.
        let mut input = typed("xe\u{0301}");
        assert_eq!(input.cursor(), input.value().len());
        input.press(code(KeyCode::Left));
        assert_eq!(input.cursor(), 1, "one Left steps over e and its accent");
        input.press(code(KeyCode::End));
        input.press(code(KeyCode::Backspace));
        assert_eq!(input.value(), "x");
    }

    /// Whether `at` is a grapheme boundary of `text`.
    fn on_boundary(text: &str, at: usize) -> bool {
        at == text.len() || text.grapheme_indices(true).any(|(start, _)| start == at)
    }

    /// Type `c` at the start of a field holding `existing`, and check the cursor lands on
    /// a boundary that `edit_layout` maps to the cell it is drawn in.
    fn type_in_front(existing: &str, c: char) -> TextInput {
        let mut input = TextInput::new(existing);
        input.press(code(KeyCode::Home));
        input.press(Key::char(c));
        assert!(
            on_boundary(input.value(), input.cursor()),
            "cursor {} is inside a cluster of {:?}",
            input.cursor(),
            input.value()
        );
        let column = crate::rows::display_width(&input.value()[..input.cursor()]);
        assert!(column > 0, "the caret moved past what was typed");
        let (_, caret) = crate::rows::edit_layout(input.value(), 40, 4, input.cursor(), 0);
        assert_eq!(caret, (0, column), "edit_layout lost the caret");
        input
    }

    #[test]
    fn a_base_typed_before_a_combining_mark_leaves_the_cursor_after_the_cluster() {
        let input = type_in_front("\u{0301}", 'e');
        assert_eq!(input.value(), "e\u{0301}");
        assert_eq!(input.cursor(), input.value().len());
    }

    #[test]
    fn a_regional_indicator_typed_before_a_flag_leaves_the_cursor_after_the_new_pair() {
        // `🇬` in front of `🇬🇧` pairs with the first indicator: `🇬🇬` then a lone `🇧`.
        let input = type_in_front(FLAG, '\u{1F1EC}');
        assert_eq!(
            input.cursor(),
            2 * '\u{1F1EC}'.len_utf8(),
            "after `🇬🇬`, before `🇧`"
        );
    }

    #[test]
    fn the_caret_column_is_display_width_not_a_count() {
        let mut input = typed("日本");
        assert_eq!(input.caret_column(), 4, "two wide glyphs are four cells");
        input.press(code(KeyCode::Left));
        assert_eq!(input.caret_column(), 2);
        assert_eq!(typed(FLAG).caret_column(), 2);
    }

    #[test]
    fn a_picker_rubs_out_a_typed_flag_in_one_backspace() {
        let mut picker = PickerState::new(
            PickerKind::Project,
            vec![Candidate::new(Pick::Project(ProjectId(1)), "Personal")],
        );
        for c in FLAG.chars() {
            picker.handle(key(c));
        }
        picker.handle(code(KeyCode::Backspace));
        assert_eq!(picker.input.value(), "");
    }

    #[test]
    fn a_picker_orders_by_match_quality_and_submits_the_highlighted_one() {
        let mut picker = PickerState::new(
            PickerKind::Project,
            vec![
                Candidate::new(Pick::Project(ProjectId(1)), "Personal"),
                Candidate::new(Pick::Project(ProjectId(2)), "Work"),
                Candidate::new(Pick::Project(ProjectId(3)), "Weekend work"),
            ],
        );
        picker.handle(key('w'));
        picker.handle(key('o'));
        assert_eq!(picker.current().unwrap().title, "Work");

        let outcome = picker.handle(code(KeyCode::Enter));
        assert_eq!(
            outcome,
            Outcome::Submit(Submission::Picked(Pick::Project(ProjectId(2))))
        );
    }

    #[test]
    fn a_picker_with_no_matches_does_not_submit_something_arbitrary() {
        let mut picker = PickerState::new(
            PickerKind::Label,
            vec![Candidate::new(Pick::Label(LabelId(7)), "urgent")],
        );
        for c in "zzz".chars() {
            picker.handle(key(c));
        }
        assert!(picker.current().is_none());
        assert_eq!(picker.handle(code(KeyCode::Enter)), Outcome::Consumed);
    }

    #[test]
    fn picker_selection_wraps_in_both_directions() {
        let mut picker = PickerState::new(
            PickerKind::Project,
            vec![
                Candidate::new(Pick::Project(ProjectId(1)), "one"),
                Candidate::new(Pick::Project(ProjectId(2)), "two"),
            ],
        );
        picker.handle(code(KeyCode::Up));
        assert_eq!(picker.current().unwrap().pick, Pick::Project(ProjectId(2)));
        picker.handle(code(KeyCode::Down));
        assert_eq!(picker.current().unwrap().pick, Pick::Project(ProjectId(1)));
    }

    #[test]
    fn a_search_filters_as_it_is_typed_and_enter_only_puts_the_prompt_away() {
        let mut modal = Modal::Search(SearchState::new(None));
        // Every keystroke asks for the narrower list, without closing.
        assert_eq!(
            modal.handle(key('b')),
            Outcome::Update(Submission::Search("b".to_string()))
        );
        assert_eq!(
            modal.handle(key('u')),
            Outcome::Update(Submission::Search("bu".to_string()))
        );
        // The results are already filtered, so Enter has nothing left to apply.
        assert_eq!(modal.handle(code(KeyCode::Enter)), Outcome::Dismiss);
    }

    #[test]
    fn abandoning_a_search_restores_the_filter_it_opened_over() {
        // Not the same as clearing: a search started over an existing filter has
        // something to go back to, and typing has already replaced it.
        let mut modal = Modal::Search(SearchState::new(Some("urgent".to_string())));
        modal.handle(code(KeyCode::Backspace));
        assert_eq!(
            modal.handle(code(KeyCode::Esc)),
            Outcome::Submit(Submission::Search("urgent".to_string()))
        );

        let mut fresh = Modal::Search(SearchState::new(None));
        fresh.handle(key('x'));
        assert_eq!(
            fresh.handle(code(KeyCode::Esc)),
            Outcome::Submit(Submission::Search(String::new())),
            "an empty string clears the filter"
        );
    }

    fn a_label(id: i64, title: &str) -> Label {
        Label {
            id: LabelId(id),
            title: title.to_string(),
            ..Label::default()
        }
    }

    #[test]
    fn space_toggles_a_label_and_a_title_with_a_space_in_it_is_still_reachable() {
        let mut form = LabelsState::new(
            TaskId(1),
            vec![a_label(1, "urgent"), a_label(2, "in progress")],
            vec![],
        );
        // Space is the toggle, so the filter can never hold one -- which would be a
        // problem if the match were a substring. It is fuzzy, so it is not.
        for c in "inprog".chars() {
            form.handle(key(c));
        }
        assert_eq!(form.current().unwrap().title, "in progress");

        form.handle(key(' '));
        assert!(form.is_chosen(LabelId(2)));
        assert_eq!(
            form.input.value(),
            "inprog",
            "the space did not type itself"
        );

        form.handle(key(' '));
        assert!(!form.is_chosen(LabelId(2)), "and it toggles back off");

        assert_eq!(
            form.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::Labels {
                task: TaskId(1),
                chosen: Vec::new()
            })
        );
    }

    #[test]
    fn toggling_with_nothing_matched_changes_nothing_rather_than_panicking() {
        let mut form = LabelsState::new(TaskId(1), vec![a_label(1, "urgent")], vec![]);
        for c in "zzz".chars() {
            form.handle(key(c));
        }
        assert!(form.current().is_none());
        form.handle(key(' '));
        assert!(form.chosen.is_empty());
    }

    #[test]
    fn a_label_form_with_no_match_offers_to_create_what_was_typed() {
        let mut form = LabelsState::new(TaskId(1), vec![a_label(1, "urgent")], vec![]);
        for c in "next".chars() {
            form.handle(key(c));
        }
        assert!(form.matches.is_empty());
        assert_eq!(form.creatable(), Some("next"));

        // Ctrl-N creates; Enter still ticks, so a fast typist cannot create by reflex.
        assert_eq!(
            form.handle(Key::ctrl('n')),
            Outcome::Update(Submission::CreateLabel("next".to_string())),
            "the form stays open: the user is still deciding this task's labels"
        );
        assert_eq!(
            form.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::Labels {
                task: TaskId(1),
                chosen: Vec::new()
            }),
            "and Enter still means 'apply the ticks I made'"
        );
    }

    #[test]
    fn a_form_does_not_offer_to_create_a_label_that_exists() {
        let mut form = LabelsState::new(TaskId(1), vec![a_label(1, "urgent")], vec![]);
        for c in "urgent".chars() {
            form.handle(key(c));
        }
        assert_eq!(form.creatable(), None);
        assert_eq!(
            form.handle(Key::ctrl('n')),
            Outcome::Consumed,
            "the key does nothing rather than making the global pool worse"
        );
    }

    #[test]
    fn a_form_does_not_offer_twice_while_the_first_create_is_still_in_flight() {
        // The provisional id is allocated by the store, so the form cannot see the label
        // it just asked for until the reload comes back. Without `awaiting`, a second
        // Ctrl-N in that window queues a second `CreateLabel` for the same title -- two
        // labels called `next` in a pool that is global to every project.
        let mut form = LabelsState::new(TaskId(1), vec![a_label(1, "urgent")], vec![]);
        for c in "next".chars() {
            form.handle(key(c));
        }
        assert!(matches!(form.handle(Key::ctrl('n')), Outcome::Update(_)));
        assert_eq!(form.creatable(), None);
        assert_eq!(form.handle(Key::ctrl('n')), Outcome::Consumed);
    }

    #[test]
    fn an_empty_box_offers_nothing_and_a_created_label_comes_back_ticked() {
        let mut form = LabelsState::new(TaskId(1), Vec::new(), Vec::new());
        assert_eq!(form.creatable(), None, "there is nothing to create yet");
        assert_eq!(form.handle(Key::ctrl('n')), Outcome::Consumed);

        for c in "next".chars() {
            form.handle(key(c));
        }
        assert!(matches!(form.handle(Key::ctrl('n')), Outcome::Update(_)));

        // The reload names it. Only what this form asked for is taken, and only that is
        // ticked -- `other` was created on another box and is nobody's business here.
        form.absorb_created(&[a_label(-1, "next"), a_label(7, "other")]);
        assert_eq!(form.labels, vec![a_label(-1, "next")]);
        assert_eq!(form.chosen, vec![LabelId(-1)]);
        assert_eq!(form.current().map(|l| l.title.as_str()), Some("next"));

        // And it is not offered a second time, nor taken a second time.
        assert_eq!(form.creatable(), None);
        form.absorb_created(&[a_label(-1, "next")]);
        assert_eq!(form.labels.len(), 1);
    }

    fn a_coloured_label(id: i64, title: &str, hex: &str) -> Label {
        Label {
            id: LabelId(id),
            title: title.to_string(),
            hex_color: hex.to_string(),
            ..Label::default()
        }
    }

    #[test]
    fn the_label_form_starts_from_what_the_label_is_now() {
        let state = LabelEditState::new(a_coloured_label(41, "next", "4287f5"));
        assert_eq!(state.title.value(), "next");
        assert_eq!(state.hex.value(), "4287f5");
        assert_eq!(state.field, LabelField::Title);
        assert!(state.error.is_none());
    }

    #[test]
    fn submitting_the_label_form_carries_both_fields() {
        // One request, one undo step, one `UpdateLabel` -- so a rename that never touched
        // the colour still sends it, because a partial body clears what it omits.
        let mut form =
            Modal::LabelEdit(LabelEditState::new(a_coloured_label(41, "next", "4287f5")));
        for _ in 0.."next".len() {
            form.handle(code(KeyCode::Backspace));
        }
        for c in "next up".chars() {
            form.handle(key(c));
        }
        assert_eq!(
            form.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::EditedLabel {
                before: Box::new(a_coloured_label(41, "next", "4287f5")),
                title: "next up".to_string(),
                hex_color: "4287f5".to_string(),
            })
        );
    }

    #[test]
    fn tab_moves_between_the_two_fields_and_esc_abandons_both() {
        let mut form = LabelEditState::new(a_coloured_label(41, "next", "4287f5"));
        assert_eq!(form.handle(code(KeyCode::Tab)), Outcome::Consumed);
        assert_eq!(form.field, LabelField::Colour);
        for _ in 0.."4287f5".len() {
            form.handle(code(KeyCode::Backspace));
        }
        for c in "e8384f".chars() {
            form.handle(key(c));
        }
        assert_eq!(form.title.value(), "next", "the title field is untouched");
        assert_eq!(form.handle(code(KeyCode::BackTab)), Outcome::Consumed);
        assert_eq!(form.field, LabelField::Title);
        assert_eq!(
            form.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::EditedLabel {
                before: Box::new(a_coloured_label(41, "next", "4287f5")),
                title: "next".to_string(),
                hex_color: "e8384f".to_string(),
            })
        );

        let mut abandoned = LabelEditState::new(a_coloured_label(41, "next", "4287f5"));
        abandoned.handle(key('x'));
        assert_eq!(abandoned.handle(code(KeyCode::Esc)), Outcome::Dismiss);
    }

    #[test]
    fn a_colour_name_resolves_before_anything_downstream_sees_it() {
        // Vikunja stores hex and nothing else, so a name is a way of typing and never a
        // way of storing. What leaves the form is the code, or the field would put the
        // word `blue` in `hex_color` and every chip drawn from it would fall back to the
        // accent -- the label would come out the same colour as an uncoloured one.
        let mut form = LabelEditState::new(a_coloured_label(41, "next", ""));
        form.handle(code(KeyCode::Tab));
        for c in "blue".chars() {
            form.handle(key(c));
        }
        assert_eq!(form.colour(), "3498db");
        assert!(form.colour_is_valid(), "a name is not a refusal");
        assert_eq!(
            form.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::EditedLabel {
                before: Box::new(a_coloured_label(41, "next", "")),
                title: "next".to_string(),
                hex_color: "3498db".to_string(),
            }),
            "the wire carries the code, not the word"
        );
    }

    #[test]
    fn a_colour_name_is_forgiving_about_case_spelling_and_nothing_else() {
        let named = |typed: &str| {
            let mut form = LabelEditState::new(a_coloured_label(41, "next", ""));
            form.handle(code(KeyCode::Tab));
            for c in typed.chars() {
                form.handle(key(c));
            }
            (form.colour().to_string(), form.colour_is_valid())
        };

        assert_eq!(named("BLUE").0, "3498db", "case folds, as titles do");
        assert_eq!(
            named("gray").0,
            named("grey").0,
            "one colour, two spellings"
        );
        assert_eq!(named("none").0, "", "the word for what empty already means");
        assert_eq!(
            named("#3498db").0,
            "3498db",
            "hex still wins where it is hex"
        );

        // And a word that is not one of them is a refusal rather than a silent fallback
        // to some nearby colour: guessing at `navy` would write a colour nobody chose.
        let (colour, valid) = named("navy");
        assert_eq!(
            colour, "navy",
            "kept as typed, so the message can be about it"
        );
        assert!(!valid);
    }

    #[test]
    fn a_colour_that_is_not_six_hex_digits_is_refused_in_the_form() {
        // Rather than queued and rejected by the server minutes later, which rolls the
        // whole mutation back -- taking the rename with it.
        let mut form = LabelEditState::new(a_coloured_label(41, "next", ""));
        form.handle(code(KeyCode::Tab));
        for c in "nope".chars() {
            form.handle(key(c));
        }
        assert_eq!(form.handle(code(KeyCode::Enter)), Outcome::Consumed);
        assert!(
            form.error.as_deref().is_some_and(|why| why.contains("hex")),
            "the form says why: {:?}",
            form.error
        );

        // Typing in the *other* field does not fix a bad colour, so the message stands.
        form.handle(code(KeyCode::Tab));
        for c in "!".chars() {
            form.handle(key(c));
        }
        assert!(
            form.error.is_some(),
            "the title has nothing to do with the colour"
        );

        // And it does not outlive the mistake it is actually about.
        form.handle(code(KeyCode::Tab));
        form.handle(Key::ctrl('u'));
        for c in "e8384f".chars() {
            form.handle(key(c));
        }
        assert!(form.error.is_none());
    }

    #[test]
    fn an_empty_colour_is_a_colour_and_a_leading_hash_is_taken_off() {
        // Empty is what Vikunja holds for a label nobody coloured, and what clearing one
        // has to send. `#4287f5` is what a colour picker puts on the clipboard;
        // `theme::parse_hex` already tolerates the hash, and the wire format has none.
        let mut cleared = LabelEditState::new(a_coloured_label(41, "next", "4287f5"));
        cleared.handle(code(KeyCode::Tab));
        cleared.handle(Key::ctrl('u'));
        assert_eq!(cleared.hex.value(), "");
        assert_eq!(
            cleared.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::EditedLabel {
                before: Box::new(a_coloured_label(41, "next", "4287f5")),
                title: "next".to_string(),
                hex_color: String::new(),
            })
        );

        let mut hashed = LabelEditState::new(a_coloured_label(41, "next", "#4287f5"));
        assert_eq!(
            hashed.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::EditedLabel {
                before: Box::new(a_coloured_label(41, "next", "#4287f5")),
                title: "next".to_string(),
                hex_color: "4287f5".to_string(),
            })
        );
    }

    #[test]
    fn a_label_cannot_be_renamed_to_nothing() {
        // Not measured against the server, and that is the point: a label with no title
        // is one nobody can find again in any of the three lists that name it, and the
        // only way back would be the id the interface never shows.
        let mut form = LabelEditState::new(a_coloured_label(41, "next", "4287f5"));
        for _ in 0.."next".len() {
            form.handle(code(KeyCode::Backspace));
        }
        assert_eq!(form.handle(code(KeyCode::Enter)), Outcome::Consumed);
        assert!(form.error.is_some());
    }

    #[test]
    fn both_lists_of_labels_open_the_same_form_on_the_highlighted_one() {
        // A label edited from the task form and one edited from `g l` must be the same
        // operation, so both surfaces ask for it the same way -- and both stay open,
        // because `Submit` would pop the form the user is still working in.
        let mut ticks = LabelsState::new(
            TaskId(1),
            vec![a_label(1, "urgent"), a_label(2, "next")],
            vec![],
        );
        ticks.handle(code(KeyCode::Down));
        assert_eq!(
            ticks.handle(Key::ctrl('e')),
            Outcome::Update(Submission::EditLabel(LabelId(2)))
        );

        let mut picker = PickerState::new(
            PickerKind::Label,
            vec![
                Candidate::new(Pick::Label(LabelId(1)), "urgent"),
                Candidate::new(Pick::Label(LabelId(2)), "next"),
            ],
        );
        picker.handle(code(KeyCode::Down));
        assert_eq!(
            picker.handle(Key::ctrl('e')),
            Outcome::Update(Submission::EditLabel(LabelId(2)))
        );

        // Only the label picker. There is nothing to edit behind a project or a command.
        let mut projects = PickerState::new(
            PickerKind::Project,
            vec![Candidate::new(Pick::Project(ProjectId(1)), "Work")],
        );
        assert_eq!(projects.handle(Key::ctrl('e')), Outcome::Consumed);
    }

    #[test]
    fn editing_nothing_does_nothing_rather_than_panicking() {
        let mut ticks = LabelsState::new(TaskId(1), vec![a_label(1, "urgent")], vec![]);
        for c in "zzz".chars() {
            ticks.handle(key(c));
        }
        assert!(ticks.current().is_none());
        assert_eq!(ticks.handle(Key::ctrl('e')), Outcome::Consumed);

        let mut picker = PickerState::new(
            PickerKind::Label,
            vec![Candidate::new(Pick::Label(LabelId(1)), "urgent")],
        );
        for c in "zzz".chars() {
            picker.handle(key(c));
        }
        assert_eq!(picker.handle(Key::ctrl('e')), Outcome::Consumed);
    }

    #[test]
    fn the_due_field_submits_an_empty_value_but_esc_still_abandons() {
        let mut modal = Modal::Due(DueState::new(TaskId(1), "24/12/2026"));
        for _ in 0..10 {
            modal.handle(code(KeyCode::Backspace));
        }
        // Clearing the date is a request, not a cancellation.
        assert_eq!(
            modal.handle(code(KeyCode::Enter)),
            Outcome::Submit(Submission::Due {
                task: TaskId(1),
                due: Prefilled::new("", "24/12/2026")
            })
        );

        let mut abandoned = Modal::Due(DueState::new(TaskId(1), "24/12/2026"));
        abandoned.handle(key('x'));
        assert_eq!(abandoned.handle(code(KeyCode::Esc)), Outcome::Dismiss);
    }

    #[test]
    fn help_scrolls_but_any_other_key_closes_it() {
        let mut modal = Modal::Help(HelpState::default());
        assert_eq!(modal.handle(key('j')), Outcome::Consumed);
        assert_eq!(modal.handle(key('x')), Outcome::Dismiss);
    }
}
