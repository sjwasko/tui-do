//! Every key, in every pane, dialog and text field.
//!
//! The other tests press the keys a feature is about. These press all of them everywhere,
//! and hold what must be true whatever was pressed: nothing panics at any size, the
//! keyboard is never on something that is not drawn, a letter typed in a field is typed
//! and nothing else, and Esc always closes the box on top.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::panic::{catch_unwind, AssertUnwindSafe};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};
use tui_do_core::models::{Label, LabelId, Project, ProjectId, Task, TaskComment, TaskId};
use tui_do_core::store::Mutation;
use tui_do_core::Config;
use tui_do_ui::keymap::{Action, Context, Key, KEYMAP};
use tui_do_ui::modal::{EditField, KeysChangedState, Modal};
use tui_do_ui::model::Focus;
use tui_do_ui::query::Scope;
use tui_do_ui::update::{reload_everything, update};
use tui_do_ui::{Effect, Model, Msg};

/// Wide, ordinary, a phone, and too small for anything.
const SIZES: [(u16, u16); 4] = [(160, 40), (80, 24), (45, 16), (18, 5)];

fn tasks() -> Vec<Task> {
    let label = |id, title: &str| Label {
        id: LabelId(id),
        title: title.to_string(),
        ..Label::default()
    };
    (1..=30)
        .map(|id| Task {
            id: TaskId(id),
            project_id: ProjectId(1 + id % 3),
            title: format!("task {id} 日本 https://a.example/{id}"),
            description: "https://b.example/x\n\n- one\n- two\n\n│ a │ b │".to_string(),
            priority: id % 6,
            labels: vec![label(1, "urgent"), label(2, "in progress")],
            comment_count: Some(1),
            comments: vec![TaskComment {
                comment: "a comment".to_string(),
                ..TaskComment::default()
            }],
            ..Task::default()
        })
        .collect()
}

/// Answer what the runtime would, so the keys act on loaded data.
fn settle(model: &mut Model, effects: &[Effect], tasks: &[Task]) {
    for effect in effects {
        if let Effect::LoadTasks { id, .. } = effect {
            let tasks = tasks.to_vec();
            update(model, Msg::TasksLoaded { id: *id, tasks });
        }
    }
}

fn loaded() -> Model {
    let now = "2026-08-24T12:00:00Z".parse::<jiff::Timestamp>().unwrap();
    let now = now.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let mut model = Model::new(&Config::example(), Scope::All, now, (160, 40));
    let effects = reload_everything(&mut model);
    settle(&mut model, &effects, &tasks());
    let project = |id, title: &str, parent| Project {
        id: ProjectId(id),
        title: title.to_string(),
        parent_project_id: ProjectId(parent),
        ..Project::default()
    };
    let projects = vec![
        project(1, "Alpha", 0),
        project(2, "Child", 1),
        project(3, "Home", 0),
    ];
    update(&mut model, Msg::ProjectsLoaded(projects));
    update(&mut model, Msg::LabelsLoaded(tasks()[0].labels.clone()));
    model
}

fn press(model: &mut Model, code: KeyCode, mods: KeyModifiers) -> Vec<Effect> {
    update(model, Msg::Key(KeyEvent::new(code, mods)))
}

/// Press a script: plain characters, `^x` for Ctrl, `~` Enter, `»` Tab, `«` Left.
fn script(model: &mut Model, keys: &str) {
    let mut keys = keys.chars();
    while let Some(c) = keys.next() {
        let (code, mods) = match c {
            '^' => (KeyCode::Char(keys.next().unwrap()), KeyModifiers::CONTROL),
            '~' => (KeyCode::Enter, KeyModifiers::NONE),
            '»' => (KeyCode::Tab, KeyModifiers::NONE),
            '«' => (KeyCode::Left, KeyModifiers::NONE),
            c => (KeyCode::Char(c), KeyModifiers::NONE),
        };
        let effects = press(model, code, mods);
        settle(model, &effects, &tasks());
    }
}

/// Every place a key can land: each pane plain, zoomed, part way through a chord and with
/// nothing in it, then each dialog and each field, as opened, emptied and typed in.
fn places() -> Vec<(String, Model)> {
    let mut places = Vec::new();
    for (name, focus) in [
        ("lists", Focus::Sidebar),
        ("tasks", Focus::List),
        ("details", Focus::Preview),
    ] {
        for keys in ["", "zz", "z", "g", "/task~", "Gt", "x", "zp", "zs"] {
            let mut model = loaded();
            model.focus = focus;
            script(&mut model, keys);
            places.push((format!("{name} [{keys}]"), model));
        }
    }
    let mut empty = loaded();
    let id = empty.query_id;
    update(
        &mut empty,
        Msg::TasksLoaded {
            id,
            tasks: Vec::new(),
        },
    );
    places.push(("no tasks".to_string(), empty));

    let mut dialogs = vec![
        "?", "/", "n", "p", "d", "l", "c", "m", "o", " ", ":", "gp", "ga",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    dialogs.extend((0..7).map(|field| format!("e{}", "»".repeat(field))));
    dialogs.extend(
        [
            "l^e",
            "l^e»",
            "nbuy milk *brandnew~",
            "nbuy milk *brandnew~y",
        ]
        .map(String::from),
    );
    for open in dialogs {
        for typed in ["", "^u", "^u日é«", "zz"] {
            let mut model = loaded();
            script(&mut model, &open);
            assert!(!model.modals.is_empty(), "{open:?} opened nothing");
            script(&mut model, typed);
            if !model.modals.is_empty() {
                places.push((format!("dialog [{open}] [{typed}]"), model));
            }
        }
    }
    let mut notice = loaded();
    let state = KeysChangedState::new("https://notes.example");
    notice.modals.push(Modal::KeysChanged(state));
    places.push(("keys changed".to_string(), notice));
    places
}

/// Everything a keyboard sends.
fn keys() -> Vec<(KeyCode, KeyModifiers)> {
    let named = [
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::Tab,
        KeyCode::BackTab,
        KeyCode::Backspace,
        KeyCode::Delete,
        KeyCode::Insert,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
    ];
    let named: Vec<_> = named.into_iter().chain((1..=12).map(KeyCode::F)).collect();
    let mut keys = Vec::new();
    for mods in [
        KeyModifiers::NONE,
        KeyModifiers::SHIFT,
        KeyModifiers::CONTROL,
        KeyModifiers::ALT,
    ] {
        keys.extend(named.iter().map(|code| (*code, mods)));
    }
    let printable = (' '..='~').chain(['é', '日', '🇺', '\u{301}', '│']);
    for c in printable {
        keys.push((KeyCode::Char(c), KeyModifiers::NONE));
        keys.push((KeyCode::Char(c), KeyModifiers::ALT));
        if c.is_ascii() && !c.is_ascii_uppercase() {
            keys.push((KeyCode::Char(c), KeyModifiers::CONTROL));
        }
    }
    keys
}

/// The text of the field the keyboard is in, when it is in one.
fn field(model: &Model) -> Option<String> {
    let input = match model.modals.last()? {
        Modal::Search(state) => &state.input,
        Modal::Add(state) => return Some(state.value().to_string()),
        Modal::Picker(state) => &state.input,
        Modal::Due(state) => &state.input,
        Modal::Labels(state) => &state.input,
        Modal::Comments(state) => &state.input,
        Modal::LabelEdit(state) => state.field(state.field),
        Modal::Edit(state) => match state.focus {
            EditField::Title => &state.title,
            EditField::Description => &state.description,
            EditField::Priority => &state.priority,
            EditField::Due => &state.due,
            EditField::Start => &state.start,
            EditField::Project => &state.project,
            EditField::Labels => &state.labels,
        },
        _ => return None,
    };
    Some(input.value().to_string())
}

/// What must be true after any key at all.
fn check(model: &Model, sizes: &[(u16, u16)]) -> Result<(), String> {
    for &(width, height) in sizes {
        let mut sized = model.clone();
        update(&mut sized, Msg::Resize(width, height));
        draw(&sized)?;
    }
    draw(model)
}

fn draw(model: &Model) -> Result<(), String> {
    let (width, height) = model.size;
    let frames = model.frames();
    match model.focus {
        Focus::Sidebar if frames.sidebar.is_none() => return Err("lists not drawn".to_string()),
        Focus::Preview if frames.preview.is_none() => return Err("details not drawn".to_string()),
        _ => {}
    }
    if model.selected_task().is_none() && !model.data.tasks.is_empty() {
        return Err("no task selected".to_string());
    }
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| tui_do_ui::view(model, frame))
        .unwrap();
    let at = terminal.get_cursor_position().unwrap();
    if at.x >= width || at.y >= height {
        return Err(format!("caret off the screen at {at:?}"));
    }
    Ok(())
}

/// What is wrong with how `model` took this key, if anything is.
fn wrong(
    before: &Model,
    code: KeyCode,
    mods: KeyModifiers,
    sizes: &[(u16, u16)],
) -> Result<Model, String> {
    let mut model = before.clone();
    let effects = press(&mut model, code, mods);
    let quits = effects.contains(&Effect::Quit);
    let ctrl_c = code == KeyCode::Char('c') && mods == KeyModifiers::CONTROL;
    let in_box = before.modals.len();
    let bare = mods == KeyModifiers::NONE;
    let is = |c| code == KeyCode::Char(c) && bare;

    // The command palette runs any command by name, these two included.
    let by_name = code == KeyCode::Enter && matches!(before.modals.last(), Some(Modal::Picker(_)));

    let quit_key = ctrl_c || (is('q') && in_box == 0 && before.pending.is_empty());
    if quits != quit_key && !by_name {
        return Err(format!("quits: {quits}"));
    }
    let deletes = effects.iter().any(|e| {
        matches!(
            e,
            Effect::Apply {
                mutation: Mutation::DeleteTask { .. },
                ..
            }
        )
    });
    let redo = code == KeyCode::Char('r') && mods == KeyModifiers::CONTROL;
    let delete_key = in_box == 0 && (is('x') || (code == KeyCode::Delete && bare) || redo);
    if deletes && !delete_key && !by_name {
        return Err("deletes a task".to_string());
    }
    if in_box > 0 {
        if code == KeyCode::Esc && model.modals.len() >= in_box {
            return Err("Esc leaves the box open".to_string());
        }
        if let KeyCode::Char(c) = code {
            // Ctrl or Alt with a letter is not the letter. Only the chords a box names work.
            let named = mods == KeyModifiers::CONTROL && "cusen".contains(c);
            // The comments box brings a scroll left too far by a resize back on any key.
            let comments = matches!(before.modals.last(), Some(Modal::Comments(_)));
            let changed = model != *before && !(comments && field(&model) == field(before));
            if !bare && !named && (changed || !effects.is_empty()) {
                return Err("a chord nothing names did something".to_string());
            }
            if bare {
                typed(before, &model, &effects, c)?;
            }
        }
    } else {
        let mut chord = before.pending.clone();
        chord.extend(Key::from_event(KeyEvent::new(code, mods)));
        let bound = KEYMAP.iter().any(|binding| {
            (binding.context == Context::Global || binding.context == before.context())
                && binding.keys.iter().any(|keys| keys.starts_with(&chord))
        });
        let mut idle = before.clone();
        idle.pending.clear();
        if !bound && !ctrl_c && (model != idle || !effects.is_empty()) {
            return Err("an unbound key did something".to_string());
        }
    }
    settle(&mut model, &effects, &tasks());
    // A key that changed nothing drew nothing new.
    if model != *before {
        check(&model, sizes)?;
    }
    Ok(model)
}

/// A letter typed in a field goes in the field, and does nothing else.
fn typed(before: &Model, after: &Model, effects: &[Effect], c: char) -> Result<(), String> {
    let (Some(was), Some(is)) = (field(before), field(after)) else {
        return if field(before).is_some() {
            Err("a letter closed the field".to_string())
        } else {
            Ok(())
        };
    };
    let exempt = match before.modals.last() {
        Some(Modal::Labels(_)) => c == ' ',
        Some(Modal::Add(_)) => c == '?',
        Some(Modal::Edit(state)) => state.focus == EditField::Priority,
        _ => false,
    };
    let searching = matches!(before.modals.last(), Some(Modal::Search(_)));
    if !exempt && (is.len() != was.len() + c.len_utf8() || !is.contains(c)) {
        return Err(format!("{was:?} became {is:?}"));
    }
    if !effects.is_empty() && !searching {
        return Err(format!("typing caused {effects:?}"));
    }
    Ok(())
}

/// Try one key and name what went wrong, a panic included.
fn attempt(
    place: &str,
    model: &Model,
    (code, mods): (KeyCode, KeyModifiers),
    sizes: &[(u16, u16)],
    bugs: &mut Vec<String>,
) -> Option<Model> {
    let result = catch_unwind(AssertUnwindSafe(|| wrong(model, code, mods, sizes)))
        .unwrap_or_else(|_| Err("PANIC".to_string()));
    result
        .map_err(|why| bugs.push(format!("{place} + {mods:?} {code:?}: {why}")))
        .ok()
}

/// Run `job` over `items` on every core, and gather the bugs.
fn on_every_core<T: Sync>(items: &[T], job: impl Fn(&T, &mut Vec<String>) + Sync) {
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let run = || {
        let mut bugs = Vec::new();
        while let Some(item) = items.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            job(item, &mut bugs);
        }
        bugs
    };
    let bugs: Vec<String> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
        runs.into_iter()
            .flat_map(|run| run.join().unwrap())
            .collect()
    });
    report(&bugs);
}

fn report(bugs: &[String]) {
    // One line for each way of going wrong, with the first key that did.
    let mut kinds = std::collections::BTreeMap::new();
    for bug in bugs {
        let kind = bug.rsplit(": ").next().unwrap_or_default();
        kinds.entry(kind).or_insert((bug, 0)).1 += 1;
    }
    let shown: Vec<_> = kinds
        .values()
        .map(|(bug, n)| format!("{n} like {bug}"))
        .collect();
    assert!(
        bugs.is_empty(),
        "{} wrong:\n{}",
        bugs.len(),
        shown.join("\n")
    );
}

#[test]
fn every_key_is_right_in_every_place() {
    on_every_core(&places(), |(place, model), bugs| {
        for key in keys() {
            attempt(place, model, key, &SIZES, bugs);
        }
    });
}

/// A key that is bound but does nothing, silently, reads as broken.
#[test]
fn every_bound_key_does_something_or_says_why_not() {
    let mut dead = Vec::new();
    for (name, focus) in [
        ("lists", Focus::Sidebar),
        ("tasks", Focus::List),
        ("details", Focus::Preview),
    ] {
        for binding in KEYMAP {
            let mut model = loaded();
            model.focus = focus;
            if binding.context != Context::Global && binding.context != model.context() {
                continue;
            }
            // From the middle, so that up and down both have somewhere to go.
            // Short, so that the details have something to scroll.
            update(&mut model, Msg::Resize(160, 12));
            script(&mut model, "jjj");
            for chord in binding.keys {
                let mut after = model.clone();
                let mut effects = Vec::new();
                for key in *chord {
                    effects = press(&mut after, key.code, key.mods);
                }
                // Esc in the task list is already as far back as it goes.
                let back = binding.action == Action::Back && focus == Focus::List;
                if after == model && effects.is_empty() && !back {
                    dead.push(format!("{name}: {}", binding.keys_display()));
                }
            }
        }
    }
    assert!(dead.is_empty(), "{dead:#?}");
}

/// Every key after every other, from every place. Minutes of work, so it is run by name:
/// `cargo test --release -p tui-do-ui --test keys -- --ignored`.
#[test]
#[ignore = "slow; run in release"]
fn every_pair_of_keys_is_right_in_every_place() {
    let places = places();
    let firsts: Vec<_> = (0..places.len())
        .flat_map(|at| keys().into_iter().map(move |key| (at, key)))
        .collect();
    on_every_core(&firsts, |(at, first), bugs| {
        let (place, model) = &places[*at];
        let Some(next) = attempt(place, model, *first, &[], bugs) else {
            return;
        };
        // The same place again is the same answers again.
        if next != *model {
            // Every size was drawn for the first key alone, so these take turns.
            for (turn, second) in keys().into_iter().enumerate() {
                let size = &SIZES[turn % SIZES.len()..=turn % SIZES.len()];
                attempt(&format!("{place} + {first:?}"), &next, second, size, bugs);
            }
        }
    });
}

/// Long random runs of keys, with syncs, resizes and vanishing tasks between them.
#[test]
#[ignore = "slow; run in release"]
fn long_random_runs_of_keys_never_break_anything() {
    let keys: Vec<_> = keys()
        .into_iter()
        .filter(|(code, mods)| {
            // Weighted to plain keys: the chords are mostly ignored by design.
            *mods == KeyModifiers::NONE || matches!(code, KeyCode::Char('u' | 's' | 'e' | 'n'))
        })
        .collect();
    let seeds: Vec<u64> = (1..=400).collect();
    on_every_core(&seeds, |seed, bugs| {
        let mut model = loaded();
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut trail = Vec::new();
        for _ in 0..1500 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let roll = usize::try_from(state >> 33).unwrap();
            match roll % 40 {
                0 => {
                    let (width, height) = SIZES[roll / 40 % SIZES.len()];
                    update(&mut model, Msg::Resize(width, height));
                }
                1 => {
                    let mut some = tasks();
                    some.truncate(roll / 40 % 30);
                    let id = model.query_id;
                    update(&mut model, Msg::TasksLoaded { id, tasks: some });
                }
                _ => {
                    let key = keys[roll / 40 % keys.len()];
                    trail.push(format!("{key:?}"));
                    let from = trail.len().saturating_sub(12);
                    let place = format!("seed {seed}, after {}", trail[from..].join(" "));
                    match attempt(&place, &model, key, &[], bugs) {
                        Some(next) => model = next,
                        None => break,
                    }
                }
            }
        }
    });
}
