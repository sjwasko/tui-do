//! Golden-file rendering tests.
//!
//! The three sizes are the three breakpoint bands: 80×24 is list-only, 120×40 gains the
//! sidebar, 160×50 gains the preview as well. Re-bless them with `TUI_DO_BLESS=1 cargo
//! test -p tui-do-ui --test render` after an intentional change, and read the diff.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::Terminal;
use tui_do_core::config::columns::{Column, ColumnLayout, ColumnSpec};
use tui_do_core::models::datetime::Timestamp;
use tui_do_core::models::{
    CommentId, Label, LabelId, Project, ProjectId, Task, TaskComment, TaskId, User,
};
use tui_do_core::store::{ProjectCounts, TaskCount};
use tui_do_core::Config;
use tui_do_ui::model::{Focus, PaneState, SyncStatus, Toast};
use tui_do_ui::query::Scope;
use tui_do_ui::theme::{ColorDepth, Mode, Theme};
use tui_do_ui::update::{reload_everything, update};
use tui_do_ui::{view, Model, Msg};

fn now() -> jiff::Timestamp {
    "2026-08-24T12:00:00Z".parse::<jiff::Timestamp>().unwrap()
}

/// The same instant, carrying an offset, which is what the model holds.
fn here() -> tui_do_core::ZonedTime {
    now().to_zoned_datetime(jiff::tz::TimeZone::UTC)
}

fn at(days: i64) -> Timestamp {
    Timestamp::from(Some(now() + jiff::SignedDuration::from_hours(24 * days)))
}

fn fixture(size: (u16, u16)) -> Model {
    let mut model = Model::new(
        &Config::example(),
        Scope::Project(ProjectId(1)),
        here(),
        size,
    );
    let _ = reload_everything(&mut model);

    let urgent = Label {
        id: LabelId(1),
        title: "urgent".to_string(),
        hex_color: "e05454".to_string(),
        ..Label::default()
    };
    let backend = Label {
        id: LabelId(2),
        title: "backend".to_string(),
        hex_color: "1973ff".to_string(),
        ..Label::default()
    };

    let tasks = vec![
        Task {
            id: TaskId(11),
            project_id: ProjectId(1),
            title: "Fix the token refresh that drops the cookie".to_string(),
            identifier: "WORK-42".to_string(),
            priority: 5,
            due_date: at(-2),
            labels: vec![urgent.clone(), backend.clone()],
            description: "The refresh call needs the cookie set by POST /login.".to_string(),
            ..Task::default()
        },
        Task {
            id: TaskId(12),
            project_id: ProjectId(1),
            title: "Ship the release".to_string(),
            identifier: "WORK-43".to_string(),
            priority: 3,
            due_date: at(1),
            ..Task::default()
        },
        Task {
            id: TaskId(13),
            project_id: ProjectId(2),
            title: "Renew the passport".to_string(),
            identifier: "HOME-7".to_string(),
            due_date: at(30),
            labels: vec![backend],
            ..Task::default()
        },
        Task {
            id: TaskId(14),
            project_id: ProjectId(1),
            title: "A task with no date at all".to_string(),
            identifier: "WORK-44".to_string(),
            ..Task::default()
        },
    ];

    let id = model.query_id;
    update(&mut model, Msg::TasksLoaded { id, tasks });
    update(
        &mut model,
        Msg::ProjectsLoaded(vec![
            Project {
                id: ProjectId(1),
                title: "Work".to_string(),
                ..Project::default()
            },
            Project {
                id: ProjectId(2),
                title: "Home".to_string(),
                ..Project::default()
            },
            Project {
                id: ProjectId(3),
                title: "Errands".to_string(),
                parent_project_id: ProjectId(2),
                ..Project::default()
            },
        ]),
    );
    update(&mut model, Msg::LabelsLoaded(vec![urgent]));
    update(
        &mut model,
        Msg::CountsLoaded(ProjectCounts {
            by_project: [
                (ProjectId(1), TaskCount { open: 3, done: 4 }),
                (ProjectId(2), TaskCount { open: 1, done: 0 }),
            ]
            .into_iter()
            .collect(),
            favorites: TaskCount { open: 2, done: 0 },
            due_soon: 2,
            overdue: 1,
            due_today: 0,
        }),
    );
    model.status.last_sync = Some(here() - jiff::SignedDuration::from_mins(2));
    model
}

fn draw(model: &Model) -> String {
    let (width, height) = model.size;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view(model, frame)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| {
            let row: String = (0..width)
                .map(|x| {
                    buffer
                        .cell((x, y))
                        .map_or(" ", |cell| cell.symbol())
                        .to_string()
                })
                .collect();
            row.trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// Compare against the stored screen, or write it when blessing.
fn golden(name: &str, actual: &str) {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "golden", name]
        .iter()
        .collect();
    if std::env::var_os("TUI_DO_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing; re-run with TUI_DO_BLESS=1", path.display()));
    assert_eq!(
        actual,
        expected,
        "\n{} changed. Read the diff, then re-bless with TUI_DO_BLESS=1.\n--- drawn ---\n{actual}",
        path.display()
    );
}

#[test]
fn list_only_at_eighty_columns() {
    let model = fixture((80, 24));
    assert!(model.frames().sidebar.is_none());
    golden("80x24-list.txt", &draw(&model));
}

#[test]
fn sidebar_but_no_preview_in_the_middle_band() {
    let model = fixture((110, 40));
    assert!(model.frames().sidebar.is_some());
    assert!(model.frames().preview.is_none(), "the preview needs 120");
    golden("110x40-sidebar.txt", &draw(&model));
}

#[test]
fn everything_at_a_hundred_and_sixty() {
    let mut model = fixture((160, 50));
    model.panes.preview = PaneState::Shown;
    assert!(model.frames().preview.is_some());
    golden("160x50-full.txt", &draw(&model));
}

#[test]
fn the_help_modal_is_the_keymap() {
    let mut model = fixture((120, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE)),
    );
    golden("120x40-help.txt", &draw(&model));
}

#[test]
fn the_help_modal_folds_rather_than_scrolling_where_there_is_room() {
    // Thirty-five bindings and four headings need forty-four rows, so a forty-row
    // terminal used to open help already scrolled -- with `q  Quit` below the fold, on
    // the one screen whose whole job is telling you which key does what.
    let mut model = fixture((120, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(
        drawn.contains("q / C-c     Quit"),
        "the last binding is off screen:\n{drawn}"
    );
    assert!(
        !drawn.contains("j/k scrolls"),
        "it folded and should not still be advertising a scroll:\n{drawn}"
    );

    // Too narrow to fold, so it scrolls and says so rather than drawing two columns of
    // truncated descriptions.
    let mut narrow = fixture((80, 24));
    update(
        &mut narrow,
        Msg::Key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE)),
    );
    let drawn = draw(&narrow);
    assert!(drawn.contains("j/k scrolls"), "{drawn}");
    assert!(drawn.contains("Navigation"), "{drawn}");
}

#[test]
fn the_question_before_a_new_label() {
    // The reason is on screen, not just the choice: `y` is the reflex, and what makes it
    // the wrong one -- a pool shared by every project -- is nowhere in the task line the
    // user just typed.
    let mut model = fixture((120, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)),
    );
    for c in "Ship it *nosuchlabel".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(drawn.contains("nosuchlabel"), "{drawn}");
    assert!(drawn.contains("y creates"), "{drawn}");
    assert!(
        drawn.contains("every project"),
        "the reason to say no:\n{drawn}"
    );
    golden("120x40-confirm-labels.txt", &drawn);
}

#[test]
fn the_question_grows_a_row_per_name_it_cannot_have() {
    // The box is sized from the list, so a second name must not push the note that says
    // why it is asking off the bottom -- which is the one thing on screen the user cannot
    // work out from the task line they just typed.
    let mut model = fixture((120, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)),
    );
    for c in "Ship it *nope *alsonope".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(drawn.contains("nope"), "{drawn}");
    assert!(drawn.contains("alsonope"), "{drawn}");
    assert!(drawn.contains("No such labels"), "plural:\n{drawn}");
    assert!(
        drawn.contains("every project"),
        "the reason survives:\n{drawn}"
    );
}

#[test]
fn the_project_picker() {
    let mut model = fixture((120, 40));
    for key in ['g', 'p'] {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE)),
        );
    }
    golden("120x40-picker.txt", &draw(&model));
}

#[test]
fn the_label_form_and_its_offer_to_create() {
    // `120x40-labels.txt` was blessed by a test that no longer calls `golden`, so the
    // form's only screen-level coverage was a file nothing read. It is read again here,
    // because this is the modal that grew a footer.
    let mut model = fixture((120, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(
        !drawn.contains("C-n"),
        "an empty box has nothing to offer:\n{drawn}"
    );
    golden("120x40-labels.txt", &drawn);

    // A name that no label has. `C-n` is advertised nowhere else -- the help modal is
    // rendered from `KEYMAP`, and this is a key the modal handles itself -- so the offer
    // is the whole of its discoverability.
    for c in "next".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    let drawn = draw(&model);
    assert!(drawn.contains("nothing matches"), "{drawn}");
    assert!(drawn.contains("C-n creates \"next\""), "{drawn}");

    // And a name one already has: the pool is global, so a duplicate is never offered.
    for _ in 0.."next".len() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
        );
    }
    for c in "urgent".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    let drawn = draw(&model);
    assert!(!drawn.contains("C-n"), "urgent already exists:\n{drawn}");
}

#[test]
fn the_label_edit_form_shows_the_colour_it_is_about_to_save() {
    // Six hex digits are not a colour anybody can read, and the label is about to be
    // worn by every task that carries it -- so the chip is drawn in the colour being
    // typed, in the style the list rows use.
    let mut model = fixture((120, 40));
    for key in ['g', 'a'] {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE)),
        );
    }
    // The footer is where the key is advertised.
    let drawn = draw(&model);
    assert!(drawn.contains("Ctrl-E edit"), "{drawn}");

    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL)),
    );
    let drawn = draw(&model);
    assert!(drawn.contains("Title"), "{drawn}");
    assert!(drawn.contains("e05454"), "the colour it has now:\n{drawn}");
    assert!(
        drawn.contains("six hex digits"),
        "the rule, before it is broken:\n{drawn}"
    );
    golden("120x40-label-edit.txt", &drawn);

    // And a colour it cannot save says so on the same row, rather than letting the
    // server answer minutes later and roll the rename back with it.
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
    );
    for c in "zz".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(
        drawn.contains("A colour is a name like blue"),
        "the refusal names both routes out of it:\n{drawn}"
    );
    assert!(
        drawn.contains("red orange yellow"),
        "and the names stay on screen through the refusal, which is when they are most \
         wanted:\n{drawn}"
    );

    // Typing one of them clears it, and the chip beside the field goes blue before the
    // form is saved -- the resolution happens where the drawing can see it.
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)),
    );
    for c in "blue".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert!(
        !draw(&model).contains("A colour is"),
        "a name is not a refusal:\n{}",
        draw(&model)
    );
}

#[test]
fn a_label_form_over_an_empty_pool_invites_a_name_rather_than_blaming_the_filter() {
    // What the deleted "No labels exist yet" toast used to say, now said inside the form
    // that can actually do something about it.
    let mut model = fixture((120, 40));
    update(&mut model, Msg::LabelsLoaded(Vec::new()));
    let id = model.query_id;
    update(
        &mut model,
        Msg::TasksLoaded {
            id,
            tasks: vec![Task {
                id: TaskId(12),
                project_id: ProjectId(1),
                title: "Ship the release".to_string(),
                ..Task::default()
            }],
        },
    );
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(drawn.contains("no labels yet — type a name"), "{drawn}");
    assert!(!drawn.contains("nothing matches"), "{drawn}");
}

/// A model whose label pool is longer than the form's box, filtered to `typed`.
fn overfull_label_form(size: (u16, u16), typed: &str) -> Model {
    let mut model = fixture(size);
    let many: Vec<Label> = (1..=20)
        .map(|n| Label {
            id: LabelId(100 + n),
            title: format!("alpha {n:02}"),
            ..Label::default()
        })
        .collect();
    update(&mut model, Msg::LabelsLoaded(many));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE)),
    );
    for c in typed.chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    model
}

#[test]
fn a_full_label_list_does_not_push_the_offer_off_the_bottom() {
    // *This was nearly broken:* the offer was appended after `lines.truncate(height)`,
    // which cuts from the end, so a list long enough to fill the box would have eaten the
    // only place `C-n` is ever advertised. The row is reserved before the list is laid
    // out instead.
    //
    // `a` matches all twenty fuzzily and is nobody's title, so the list overflows and the
    // offer stands.
    let model = overfull_label_form((120, 40), "a");
    let drawn = draw(&model);
    assert!(drawn.contains("alpha 01"), "the list is drawn:\n{drawn}");
    assert!(drawn.contains("C-n creates \"a\""), "{drawn}");
    // One row fewer of list than without the offer, not one row more of box. Counted by
    // the tick box rather than the title, because the footer names a label too -- `C-e`
    // is offered beside `C-n` whenever there is a row under the cursor to edit.
    assert!(drawn.contains("C-e edits \"alpha 01\""), "{drawn}");
    assert_eq!(
        drawn.matches("[ ] alpha ").count(),
        12,
        "the offer took its row off the list:\n{drawn}"
    );
}

#[test]
fn a_label_form_clipped_to_one_row_keeps_what_is_being_typed() {
    // `centered` clips the box to whatever the terminal has, so the inner area can come
    // out at a single row. What the user is typing outranks the offer to create it --
    // without the `.max(1)` the input line was the line that went.
    let model = overfull_label_form((120, 3), "zz");
    let drawn = draw(&model);
    assert!(drawn.contains("> zz"), "the field survived:\n{drawn}");
    assert!(
        !drawn.contains("C-n"),
        "and the offer is what gave way, not the field:\n{drawn}"
    );
}

#[test]
fn the_command_palette() {
    let mut model = fixture((120, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE)),
    );
    for c in "la".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    golden("120x40-palette.txt", &draw(&model));
}

#[test]
fn the_search_prompt_sits_on_the_status_line_and_counts_as_it_goes() {
    // A panel in the middle of the screen would cover the list it is filtering.
    let mut model = fixture((80, 24));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE)),
    );
    for c in "renew".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    // The store answers the narrowed query.
    let id = model.query_id;
    let matching: Vec<_> = model
        .data
        .tasks
        .iter()
        .filter(|task| task.title.to_lowercase().contains("renew"))
        .cloned()
        .collect();
    update(
        &mut model,
        Msg::TasksLoaded {
            id,
            tasks: matching,
        },
    );

    let drawn = draw(&model);
    let status = drawn.lines().last().unwrap_or_default();
    assert!(status.starts_with("/renew"), "{status}");
    assert!(status.contains("1 match"), "{status}");
    assert!(status.contains("Esc:cancel"), "{status}");
    // The list is still visible, which is the whole point.
    assert!(drawn.contains("Renew the passport"));
    golden("80x24-search.txt", &draw(&model));
}

#[test]
fn a_filtered_view_says_how_to_leave_it() {
    // Finding your way out of a narrowed list should not require opening the help modal.
    let mut model = fixture((80, 24));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE)),
    );
    for c in "the".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
    );
    assert_eq!(model.query.search.as_deref(), Some("the"));

    let drawn = draw(&model);
    let status = drawn.lines().last().unwrap_or_default();
    assert!(status.contains("Esc clear filter"), "{status}");
    assert!(status.contains("filtered"), "{status}");
    golden("80x24-filtered.txt", &draw(&model));
}

#[test]
fn a_phone_terminal_still_answers_the_two_questions_the_header_is_for() {
    // Termux on a phone, portrait. There is no strip at the top; which list this is and
    // whether it is talking to the server are in the border of the box instead.
    let model = fixture((45, 20));
    let drawn = draw(&model);
    let header = drawn.lines().next().unwrap_or_default();

    assert!(header.contains("Work"), "the breadcrumb survives: {header}");
    assert!(header.contains("✓ 2m ago"), "and the sync state: {header}");
    assert!(
        header.chars().count() <= 45,
        "and nothing overflowed: {header}"
    );
    assert!(model.frames().sidebar.is_none());
    assert!(model.frames().preview.is_none());
    golden("45x20-phone.txt", &draw(&model));
}

#[test]
fn a_phone_terminal_can_still_read_the_help() {
    let mut model = fixture((45, 20));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    // Too short to hold the whole keymap, so the title says how to see the rest.
    assert!(drawn.contains("j/k scrolls"), "{drawn}");
    assert!(drawn.lines().all(|line| line.chars().count() <= 45));
    golden("45x20-help.txt", &draw(&model));
}

#[test]
fn the_add_prompt_teaches_the_syntax_and_then_shows_the_parse() {
    let mut model = fixture((110, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)),
    );
    // Nothing typed: the legend, because there is no order to remember and the sigils
    // are the whole of what there is to learn.
    let empty = draw(&model);
    let status = empty.lines().last().unwrap_or_default();
    assert!(status.contains("*label"), "{status}");
    assert!(status.contains("!1-5"), "{status}");

    for c in "Call the VA *urgent !3 tomorrow".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    let typed = draw(&model);
    let status = typed.lines().last().unwrap_or_default();
    assert!(status.starts_with("+ Call the VA"), "{status}");
    assert!(status.contains("*urgent"), "{status}");
    assert!(status.contains("P3"), "{status}");
    assert!(status.contains("due Tomorrow"), "{status}");
    golden("110x40-add.txt", &draw(&model));
}

#[test]
fn the_add_prompt_still_shows_a_date_kept_in_the_title() {
    // BUG-29: a date mid-sentence stays in the title but is still set, so the summary
    // must still name it, or the user cannot tell it was read.
    let mut model = fixture((110, 40));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)),
    );
    for c in "tomorrow buy milk".chars() {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
        );
    }
    let typed = draw(&model);
    let status = typed.lines().last().unwrap_or_default();
    assert!(status.starts_with("+ tomorrow buy milk"), "{status}");
    assert!(status.contains("due Tomorrow"), "{status}");
}

/// Press each of `keys` in turn.
fn press_all(model: &mut Model, keys: &[KeyEvent]) {
    for key in keys {
        update(model, Msg::Key(*key));
    }
}

fn chars(text: &str) -> Vec<KeyEvent> {
    text.chars()
        .map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
        .collect()
}

#[test]
fn the_add_prompt_completes_a_project_and_lists_on_a_second_tab() {
    // Item 12: `a` shares the completion `tui-do add` has, fed from what the model holds.
    let mut model = fixture((110, 40));
    let tab = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
    press_all(&mut model, &chars("nBuy stamps +Err"));
    press_all(&mut model, &[tab]);
    let screen = draw(&model);
    let status = screen.lines().last().unwrap_or_default();
    assert!(status.starts_with("+ Buy stamps +Errands "), "{status}");

    press_all(&mut model, &chars("+"));
    press_all(&mut model, &[tab]);
    assert!(
        !draw(&model).contains("+Errands  +Home"),
        "one Tab does not list"
    );
    press_all(&mut model, &[tab]);
    let screen = draw(&model);
    assert!(
        screen.contains("+Errands  +Home  +Work"),
        "the second Tab lists the projects:\n{screen}"
    );
}

#[test]
fn the_add_prompt_completes_users_from_the_list_the_store_sent() {
    // Item 12: one user list for both prompts, loaded like the labels, rather than
    // whatever assignees happen to be on screen.
    let mut model = fixture((110, 40));
    let effects = reload_everything(&mut model);
    assert!(
        effects.contains(&tui_do_ui::Effect::LoadUsers),
        "{effects:?}"
    );
    update(
        &mut model,
        Msg::UsersLoaded(
            ["ada", "admin"]
                .into_iter()
                .zip(1..)
                .map(|(name, id)| tui_do_core::models::User {
                    id: tui_do_core::models::UserId(id),
                    username: name.to_string(),
                    ..tui_do_core::models::User::default()
                })
                .collect(),
        ),
    );
    let tab = KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE);
    press_all(&mut model, &chars("nShip it @adm"));
    press_all(&mut model, &[tab]);
    let screen = draw(&model);
    let status = screen.lines().last().unwrap_or_default();
    assert!(status.starts_with("+ Ship it @admin "), "{status}");
}

#[test]
fn the_add_prompt_will_not_add_a_line_with_an_open_bracket() {
    let mut model = fixture((110, 40));
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    press_all(&mut model, &chars("nBuy stamps +[Err"));
    press_all(&mut model, &[enter]);
    let screen = draw(&model);
    let status = screen.lines().last().unwrap_or_default();
    assert!(
        status.starts_with("+ Buy stamps +[Err"),
        "the prompt closed: {status}"
    );
    assert!(status.contains("+[Err is not closed"), "{status}");
    assert!(!model.modals.is_empty(), "the add prompt is still open");
}

#[test]
fn a_question_mark_after_a_sigil_in_the_add_prompt_is_help() {
    let mut model = fixture((110, 40));
    press_all(&mut model, &chars("nCall +?"));
    let screen = draw(&model);
    let status = screen.lines().last().unwrap_or_default();
    assert!(status.starts_with("+ Call + "), "the ? was typed: {status}");
    assert!(screen.contains("+Errands  +Home  +Work"), "{screen}");

    // In a sentence it is the character.
    let mut model = fixture((110, 40));
    press_all(&mut model, &chars("nIs that the date?"));
    let screen = draw(&model);
    let status = screen.lines().last().unwrap_or_default();
    assert!(status.starts_with("+ Is that the date?"), "{status}");
}

#[test]
fn an_empty_list_says_which_kind_of_empty_it_is() {
    let mut model = fixture((80, 24));
    let id = model.query_id;
    update(&mut model, Msg::TasksLoaded { id, tasks: vec![] });
    golden("80x24-empty.txt", &draw(&model));
}

#[test]
fn an_unreachable_server_is_a_status_line_not_a_dead_screen() {
    let mut model = fixture((80, 24));
    model.status.sync = SyncStatus::Failed {
        message: "connection refused".to_string(),
    };
    model.status.queued = 3;
    golden("80x24-offline.txt", &draw(&model));
}

/// The last `n` rows of a drawn screen, top to bottom.
fn tail(drawn: &str, n: usize) -> Vec<String> {
    let lines: Vec<&str> = drawn.lines().collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|line| (*line).to_string())
        .collect()
}

#[test]
fn a_long_message_wraps_rather_than_losing_its_tail() {
    // BUG-16. The status line was one row and a toast was cut to fit it, so the part of a
    // message that says what to do about it was the part that disappeared. This one is
    // 155 characters and the diagnosis -- the path, and "No such file or directory" -- is
    // entirely in the third of it that used to be off the end.
    const MESSAGE: &str = "Not syncing: config error in /home/someone/.config/tui-do/token: \
                           could not read the API token file: No such file or directory \
                           (os error 2)";
    let mut model = fixture((80, 24));
    model.status.toast = Some(Toast::error(MESSAGE));
    let drawn = draw(&model);
    let shown = tail(&drawn, 3).join(" ");
    for word in MESSAGE.split_whitespace() {
        assert!(shown.contains(word), "`{word}` is not on screen:\n{shown}");
    }
    assert!(
        !shown.contains('…'),
        "nothing was cut, so nothing should say it was:\n{shown}"
    );
    golden("80x24-long-message.txt", &draw(&model));
}

#[test]
fn a_toast_never_swallows_the_list_it_is_reporting_on() {
    // A toast grows upward over the list, so on a short terminal the cap has to yield to
    // the room there actually is: the box's title and one task survive.
    let mut model = fixture((40, 6));
    model.status.toast = Some(Toast::error(
        "Not syncing: config error in /home/someone/.config/tui-do/token: could not read \
         the API token file: No such file or directory (os error 2)",
    ));
    let drawn = draw(&model);
    let lines: Vec<&str> = drawn.lines().collect();
    assert!(lines[0].contains("Work"), "the title: {:?}", lines[0]);
    assert!(
        lines.iter().any(|line| line.contains("Fix the token")),
        "one task at least: {drawn}"
    );
}

#[test]
fn a_toast_takes_the_whole_status_line() {
    // The hints are always true and one `?` away. A message telling the user what to do
    // about something is neither, and sharing the line cut it off mid-advice -- which is
    // exactly how "hide it with z s" disappeared on a 70-column terminal.
    let mut model = fixture((80, 24));
    model.status.toast = Some(Toast::info(
        "No room beside the sidebar at 70 columns — hide it with z s",
    ));
    let drawn = draw(&model);
    let status = drawn.lines().last().unwrap_or_default();
    assert!(status.contains("hide it with z s"), "{status}");
    assert!(
        !status.contains("? help"),
        "the hints stood aside: {status}"
    );
    golden("80x24-toast.txt", &draw(&model));
}

#[test]
fn a_chord_in_flight_is_visible() {
    let mut model = fixture((80, 24));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE)),
    );
    assert_eq!(model.pending.len(), 1);
    let drawn = draw(&model);
    assert!(drawn.contains("p Go to a project"), "{drawn}");
    golden("80x24-chord.txt", &drawn);
}

#[test]
fn the_selection_stays_on_screen_when_rows_wrap() {
    // Reported from a tiled Hyprland window: eighteen tasks in the inbox, ten drawn, and
    // holding Down moved the preview through items 11-18 while the list never scrolled.
    //
    // A row wraps to as many as `rows::MAX_ROW_LINES` lines, so a body with room for
    // eighteen *lines* holds far fewer *tasks*. The scroll maths counted lines, decided
    // everything already fitted, and never moved the offset.
    let mut model = fixture((80, 24));
    // The shipped layouts truncate now, so a layout that wraps has to be asked for --
    // `wrap` is still the user's to set, and the scroll maths still has to survive it.
    model.layouts = vec![ColumnLayout {
        name: "wrapping".to_string(),
        description: None,
        columns: vec![ColumnSpec {
            min_width: Some(20),
            wrap: true,
            ..ColumnSpec::new(Column::Title)
        }],
    }];
    model.layout_ix = 0;
    model.data.tasks = (1..=18)
        .map(|n| Task {
            id: TaskId(n),
            project_id: ProjectId(1),
            title: format!(
                "Task {n} - a title long enough that it has to wrap across more than \
                 one line when the column is narrow"
            ),
            ..Task::default()
        })
        .collect();
    model.list.selected = Some(TaskId(1));
    model.list.offset = 0;

    for _ in 0..17 {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
        );
    }
    assert_eq!(
        model.list.selected,
        Some(TaskId(18)),
        "the selection itself moved"
    );

    let screen = draw(&model);
    assert!(
        screen.contains("Task 18"),
        "the selected task is not on the screen the user is looking at:\n{screen}"
    );
}

#[test]
fn the_scroll_maths_measures_rows_at_the_width_they_are_drawn() {
    // The list draws in from its edge, and the scroll maths measured at the full width. A
    // title one column too long for the space it is drawn in was one line to the maths and two on screen, so the selection walked
    // off the bottom with the offset still at zero.
    let mut model = fixture((80, 24));
    model.layouts = vec![ColumnLayout {
        name: "wrapping".to_string(),
        description: None,
        columns: vec![ColumnSpec {
            wrap: true,
            ..ColumnSpec::new(Column::Title)
        }],
    }];
    model.layout_ix = 0;
    let width = model.frames().list_text_width() as usize + 1;
    model.data.tasks = (1..=30)
        .map(|n| {
            let mut title = format!("T{n:02}");
            while title.len() + 5 <= width {
                title.push_str(" word");
            }
            title.push_str(&"x".repeat(width - title.len()));
            assert_eq!(title.len(), width);
            Task {
                id: TaskId(n),
                project_id: ProjectId(1),
                title,
                ..Task::default()
            }
        })
        .collect();
    model.list.selected = Some(TaskId(1));
    model.list.offset = 0;

    for _ in 0..15 {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)),
        );
    }
    assert_eq!(model.list.selected, Some(TaskId(16)));
    let screen = draw(&model);
    assert!(
        screen.contains("T16 word"),
        "the selected task is off screen at offset {}:\n{screen}",
        model.list.offset
    );
}

/// The style of the row containing `needle`, searched inside one pane only.
///
/// Scoped to a pane on purpose: the preview draws the selected task's title too, so a
/// whole-screen search finds that copy first and reads the style of the wrong thing.
fn style_in_pane(
    model: &Model,
    area: ratatui::layout::Rect,
    needle: &str,
) -> ratatui::style::Style {
    let (width, height) = model.size;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view(model, frame)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    for y in area.y..area.y.saturating_add(area.height) {
        let row: String = (area.x..area.x.saturating_add(area.width))
            .map(|x| buffer.cell((x, y)).map_or(" ", |cell| cell.symbol()))
            .collect();
        if let Some(at_byte) = row.find(needle) {
            // Byte offset is not a column: rows carry multibyte box-drawing characters.
            let at = area.x + row[..at_byte].chars().count() as u16;
            return buffer.cell((at, y)).unwrap().style();
        }
    }
    panic!("no row containing {needle:?} in {area:?}");
}

#[test]
fn the_pane_being_driven_wears_the_brighter_selection() {
    // Reported as "the colours are backwards": the unfocused row used REVERSED, which
    // swaps each span's own colour into its background. A row carrying a due-soon date
    // therefore became a yellow bar -- on the pane the user was *not* driving, while the
    // focused pane got a quiet dark blue.
    let mut model = fixture((160, 50));
    let title = "Fix the token refresh";
    let theme = model.theme;
    let list = model.frames().list;
    let sidebar = model
        .frames()
        .sidebar
        .expect("the sidebar shows at 160 wide");

    assert_eq!(model.focus, Focus::List, "the list starts focused");
    let driven = style_in_pane(&model, list, title);
    assert_eq!(
        driven.bg,
        theme.selected(true).bg,
        "the focused list should wear the focused selection"
    );
    assert_eq!(
        style_in_pane(&model, sidebar, "Work").bg,
        theme.selected(false).bg,
        "and the sidebar, which is not being driven, the quiet one"
    );

    // Tab off the list. With every pane showing, focus leaves the list.
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
    );
    assert_ne!(model.focus, Focus::List);

    let idle = style_in_pane(&model, list, title);
    assert_eq!(
        idle.bg,
        theme.selected(false).bg,
        "the list should step back once it is not the pane being driven"
    );
    assert_ne!(
        driven.bg, idle.bg,
        "the two states have to be told apart at a glance"
    );
}

#[test]
fn a_selected_row_is_one_colour_of_text_on_one_colour_of_bar() {
    // A red date and a label's own colour could barely be read on the bar.
    let mut model = fixture((160, 50));
    model.theme = Theme::new(ColorDepth::TrueColor).with_mode(Mode::Dark);
    for focused in [true, false] {
        model.focus = if focused { Focus::List } else { Focus::Sidebar };
        let body = model.frames().list_body();
        let (width, height) = model.size;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| view(&model, frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let bar = model.theme.selected(focused);
        let row = (body.y..body.bottom())
            .find(|y| buffer.cell((body.x, *y)).unwrap().bg == bar.bg.unwrap())
            .expect("a bar");
        for x in body.x..body.right() {
            let cell = buffer.cell((x, row)).unwrap();
            assert_eq!((Some(cell.bg), Some(cell.fg)), (bar.bg, bar.fg), "at {x}");
        }
    }
}

#[test]
fn every_other_task_under_a_heading_is_striped_wherever_the_list_starts() {
    let mut model = fixture((160, 24));
    model.theme = Theme::new(ColorDepth::TrueColor).with_mode(Mode::Dark);
    model.data.tasks = spread_out(6);
    model.focus = Focus::List;
    let body = model.frames().list_body();
    let mut seen = std::collections::BTreeMap::new();
    for offset in 0..12 {
        model.list.offset = offset;
        model.list.selected = None;
        let mut terminal = Terminal::new(TestBackend::new(160, 24)).unwrap();
        terminal.draw(|frame| view(&model, frame)).unwrap();
        let buffer = terminal.backend().buffer();
        for y in body.y..body.bottom() {
            let text: String = (body.x..body.right())
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect();
            let Some(at) = text.find("Task ") else {
                continue;
            };
            let id: usize = text[at + 5..at + 7].parse().unwrap();
            let striped = Some(buffer.cell((body.x, y)).unwrap().bg) == model.theme.stripe().bg;
            assert_eq!(
                *seen.entry(id).or_insert(striped),
                striped,
                "task {id} moved"
            );
        }
    }
    assert!(seen.len() > 12);
    for (id, striped) in seen {
        // Six tasks to a group, the first of each on the plain page.
        assert_eq!(striped, (id - 1) % 6 % 2 == 1, "task {id}");
    }
}

#[test]
fn a_selection_can_be_found_with_no_colour_at_all() {
    let theme = Theme::new(ColorDepth::None);
    assert!(theme
        .selected(true)
        .add_modifier
        .contains(Modifier::REVERSED));
    assert_ne!(theme.selected(true), theme.selected(false));
}

#[test]
fn the_pane_being_driven_has_the_heavy_border() {
    let mut model = fixture((160, 50));
    let corner = |model: &Model, area: ratatui::layout::Rect| {
        let line = draw(model)
            .lines()
            .nth(usize::from(area.y))
            .unwrap()
            .to_string();
        line.chars().nth(usize::from(area.x)).unwrap()
    };
    let (list, sidebar) = (model.frames().list, model.frames().sidebar.unwrap());
    assert_eq!((corner(&model, list), corner(&model, sidebar)), ('┏', '╭'));
    model.focus = Focus::Sidebar;
    assert_eq!((corner(&model, list), corner(&model, sidebar)), ('╭', '┏'));
}

/// Tasks due across every group, `each` of them in each.
fn spread_out(each: i64) -> Vec<Task> {
    let due = [Some(-3), Some(0), Some(3), Some(40), None];
    let mut tasks = Vec::new();
    for (group, days) in due.into_iter().enumerate() {
        for n in 0..each {
            let id = group as i64 * each + n + 1;
            tasks.push(Task {
                id: TaskId(id),
                project_id: ProjectId(1),
                title: format!("Task {id:02}."),
                due_date: days.map_or_else(Timestamp::default, |days| {
                    if days == 0 {
                        Some(now() + jiff::SignedDuration::from_mins(1)).into()
                    } else {
                        at(days)
                    }
                }),
                ..Task::default()
            });
        }
    }
    tasks
}

#[test]
fn a_list_sorted_by_due_date_is_headed_by_group_and_any_other_is_not() {
    let mut model = fixture((80, 24));
    model.data.tasks = spread_out(2);
    let drawn = draw(&model);
    let mut from = 0;
    for name in [
        "▌ Overdue 2",
        "▌ Today 2",
        "▌ This week 2",
        "▌ Later 2",
        "▌ No date 2",
    ] {
        let at = drawn[from..].find(name);
        from += at.unwrap_or_else(|| panic!("{name} is missing or out of order:\n{drawn}"));
    }

    // Finished tasks among them are not overdue.
    model.query.include_done = true;
    assert!(draw(&model).contains("Earlier 2"));

    model.query.sort.descending = true;
    assert!(!draw(&model).contains("Today 2"));
}

#[test]
fn the_selection_stays_on_screen_among_the_headings_whichever_way_it_moves() {
    for size in [
        (80, 24),
        (80, 11),
        (45, 20),
        (45, 8),
        (45, 6),
        (45, 5),
        (45, 4),
    ] {
        let mut model = fixture(size);
        model.data.tasks = spread_out(6);
        model.list.selected = Some(TaskId(1));
        model.list.offset = 0;
        let mut check = |key: KeyCode| {
            update(&mut model, Msg::Key(KeyEvent::new(key, KeyModifiers::NONE)));
            let id = model.list.selected.unwrap().get();
            let drawn = draw(&model);
            assert!(
                drawn.contains(&format!("Task {id:02}.")),
                "{size:?} after {key:?}: task {id} is off screen:\n{drawn}"
            );
            id
        };
        for key in [KeyCode::Down, KeyCode::PageDown] {
            for _ in 0..30 {
                check(key);
            }
            assert_eq!(check(key), 30, "{size:?} reached the end");
            let back = if key == KeyCode::Down {
                KeyCode::Up
            } else {
                KeyCode::PageUp
            };
            for _ in 0..30 {
                check(back);
            }
            assert_eq!(check(back), 1, "{size:?} came back");
        }
    }
}

#[test]
fn the_edit_form_draws_a_description_on_the_lines_the_user_typed() {
    // `wrap` used `split_whitespace`, which ate the newline: two paragraphs came out as
    // one run-on line, so pressing Enter in the form appeared to do nothing at all.
    let mut model = fixture((120, 40));
    let task = tui_do_core::models::Task {
        id: tui_do_core::models::TaskId(1),
        project_id: tui_do_core::models::ProjectId(1),
        title: "with a description".to_string(),
        description: "first paragraph\nsecond paragraph".to_string(),
        ..Default::default()
    };
    model.modals.push(tui_do_ui::modal::Modal::Edit(Box::new(
        tui_do_ui::modal::EditState::new(&task, "Alpha", &model.now),
    )));

    let screen = draw(&model);
    assert!(
        screen.contains("first paragraph"),
        "no first line:\n{screen}"
    );
    let first = screen
        .lines()
        .position(|line| line.contains("first paragraph"))
        .expect("first line is on screen");
    let second = screen
        .lines()
        .position(|line| line.contains("second paragraph"))
        .expect("second line is on screen");
    assert_eq!(
        second,
        first + 1,
        "the two paragraphs must be on consecutive rows, not joined:\n{screen}"
    );
}

#[test]
fn preview_scrolling_stops_at_the_end_of_the_content() {
    // `j` in the preview scrolled up to u16::MAX: past the last line into an empty pane,
    // and then as many presses of `k` again to come back. `G` did nothing at all there.
    let mut model = fixture((160, 40));
    let description: String = (1..=100).map(|n| format!("line {n}\n")).collect();
    model.data.tasks[0].description = description;
    let key = |model: &mut Model, code: KeyCode| {
        update(model, Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    };
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.focus, Focus::Preview);

    key(&mut model, KeyCode::Char('G'));
    let bottom = model.list.preview_scroll;
    assert!(bottom > 0, "G reached the end of the preview");
    let screen = draw(&model);
    assert!(screen.contains("line 100"), "{screen}");
    assert!(!screen.contains("line 50\n"), "{screen}");

    for _ in 0..150 {
        key(&mut model, KeyCode::Char('j'));
    }
    assert_eq!(model.list.preview_scroll, bottom, "j stops at the end");
    assert!(draw(&model).contains("line 100"));

    key(&mut model, KeyCode::Char('k'));
    assert_eq!(
        model.list.preview_scroll,
        bottom - 1,
        "one k is one line back"
    );

    // A task whose preview fits does not scroll at all.
    model.data.tasks[0].description = "short".to_string();
    key(&mut model, KeyCode::Char('g'));
    key(&mut model, KeyCode::Char('g'));
    key(&mut model, KeyCode::Char('j'));
    assert_eq!(model.list.preview_scroll, 0);
    key(&mut model, KeyCode::Char('G'));
    assert_eq!(model.list.preview_scroll, 0);
}

#[test]
fn a_clipped_edit_form_scrolls_to_the_focused_field() {
    // At 80x10 the form is clipped from the bottom and Labels went with it, while Tab
    // still focused it and typing landed somewhere nobody could see.
    let mut model = fixture((80, 10));
    let task = tui_do_core::models::Task {
        id: tui_do_core::models::TaskId(1),
        project_id: tui_do_core::models::ProjectId(1),
        title: "short screen".to_string(),
        ..Default::default()
    };
    model.modals.push(tui_do_ui::modal::Modal::Edit(Box::new(
        tui_do_ui::modal::EditState::new(&task, "Alpha", &model.now),
    )));
    let key = |model: &mut Model, code: KeyCode| {
        update(model, Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    };
    for _ in 0..6 {
        key(&mut model, KeyCode::Tab);
    }
    for c in "zzq".chars() {
        key(&mut model, KeyCode::Char(c));
    }

    let mut terminal = Terminal::new(TestBackend::new(80, 10)).unwrap();
    terminal.draw(|frame| view(&model, frame)).unwrap();
    let screen = draw(&model);
    let row = screen
        .lines()
        .position(|line| line.contains("Labels") && line.contains("zzq"))
        .unwrap_or_else(|| panic!("the focused Labels field is off screen:\n{screen}"));
    let cursor = terminal.get_cursor_position().unwrap();
    assert_eq!(usize::from(cursor.y), row, "the caret is on the Labels row");
    assert!(cursor.x < 80, "{cursor:?}");

    // And back to the top: the title is reachable again.
    key(&mut model, KeyCode::Tab);
    let screen = draw(&model);
    assert!(screen.contains("short screen"), "{screen}");
}

#[test]
fn a_clipped_modal_scrolls_to_its_highlight_rather_than_truncating() {
    // *This was broken:* every list modal is sized to its content and then clipped by
    // `centered` to whatever the terminal has. On a short window the bottom rows went
    // away with nothing to scroll them back, so the highlight moved off the edge and the
    // arrow keys read as doing nothing at all.
    let mut model = fixture((80, 8));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE)),
    );
    // The task is priority 5, the last row, and the box has room for five of six.
    let drawn = draw(&model);
    assert!(
        drawn.contains("5  DO NOW"),
        "the highlight is on screen:\n{drawn}"
    );
    assert!(
        !drawn.contains("0  Unset"),
        "and the row it scrolled past is not"
    );

    // Wrapping back to 0 brings the top of the list with it.
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
    );
    let drawn = draw(&model);
    assert!(
        drawn.contains("0  Unset"),
        "the highlight is on screen:\n{drawn}"
    );
    assert!(!drawn.contains("5  DO NOW"));
}

#[test]
fn the_description_is_inset_to_match_the_fields_above_it() {
    // The pane insets everything by one column -- `width` passed to `markdown::render` is
    // already `inner.width - 1` to pay for it, so `view` has to add the column back onto
    // every rendered line itself. Losing that `Span::raw(" ")` would leave the description
    // sitting one column left of the title and the fields drawn above it.
    let model = fixture((160, 50));
    let drawn = draw(&model);
    // Cells, not bytes; and `that drops` is past where the list cuts the title.
    let find = |needle: &str| drawn.lines().find_map(|line| column_of(line, needle));
    let title_col = find("Fix the token refresh that drops").expect("the title is drawn");
    let field_col = find("Project  Work").expect("the project field is drawn");
    let description_col = find("The refresh call needs").expect("the description is drawn");
    assert_eq!(
        description_col, title_col,
        "the description should line up with the title:\n{drawn}"
    );
    assert_eq!(
        description_col, field_col,
        "and with the fields above it:\n{drawn}"
    );
}

#[test]
fn a_short_sidebar_draws_the_window_the_selection_is_in() {
    let mut model = fixture((120, 12));
    // More projects than the pane has rows, which is the only case that scrolls.
    update(
        &mut model,
        Msg::ProjectsLoaded(
            (1..=15)
                .map(|id| Project {
                    id: ProjectId(id),
                    title: format!("Project {id:02}"),
                    ..Project::default()
                })
                .collect(),
        ),
    );
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE)),
    );
    for _ in 0..14 {
        update(
            &mut model,
            Msg::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)),
        );
    }
    // The last project, not the first: the pane holds nine rows and the tree is
    // seventeen, so the window has to have moved for this to be drawable at all.
    golden("120x12-sidebar-scrolled.txt", &draw(&model));
}

/// Draw, and say where the terminal's caret was left, if it was shown at all.
fn draw_with_caret(model: &Model) -> (String, Option<(u16, u16)>) {
    let (width, height) = model.size;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| view(model, frame)).unwrap();
    let backend = terminal.backend();
    let caret = backend.cursor_visible().then(|| {
        let at = backend.cursor_position();
        (at.x, at.y)
    });
    (draw(model), caret)
}

fn press(model: &mut Model, code: KeyCode) {
    update(model, Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

/// The column, in cells, at which `needle` starts on `row`. Every glyph on these rows is
/// one cell wide, so a count of chars is a count of cells.
fn column_of(row: &str, needle: &str) -> Option<u16> {
    let at = row.find(needle)?;
    u16::try_from(row[..at].chars().count()).ok()
}

#[test]
fn a_long_title_in_the_edit_form_scrolls_to_the_caret() {
    // BUG-32, as the user reported it: `e` on a task whose title is longer than the field
    // showed the start cut with `…`, and moving the caret right scrolled nothing.
    let title = format!("BEGIN{}FINAL", "x".repeat(110));
    assert_eq!(title.len(), 120);
    let mut model = fixture((60, 24));
    let id = model.query_id;
    update(
        &mut model,
        Msg::TasksLoaded {
            id,
            tasks: vec![Task {
                id: TaskId(21),
                project_id: ProjectId(1),
                title: title.clone(),
                ..Task::default()
            }],
        },
    );
    press(&mut model, KeyCode::Char('e'));
    let title_row = |drawn: &str| -> (usize, String) {
        drawn
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains("┃ Title"))
            .map(|(y, line)| (y, line.to_string()))
            .expect("the title field is drawn")
    };

    // The field opens with the caret at the end, and End keeps it there.
    press(&mut model, KeyCode::End);
    let (drawn, caret) = draw_with_caret(&model);
    let (y, row) = title_row(&drawn);
    let field = &row[row.find("Title").unwrap()..];
    assert!(field.contains("FINAL"), "the end is not visible:\n{drawn}");
    assert!(!field.contains("BEGIN"), "{row}");
    let after = column_of(&row, "FINAL").unwrap() + 5;
    assert_eq!(
        caret,
        Some((after, u16::try_from(y).unwrap())),
        "the caret sits after the last glyph:\n{drawn}"
    );

    // Home brings the start back, with the caret on its first glyph.
    press(&mut model, KeyCode::Home);
    let (drawn, caret) = draw_with_caret(&model);
    let (y, row) = title_row(&drawn);
    let field = &row[row.find("Title").unwrap()..];
    assert!(
        field.contains("BEGIN"),
        "the start is not visible:\n{drawn}"
    );
    assert!(!field.contains("FINAL"), "{row}");
    assert_eq!(
        caret,
        Some((column_of(&row, "BEGIN").unwrap(), u16::try_from(y).unwrap()))
    );

    // Right from the start walks the caret to the edge and then scrolls, never past it.
    for _ in 0..title.len() {
        press(&mut model, KeyCode::Right);
        let (drawn, caret) = draw_with_caret(&model);
        let (y, _) = title_row(&drawn);
        let (x, caret_y) = caret.expect("the caret is always shown");
        assert_eq!(usize::from(caret_y), y);
        assert!(x < 60, "the caret left the screen:\n{drawn}");
    }
    let (drawn, _) = draw_with_caret(&model);
    assert!(title_row(&drawn).1.contains("FINAL"), "{drawn}");
}

#[test]
fn a_long_search_scrolls_to_the_caret() {
    // BUG-32 on the status line: the whole query was drawn, cut at the count on the
    // right, and a caret past that point was simply not placed.
    let mut model = fixture((60, 24));
    press(&mut model, KeyCode::Char('/'));
    let query = format!("begin{}final", "q".repeat(70));
    for c in query.chars() {
        press(&mut model, KeyCode::Char(c));
        // The caret must be on screen after every key, not only at the end.
        let (_, caret) = draw_with_caret(&model);
        assert!(caret.is_some(), "the caret vanished");
    }
    let (drawn, caret) = draw_with_caret(&model);
    let status = drawn.lines().last().unwrap_or_default().to_string();
    let y = u16::try_from(drawn.lines().count() - 1).unwrap();
    assert!(status.starts_with("/…"), "{status}");
    assert!(status.contains("final"), "the end is not visible: {status}");
    assert!(status.contains("Esc:cancel"), "{status}");
    assert_eq!(caret, Some((column_of(&status, "final").unwrap() + 5, y)));

    press(&mut model, KeyCode::Home);
    let (drawn, caret) = draw_with_caret(&model);
    let status = drawn.lines().last().unwrap_or_default().to_string();
    assert!(
        status.starts_with("/begin"),
        "the start is not visible: {status}"
    );
    assert!(!status.contains("final"), "{status}");
    assert_eq!(caret, Some((1, y)));
}

#[test]
fn the_keys_changed_notice() {
    for (size, name) in [
        ((120, 40), "120x40-keys-changed.txt"),
        ((45, 20), "45x20-keys-changed.txt"),
    ] {
        let mut model = fixture(size);
        model.modals.push(tui_do_ui::Modal::KeysChanged(
            tui_do_ui::modal::KeysChangedState::new("https://example.test/notes"),
        ));
        golden(name, &draw(&model));
    }
}

#[test]
fn the_due_prompt_says_a_date_cannot_be_stored_before_enter_does() {
    // Found by the 2026-11-10 review: the preview offered `Enter:set` for a date that Enter
    // then refused. The clock here is at UTC, so the year 1 is the reachable case.
    let mut model = fixture((120, 40));
    press(&mut model, KeyCode::Char('d'));
    update(
        &mut model,
        Msg::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)),
    );
    for c in "0001-01-01".chars() {
        press(&mut model, KeyCode::Char(c));
    }
    let screen = draw(&model);
    assert!(
        screen.contains("Vikunja cannot store that date"),
        "{screen}"
    );
    assert!(!screen.contains("Enter:set"), "{screen}");
}

#[test]
fn a_terminal_one_or_two_rows_tall_keeps_the_prompt_and_caret_inside_it() {
    // The status row sat below the header, and at heights 1-2 that is below the frame:
    // a prompt drew nowhere and the caret went outside the buffer.
    for (width, height) in [(1, 1), (2, 1), (80, 1), (1, 2), (80, 2), (80, 3), (3, 3)] {
        for keys in ["", "/", "n", "d", "e", ":", "?", "p", "/xq", "nabc"] {
            let mut model = fixture((width, height));
            for c in keys.chars() {
                update(
                    &mut model,
                    Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)),
                );
            }
            let status = model.frames().status;
            assert!(
                status.bottom() <= height,
                "{width}x{height}: status at {status:?}"
            );
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| view(&model, frame)).unwrap();
            let cursor = terminal.get_cursor_position().unwrap();
            assert!(
                cursor.x < width && cursor.y < height,
                "{width}x{height} after {keys:?}: caret at {cursor:?}"
            );
            if width >= 80 && keys == "/xq" {
                let screen = draw(&model);
                assert!(
                    screen.contains("xq"),
                    "{width}x{height}: the prompt drew nowhere:\n{screen}"
                );
            }
        }
    }
}

/// `fixture`, with a conversation on its first task: `extra` one-line comments, then two.
fn commented(size: (u16, u16), extra: i64) -> Model {
    let mut model = fixture(size);
    let by = |name: &str| {
        Some(User {
            username: name.to_string(),
            ..User::default()
        })
    };
    let mut comments: Vec<TaskComment> = (1..=extra)
        .map(|n| TaskComment {
            id: CommentId(n),
            comment: format!("<p>earlier {n}</p>"),
            author: by("alice"),
            created: at(-3),
            ..TaskComment::default()
        })
        .collect();
    comments.push(TaskComment {
        id: CommentId(90),
        comment: "<p>The vendor says the cookie is set by <strong>POST</strong>, not GET.</p>"
            .to_string(),
        author: by("alice"),
        created: at(-1),
        ..TaskComment::default()
    });
    comments.push(TaskComment {
        id: CommentId(-1),
        comment: "<p>a&lt;b &amp; that fixed it</p>".to_string(),
        created: at(0),
        ..TaskComment::default()
    });
    model.data.tasks[0].comments = comments;
    model
}

fn key(model: &mut Model, code: KeyCode) {
    update(model, Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

#[test]
fn comments_follow_the_description_in_the_preview() {
    let drawn = draw(&commented((160, 50), 0));
    assert!(drawn.contains("├─ Comments · 2 ──"), "{drawn}");
    golden("160x50-comments.txt", &drawn);
}

#[test]
fn the_comments_box_reads_and_writes_on_a_phone() {
    let mut model = commented((45, 20), 0);
    key(&mut model, KeyCode::Char('c'));
    golden("45x20-comments.txt", &draw(&model));
}

#[test]
fn a_long_thread_opens_at_its_newest_and_scrolls_to_its_oldest() {
    let mut model = commented((80, 24), 30);
    key(&mut model, KeyCode::Char('c'));
    let drawn = draw(&model);
    assert!(drawn.contains("a<b & that fixed it"), "{drawn}");
    assert!(!drawn.contains("earlier 1 "), "{drawn}");

    for _ in 0..40 {
        key(&mut model, KeyCode::PageUp);
    }
    let top = draw(&model);
    assert!(top.contains("earlier 1"), "{top}");
    // Held to what there is, so the first key back down moves.
    key(&mut model, KeyCode::Down);
    assert_ne!(draw(&model), top);
}

#[test]
fn an_empty_comments_box_says_whether_the_server_was_asked() {
    let mut model = fixture((45, 20));
    key(&mut model, KeyCode::Char('c'));
    assert!(draw(&model).contains("tasks_comments"));
    model.data.tasks[0].comment_count = Some(0);
    assert!(draw(&model).contains("No comments yet"));
}

#[test]
fn the_version_is_in_the_header_and_on_a_phone_in_the_help() {
    let mut wide = fixture((120, 40));
    wide.version = "9.8.7".to_string();
    let drawn = draw(&wide);
    assert!(
        drawn.lines().next().unwrap().starts_with(" tui-do 9.8.7  "),
        "{drawn}"
    );

    let mut phone = fixture((45, 20));
    phone.version = "9.8.7-dev (abc1234)".to_string();
    let header = draw(&phone).lines().next().unwrap().to_string();
    assert!(header.contains("Work"), "the list keeps its name: {header}");
    key(&mut phone, KeyCode::Char('?'));
    let drawn = draw(&phone);
    assert!(drawn.contains("9.8.7-dev (abc1234)"), "{drawn}");
    assert!(drawn.contains("j/k scrolls"), "{drawn}");
}

#[test]
fn z_t_paints_every_cell_of_the_screen_and_of_a_modal() {
    use ratatui::style::Color;

    let cells = |model: &Model| {
        let (width, height) = model.size;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| view(model, frame)).unwrap();
        terminal.backend().buffer().content.clone()
    };
    let mut model = fixture((160, 50));
    let before = cells(&model);
    assert!(before.iter().any(|cell| cell.bg == Color::Reset));

    for mode in [Mode::Light, Mode::Dark] {
        press_all(&mut model, &chars("zt"));
        assert_eq!(model.theme.mode(), mode);
        for modal in [false, true] {
            if modal {
                key(&mut model, KeyCode::Char('?'));
            }
            assert!(
                cells(&model)
                    .iter()
                    .all(|cell| cell.bg != Color::Reset && cell.fg != Color::Reset),
                "{mode:?}, modal {modal}"
            );
        }
        key(&mut model, KeyCode::Esc);
    }

    press_all(&mut model, &chars("zt"));
    model.status.toast = None;
    assert!(cells(&model) == before, "the third press puts it all back");
}

#[test]
fn a_resized_edit_form_shows_more_of_the_description() {
    let mut model = fixture((120, 40));
    let lines: Vec<String> = (1..=12)
        .map(|n| format!("{n:02} {}", "x".repeat(80)))
        .collect();
    let task = tui_do_core::models::Task {
        title: "a long one".to_string(),
        description: lines.join("\n"),
        ..Default::default()
    };
    model.modals.push(tui_do_ui::modal::Modal::Edit(Box::new(
        tui_do_ui::modal::EditState::new(&task, "Alpha", &model.now),
    )));
    let whole = |screen: &str| lines.iter().filter(|line| screen.contains(*line)).count();
    assert_eq!(whole(&draw(&model)), 0);

    model.panes.widths.edit_width = Some(112);
    model.panes.widths.edit_lines = Some(12);
    let screen = draw(&model);
    assert_eq!(whole(&screen), 12, "{screen}");
    assert!(screen.contains(" Labels "), "{screen}");
}
