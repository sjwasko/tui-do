//! Drawing the model.
//!
//! `view` only reads. Every decision it makes is already in the model — which pane has
//! focus, what the store answered, whether a query is still in flight — so a screenshot
//! of tui-do is a pure function of a `Model` and a size, and the golden tests exercise it
//! without a terminal.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use tui_do_core::config::columns::Column;
use tui_do_core::models::Task;
use tui_do_core::store::{TaskOrder, TaskSort};

use crate::assist::{Aside, QuickAddInput};
use crate::geometry::{self, EDIT_CHROME};
use crate::groups::{DueGroup, DueGroups};
use crate::keymap::{help_rows, Action, Binding, Context, HelpRow, KEYMAP};
use crate::markdown;
use crate::modal::{
    CommentsState, ConfirmLabelsState, DueState, EditField, EditState, KeysChangedState,
    LabelEditState, LabelField, LabelsState, Modal, PickerState, PriorityState, QuickActionsState,
    SearchState, TextInput, MAX_PRIORITY,
};
use crate::model::{Focus, Level, Model, SyncStatus};
use crate::query::Scope;
use crate::rows::{self, InputWindow, MeasuredColumn};
use crate::sidebar::{self, SidebarRow};
use crate::theme::{self, Theme};
use crate::update::row_context;

/// Draw everything.
pub fn view(model: &Model, frame: &mut Frame) {
    let frames = model.frames();
    header(model, frame, frames.header);
    if let Some(area) = frames.sidebar {
        draw_sidebar(model, frame, area);
    }
    if !matches!(model.zoom(), Some(Focus::Sidebar | Focus::Preview)) {
        list(model, frame, &frames);
    }
    if let Some(area) = frames.preview {
        preview(model, frame, area);
    }
    status(model, frame, frames.status);

    // The stack draws bottom-up, so the modal the keyboard is talking to is the one on
    // top -- the same order `update` routes keys in.
    for modal in &model.modals {
        draw_modal(model, modal, frame);
    }
    model.theme.paint(frame.buffer_mut());
}

/// The strip across the top: the build, what is due, and what sync is doing.
///
/// Sync outranks the totals and the totals outrank the version, so that is the order they
/// give way in when the terminal is narrow.
fn header(model: &Model, frame: &mut Frame, area: Rect) {
    if area.height == 0 {
        return;
    }
    let theme = model.theme;
    let brand = Span::styled(" tui-do", theme.accent().add_modifier(Modifier::BOLD));
    let version = Span::styled(format!(" {}", model.version), theme.muted());

    let mut left = vec![brand];
    let mut right = sync_indicator(model);
    let room = |left: &[Span<'_>], right: &[Span<'_>]| {
        area.width
            .saturating_sub(line_width(left) + line_width(right) + 2)
    };
    let totals = due_totals(model);
    if line_width(&totals) <= room(&left, &right) {
        right.splice(0..0, totals);
    }
    if !model.version.is_empty()
        && line_width(std::slice::from_ref(&version)) <= room(&left, &right)
    {
        left.push(version);
    }
    strip(frame, area, left, right, theme);
}

/// How many open tasks, in every project, are overdue, due today and due this week.
fn due_totals(model: &Model) -> Vec<Span<'static>> {
    let theme = model.theme;
    let counts = &model.data.counts;
    let week = counts.due_soon - counts.overdue - counts.due_today;
    let bold = Modifier::BOLD;
    [
        (counts.overdue, "!", "overdue", theme.error()),
        (counts.due_today, "●", "today", theme.warning()),
        (week, "○", "this week", theme.accent()),
    ]
    .into_iter()
    .filter(|(count, ..)| *count > 0)
    .map(|(count, mark, name, style)| {
        Span::styled(
            format!("{mark} {count} {name}   "),
            style.add_modifier(bold),
        )
    })
    .collect()
}

/// One full-width line on the strip's own shade, with `right` pushed to the far end.
fn strip(
    frame: &mut Frame,
    area: Rect,
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    theme: Theme,
) {
    let left = fit(left, area.width.saturating_sub(line_width(&right) + 1));
    let gap = area
        .width
        .saturating_sub(line_width(&left) + line_width(&right));
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(usize::from(gap))));
    spans.extend(right);
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(theme.surface()),
        area,
    );
}

/// A pane's box. The one being driven has a heavy border in the accent colour, so it can
/// be told apart by shape as well as by colour.
fn pane_box(
    theme: Theme,
    focused: bool,
    area: Rect,
    title: &str,
    right: Vec<Span<'static>>,
) -> Block<'static> {
    // Two corners, and a space either side of the title.
    let room = area.width.saturating_sub(4);
    let aside = line_width(&right);
    // The right-hand title is the one that gives way: the left says what this box is.
    let aside_fits = aside > 0 && rows::display_width(title).min(12) + aside + 4 <= room;
    let title_room = room.saturating_sub(if aside_fits { aside + 4 } else { 0 });
    let title = Span::styled(
        format!(" {} ", rows::truncate(title, title_room)),
        theme.title(focused),
    );
    let mut block = Block::bordered()
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Rounded
        })
        .border_style(theme.pane(focused))
        .title(title);
    if aside_fits {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(right);
        spans.push(Span::raw(" "));
        block = block.title(Line::from(spans).right_aligned());
    }
    block
}

/// What the list is showing, in words.
fn breadcrumb(model: &Model) -> String {
    match model.query.scope {
        Scope::All => "All tasks".to_string(),
        Scope::DueSoon => "Due soon".to_string(),
        Scope::Favorites => "Favorites".to_string(),
        Scope::Project(id) => model
            .project(id)
            .map_or_else(|| format!("Project {id}"), |project| project.title.clone()),
        Scope::Label(id) => model
            .data
            .labels
            .iter()
            .find(|label| label.id == id)
            .map_or_else(
                || format!("Label {id}"),
                |label| format!("#{}", label.title),
            ),
    }
}

/// What sync is doing, in the two or three words a box's border has room for.
fn sync_mark(model: &Model) -> Span<'static> {
    let theme = model.theme;
    match (&model.status.sync, &model.status.last_sync) {
        (SyncStatus::Working { .. }, _) => Span::styled("⟳ syncing", theme.accent()),
        (SyncStatus::Failed { .. }, _) => Span::styled("⚠ offline", theme.error()),
        (SyncStatus::Idle, Some(at)) => Span::styled(
            format!("✓ {}", ago(model.now.duration_since(at))),
            theme.muted(),
        ),
        (SyncStatus::Idle, None) => Span::styled("not synced", theme.muted()),
    }
}

/// What sync is doing, in full.
fn sync_indicator(model: &Model) -> Vec<Span<'static>> {
    let theme = model.theme;
    match &model.status.sync {
        SyncStatus::Working { detail } => {
            vec![Span::styled(format!("⟳ {detail} "), theme.accent())]
        }
        SyncStatus::Failed { message } => vec![Span::styled(
            format!("⚠ offline — {} ", rows::truncate(message, 30)),
            theme.error(),
        )],
        SyncStatus::Idle => {
            let text = match &model.status.last_sync {
                Some(at) => format!("✓ synced {} ", ago(model.now.duration_since(at))),
                None => "not synced yet ".to_string(),
            };
            vec![Span::styled(text, theme.muted())]
        }
    }
}

/// A duration, the way a status line says it.
fn ago(elapsed: jiff::SignedDuration) -> String {
    let seconds = elapsed.as_secs().max(0);
    match seconds {
        0..=45 => "just now".to_string(),
        46..=5400 => format!("{}m ago", (seconds + 30) / 60),
        _ => format!("{}h ago", (seconds + 1800) / 3600),
    }
}

/// The project tree.
fn draw_sidebar(model: &Model, frame: &mut Frame, area: Rect) {
    let theme = model.theme;
    let focused = model.focus == Focus::Sidebar;
    frame.render_widget(pane_box(theme, focused, area, "Lists", Vec::new()), area);
    let inner = geometry::inside(area);

    let all = sidebar::rows(&model.data.projects, &model.data.counts, &model.sidebar);
    let lines: Vec<Line<'static>> = all
        .iter()
        .skip(model.sidebar.offset)
        .take(usize::from(inner.height))
        .map(|row| sidebar_line(row, model, focused, inner.width))
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn sidebar_line(row: &SidebarRow, model: &Model, focused: bool, width: u16) -> Line<'static> {
    let theme = model.theme;
    match row {
        SidebarRow::Heading(text) => Line::from(Span::styled(format!(" {text}"), theme.heading())),
        SidebarRow::Target {
            target,
            title,
            open,
            alert,
            depth,
            has_children,
            collapsed,
        } => {
            let marker = if *has_children {
                if *collapsed {
                    "▸ "
                } else {
                    "▾ "
                }
            } else {
                "  "
            };
            let indent = "  ".repeat(usize::from(*depth));
            // Trailing space so the count does not sit against the pane's border.
            let count = if *open > 0 {
                format!(" {open} ")
            } else {
                "  ".to_string()
            };
            let room = width
                .saturating_sub(rows::display_width(&indent))
                .saturating_sub(rows::display_width(marker))
                .saturating_sub(rows::display_width(&count));
            let label = rows::truncate(title, room);
            let pad = usize::from(room.saturating_sub(rows::display_width(&label)));

            let selected = model.sidebar.selected == *target;
            let base = if selected {
                theme.selected(focused)
            } else {
                theme.text()
            };
            let line = Line::from(vec![
                Span::styled(format!("{indent}{marker}{label}"), base),
                Span::styled(" ".repeat(pad), base),
                Span::styled(
                    count,
                    match (selected, *alert) {
                        (true, _) => base,
                        (false, true) => theme.error(),
                        (false, false) => theme.muted(),
                    },
                ),
            ]);
            if selected {
                line.style(base)
            } else {
                line
            }
        }
    }
}

/// The task list: a box holding column headings, then rows under due-date headings.
fn list(model: &Model, frame: &mut Frame, frames: &geometry::Frames) {
    let theme = model.theme;
    let focused = model.focus == Focus::List;
    let more = if model.data.truncated { "+" } else { "" };
    let title = format!("{} · {}{more}", breadcrumb(model), model.data.tasks.len());
    let aside = if frames.compact() {
        // No strip above to say it, so the box does.
        vec![sync_mark(model)]
    } else {
        vec![Span::styled(sorted_by(model), theme.muted())]
    };
    frame.render_widget(
        pane_box(theme, focused, frames.list, &title, aside),
        frames.list,
    );

    let columns = rows::measure(model.layout(), frames.list_text_width());
    let heading = frames.list_heading();
    if heading.height > 0 {
        let cells = columns.iter().enumerate().map(|(index, column)| {
            let text = rows::truncate(&column.heading, column.width);
            let cell = vec![Span::styled(text, theme.title(false))];
            align(cell, column, index + 1 == columns.len())
        });
        let line = bar(interleave(cells.collect()), heading.width, theme.panel());
        frame.render_widget(Paragraph::new(line), heading);
    }

    let body = frames.list_body();
    if body.height == 0 {
        return;
    }
    if let Some(message) = empty_message(model) {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(" {message}"),
                theme.muted(),
            ))),
            body,
        );
        return;
    }

    // Only the visible window is laid out. Everything below is arithmetic on rows that
    // will actually be drawn.
    let window: Vec<_> = model
        .data
        .tasks
        .iter()
        .skip(model.list.offset)
        .take(usize::from(body.height))
        .cloned()
        .collect();
    let context = row_context(model);
    let rendered = rows::render(&window, &columns, context);

    // How far the first task drawn is below its heading. Counted from there rather than from
    // the top of the screen, a task keeps its stripe while the list scrolls.
    let tasks = &model.data.tasks;
    let mut below = (1..=model.list.offset)
        .rev()
        .take_while(|at| match (tasks.get(at - 1), tasks.get(*at)) {
            (above, Some(task)) => !context.headed(above, task),
            _ => false,
        })
        .count();

    let mut lines: Vec<Line<'static>> = Vec::new();
    for (index, (task, row)) in window.iter().zip(&rendered).enumerate() {
        let above = index.checked_sub(1).and_then(|above| window.get(above));
        if context.headed(above, task) {
            lines.push(group_heading(model, task, body.width));
            if above.is_some() {
                below = 0;
            }
        }
        let shade = if below % 2 == 1 {
            theme.stripe()
        } else {
            Style::new()
        };
        below += 1;
        let selected = model.list.selected == Some(row.task);
        for spans in row_lines(row, &columns) {
            lines.push(if selected {
                highlight(spans, body.width, theme.selected(focused))
            } else {
                bar(spans, body.width, shade)
            });
        }
        if lines.len() >= usize::from(body.height) {
            break;
        }
    }
    lines.truncate(usize::from(body.height));
    frame.render_widget(Paragraph::new(lines), body);
}

/// The heading over a run of tasks due in the same stretch: a mark, its name, how many.
fn group_heading(model: &Model, task: &Task, width: u16) -> Line<'static> {
    let theme = model.theme;
    let groups = DueGroups::new(&model.now);
    let group = groups.of(task.due_date.get());
    let count = model
        .data
        .tasks
        .iter()
        .filter(|task| groups.of(task.due_date.get()) == group)
        .count();
    let (name, style) = match group {
        // Finished tasks are in the list too, and a finished task is not overdue.
        DueGroup::Overdue if model.query.include_done => ("Earlier", theme.heading()),
        DueGroup::Overdue => ("Overdue", theme.group(group)),
        DueGroup::Today => ("Today", theme.group(group)),
        DueGroup::Week => ("This week", theme.group(group)),
        DueGroup::Later => ("Later", theme.group(group)),
        DueGroup::None => ("No date", theme.group(group)),
    };
    let mut line = bar(
        vec![
            Span::styled(format!(" {name}"), style),
            Span::styled(format!(" {count}"), theme.muted()),
        ],
        width,
        theme.surface(),
    );
    if let Some(edge) = line.spans.first_mut() {
        *edge = Span::styled("▌", style);
    }
    line
}

/// What the list is sorted by, for the corner of its box.
fn sorted_by(model: &Model) -> String {
    let sort = if model.query.scope == Scope::DueSoon {
        TaskSort::default()
    } else {
        model.query.sort
    };
    let name = match sort.order {
        TaskOrder::DueDate => "due date",
        TaskOrder::Priority => "priority",
        TaskOrder::Title => "title",
        TaskOrder::Position => "position",
        TaskOrder::StartDate => "start date",
        TaskOrder::Created => "created",
        TaskOrder::Updated => "updated",
        TaskOrder::Status => "status",
        TaskOrder::PercentDone => "progress",
        TaskOrder::Id => "ID",
    };
    let order = if sort.descending { ", reversed" } else { "" };
    format!("by {name}{order}")
}

/// A line inset by one column and filled out to `width`, on `style`.
fn bar(spans: Vec<Span<'static>>, width: u16, style: Style) -> Line<'static> {
    let used = line_width(&spans) + 1;
    let mut all = vec![Span::raw(" ")];
    all.extend(spans);
    all.push(Span::raw(
        " ".repeat(usize::from(width.saturating_sub(used))),
    ));
    Line::from(all).style(style)
}

/// A selected line: every span takes the one style, keeping only a finished task's strike.
fn highlight(spans: Vec<Span<'static>>, width: u16, style: Style) -> Line<'static> {
    let mut line = bar(spans, width, style);
    for span in &mut line.spans {
        let struck = span.style.add_modifier & Modifier::CROSSED_OUT;
        span.style = style.add_modifier(struck);
    }
    line
}

/// What to say when there is nothing to draw.
///
/// "Loading" and "nothing here" are different facts and the user can tell them apart.
fn empty_message(model: &Model) -> Option<String> {
    if let Some(error) = &model.data.error {
        return Some(format!("Could not read the local store: {error}"));
    }
    if !model.data.tasks.is_empty() {
        return None;
    }
    Some(if model.data.loading {
        "Loading…".to_string()
    } else if model.query.search.is_some() {
        "Nothing matches that search.".to_string()
    } else if model.query.include_done {
        "No tasks here.".to_string()
    } else {
        "No open tasks here. Press z d to include completed ones.".to_string()
    })
}

/// One row's worth of lines, cells laid side by side.
fn row_lines(row: &rows::RenderedRow, columns: &[MeasuredColumn]) -> Vec<Vec<Span<'static>>> {
    (0..row.height)
        .map(|index| {
            let cells = columns.iter().enumerate().map(|(at, column)| {
                let cell = row
                    .cells
                    .get(at)
                    .and_then(|lines| lines.get(usize::from(index)))
                    .cloned()
                    .unwrap_or_default()
                    .spans;
                align(cell, column, at + 1 == columns.len())
            });
            interleave(cells.collect())
        })
        .collect()
}

/// Pad a cell to its column. A due date in the last column sits against the right edge.
fn align(mut cell: Vec<Span<'static>>, column: &MeasuredColumn, last: bool) -> Vec<Span<'static>> {
    let gap = usize::from(column.width.saturating_sub(line_width(&cell)));
    let gap = Span::raw(" ".repeat(gap));
    if last && column.column == Column::DueDate {
        cell.insert(0, gap);
    } else {
        cell.push(gap);
    }
    cell
}

/// The selected task, in more detail than a row can hold.
fn preview(model: &Model, frame: &mut Frame, area: Rect) {
    let theme = model.theme;
    let focused = model.focus == Focus::Preview;
    let inner = geometry::inside(area);

    let Some(task) = model.selected_task() else {
        return;
    };
    // Clamped here too, not only in `update`: a resize or a shorter task can leave a
    // scroll that was in range past the end of what is now there. Rendered once a frame:
    // unscrolled, only what fits is laid out; scrolled, the whole description is, and the
    // clamp comes from those same lines rather than from a second render.
    let height = usize::from(inner.height);
    let wanted = usize::from(model.list.preview_scroll);
    let budget = if wanted == 0 { height } else { usize::MAX };
    let (lines, comments) = preview_lines(model, task, inner, budget);
    let scroll = wanted.min(lines.len().saturating_sub(height));

    // The project gives way before the identifier, which is the half people quote.
    let id = task.display_identifier();
    let title = match model.project(task.project_id) {
        Some(project) => {
            let room = area.width.saturating_sub(rows::display_width(&id) + 7);
            format!("{} · {id}", rows::truncate(&project.title, room))
        }
        None => id,
    };
    frame.render_widget(pane_box(theme, focused, area, &title, Vec::new()), area);
    let scrolled: Vec<Line<'static>> = lines.into_iter().skip(scroll).collect();
    frame.render_widget(Paragraph::new(scrolled), inner);

    // The rule over the comments runs into the border on both sides.
    let row = comments.and_then(|at| at.checked_sub(scroll));
    if let Some(row) = row.filter(|row| *row < height) {
        let y = inner.y + u16::try_from(row).unwrap_or(0);
        let ends = if focused {
            ("┠", "┨")
        } else {
            ("├", "┤")
        };
        let buffer = frame.buffer_mut();
        buffer.set_string(area.x, y, ends.0, theme.pane(focused));
        buffer.set_string(inner.right(), y, ends.1, theme.pane(focused));
    }
}

/// Where the preview's content is drawn: the pane less its border.
fn preview_inner(model: &Model) -> Option<Rect> {
    model.frames().preview.map(geometry::inside)
}

/// The furthest the preview can scroll: its last line at the bottom of the pane.
///
/// `update` clamps to this and `view` draws with it, from the same lines, so `j` stops
/// where the content does and `G` lands there.
#[must_use]
pub(crate) fn preview_max_scroll(model: &Model) -> u16 {
    let (Some(task), Some(inner)) = (model.selected_task(), preview_inner(model)) else {
        return 0;
    };
    let total = preview_lines(model, task, inner, usize::MAX).0.len();
    u16::try_from(total.saturating_sub(usize::from(inner.height))).unwrap_or(u16::MAX)
}

/// Every line the preview shows for `task`, up to `budget` of them, and which one is the
/// rule over its comments.
fn preview_lines(
    model: &Model,
    task: &Task,
    inner: Rect,
    budget: usize,
) -> (Vec<Line<'static>>, Option<usize>) {
    let theme = model.theme;
    let width = inner.width.saturating_sub(2);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for line in rows::wrap(&task.title, width, 3) {
        lines.push(Line::from(Span::styled(
            format!(" {line}"),
            theme.text().add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::default());

    let project = model
        .project(task.project_id)
        .map_or_else(String::new, |project| project.title.clone());
    lines.push(field(" Project", &project, theme.text(), theme));
    lines.push(field(
        " Due",
        &rows::relative_date(task.due_date.get(), &model.now),
        theme.due(task.due_date.get(), task.done, &model.now),
        theme,
    ));
    if let Some(start) = task.start_date.get() {
        let start = rows::relative_date(Some(start), &model.now);
        lines.push(field(" Start", &start, theme.text(), theme));
    }
    if task.has_priority() {
        lines.push(Line::from(vec![
            Span::styled(format!(" {:<9}", "Priority"), theme.muted()),
            Span::styled(
                format!(
                    "P{} · {}",
                    task.priority,
                    rows::priority_name(task.priority)
                ),
                theme.priority(task.priority),
            ),
        ]));
    }
    if !task.labels.is_empty() {
        let mut spans = vec![Span::styled(format!(" {:<9}", "Labels"), theme.muted())];
        spans.extend(rows::label_spans(task, width.saturating_sub(10), theme));
        lines.push(Line::from(spans));
    }
    if !task.assignees.is_empty() {
        let names: Vec<String> = task
            .assignees
            .iter()
            .map(|user| user.display_name().to_string())
            .collect();
        lines.push(field(" Assignees", &names.join(", "), theme.text(), theme));
    }

    // Rendered rather than stripped: `markdown::render` answers with styled, wrapped
    // lines whether the description is Markdown, plain text, or the HTML the web editor
    // stores. It runs in process, so this stays a pure call from `view`.
    let rendered = markdown::render(&task.description, width, theme);
    if !rendered.is_empty() {
        lines.push(Line::default());
        // Only what can be seen is laid out. Rendering is cheap -- a median description
        // is 118 bytes -- but pushing every line of a 17 KB one into a vector to draw the
        // dozen that fit is the same waste the task list already avoids.
        for line in rendered {
            if lines.len() >= budget {
                break;
            }
            // The pane insets everything by one column, which is why `width` above is
            // `inner.width - 1`. The rendered lines pay it the same way the title and
            // the fields do.
            let mut spans = vec![Span::raw(" ")];
            spans.extend(line.spans);
            lines.push(Line::from(spans));
        }
    }
    let mut rule = None;
    if !task.comments.is_empty() && lines.len() < budget {
        lines.push(Line::default());
        rule = Some(lines.len());
        let title = format!(" Comments · {} ", task.comments.len());
        let used = rows::display_width(&title) + 1 + 7 + 1;
        let gap = usize::from(inner.width.saturating_sub(used));
        lines.push(Line::from(vec![
            Span::styled("─", theme.border()),
            Span::styled(title, theme.title(false)),
            Span::styled("─".repeat(gap), theme.border()),
            Span::styled(" c ", theme.accent()),
            Span::styled("add ", theme.muted()),
            Span::styled("─", theme.border()),
        ]));
        lines.extend(comment_lines(model, task, width));
    }
    (lines, rule)
}

/// A task's comments, oldest first, inset by one column: who, when, then what they said.
fn comment_lines(model: &Model, task: &Task, width: u16) -> Vec<Line<'static>> {
    let theme = model.theme;
    let mut lines: Vec<Line<'static>> = Vec::new();
    for comment in &task.comments {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        let author = match &comment.author {
            // Typed here, and the server has not answered yet.
            _ if comment.id.get() <= 0 => "You".to_string(),
            Some(author) => author.display_name().to_string(),
            None => "Someone".to_string(),
        };
        let made = comment.created.get();
        let time = made.map_or_else(String::new, |at| {
            at.to_zoned_datetime(model.now.time_zone().clone())
                .strftime(" %-I:%M %p")
                .to_string()
        });
        lines.push(Line::from(vec![
            Span::styled(format!(" {author}"), theme.accent()),
            Span::styled(
                format!(" · {}{time}", rows::relative_date(made, &model.now)),
                theme.muted(),
            ),
        ]));
        for line in markdown::render(&comment.comment, width, theme) {
            let mut spans = vec![Span::raw(" ")];
            spans.extend(line.spans);
            lines.push(Line::from(spans));
        }
    }
    lines
}

/// The size asked for by the comments box, borders included.
const COMMENTS_SIZE: (u16, u16) = (76, 24);

/// The comments box: the thread's rows, and the thread itself.
///
/// The last two rows inside the border are the rule and the line being typed.
fn comment_thread(model: &Model, state: &CommentsState, inner: Rect) -> (Rect, Vec<Line<'static>>) {
    let area = Rect {
        height: inner.height.saturating_sub(2),
        ..inner
    };
    let lines = model
        .data
        .tasks
        .iter()
        .find(|task| task.id == state.task)
        .map(|task| comment_lines(model, task, area.width.saturating_sub(2)))
        .unwrap_or_default();
    (area, lines)
}

/// The furthest the open comments box can scroll up, or 0 when it is not open.
#[must_use]
pub(crate) fn comments_max_scroll(model: &Model) -> u16 {
    let Some(Modal::Comments(state)) = model.modals.last() else {
        return 0;
    };
    let (width, height) = model.size;
    let screen = Rect::new(0, 0, width, height);
    let inner = Block::bordered().inner(centered(screen, COMMENTS_SIZE.0, COMMENTS_SIZE.1));
    let (area, lines) = comment_thread(model, state, inner);
    u16::try_from(lines.len().saturating_sub(usize::from(area.height))).unwrap_or(u16::MAX)
}

fn comments_body(model: &Model, state: &CommentsState, frame: &mut Frame, inner: Rect) {
    let theme = model.theme;
    let (area, lines) = comment_thread(model, state, inner);
    if lines.is_empty() {
        let task = model.data.tasks.iter().find(|task| task.id == state.task);
        let empty = match task.map(|task| task.comment_count) {
            None => "This task is no longer in the list.",
            Some(Some(_)) => "No comments yet",
            // A task the server has never described the comments of.
            Some(None) => {
                "No comments received. If this stays after a sync, your API token may lack the \
                 tasks_comments permission."
            }
        };
        let empty: Vec<Line<'static>> = rows::wrap(empty, area.width.saturating_sub(2), 4)
            .into_iter()
            .map(|line| Line::from(Span::styled(format!(" {line}"), theme.muted())))
            .collect();
        frame.render_widget(Paragraph::new(empty), area);
    }
    let most = lines.len().saturating_sub(usize::from(area.height));
    let from = most.saturating_sub(usize::from(state.up));
    let shown: Vec<Line<'static>> = lines.into_iter().skip(from).collect();
    frame.render_widget(Paragraph::new(shown), area);

    let field = state.input.window(inner.width.saturating_sub(2));
    let typed = if state.input.value().is_empty() {
        Line::from(vec![
            Span::styled("> ", theme.accent()),
            Span::styled("Write a comment", theme.muted()),
        ])
    } else {
        input_line(&field, theme)
    };
    let foot = Rect {
        y: area.bottom(),
        height: inner.height.min(2),
        ..inner
    };
    let rule = Span::styled("─".repeat(usize::from(inner.width)), theme.border());
    frame.render_widget(Paragraph::new(vec![Line::from(rule), typed]), foot);
    set_caret(frame, inner, inner.x + 2 + field.caret_x, foot.y + 1);
}

fn field(name: &str, value: &str, style: Style, theme: Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{name:<10}"), theme.muted()),
        Span::styled(value.to_string(), style),
    ])
}

/// The most rows a toast may take, counting the status line itself.
///
/// A message worth reading is a long one -- a rejected write, a credential the server does
/// not accept -- and those were exactly the ones being cut. Three rows is 240 characters at
/// 80 columns and 135 at the 45 a phone terminal gives, which covers every message tui-do
/// or the server has produced so far. It is a cap rather than "however many it takes"
/// because a toast draws over the task list, and five seconds of message should not take
/// the screen.
const TOAST_MAX_ROWS: u16 = 3;

/// The rectangle a toast may draw in, given the status line.
///
/// It grows *upward*, over the bottom of the list, rather than making the list shorter.
/// `model.list.offset` is chosen in `update` and would not hear about a window that had
/// shrunk, so a shorter list would slide the selected task off the screen for as long as
/// the toast lived. Overdrawing costs a task row for five seconds and nothing else.
///
/// The column headings and at least one task row are always left visible, so the message
/// cannot swallow the pane it is reporting on.
fn toast_area(model: &Model, status: Rect) -> Rect {
    // The body's first two rows are a date heading and the task under it.
    let headroom = status
        .y
        .saturating_sub(model.frames().list_body().y + 1 + u16::from(model.groups().is_some()));
    let height = TOAST_MAX_ROWS.min(status.height.saturating_add(headroom));
    Rect {
        y: status.bottom().saturating_sub(height),
        height,
        ..status
    }
}

/// The strip across the bottom: where the keyboard is, anything about the list that is not
/// plain from looking at it, and the keys that work here.
fn status(model: &Model, frame: &mut Frame, area: Rect) {
    let theme = model.theme;
    if area.height == 0 {
        return;
    }
    // A toast takes the whole line. The hints are always true and one `?` away; a
    // transient message is neither, and cutting it in half loses exactly the part that
    // tells the user what to do about it.
    if let Some(toast) = &model.status.toast {
        let style = match toast.level {
            Level::Info => theme.accent(),
            Level::Warning => theme.warning(),
            Level::Error => theme.error(),
        };
        let rect = toast_area(model, area);
        let lines = rows::wrap(&toast.text, rect.width, rect.height);
        // Only as tall as the message actually needs. `wrap` never answers with more
        // lines than it was allowed, so this only ever shrinks the rectangle.
        let height = u16::try_from(lines.len())
            .unwrap_or(1)
            .clamp(1, rect.height.max(1));
        let rect = Rect {
            y: area.bottom().saturating_sub(height),
            height,
            ..rect
        };
        // The rows above the status line belong to the list, which drew first.
        frame.render_widget(Clear, rect);
        frame.render_widget(
            Paragraph::new(
                lines
                    .into_iter()
                    .map(|line| Line::from(Span::styled(line, style)))
                    .collect::<Vec<_>>(),
            )
            .style(theme.surface()),
            rect,
        );
        return;
    }

    let modal = model.modals.last();
    let chip = modal.map_or(
        match model.focus {
            Focus::Sidebar => "LISTS",
            Focus::List => "TASKS",
            Focus::Preview => "DETAILS",
        },
        Modal::chip,
    );
    let mut left = vec![
        Span::styled(format!(" {chip} "), theme.selected(true)),
        Span::raw(" "),
    ];
    let right = if modal.is_some() {
        Vec::new()
    } else {
        vec![
            Span::styled(
                keys_for(Action::Help),
                theme.accent().add_modifier(Modifier::BOLD),
            ),
            Span::styled(" help ", theme.muted()),
        ]
    };
    if !model.pending.is_empty() {
        // A chord in flight is visible, so a half-pressed `g` is never a mystery.
        let keys: Vec<String> = model.pending.iter().map(ToString::to_string).collect();
        left.push(Span::styled(
            format!("{} …", keys.join(" ")),
            theme.accent().add_modifier(Modifier::BOLD),
        ));
        left.push(Span::raw("  "));
    } else if modal.is_none() {
        for note in list_notes(model) {
            left.extend([note, Span::raw("  ")]);
        }
    }
    let room = area.width.saturating_sub(line_width(&right) + 1);
    for (key, does) in hints(model) {
        let hint = [
            Span::styled(key, theme.accent().add_modifier(Modifier::BOLD)),
            Span::styled(format!(" {does}  "), theme.muted()),
        ];
        // Whole hints only: half of one teaches nothing.
        if line_width(&left) + line_width(&hint) > room {
            break;
        }
        left.extend(hint);
    }
    strip(frame, area, left, right, theme);
}

/// What the footer has to say about the list before it says which keys work.
fn list_notes(model: &Model) -> Vec<Span<'static>> {
    let theme = model.theme;
    let mut notes = Vec::new();
    if model.data.truncated {
        notes.push(Span::styled("list capped", theme.warning()));
    }
    if model.status.failing > 0 {
        // "3 queued" while the server is refusing all three reads as progress. It is not,
        // and the count alone never goes down to say so.
        notes.push(Span::styled(
            format!(
                "{} queued ({} failing)",
                model.status.queued, model.status.failing
            ),
            theme.error(),
        ));
    } else if model.status.queued > 0 {
        notes.push(Span::styled(
            format!("{} queued", model.status.queued),
            theme.warning(),
        ));
    }
    if model.query.search.is_some() {
        notes.push(Span::styled("filtered", theme.accent()));
    }
    notes
}

/// The keys worth naming here, most useful first.
fn hints(model: &Model) -> Vec<(String, &'static str)> {
    if let Some(modal) = model.modals.last() {
        return modal
            .keys()
            .iter()
            .map(|(key, does)| ((*key).to_string(), *does))
            .collect();
    }
    if !model.pending.is_empty() {
        // Part way through a chord, the useful keys are the ones that finish it.
        let context = model.context();
        return KEYMAP
            .iter()
            .filter(|binding| binding.context == Context::Global || binding.context == context)
            .flat_map(|binding| binding.keys.iter().map(move |chord| (chord, binding.doc)))
            .filter_map(|(chord, doc)| {
                let rest = chord.strip_prefix(model.pending.as_slice())?;
                let keys: Vec<String> = rest.iter().map(ToString::to_string).collect();
                Some((keys.join(" "), doc))
            })
            .collect();
    }
    let mut actions: Vec<(Action, &'static str)> = Vec::new();
    if model.query.search.is_some() {
        // The way out of a narrowed view belongs where the user looks for it, which is
        // not the help modal.
        actions.push((Action::Back, "clear filter"));
    }
    let zoomed = model.zoom().is_some();
    if zoomed {
        actions.push((Action::ZoomPane, "all panes"));
    }
    let usual: &[_] = match model.focus {
        Focus::List => &[
            (Action::AddTask, "add"),
            (Action::EditTask, "edit"),
            (Action::ToggleDone, "done"),
            (Action::SetDue, "due"),
            (Action::Comments, "comments"),
            (Action::Search, "search"),
            (Action::NextMode, "light/dark"),
            (Action::NextColors, "colors"),
            (Action::Quit, "quit"),
            (Action::WidenPane, "wider"),
            (Action::NarrowPane, "narrower"),
            (Action::ZoomPane, "full window"),
        ],
        Focus::Sidebar => &[
            (Action::FocusNext, "tasks"),
            (Action::CollapseOrParent, "fold"),
            (Action::GotoProject, "go to list"),
            (Action::AddTask, "add"),
            (Action::Search, "search"),
            (Action::Quit, "quit"),
            (Action::WidenPane, "wider"),
            (Action::NarrowPane, "narrower"),
            (Action::ZoomPane, "full window"),
        ],
        Focus::Preview => &[
            (Action::MoveDown, "scroll"),
            (Action::EditTask, "edit"),
            (Action::Comments, "comments"),
            (Action::OpenUrl, "open link"),
            (Action::Quit, "quit"),
            (Action::WidenPane, "wider"),
            (Action::NarrowPane, "narrower"),
            (Action::ZoomPane, "full window"),
        ],
    };
    let resizes = [Action::WidenPane, Action::NarrowPane, Action::ZoomPane];
    actions.extend(
        usual
            .iter()
            .filter(|(action, _)| !(zoomed && resizes.contains(action))),
    );
    actions
        .into_iter()
        .map(|(action, does)| (keys_for(action), does))
        .collect()
}

/// The first key that does `action`, read from the keymap so a hint cannot be out of date.
fn keys_for(action: Action) -> String {
    KEYMAP
        .iter()
        .find(|binding| binding.action == action)
        .map_or_else(String::new, Binding::first_keys)
}

/// Draw one modal over whatever is underneath.
fn draw_modal(model: &Model, modal: &Modal, frame: &mut Frame) {
    let theme = model.theme;

    // The search is a prompt, not a box. It filters as it is typed, so a panel in the
    // middle of the screen would cover the very list the user is watching change.
    if let Modal::Search(state) = modal {
        search_prompt(model, state, frame);
        return;
    }
    if let Modal::Add(state) = modal {
        add_prompt(model, state, frame);
        return;
    }
    if let Modal::Due(state) = modal {
        due_prompt(model, state, frame);
        return;
    }

    let rows = match modal {
        Modal::Help(state) => help_rows(state.context),
        _ => Vec::new(),
    };
    let help = matches!(modal, Modal::Help(_)).then(|| help_layout(&rows, frame.area()));
    let (width, height) = match modal {
        // Sized to what it has to say, so adding a binding cannot silently push the last
        // one off the bottom -- which is exactly what binding Esc did. How wide, and
        // whether that is one column or two, depends on the terminal: see `help_layout`.
        Modal::Help(_) => help.map_or((64, 0), |layout| (layout.width, layout.height)),
        // Both draw as prompts and return before this is reached; the arm exists so
        // adding a modal is a compile error until it has been given a size.
        Modal::Search(_) | Modal::Add(_) | Modal::Due(_) => (60, 3),
        Modal::Picker(_) | Modal::Labels(_) => (60, 16),
        Modal::Comments(_) => COMMENTS_SIZE,
        // Two fields, the line that says why the last Enter was refused, the names that
        // line cannot fit, and the border. Both hint rows are always drawn: one holds the
        // refusal when there is one, so the box does not resize under the user as they
        // type, and the other is the palette, which is only useful before a mistake. A
        // terminal too short for the last row loses the names and keeps the reason,
        // because `centered` clips from the bottom.
        Modal::LabelEdit(_) => (60, 6),
        // One row per name the user typed and cannot have, plus the border, a blank line
        // and the row that says what is happening. That row is always drawn -- it holds
        // the reason before the answer and "Creating…" after it -- so the box does not
        // resize under a user who has just pressed a key.
        Modal::ConfirmLabels(state) => (
            60,
            u16::try_from(state.unknown.len())
                .unwrap_or(u16::MAX)
                .saturating_add(4),
        ),
        // One row per priority plus the field and the border: the whole range is on
        // screen at once, which is the point of a fixed scale.
        Modal::Priority(_) => (44, MAX_PRIORITY as u16 + 4),
        // Sized to what was configured, plus the border: a menu that cut off the last
        // quick action would be a menu that hid the key the user was reaching for.
        Modal::QuickActions(state) => (48, state.rows.len() as u16 + 2),
        // Three lines of why, the moved keys, three lines of what to press, two blank
        // separators and the border. Narrow enough for a phone-sized terminal, so the
        // notice does not clip the one screen it has to be read on.
        Modal::KeysChanged(_) => (45, KeysChangedState::moves().len() as u16 + 10),
        // One line per field, the description given room to be a description, plus the
        // border. Sized to its content for the same reason the help modal
        // is: a fixed height is how a row goes missing.
        Modal::Edit(_) => {
            let (width, lines) = model.panes.widths.edit_size(model.size);
            (width, lines + EDIT_CHROME)
        }
    };
    let area = centered(frame.area(), width, height);
    let truncated = help.is_some_and(|layout| area.height < layout.height);
    // The help names the build too, for a terminal whose header has no room to.
    let name = match modal {
        Modal::Help(_) if !model.version.is_empty() => {
            format!("{} · {}", modal.title(), model.version)
        }
        _ => modal.title(),
    };
    let title = if truncated {
        // On a terminal too short to hold it, the title says so rather than leaving the
        // reader to guess that the list continues.
        format!("{name} — j/k scrolls")
    } else {
        name
    };
    let block = pane_box(theme, true, area, &title, Vec::new());
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);

    match modal {
        Modal::Help(state) => {
            let layout = help.unwrap_or_else(|| help_layout(&rows, frame.area()));
            help_body(&rows, layout, state.offset, frame, inner, theme);
        }
        // Drawn as prompts above, never as boxes.
        Modal::Search(_) | Modal::Add(_) | Modal::Due(_) => {}
        Modal::Edit(state) => {
            let (_, lines) = model.panes.widths.edit_size(model.size);
            edit_body(state, lines, frame, inner, theme);
        }
        Modal::Picker(picker) => {
            picker_body(picker, frame, inner, theme);
        }
        Modal::Priority(state) => priority_body(state, frame, inner, theme),
        Modal::Labels(state) => labels_body(state, frame, inner, theme),
        Modal::Comments(state) => comments_body(model, state, frame, inner),
        Modal::LabelEdit(state) => label_edit_body(state, frame, inner, theme),
        Modal::ConfirmLabels(state) => confirm_labels_body(state, frame, inner, theme),
        Modal::QuickActions(state) => quick_actions_body(state, frame, inner, theme),
        Modal::KeysChanged(_) => keys_changed_body(frame, inner, theme),
    }
}

/// The gap between the help modal's two columns.
const HELP_GUTTER: u16 = 3;
/// The two spaces a binding's keys are indented by.
const HELP_INDENT: usize = 2;
/// What a binding's keys are padded out to before its description begins.
const HELP_KEYS_WIDTH: usize = 12;
/// The narrowest a help column is drawn, which is what it was before it could be two.
const HELP_MIN_COLUMN: u16 = 62;

/// How the help modal is laid out.
///
/// The one decision in this file that depends on the terminal rather than only on the
/// model, which is why it is a value computed here and not a field somewhere: `view` is
/// still a pure function of a `Model` and a size.
#[derive(Debug, Clone, Copy)]
struct HelpLayout {
    /// Where the second column starts, or `None` for a single column.
    split: Option<usize>,
    /// Outer width, borders included.
    width: u16,
    /// Outer height, borders included.
    height: u16,
}

/// Choose between one column and two.
///
/// One column is the better read whenever it fits: the bindings run top to bottom in the
/// order the keymap declares them, and nothing has to be looked for twice. Two is for
/// when it does not — thirty-five bindings and four headings need forty-four rows, so a
/// forty-row terminal scrolls, and a *help* screen is the worst place to have to scroll
/// to find `q  Quit`. A hundred and twenty columns has room for both halves side by
/// side, so on that terminal the whole reference is on screen at once.
fn help_layout(rows: &[HelpRow], screen: Rect) -> HelpLayout {
    let column = help_column_width(rows);
    let single = HelpLayout {
        split: None,
        // Never narrower than the single column always was: a keymap that lost its
        // longest description should not make the box visibly shrink. The folded form
        // takes the measured width instead, because two columns at the floor would not
        // fit the terminal this exists for.
        width: column.max(HELP_MIN_COLUMN) + 2,
        height: u16::try_from(rows.len())
            .unwrap_or(u16::MAX)
            .saturating_add(2),
    };
    if single.height <= screen.height {
        return single;
    }
    let width = column * 2 + HELP_GUTTER + 2;
    if width > screen.width {
        // Too narrow to fold, so it scrolls — which is what the title says it does.
        return single;
    }
    let split = help_split(rows);
    let (left, right) = help_columns(rows, split);
    if right.is_empty() {
        return single;
    }
    HelpLayout {
        split: Some(split),
        width,
        height: u16::try_from(left.len().max(right.len()))
            .unwrap_or(u16::MAX)
            .saturating_add(2),
    }
}

/// How wide one column of help has to be to hold every row whole.
fn help_column_width(rows: &[HelpRow]) -> u16 {
    let widest = rows
        .iter()
        .map(|row| match row {
            HelpRow::Heading(text) => usize::from(rows::display_width(text)),
            HelpRow::Binding(binding) => {
                HELP_INDENT
                    + usize::from(rows::display_width(&binding.keys_display())).max(HELP_KEYS_WIDTH)
                    + usize::from(rows::display_width(binding.doc))
            }
            HelpRow::Blank => 0,
        })
        .max()
        .unwrap_or(0);
    u16::try_from(widest).unwrap_or(u16::MAX)
}

/// Where to fold the rows into two columns.
///
/// Only ever at a heading, so a section is never cut in half across the gutter — the
/// reader would have no way to tell that the four bindings at the top of the right
/// column belong to the heading at the foot of the left one.
fn help_split(rows: &[HelpRow]) -> usize {
    let mut best = rows.len();
    let mut closest = usize::MAX;
    for (index, row) in rows.iter().enumerate().skip(1) {
        if !matches!(row, HelpRow::Heading(_)) {
            continue;
        }
        let distance = index.abs_diff(rows.len() - index);
        if distance < closest {
            closest = distance;
            best = index;
        }
    }
    best
}

/// The rows either side of the fold.
fn help_columns(rows: &[HelpRow], split: usize) -> (&[HelpRow], &[HelpRow]) {
    let (left, right) = rows.split_at(split.min(rows.len()));
    // The blank that separated the two sections is the gutter now, and leaving it at the
    // foot of the left column would make the box a row taller for nothing.
    let left = match left.last() {
        Some(HelpRow::Blank) => &left[..left.len() - 1],
        _ => left,
    };
    (left, right)
}

/// Draw the help modal's rows, in one column or two.
fn help_body(
    rows: &[HelpRow],
    layout: HelpLayout,
    offset: usize,
    frame: &mut Frame,
    area: Rect,
    theme: Theme,
) {
    let Some(split) = layout.split else {
        help_column(rows, offset, frame, area, theme);
        return;
    };
    let (left, right) = help_columns(rows, split);
    let width = area.width.saturating_sub(HELP_GUTTER) / 2;
    help_column(left, offset, frame, Rect { width, ..area }, theme);
    help_column(
        right,
        offset,
        frame,
        Rect {
            x: area.x + width + HELP_GUTTER,
            width: area.width.saturating_sub(width + HELP_GUTTER),
            ..area
        },
        theme,
    );
}

/// Draw one column of help, scrolled to `offset`.
fn help_column(rows: &[HelpRow], offset: usize, frame: &mut Frame, area: Rect, theme: Theme) {
    // Clamped to what is actually left below, so scrolling stops with the last row at the
    // foot of the box rather than carrying on until the box is empty. The modal's own
    // bound counts every row, which is right for one column and one column too many for
    // two.
    let last = rows.len().saturating_sub(area.height as usize);
    let lines: Vec<Line<'static>> = rows
        .iter()
        .skip(offset.min(last))
        .map(|row| match row {
            HelpRow::Heading(text) => {
                Line::from(Span::styled((*text).to_string(), theme.heading()))
            }
            HelpRow::Binding(binding) => Line::from(vec![
                Span::styled(
                    format!(
                        "{:indent$}{:<width$}",
                        "",
                        binding.keys_display(),
                        indent = HELP_INDENT,
                        width = HELP_KEYS_WIDTH
                    ),
                    theme.accent(),
                ),
                Span::styled(binding.doc.to_string(), theme.text()),
            ]),
            HelpRow::Blank => Line::default(),
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

/// Where a scrolling list has to start so `selected` is on screen.
///
/// Every modal that holds a list is sized to its content, and `centered` then clips it to
/// whatever the terminal actually has. On a short window that clipping used to take the
/// bottom rows away with nothing to scroll them back: the highlight moved off the edge
/// and the arrow keys read as doing nothing at all, because the one thing on screen that
/// would have shown otherwise was gone.
fn scrolled_to(selected: usize, count: usize, height: usize) -> usize {
    if height == 0 || count <= height {
        return 0;
    }
    let last_start = count - height;
    // Keep the highlight one row inside the edge where there is room, so there is always
    // a hint that the list continues.
    selected.saturating_sub(height - 1).min(last_start)
}

/// The priority field: every level on screen, with the one in force marked.
fn priority_body(state: &PriorityState, frame: &mut Frame, area: Rect, theme: Theme) {
    let mut lines = vec![Line::from(vec![
        Span::styled("> ", theme.accent()),
        Span::styled(state.typed.clone(), theme.text()),
    ])];
    // The field occupies the first line, so the rows have one less than the box.
    let rows = usize::from(area.height).saturating_sub(1);
    let first = scrolled_to(state.selected.clamp(0, MAX_PRIORITY) as usize, 6, rows);
    for value in (first as i64)..=MAX_PRIORITY {
        let selected = value == state.selected;
        let style = if selected {
            theme.selected(true)
        } else {
            // Priority 4 and 5 are the colours the list column uses, so the scale reads
            // the same here as it does on the row.
            theme.priority(value)
        };
        let hint = if value == state.current {
            "current"
        } else {
            ""
        };
        let left = format!(" {value}  {}", rows::priority_name(value));
        let room = area.width.saturating_sub(rows::display_width(hint) + 2);
        let gap = usize::from(room.saturating_sub(rows::display_width(&left))) + 1;
        lines.push(Line::from(vec![
            Span::styled(left, style),
            Span::styled(" ".repeat(gap), style),
            Span::styled(
                hint.to_string(),
                if selected { style } else { theme.muted() },
            ),
        ]));
    }
    lines.truncate(usize::from(area.height));
    frame.render_widget(Paragraph::new(lines), area);
    let cursor = rows::display_width(&state.typed);
    set_caret(
        frame,
        area,
        area.x.saturating_add(2).saturating_add(cursor),
        area.y,
    );
}

/// The due-date prompt, on the status line.
///
/// A prompt rather than a box for the same reason the search is one: the task it is about
/// is in the list, and a panel in the middle of the screen would cover it. The right-hand
/// side shows what the parser made of the text, so `next friday` can be checked before
/// Enter commits to it.
fn due_prompt(model: &Model, state: &DueState, frame: &mut Frame) {
    let theme = model.theme;
    let area = model.frames().status;
    if area.height == 0 {
        return;
    }

    let typed = state.input.value().trim();
    let right = if typed.is_empty() {
        vec![Span::styled(
            "empty clears the date   Enter:set  Esc:cancel",
            theme.muted(),
        )]
    } else {
        match tui_do_core::quickadd::parse_due(typed, &model.now) {
            // What Enter would answer, said before it is pressed: the prompt refuses a date
            // the server cannot store (`quickadd::date_refusal`), so it is not offered.
            Some(due) if tui_do_core::quickadd::date_refusal("due", due).is_some() => {
                vec![Span::styled(
                    "Vikunja cannot store that date   C-u:clear  Esc:cancel",
                    theme.muted(),
                )]
            }
            Some(due) => vec![
                Span::styled(
                    rows::relative_date(Some(due), &model.now),
                    theme.due(Some(due), false, &model.now),
                ),
                Span::styled("  Enter:set  C-u:clear  Esc:cancel", theme.muted()),
            ],
            // Named as not-understood while it is still being typed, because half of
            // `tomorrow` is not a date either and the user is mid-word.
            None => vec![Span::styled(
                "not a date yet   C-u:clear  Esc:cancel",
                theme.muted(),
            )],
        }
    };
    prompt_line(frame, area, "due ", &state.input, right, theme);
}

/// The footer of the label form: the two keys the modal handles itself.
///
/// The only place either is ever advertised. Both are modal-local -- the modal stack
/// takes every key before `KEYMAP` is consulted -- so the help modal, which is rendered
/// from that table, cannot know about them. Each is shown exactly when it would do
/// something, which is also when the user is looking for it: `C-n` when what has been
/// typed is a name no label has, `C-e` when there is a row under the cursor to rename.
fn labels_offer(state: &LabelsState, theme: Theme, width: u16) -> Option<Line<'static>> {
    /// What each hint is keyed and worded as. The pair is the single source of both the
    /// spans below and the width they are measured at, so a rewording cannot leave the
    /// truncation sized for the old text.
    const CREATE: (&str, &str) = (" C-n ", "creates");
    const EDIT: (&str, &str) = (" C-e ", "edits");
    /// What separates them when both are on the row.
    const GAP: &str = " ";

    /// The row a hint spends before its title: the key, the verb, and the quotes the
    /// title is written inside. Measured from the very string that gets rendered, with
    /// the title left out.
    fn chrome((key, verb): (&str, &str)) -> u16 {
        rows::display_width(key) + rows::display_width(&format!("{verb} \"\""))
    }

    let creatable = state.creatable().map(ToString::to_string);
    let editable = state.current().map(|label| label.title.clone());
    if creatable.is_none() && editable.is_none() {
        return None;
    }
    let mut spent = rows::display_width(GAP);
    if creatable.is_some() {
        spent += chrome(CREATE);
    }
    if editable.is_some() {
        spent += chrome(EDIT);
    }
    // What is left over, split between however many titles are on the row -- so a long
    // label cannot push the other key off the end of a line nobody can scroll.
    let titles = u16::from(creatable.is_some()) + u16::from(editable.is_some());
    let room = width.saturating_sub(spent) / titles.max(1);

    let mut spans: Vec<Span<'static>> = Vec::new();
    if let Some(title) = creatable {
        spans.push(Span::styled(CREATE.0.to_string(), theme.accent()));
        spans.push(Span::styled(
            format!("{} \"{}\"", CREATE.1, rows::truncate(&title, room)),
            theme.muted(),
        ));
    }
    if let Some(title) = editable {
        let key = if spans.is_empty() {
            EDIT.0.to_string()
        } else {
            format!("{GAP}{}", EDIT.0)
        };
        spans.push(Span::styled(key, theme.accent()));
        spans.push(Span::styled(
            format!("{} \"{}\"", EDIT.1, rows::truncate(&title, room)),
            theme.muted(),
        ));
    }
    Some(Line::from(spans))
}

/// The label form: every label, with the ones on the task ticked.
fn labels_body(state: &LabelsState, frame: &mut Frame, area: Rect, theme: Theme) {
    let offer = labels_offer(state, theme, area.width);
    // A row of its own, taken off the list rather than added to the box: `lines` is
    // truncated to the height at the end, and a full list would otherwise push the offer
    // off the bottom -- hiding the key precisely when it is being offered.
    let field = state.input.window(area.width.saturating_sub(2));
    let mut lines = vec![input_line(&field, theme)];
    let rows = usize::from(area.height).saturating_sub(1 + usize::from(offer.is_some()));
    let first = scrolled_to(state.selected, state.matches.len(), rows);
    for (position, index) in state.matches.iter().enumerate().skip(first) {
        let Some(label) = state.labels.get(*index) else {
            continue;
        };
        let selected = position == state.selected;
        let style = if selected {
            theme.selected(true)
        } else {
            theme.text()
        };
        // A box rather than a colour, so which labels are on the task survives a terminal
        // with no colour at all and a reader who cannot tell two of them apart.
        let tick = if state.is_chosen(label.id) {
            "[x] "
        } else {
            "[ ] "
        };
        let title = rows::truncate(&label.title, area.width.saturating_sub(5));
        lines.push(Line::from(Span::styled(
            pad(&format!(" {tick}{title}"), area.width),
            style,
        )));
    }
    if state.matches.is_empty() {
        lines.push(Line::from(Span::styled(
            if state.labels.is_empty() {
                // The case the deleted "No labels exist yet" toast used to cover. The
                // form opens on an empty pool now, and "nothing matches" over an empty
                // box reads as a broken filter rather than as an invitation.
                " no labels yet — type a name".to_string()
            } else {
                " nothing matches".to_string()
            },
            theme.muted(),
        )));
    }
    // Never below one: on a box clipped to a single row by a short terminal, what the
    // user is typing outranks the offer to create it.
    lines.truncate(
        usize::from(area.height)
            .saturating_sub(usize::from(offer.is_some()))
            .max(1),
    );
    lines.extend(offer);
    frame.render_widget(Paragraph::new(lines), area);
    place_cursor(frame, area, 2, &field);
}

/// The question: the names that do not exist, and why it is worth asking.
///
/// The reason is on screen rather than left to the user to remember, because the answer
/// only looks obvious from one side. `y` is the reflex, and what makes it the wrong
/// reflex -- that the pool is shared by every project, so the typo would follow them into
/// all of them -- is not something the task line they just typed says anywhere.
fn confirm_labels_body(state: &ConfirmLabelsState, frame: &mut Frame, area: Rect, theme: Theme) {
    let mut lines: Vec<Line<'static>> = state
        .unknown
        .iter()
        .map(|title| {
            Line::from(Span::styled(
                format!(" {}", rows::truncate(title, area.width.saturating_sub(1))),
                theme.text().add_modifier(Modifier::BOLD),
            ))
        })
        .collect();
    // Never below one: on a box clipped by a short terminal, the note that says what is
    // happening outranks the last of a long list of names.
    lines.truncate(usize::from(area.height).saturating_sub(2).max(1));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        format!(
            " {}",
            rows::truncate(state.note(), area.width.saturating_sub(1))
        ),
        theme.muted(),
    )));
    frame.render_widget(Paragraph::new(lines), area);
}

/// The label form: a title, a colour, and the colour worn as the user types it.
///
/// The chip is the reason the colour is a field rather than a prompt. Six hex digits are
/// not a colour anybody can read, and the label is about to be worn by every task that
/// carries it -- so it is shown in the colour it would have, in the same chip style the
/// list rows use.
/// The colour names, listed whole or not at all.
///
/// A list is only useful if it is the whole list: `red, blue, …` tells a reader there are
/// others without saying what they are, which is worse than not offering names at all. So
/// a terminal too narrow for every name gets the sentence instead, and the row above it
/// carries the rule either way. Measured against the very string that gets rendered, so a
/// name added to [`theme::COLOUR_NAMES`] cannot leave the choice sized for the old list.
fn colour_names(width: u16) -> String {
    let names: Vec<&str> = theme::COLOUR_NAMES.iter().map(|(name, _)| *name).collect();
    let listed = format!(" {}", names.join(" "));
    if rows::display_width(&listed) <= width {
        return listed;
    }
    " any of eight colour names".to_string()
}

fn label_edit_body(state: &LabelEditState, frame: &mut Frame, area: Rect, theme: Theme) {
    /// Room for the wider of the two field names plus its gap.
    const GUTTER: u16 = 10;

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut caret: Option<(u16, u16)> = None;
    for field in [LabelField::Title, LabelField::Colour] {
        let focused = state.field == field;
        let input = state.field(field);
        let room = area.width.saturating_sub(GUTTER + 1);
        // The label carries the focus, the same as the task form: which field has the
        // keyboard is readable without hunting for the caret.
        let name = Span::styled(
            format!(
                " {:<width$}",
                field.label(),
                width = usize::from(GUTTER) - 1
            ),
            if focused {
                theme.pane(true).add_modifier(Modifier::BOLD)
            } else {
                theme.muted()
            },
        );
        // Scrolled to the caret while focused, the same as the task form (BUG-32).
        let shown = if focused {
            let field = input.window(room);
            caret = Some((
                area.x + GUTTER + field.caret_x,
                area.y + u16::try_from(lines.len()).unwrap_or(0),
            ));
            field.text
        } else {
            rows::truncate(input.value(), room)
        };
        // The colour's field stops short, so what it looks like can be shown beside it.
        let room = room.min(if field == LabelField::Colour {
            24
        } else {
            room
        });
        let [text, rest] = value_spans(theme, focused, shown, room);
        let mut spans = vec![name, text, rest];
        if field == LabelField::Colour && state.colour_is_valid() {
            spans.push(Span::raw("  "));
            spans.push(Span::styled("● ", theme.label(state.colour())));
            spans.push(Span::styled(
                rows::truncate(state.typed_title(), 20),
                theme.muted(),
            ));
        }
        lines.push(Line::from(spans));
    }
    // Always a third row, holding the refusal or the rule it broke. A colour that is not
    // six hex digits is refused here rather than queued, because the server's answer
    // arrives minutes later and rolls the *whole* mutation back -- rename included.
    lines.push(match &state.error {
        Some(why) => Line::from(Span::styled(format!(" {why}"), theme.error())),
        None => Line::from(Span::styled(
            " a name or six hex digits, or empty to let tui-do pick".to_string(),
            theme.muted(),
        )),
    });
    lines.push(Line::from(Span::styled(
        colour_names(area.width),
        theme.muted(),
    )));
    frame.render_widget(Paragraph::new(lines), area);
    // After the widget, so the cursor is not painted over by it.
    if let Some((x, y)) = caret {
        set_caret(frame, area, x, y);
    }
}

/// The quick-action menu: one line per configured key.
fn quick_actions_body(state: &QuickActionsState, frame: &mut Frame, area: Rect, theme: Theme) {
    let lines: Vec<Line<'static>> = state
        .rows
        .iter()
        .map(|(key, doc)| {
            Line::from(vec![
                Span::styled(format!(" {key}  "), theme.accent()),
                Span::styled(doc.clone(), theme.text()),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

/// The startup notice: why the keys moved, which ones, and what to press now.
fn keys_changed_body(frame: &mut Frame, area: Rect, theme: Theme) {
    let mut lines: Vec<Line<'static>> = [
        " Keys now match Vikunja's web shortcuts",
        " as well as omavikunja, the Omarchy",
        " plugin, to maintain consistency.",
        "",
    ]
    .into_iter()
    .map(|text| Line::from(Span::styled(text, theme.text())))
    .collect();
    for (doc, before, after) in KeysChangedState::moves() {
        let was = if before.is_empty() {
            "new".to_string()
        } else {
            format!("was {before}")
        };
        lines.push(Line::from(vec![
            Span::styled(format!("   {after:<7}"), theme.accent()),
            Span::styled(format!("{doc:<25}"), theme.text()),
            Span::styled(was, theme.muted()),
        ]));
    }
    lines.push(Line::from(""));
    for (key, doc) in [
        ("o", "Open the release notes"),
        ("Enter", "Continue"),
        ("d", "Don't show this again"),
    ] {
        lines.push(Line::from(vec![
            Span::styled(format!("   {key:<7}"), theme.accent()),
            Span::styled(doc, theme.text()),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// The edit form: every field of one task, with the focused one marked.
fn edit_body(
    state: &EditState,
    description_lines: u16,
    frame: &mut Frame,
    area: Rect,
    theme: Theme,
) {
    const GUTTER: u16 = geometry::EDIT_GUTTER;

    let mut lines: Vec<Line<'static>> = Vec::new();
    // Where the terminal's own cursor goes. The focused field's label and underline say
    // *which* field has the keyboard; only a real caret says where in it the next
    // character lands, and a multi-line box without one is unreadable.
    let mut caret: Option<(u16, u16)> = None;
    // The focused field's rows, so a form taller than the terminal can scroll to it.
    let mut focused_rows = 0..0;
    for field in EditField::ALL {
        let focused = state.focus == field;
        let first_row = lines.len();
        let input = state.field(field);
        let width = area.width.saturating_sub(GUTTER + 1);

        // The label carries the focus, so the field being typed into is findable without
        // hunting for a cursor -- the same accent the focused pane uses.
        let label = Span::styled(
            format!(
                " {:<width$}",
                field.label(),
                width = usize::from(GUTTER) - 1
            ),
            if focused {
                theme.pane(true).add_modifier(Modifier::BOLD)
            } else {
                theme.muted()
            },
        );

        if input.is_multiline() {
            let (wrapped, (caret_row, caret_col)) = rows::edit_layout(
                input.value(),
                width,
                description_lines,
                input.cursor(),
                state.top,
            );
            if focused {
                caret = Some((
                    area.x + GUTTER + caret_col,
                    area.y + u16::try_from(lines.len()).unwrap_or(0) + caret_row,
                ));
            }
            for (index, text) in wrapped.iter().enumerate() {
                let gutter = if index == 0 {
                    label.clone()
                } else {
                    Span::raw(" ".repeat(usize::from(GUTTER)))
                };
                let [first, rest] = value_spans(theme, focused, text.clone(), width);
                lines.push(Line::from(vec![gutter, first, rest]));
            }
            // Keep the box a constant height whatever the description holds, so the
            // fields below it do not move as the user types.
            for _ in wrapped.len()..usize::from(description_lines) {
                let [_, rest] = value_spans(theme, focused, String::new(), width);
                let gutter = Span::raw(" ".repeat(usize::from(GUTTER)));
                lines.push(Line::from(vec![gutter, rest]));
            }
        } else {
            // The focused field scrolls to keep its caret in view (BUG-32); the others
            // show their start, cut with an ellipsis.
            let shown = if focused {
                let field = input.window(width);
                caret = Some((
                    area.x + GUTTER + field.caret_x,
                    area.y + u16::try_from(lines.len()).unwrap_or(0),
                ));
                field.text
            } else {
                rows::truncate(input.value(), width)
            };
            let [mut text, rest] = if shown.is_empty() && !focused {
                value_spans(theme, focused, "—".to_string(), width)
            } else {
                value_spans(theme, focused, shown.clone(), width)
            };
            if shown.is_empty() && !focused {
                text.style = text.style.patch(theme.muted());
            }
            lines.push(Line::from(vec![label, text, rest]));
        }
        if focused {
            focused_rows = first_row..lines.len();
        }
    }
    // A short terminal clips the box from the bottom, so the form scrolls to keep the
    // focused field on screen -- worked out from the focus alone, every frame, so the
    // view still only reads the model (Rule 1).
    let caret_row = caret.map(|(_, y)| usize::from(y.saturating_sub(area.y)));
    let offset = edit_scroll(focused_rows, caret_row, usize::from(area.height));
    let offset = u16::try_from(offset).unwrap_or(0);
    frame.render_widget(Paragraph::new(lines).scroll((offset, 0)), area);
    // After the widget, so the cursor is not painted over by it.
    if let Some((x, y)) = caret {
        if let Some(y) = y.checked_sub(offset) {
            set_caret(frame, area, x, y);
        }
    }
}

/// How many rows of the edit form to scroll past so the focused field is in view.
///
/// The whole field when it fits; when it does not, the row holding the caret.
fn edit_scroll(focused: std::ops::Range<usize>, caret: Option<usize>, height: usize) -> usize {
    if height == 0 {
        return 0;
    }
    let mut offset = focused.end.saturating_sub(height).min(focused.start);
    if let Some(caret) = caret {
        if caret >= offset + height {
            offset = caret + 1 - height;
        }
        offset = offset.min(caret);
    }
    offset
}

/// A form value filled out to `width`, marked while its field has the keyboard.
fn value_spans(theme: Theme, focused: bool, text: String, width: u16) -> [Span<'static>; 2] {
    let gap = usize::from(width.saturating_sub(rows::display_width(&text)));
    let style = theme.field(focused);
    [
        Span::styled(text, style),
        // Shaded with the value, but never underlined: that marks what was typed.
        Span::styled(" ".repeat(gap), style.remove_modifier(Modifier::UNDERLINED)),
    ]
}

/// The quick-add prompt, with what the parser made of it shown as it is typed.
///
/// The syntax is only worth having if it is visible before the task exists. Typing
/// `*urgent !3 +Legal tomorrow` and finding out afterwards what it meant is how magic
/// syntax gets a bad name.
fn add_prompt(model: &Model, state: &QuickAddInput, frame: &mut Frame) {
    let theme = model.theme;
    let area = model.frames().status;
    if area.height == 0 {
        return;
    }
    let input = &state.input;
    if let Some(aside) = state.aside() {
        add_aside(aside, area, frame, theme);
    }

    let parsed = tui_do_core::quickadd::parse(input.value(), &model.now);
    let mut summary: Vec<String> = Vec::new();
    if let Some(project) = &parsed.project {
        summary.push(format!("+{project}"));
    }
    for label in &parsed.labels {
        summary.push(format!("*{label}"));
    }
    if let Some(priority) = parsed.priority {
        summary.push(format!("P{priority}"));
    }
    if let Some(due) = parsed.due_date {
        summary.push(format!(
            "due {}",
            rows::relative_date(Some(due), &model.now)
        ));
    }
    if parsed.repeat.is_some() {
        summary.push("repeats".to_string());
    }

    let right = if input.value().is_empty() {
        // Nothing typed yet is exactly when the syntax is worth showing. There is no
        // order to remember -- the parser takes these anywhere in the line -- so the
        // legend is the whole of what there is to learn.
        vec![Span::styled(
            "*label  +project  !1-5  @user  a date   Tab  ?:help  Esc:cancel",
            theme.muted(),
        )]
    } else if let Some(open) = crate::assist::unclosed(input.value()) {
        vec![
            Span::styled(open.hint(), theme.warning()),
            Span::styled("  Esc:cancel", theme.muted()),
        ]
    } else if summary.is_empty() {
        vec![Span::styled("Enter:add  Esc:cancel", theme.muted())]
    } else {
        vec![
            Span::styled(summary.join(" · "), theme.accent()),
            Span::styled("  Enter:add  Esc:cancel", theme.muted()),
        ]
    };
    prompt_line(frame, area, "+ ", input, right, theme);
}

/// What Tab listed or `?` explained, in the rows just above the add prompt.
///
/// Over the list rather than in a box, because it belongs to the line being typed and
/// goes away on the next key.
fn add_aside(aside: &Aside, prompt: Rect, frame: &mut Frame, theme: Theme) {
    let rows = usize::from(prompt.y.min(ADD_ASIDE_ROWS));
    let lines = aside.lines(prompt.width, rows);
    let height = u16::try_from(lines.len()).unwrap_or(u16::MAX).min(prompt.y);
    let area = Rect {
        x: prompt.x,
        y: prompt.y - height,
        width: prompt.width,
        height,
    };
    let lines: Vec<Line> = lines
        .into_iter()
        .enumerate()
        .map(|(row, line)| {
            let style = if row == 0 {
                theme.accent()
            } else {
                theme.text()
            };
            Line::from(Span::styled(line, style))
        })
        .collect();
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines), area);
}

/// How many rows the add prompt's matches or help may take above it.
const ADD_ASIDE_ROWS: u16 = 8;

/// The search prompt, along the status line, with a live count of what matches.
fn search_prompt(model: &Model, state: &SearchState, frame: &mut Frame) {
    let theme = model.theme;
    let area = model.frames().status;
    if area.height == 0 {
        return;
    }

    let count = if model.data.loading {
        String::new()
    } else if state.input.value().is_empty() {
        format!("{} tasks", model.data.tasks.len())
    } else if model.data.tasks.len() == 1 {
        "1 match".to_string()
    } else {
        format!("{} matches", model.data.tasks.len())
    };
    let right = vec![Span::styled(
        format!("{count}  Enter:keep  Esc:cancel"),
        theme.muted(),
    )];
    prompt_line(frame, area, "/", &state.input, right, theme);
}

/// A prompt on the status line: the prompt, the field, and `right` pushed to the far end.
///
/// The field gets whatever `right` and the prompt leave, less one column of gap, and is
/// windowed into it so the caret is always on screen (BUG-32).
fn prompt_line(
    frame: &mut Frame,
    area: Rect,
    prompt: &'static str,
    input: &TextInput,
    right: Vec<Span<'static>>,
    theme: Theme,
) {
    let prefix = rows::display_width(prompt);
    let field = input.window(area.width.saturating_sub(line_width(&right) + 1 + prefix));
    let left = vec![
        Span::styled(prompt, theme.accent()),
        Span::styled(field.text.clone(), theme.text()),
    ];
    let padding = usize::from(
        area.width
            .saturating_sub(line_width(&left) + line_width(&right)),
    );
    let mut spans = fit(left, area.width.saturating_sub(line_width(&right) + 1));
    spans.push(Span::raw(" ".repeat(padding)));
    spans.extend(right);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(theme.surface()),
        area,
    );
    place_cursor(frame, area, prefix, &field);
}

/// A query field on the first row of a box: `> ` and the window of the value that fits.
fn input_line(field: &InputWindow, theme: Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled("> ", theme.accent()),
        Span::styled(field.text.clone(), theme.text()),
    ])
}

/// Put the terminal's caret in a one-line field drawn `prefix` columns into `area`.
///
/// The window already holds the caret inside the field's width, so the check against the
/// right edge only matters for a field that was given no width at all.
fn place_cursor(frame: &mut Frame, area: Rect, prefix: u16, field: &InputWindow) {
    let x = area.x.saturating_add(prefix).saturating_add(field.caret_x);
    set_caret(frame, area, x, area.y);
}

/// Put the terminal's caret at `(x, y)`, but only inside both `area` and the frame.
///
/// Every caret goes through here. A box clipped to nothing on a one-row terminal still
/// has an `area.y`, and that row is outside the buffer; a caret parked there is drawn
/// wherever the terminal decides.
fn set_caret(frame: &mut Frame, area: Rect, x: u16, y: u16) {
    let inside = |rect: Rect| x >= rect.x && x < rect.right() && y >= rect.y && y < rect.bottom();
    if inside(area) && inside(frame.area()) {
        frame.set_cursor_position((x, y));
    }
}

fn picker_body(picker: &PickerState, frame: &mut Frame, area: Rect, theme: Theme) {
    let field = picker.input.window(area.width.saturating_sub(2));
    let mut lines = vec![input_line(&field, theme)];
    let rows = usize::from(area.height).saturating_sub(1);
    let first = scrolled_to(picker.selected, picker.matches.len(), rows);
    for (position, index) in picker.matches.iter().enumerate().skip(first) {
        let Some(candidate) = picker.candidates.get(*index) else {
            continue;
        };
        let selected = position == picker.selected;
        let style = if selected {
            theme.selected(true)
        } else {
            theme.text()
        };
        // The hint is right-aligned, so the palette reads as "what it does … which key",
        // and using a command by name teaches the binding for next time.
        let hint_width = rows::display_width(&candidate.hint);
        // +3 rather than +2: one for the leading space, one for the gap, and one so the
        // key does not sit against the border.
        let room = area.width.saturating_sub(hint_width + 3);
        let title = rows::truncate(&candidate.title, room);
        let gap = usize::from(room.saturating_sub(rows::display_width(&title))) + 1;
        let mut spans = vec![
            Span::styled(format!(" {title}"), style),
            Span::styled(" ".repeat(gap), style),
        ];
        if hint_width > 0 {
            spans.push(Span::styled(
                candidate.hint.clone(),
                if selected { style } else { theme.muted() },
            ));
        }
        lines.push(Line::from(spans));
    }
    if picker.matches.is_empty() {
        lines.push(Line::from(Span::styled(
            " nothing matches".to_string(),
            theme.muted(),
        )));
    }
    lines.truncate(usize::from(area.height));
    frame.render_widget(Paragraph::new(lines), area);
    place_cursor(frame, area, 2, &field);
}

/// A box of this size in the middle of `area`.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn pad(text: &str, width: u16) -> String {
    let used = rows::display_width(text);
    format!(
        "{text}{}",
        " ".repeat(usize::from(width.saturating_sub(used)))
    )
}

/// Cut a run of spans down to `width`, ellipsising whatever is left in the middle of a
/// span. A status message longer than the terminal must not walk over the key hints.
fn fit(spans: Vec<Span<'static>>, width: u16) -> Vec<Span<'static>> {
    if line_width(&spans) <= width {
        return spans;
    }
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0u16;
    for span in spans {
        let span_width = rows::display_width(&span.content);
        if used + span_width <= width {
            used += span_width;
            out.push(span);
            continue;
        }
        let room = width.saturating_sub(used);
        if room > 0 {
            let style = span.style;
            out.push(Span::styled(rows::truncate(&span.content, room), style));
        }
        break;
    }
    out
}

fn line_width(spans: &[Span<'_>]) -> u16 {
    spans
        .iter()
        .map(|span| rows::display_width(&span.content))
        .sum()
}

/// Join cells with a single space between them.
fn interleave(cells: Vec<Vec<Span<'static>>>) -> Vec<Span<'static>> {
    let mut out: Vec<Span<'static>> = Vec::new();
    for (index, cell) in cells.into_iter().enumerate() {
        if index > 0 {
            out.push(Span::raw(" ".repeat(usize::from(rows::GAP))));
        }
        out.extend(cell);
    }
    out
}
